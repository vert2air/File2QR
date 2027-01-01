//! GUI に依存しないファイル入出力。iced 版と Tauri 版で共有する。

use crate::decode::{self, HashEntry};
use crate::encode::{self, EcLevel, EncodeInput};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const DIRECT_TEXT: &str = "(direct_text)";

/// `file_path` があればファイル、なければ `text` をフラグメントにする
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

/// 出力先ディレクトリの選択肢
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", content = "path", rename_all = "snake_case")]
pub enum OutputDir {
    SameAsInput,
    Downloads,
    CurrentDir,
    Custom(String),
}

impl OutputDir {
    pub fn label(&self) -> &str {
        match self {
            OutputDir::SameAsInput => "入力ファイルと同じディレクトリ",
            OutputDir::Downloads => "Downloadsディレクトリ",
            OutputDir::CurrentDir => "カレントディレクトリ",
            OutputDir::Custom(_) => "指定ディレクトリ",
        }
    }

    /// カレントディレクトリは空のパスで返す (`join` すると相対パスになる)
    pub fn resolve(
        &self,
        files: &[String],
        downloads: Option<PathBuf>,
    ) -> Result<PathBuf, String> {
        Ok(match self {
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
        })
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

/// 復元結果
#[derive(Debug)]
pub enum Restored {
    File(PathBuf),
    Text(String),
}

/// 1件を復元する。ファイルは `out_dir` の直下に書き込む
pub fn restore(entry: &HashEntry, out_dir: &Path) -> Result<Restored, String> {
    let data = decode::reconstruct(entry)
        .map_err(|e| format!("復元エラー ({}): {}", entry.hash, e))?;
    let name = entry.filename.as_deref().unwrap_or("output");
    if name == DIRECT_TEXT {
        return String::from_utf8(data)
            .map(Restored::Text)
            .map_err(|e| format!("UTF-8変換エラー: {}", e));
    }
    let path = out_dir.join(safe_file_name(name)?);
    std::fs::write(&path, data).map_err(|e| {
        format!("ファイル書き込みエラー ({}): {}", path.display(), e)
    })?;
    Ok(Restored::File(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "file2qr-core-{}-{}",
            std::process::id(),
            name
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry_of(fragments: &[String]) -> HashEntry {
        let refs: Vec<&str> = fragments.iter().map(String::as_str).collect();
        decode::parse_lines(&refs).into_values().next().unwrap()
    }

    #[test]
    fn file_roundtrip() {
        let dir = temp_dir("file");
        let src = dir.join("data.bin");
        let data: Vec<u8> = (0..10_000).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &data).unwrap();
        let frags =
            make_fragments(src.to_str(), None, false, EcLevel::L).unwrap();
        let out_dir = dir.join("out");
        std::fs::create_dir_all(&out_dir).unwrap();
        restore(&entry_of(&frags), &out_dir).unwrap();
        assert_eq!(std::fs::read(out_dir.join("data.bin")).unwrap(), data);
    }

    #[test]
    fn text_roundtrip() {
        let frags = make_fragments(None, Some("こんにちは"), true, EcLevel::H)
            .unwrap();
        match restore(&entry_of(&frags), Path::new("")).unwrap() {
            Restored::Text(t) => assert_eq!(t, "こんにちは"),
            other => panic!("{other:?}"),
        }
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
        assert_eq!(dir.join("a"), PathBuf::from("a"));
        assert!(OutputDir::Custom(" ".into()).resolve(&files, None).is_err());
    }
}
