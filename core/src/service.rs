//! GUI に依存しないファイル入出力。iced 版と Tauri 版で共有する。

use crate::decode::{self, HashEntry};
use crate::encode::{self, EcLevel, EncodeInput};
use crate::error::{Error, Result};
pub use crate::filename::{
    NameHelp, RestoreOptions, display_name, name_help, safe_file_name,
};
use crate::filename::{name_problems, target_file_name};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Write};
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

/// ファイルをどう保存したか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    Created,
    /// 同名のファイルがあったので別名にした
    Renamed,
    /// 同名のファイルを置き換えた
    Overwritten,
}

/// 復元結果
#[derive(Debug)]
pub enum Restored {
    File {
        path: PathBuf,
        saved: Saved,
        /// ファイル名の問題で別の名前にしたときの、元の名前 (表示用)
        changed_from: Option<String>,
    },
    Text(String),
}

/// 1件を復元する。ファイルは `out_dir` の直下に書き込む。
///
/// `written` には今回の復元で書いたファイルを記録し、それは上書きしない。
pub fn restore(
    entry: &HashEntry,
    out_dir: &Path,
    options: RestoreOptions,
    written: &mut HashSet<PathBuf>,
) -> Result<Restored> {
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
    let target = target_file_name(name, &entry.hash, options)?;
    let changed_from = (target != name).then(|| display_name(name));
    let name = target.as_str();
    // 特殊な名前は、OS に読み替えられない形のパスで書き込む
    let out_dir = if cfg!(windows) && !name_problems(name).is_empty() {
        verbatim(out_dir)?
    } else {
        out_dir.to_path_buf()
    };
    let path = out_dir.join(name);
    let (path, saved) = if options.overwrite && replaceable(&path, written) {
        replace(&out_dir, &path, &data)?;
        (path, Saved::Overwritten)
    } else {
        write_new(&out_dir, name, &data)?
    };
    // 大文字小文字の違いなどを吸収するため、正規化したパスで覚える
    written.extend(std::fs::canonicalize(&path));
    Ok(Restored::File { path, saved, changed_from })
}

/// Windows では `\\?\` で始まるパスになり、名前がそのまま使われる
fn verbatim(dir: &Path) -> Result<PathBuf> {
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    std::fs::canonicalize(dir)
        .map_err(|source| Error::WriteFile { path: dir.to_path_buf(), source })
}

/// 上書きしてよい既存のファイルがあるか
fn replaceable(path: &Path, written: &HashSet<PathBuf>) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir())
        && std::fs::canonicalize(path).map_or(true, |p| !written.contains(&p))
}

/// 一時ファイルに書いてから置き換える。失敗しても元のファイルは残る
fn replace(out_dir: &Path, path: &Path, data: &[u8]) -> Result<()> {
    let temp_name = format!(".file2qr-{}.tmp", std::process::id());
    let (temp, _) = write_new(out_dir, &temp_name, data)?;
    std::fs::rename(&temp, path).map_err(|source| {
        let _ = std::fs::remove_file(&temp);
        Error::WriteFile { path: path.to_path_buf(), source }
    })
}

