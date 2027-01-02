//! 画面に返す形への変換。共通処理は file2qr-core にある。

use crate::error::AppError;
use file2qr_core::encode::EcLevel;
use file2qr_core::service::{self, RestoreOptions, Restored, Saved};
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

pub fn parse_level(s: &str) -> Result<EcLevel, AppError> {
    EcLevel::all()
        .iter()
        .copied()
        .find(|l| l.label() == s)
        .ok_or_else(|| AppError::UnknownLevel(s.to_string()))
}

#[derive(Debug, Serialize)]
pub struct EntryView {
    pub hash: String,
    pub filename: Option<String>,
    /// 画面表示用のファイル名 (紛らわしい文字は記号にする)
    pub label: Option<String>,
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
    let (map, errors) = service::load_entries(files);
    let mut entries: Vec<EntryView> = map
        .values()
        .map(|e| EntryView {
            hash: e.hash.clone(),
            filename: e.meta.as_ref().map(|m| m.filename.clone()),
            label: e.meta.as_ref().map(|m| service::display_name(&m.filename)),
            compressed: e.meta.as_ref().map(|m| m.compressed),
            missing: e.missing_indices(),
            complete: e.is_complete(),
        })
        .collect();
    entries.sort_by(|a, b| a.hash.cmp(&b.hash));
    let errors = errors.iter().map(ToString::to_string).collect();
    Analysis { entries, errors }
}

#[derive(Debug, Default, Serialize)]
pub struct DecodeOutcome {
    pub saved: usize,
    /// ファイル名の問題で名前を変えたもの ("元の名前 → 保存名")
    pub changed: Vec<String>,
    /// 別名で保存したファイル名
    pub renamed: Vec<String>,
    /// 上書きしたファイル名
    pub overwritten: Vec<String>,
    pub texts: Vec<String>,
    pub errors: Vec<String>,
}

pub fn decode_selected(
    files: &[String],
    hashes: &[String],
    out_dir: &Path,
    options: RestoreOptions,
) -> DecodeOutcome {
    let (map, errors) = service::load_entries(files);
    let mut out = DecodeOutcome {
        errors: errors.iter().map(ToString::to_string).collect(),
        ..Default::default()
    };
    let mut written = HashSet::new();
    for hash in hashes {
        let result = map
            .get(hash)
            .ok_or_else(|| AppError::NoData(hash.clone()))
            .and_then(|entry| {
                Ok(service::restore(entry, out_dir, options, &mut written)?)
            });
        match result {
            Ok(Restored::File { path, saved, changed_from }) => {
                out.saved += 1;
                let name = path.file_name().map_or_else(String::new, |n| {
                    service::display_name(&n.to_string_lossy())
                });
                if let Some(original) = changed_from {
                    out.changed.push(format!("「{original}」→「{name}」"));
                }
                match saved {
                    Saved::Created => {}
                    Saved::Renamed => out.renamed.push(name),
                    Saved::Overwritten => out.overwritten.push(name),
                }
            }
            Ok(Restored::Text(t)) => out.texts.push(t),
            Err(e) => out.errors.push(e.to_string()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "file2qr-tauri-{}-{}",
            std::process::id(),
            name
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// フラグメントを1行ずつ書いた入力ファイルを作る
    fn write_input(dir: &Path, fragments: &[String]) -> Vec<String> {
        let path = dir.join("input.txt");
        std::fs::write(&path, fragments.join("\n")).unwrap();
        vec![path.to_string_lossy().into_owned()]
    }

    fn text_fragments(text: &str) -> Vec<String> {
        service::make_fragments(None, Some(text), false, EcLevel::L).unwrap()
    }

    #[test]
    fn parse_level_accepts_every_label() {
        for level in EcLevel::all() {
            let parsed = parse_level(level.label()).unwrap();
            assert_eq!(parsed.label(), level.label());
        }
        assert!(parse_level("X").is_err());
    }

    #[test]
    fn analyze_reports_complete_entry() {
        let dir = temp_dir("complete");
        let files = write_input(&dir, &text_fragments("hello"));

        let analysis = analyze(&files);

        assert!(analysis.errors.is_empty());
        assert_eq!(analysis.entries.len(), 1);
        let entry = &analysis.entries[0];
        assert!(entry.complete);
        assert!(entry.missing.is_empty());
        assert_eq!(entry.filename.as_deref(), Some(service::DIRECT_TEXT));
        assert_eq!(entry.compressed, Some(false));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn analyze_reports_missing_fragment() {
        let dir = temp_dir("missing");
        let mut fragments = text_fragments(&"a".repeat(10_000));
        let total = fragments.len();
        assert!(total > 1);
        fragments.pop();
        let files = write_input(&dir, &fragments);

        let analysis = analyze(&files);

        assert!(!analysis.entries[0].complete);
        assert_eq!(analysis.entries[0].missing, vec![total]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn analyze_reports_unreadable_file() {
        let dir = temp_dir("unreadable");
        let files = vec![dir.join("none.txt").to_string_lossy().into_owned()];

        let analysis = analyze(&files);

        assert!(analysis.entries.is_empty());
        assert_eq!(analysis.errors.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn decode_selected_returns_text() {
        let dir = temp_dir("text");
        let files = write_input(&dir, &text_fragments("こんにちは"));
        let hash = analyze(&files).entries[0].hash.clone();

        let outcome =
            decode_selected(&files, &[hash], &dir, RestoreOptions::default());

        assert!(outcome.errors.is_empty());
        assert_eq!(outcome.saved, 0);
        assert_eq!(outcome.texts, vec!["こんにちは".to_string()]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn decode_selected_saves_file() {
        let dir = temp_dir("file");
        let source = dir.join("data.bin");
        let data: Vec<u8> = (0..=255).collect();
        std::fs::write(&source, &data).unwrap();
        let fragments = service::make_fragments(
            Some(&source.to_string_lossy()),
            None,
            true,
            EcLevel::L,
        )
        .unwrap();
        let files = write_input(&dir, &fragments);
        let hash = analyze(&files).entries[0].hash.clone();
        let out_dir = dir.join("out");
        std::fs::create_dir_all(&out_dir).unwrap();

        let outcome = decode_selected(
            &files,
            &[hash],
            &out_dir,
            RestoreOptions::default(),
        );

        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert_eq!(outcome.saved, 1);
        assert_eq!(std::fs::read(out_dir.join("data.bin")).unwrap(), data);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn decode_selected_reports_unknown_hash() {
        let dir = temp_dir("unknown");
        let files = write_input(&dir, &text_fragments("hello"));

        let outcome = decode_selected(
            &files,
            &["00000000".to_string()],
            &dir,
            RestoreOptions::default(),
        );

        assert_eq!(outcome.saved, 0);
        assert_eq!(outcome.errors.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
