//! 画面に返す形への変換。共通処理は file2qr-core にある。

use file2qr_core::encode::EcLevel;
use file2qr_core::service::{self, Restored};
use serde::Serialize;
use std::path::Path;

pub fn parse_level(s: &str) -> Result<EcLevel, String> {
    EcLevel::all()
        .iter()
        .copied()
        .find(|l| l.label() == s)
        .ok_or_else(|| format!("不明なエラー訂正レベル: {}", s))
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
    let (map, errors) = service::load_entries(files);
    let mut entries: Vec<EntryView> = map
        .values()
        .map(|e| EntryView {
            hash: e.hash.clone(),
            filename: e.meta.as_ref().map(|m| m.filename.clone()),
            compressed: e.meta.as_ref().map(|m| m.compressed),
            missing: e.missing_indices(),
            complete: e.is_complete(),
        })
        .collect();
    entries.sort_by(|a, b| a.hash.cmp(&b.hash));
    Analysis { entries, errors }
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
    let (map, errors) = service::load_entries(files);
    let mut out = DecodeOutcome { errors, ..Default::default() };
    for hash in hashes {
        let result = map
            .get(hash)
            .ok_or_else(|| {
                format!("復元エラー ({}): データがありません", hash)
            })
            .and_then(|entry| service::restore(entry, out_dir));
        match result {
            Ok(Restored::File(_)) => out.saved += 1,
            Ok(Restored::Text(t)) => out.texts.push(t),
            Err(e) => out.errors.push(e),
        }
    }
    out
}