/// 同名のファイルがあれば "名前 (1).拡張子" のような別名で作成する
fn write_new(
    out_dir: &Path,
    name: &str,
    data: &[u8],
) -> Result<(PathBuf, Saved)> {
    let stem = Path::new(name).file_stem().unwrap_or_default();
    let ext = Path::new(name).extension();
    let mut number = 0;
    loop {
        let candidate = if number == 0 {
            name.to_string()
        } else {
            let ext = ext.map_or_else(String::new, |e| {
                format!(".{}", e.to_string_lossy())
            });
            format!("{} ({}){}", stem.to_string_lossy(), number, ext)
        };
        let path = out_dir.join(candidate);
        let error = |source| Error::WriteFile { path: path.clone(), source };
        // 存在確認と作成を同時に行う (リンク先への書き込みもしない)
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(data).map_err(error)?;
                let saved =
                    if number == 0 { Saved::Created } else { Saved::Renamed };
                return Ok((path, saved));
            }
            // 同名のディレクトリは、OS によって別の種類のエラーになる
            Err(e)
                if number < 9999
                    && (e.kind() == ErrorKind::AlreadyExists
                        || path.is_dir()) =>
            {
                number += 1;
            }
            Err(e) => return Err(error(e)),
        }
    }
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

    fn restore_once(
        fragments: &[String],
        out_dir: &Path,
        options: RestoreOptions,
    ) -> Restored {
        let entry = entry_of(fragments);
        restore(&entry, out_dir, options, &mut HashSet::new()).unwrap()
    }

    #[test]
    fn file_roundtrip() {
        let dir = temp_dir("file");
        let _ = std::fs::remove_dir_all(dir.join("out"));
        let src = dir.join("data.bin");
        let data: Vec<u8> = (0..10_000).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &data).unwrap();
        let frags =
            make_fragments(src.to_str(), None, false, EcLevel::L).unwrap();
        let out_dir = dir.join("out");
        std::fs::create_dir_all(&out_dir).unwrap();
        restore_once(&frags, &out_dir, RestoreOptions::default());
        assert_eq!(std::fs::read(out_dir.join("data.bin")).unwrap(), data);
    }

    #[test]
    fn restore_does_not_overwrite() {
        let dir = temp_dir("no-overwrite");
        let src = dir.join("data.bin");
        std::fs::write(&src, b"new").unwrap();
        let frags =
            make_fragments(src.to_str(), None, false, EcLevel::L).unwrap();
        std::fs::write(&src, b"old").unwrap();

        for expected in ["data (1).bin", "data (2).bin"] {
            match restore_once(&frags, &dir, RestoreOptions::default()) {
                Restored::File { path, saved, .. } => {
                    assert_eq!(saved, Saved::Renamed);
                    assert_eq!(path, dir.join(expected));
                    assert_eq!(std::fs::read(path).unwrap(), b"new");
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(std::fs::read(&src).unwrap(), b"old");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restore_overwrites_when_requested() {
        let dir = temp_dir("overwrite");
        let src = dir.join("data.bin");
        std::fs::write(&src, b"new").unwrap();
        let frags =
            make_fragments(src.to_str(), None, false, EcLevel::L).unwrap();
        std::fs::write(&src, b"old").unwrap();
        let entry = entry_of(&frags);
        let mut written = HashSet::new();

        // 1件目は置き換え、同じ回の2件目は1件目を残して別名にする
        for (file, expected) in [
            ("data.bin", Saved::Overwritten),
            ("data (1).bin", Saved::Renamed),
        ] {
            let options =
                RestoreOptions { overwrite: true, ..Default::default() };
            match restore(&entry, &dir, options, &mut written).unwrap() {
                Restored::File { path, saved, .. } => {
                    assert_eq!(saved, expected);
                    assert_eq!(path, dir.join(file));
                    assert_eq!(std::fs::read(path).unwrap(), b"new");
                }
                other => panic!("{other:?}"),
            }
        }
        // 一時ファイルは残らない
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Windows で、指定どおりの名前のファイルができることを確認する
    #[cfg(windows)]
    #[test]
    fn restore_keeps_unsafe_name_when_allowed() {
        let dir = temp_dir("unsafe-name");
        for name in ["NUL", "trail.txt."] {
            let input = EncodeInput {
                data: b"abc".to_vec(),
                filename: name.to_string(),
                compress: false,
                ec_level: EcLevel::L,
            };
            let frags = encode::encode(input).unwrap().fragments;
            let entry = entry_of(&frags);

            let refused = restore(
                &entry,
                &dir,
                RestoreOptions::default(),
                &mut HashSet::new(),
            );
            assert!(matches!(refused, Err(Error::UnsafeFileName { .. })));

            let options = RestoreOptions {
                allow_unsafe_name: true,
                ..Default::default()
            };
            match restore_once(&frags, &dir, options) {
                Restored::File { path, .. } => {
                    assert_eq!(path.file_name().unwrap(), name);
                    assert_eq!(std::fs::read(path).unwrap(), b"abc");
                }
                other => panic!("{other:?}"),
            }
        }
        let verbatim = std::fs::canonicalize(&dir).unwrap();
        std::fs::remove_dir_all(verbatim).unwrap();
    }

    #[test]
    fn restore_uses_fallback_name_for_broken_name() {
        let dir = temp_dir("fallback");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // ファイル名が UTF-8 でなく、パスも含むデータ
        let hash_data = "%2E%2E%2F%FF%2F::YWJj";
        let hash = hex::encode(
            &<sha2::Sha256 as sha2::Digest>::digest(hash_data)[..4],
        );
        let frags = vec![format!("{hash}:001:001:{hash_data}")];
        let options = RestoreOptions {
            strip_path: true,
            fallback_name: true,
            ..Default::default()
        };

        match restore_once(&frags, &dir, options) {
            Restored::File { path, changed_from, .. } => {
                assert_eq!(path, dir.join(format!("{hash}_contents.txt")));
                assert_eq!(std::fs::read(path).unwrap(), b"abc");
                assert_eq!(changed_from.unwrap(), "../\u{FFFD}/");
            }
            other => panic!("{other:?}"),
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn text_roundtrip() {
        let frags = make_fragments(None, Some("こんにちは"), true, EcLevel::H)
            .unwrap();
        match restore_once(&frags, Path::new(""), RestoreOptions::default()) {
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
