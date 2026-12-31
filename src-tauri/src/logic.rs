//! Tauri に依存しない処理。単体テストはここに書く。

use file2qr::decode::{self, HashEntry};
use file2qr::encode::{self, EcLevel, EncodeInput};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const DIRECT_TEXT: &str = "(direct_text)";

pub fn parse_level(s: &str) -> Result<EcLevel, String> {
    EcLevel::all()
        .iter()
        .copied()
        .find(|l| l.label() == s)
        .ok_or_else(|| format!("不明なエラー訂正レベル: {}", s))
}

pub fn make_fragments(
    file_path: Option<&str>,
    text: Option<&str>,
    compress: bool,
    ec_level: EcLevel,
) -> Result<Vec<String>, String> {
    let (data, filename) = match (file_path, text) {
        (Some(path), _) => {
            if path.trim().is_empty() {
                return Err("ファイルパスを指定してください".to_string());
            }
            let data = std::fs::read(path)
                .map_err(|e| format!("ファイル読み込みエラー: {}", e))?;
            let name = Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "unknown".to_string());
            (data, name)
        }
        (None, Some(text)) if !text.trim().is_empty() => {
            (text.as_bytes().to_vec(), DIRECT_TEXT.to_string())
        }
        _ => return Err("テキストを入力してください".to_string()),
    };
    let input = EncodeInput { data, filename, compress, ec_level };
    Ok(encode::encode(input)?.fragments)
}

/// 入力ファイル群を解析する。読めないファイルはエラー文言を返して読み飛ばす
pub fn load_entries(
    files: &[String],
) -> (HashMap<String, HashEntry>, Vec<String>) {
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    for path in files {
        match std::fs::read_to_string(path) {
            Ok(s) => lines.extend(s.lines().map(str::to_string)),
            Err(e) => errors
                .push(format!("ファイル読み込みエラー ({}): {}", path, e)),
        }
    }
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    (decode::parse_lines(&refs), errors)
}

#[derive(Debug, Serialize)]
pub struct EntryView {
    pub hash: String,
    pub filename: Option<String>,
    pub compressed: Option<bool>,
    pub missing: Vec<usize>,
    pub complete: bool,
}

#[derive(Debug, Serialize)]
pub struct Analysis {
    pub entries: Vec<EntryView>,
    pub errors: Vec<String>,
}

