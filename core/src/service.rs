//! GUI に依存しないファイル入出力。iced 版と Tauri 版で共有する。

pub use crate::decode::safe_file_name;
use crate::decode::{self, HashEntry};
use crate::encode::{self, EcLevel, EncodeInput};
use crate::error::{Error, Result};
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
) -> Result<Vec<String>> {
    let (data, filename) = match (file_path, text) {
        (Some(path), _) => {
            if path.trim().is_empty() {
                return Err(Error::EmptyFilePath);
            }
            let data = std::fs::read(path)
                .map_err(|source| Error::ReadFile { path: None, source })?;
            let name = Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "unknown".to_string());
            (data, name)
        }
        (None, Some(text)) if !text.trim().is_empty() => {
            (text.as_bytes().to_vec(), DIRECT_TEXT.to_string())
        }
        _ => return Err(Error::EmptyText),
    };
    let input = EncodeInput { data, filename, compress, ec_level };
    Ok(encode::encode(input)?.fragments)
}

/// 入力ファイル群を解析する。読めないファイルはエラーを返して読み飛ばす
pub fn load_entries(
    files: &[String],
) -> (HashMap<String, HashEntry>, Vec<Error>) {
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    for path in files {
        match std::fs::read_to_string(path) {
            Ok(s) => lines.extend(s.lines().map(str::to_string)),
            Err(source) => errors
                .push(Error::ReadFile { path: Some(path.clone()), source }),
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
    ) -> Result<PathBuf> {
        Ok(match self {
            OutputDir::SameAsInput => files
                .first()
                .and_then(|f| Path::new(f).parent())
                .map(Path::to_path_buf)
                .unwrap_or_default(),
            OutputDir::Downloads => {
                downloads.ok_or(Error::DownloadsNotFound)?
            }
            OutputDir::CurrentDir => PathBuf::new(),
            OutputDir::Custom(d) if d.trim().is_empty() => {
                return Err(Error::EmptyOutputDir);
            }
            OutputDir::Custom(d) => PathBuf::from(d),
        })
    }
}

/// 復元結果
#[derive(Debug)]
pub enum Restored {
    File(PathBuf),
    Text(String),
}

/// 1件を復元する。ファイルは `out_dir` の直下に書き込む
pub fn restore(entry: &HashEntry, out_dir: &Path) -> Result<Restored> {
    let in_restore =
        |e| Error::Restore { hash: entry.hash.clone(), source: Box::new(e) };
    let meta = entry
        .meta
        .as_ref()
        .ok_or_else(|| in_restore(Error::UnknownQrCount))?;
    let data = decode::reconstruct(entry).map_err(in_restore)?;
    let name = meta.filename.as_str();
    if name == DIRECT_TEXT {
        return String::from_utf8(data)
            .map(Restored::Text)
            .map_err(Error::Utf8);
    }
    let path = out_dir.join(safe_file_name(name)?);
    std::fs::write(&path, data)
        .map_err(|source| Error::WriteFile { path: path.clone(), source })?;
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
    fn output_dir_resolution() {
        let files = vec!["frags.txt".to_string()];
        let dir = OutputDir::SameAsInput.resolve(&files, None).unwrap();
        assert_eq!(dir.join("a"), PathBuf::from("a"));
        assert!(matches!(
            OutputDir::Custom(" ".into()).resolve(&files, None),
            Err(Error::EmptyOutputDir)
        ));
    }
}