pub fn analyze(files: &[String]) -> Analysis {
    let (map, errors) = load_entries(files);
    let mut entries: Vec<EntryView> = map
        .values()
        .map(|e| EntryView {
            hash: e.hash.clone(),
            filename: e.filename.clone(),
            compressed: e.compressed,
            missing: e.missing_indices(),
            complete: e.is_complete(),
        })
        .collect();
    entries.sort_by(|a, b| a.hash.cmp(&b.hash));
    Analysis { entries, errors }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", content = "path", rename_all = "snake_case")]
pub enum OutputDir {
    SameAsInput,
    Downloads,
    CurrentDir,
    Custom(String),
}

impl OutputDir {
    pub fn resolve(
        &self,
        files: &[String],
        downloads: Option<PathBuf>,
    ) -> Result<PathBuf, String> {
        let dir = match self {
            OutputDir::SameAsInput => files
                .first()
                .and_then(|f| Path::new(f).parent())
                .map(Path::to_path_buf)
                .unwrap_or_default(),
            OutputDir::Downloads => {
                downloads.ok_or("Downloadsディレクトリが見つかりません")?
            }
            OutputDir::CurrentDir => PathBuf::new(),
            OutputDir::Custom(d) if d.trim().is_empty() => {
                return Err("出力ディレクトリを指定してください".to_string());
            }
            OutputDir::Custom(d) => PathBuf::from(d),
        };
        Ok(if dir.as_os_str().is_empty() { PathBuf::from(".") } else { dir })
    }
}

/// QR データ中のファイル名は外部入力なので、出力先の外に書けないようにする
pub fn safe_file_name(name: &str) -> Result<&str, String> {
    let bad = matches!(name, "" | "." | "..")
        || name.contains(['/', '\\', '\0'])
        || (cfg!(windows) && name.contains(':'));
    if bad {
        Err(format!("安全でないファイル名です: {}", name))
    } else {
        Ok(name)
    }
}

#[derive(Debug, Default, Serialize)]
pub struct DecodeOutcome {
    pub saved: usize,
    pub texts: Vec<String>,
    pub errors: Vec<String>,
}

pub fn decode_selected(
    files: &[String],
    hashes: &[String],
    out_dir: &Path,
) -> DecodeOutcome {
    let (map, errors) = load_entries(files);
    let mut out = DecodeOutcome { errors, ..Default::default() };
    for hash in hashes {
        let result = map
            .get(hash)
            .ok_or_else(|| "データがありません".to_string())
            .and_then(|entry| {
                let data = decode::reconstruct(entry)?;
                let name = entry.filename.as_deref().unwrap_or("output");
                if name == DIRECT_TEXT {
                    let text = String::from_utf8(data)
                        .map_err(|e| format!("UTF-8変換エラー: {}", e))?;
                    out.texts.push(text);
                } else {
                    let path = out_dir.join(safe_file_name(name)?);
                    std::fs::write(&path, data).map_err(|e| {
                        format!(
                            "ファイル書き込みエラー ({}): {}",
                            path.display(),
                            e
                        )
                    })?;
                    out.saved += 1;
                }
                Ok(())
            });
        if let Err(e) = result {
            out.errors.push(format!("復元エラー ({}): {}", hash, e));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "file2qr-tauri-{}-{}",
            std::process::id(),
            name
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_fragments(dir: &Path, fragments: &[String]) -> Vec<String> {
        let path = dir.join("frags.txt");
        std::fs::write(&path, fragments.join("\n")).unwrap();
        vec![path.to_string_lossy().to_string()]
    }

    #[test]
    fn file_roundtrip() {
        let dir = temp_dir("file");
        let src = dir.join("data.bin");
        let data: Vec<u8> = (0..10_000).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &data).unwrap();
        let frags =
            make_fragments(src.to_str(), None, false, EcLevel::L).unwrap();
        let files = write_fragments(&dir, &frags);
        let info = analyze(&files);
        assert!(info.entries[0].complete);

        let out_dir = dir.join("out");
        std::fs::create_dir_all(&out_dir).unwrap();
        let hashes = vec![info.entries[0].hash.clone()];
        let out = decode_selected(&files, &hashes, &out_dir);
        assert_eq!((out.saved, out.errors.len()), (1, 0));
        assert_eq!(std::fs::read(out_dir.join("data.bin")).unwrap(), data);
    }

    #[test]
    fn text_roundtrip() {
        let dir = temp_dir("text");
        let frags = make_fragments(None, Some("こんにちは"), true, EcLevel::H)
            .unwrap();
        let files = write_fragments(&dir, &frags);
        let hashes = vec![analyze(&files).entries[0].hash.clone()];
        let out = decode_selected(&files, &hashes, &dir);
        assert_eq!(out.texts, vec!["こんにちは".to_string()]);
    }

    #[test]
    fn rejects_path_traversal() {
        for name in ["", "..", "../a", "/etc/passwd", "a\\b"] {
            assert!(safe_file_name(name).is_err(), "{name}");
        }
        assert!(safe_file_name("報告書 v2.txt").is_ok());
    }

    #[test]
    fn output_dir_resolution() {
        let files = vec!["frags.txt".to_string()];
        let dir = OutputDir::SameAsInput.resolve(&files, None).unwrap();
        assert_eq!(dir, PathBuf::from("."));
        assert!(OutputDir::Custom(" ".into()).resolve(&files, None).is_err());
    }
}
