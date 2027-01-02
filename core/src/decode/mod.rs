#[cfg(test)]
mod tests;

use crate::encode::{MAX_DATA_BYTES, MAX_FRAGMENTS};
use crate::error::{Error, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use percent_encoding::percent_decode_str;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// 1つのフラグメント行を解析した結果
#[derive(Debug, Clone)]
pub struct ParsedFragment {
    pub hash: String,
    pub index: usize,
    pub chunk: String,
}

/// 1番目のQRコードに書かれているメタ情報
#[derive(Debug, Clone)]
pub struct Meta {
    pub qr_num: usize,
    pub filename: String,
    pub compressed: bool,
}

/// hash値ごとに集約したデータ
#[derive(Debug, Clone)]
pub struct HashEntry {
    pub hash: String,
    /// 1番目のQRコードを読むまでは `None`
    pub meta: Option<Meta>,
    pub fragments: HashMap<usize, String>,
}

impl HashEntry {
    pub fn new(hash: &str) -> Self {
        Self { hash: hash.to_string(), meta: None, fragments: HashMap::new() }
    }

    /// 不足しているフラグメントの番号を返す（1オリジン）
    pub fn missing_indices(&self) -> Vec<usize> {
        if let Some(meta) = &self.meta {
            (1..=meta.qr_num)
                .filter(|i| !self.fragments.contains_key(i))
                .collect()
        } else {
            vec![]
        }
    }

    pub fn is_complete(&self) -> bool {
        self.meta.is_some() && self.missing_indices().is_empty()
    }
}

/// テキスト行のリストからフラグメントを解析し、HashEntryのマップを返す
pub fn parse_lines(lines: &[&str]) -> HashMap<String, HashEntry> {
    let mut entries: HashMap<String, HashEntry> = HashMap::new();

    for line in lines {
        if let Some(frag) = parse_fragment_line(line) {
            let entry = entries
                .entry(frag.hash.clone())
                .or_insert_with(|| HashEntry::new(&frag.hash));

            // 1番目のフラグメント（1オリジン）からメタ情報を抽出
            if frag.index == 1
                && let Some(meta) = extract_meta(&frag.chunk)
            {
                entry.meta = Some(meta);
            }

            entry.fragments.insert(frag.index, frag.chunk);
        }
    }

    entries
}

/// 1行からフラグメントを抽出する
fn parse_fragment_line(line: &str) -> Option<ParsedFragment> {
    // パターン: <8桁hex>:<3桁数字>:<残り>
    let re_find = |s: &str| -> Option<(usize, usize)> {
        let bytes = s.as_bytes();
        'outer: for i in 0..s.len() {
            if i + 8 >= s.len() {
                break;
            }
            for j in 0..8 {
                if !bytes[i + j].is_ascii_hexdigit() {
                    continue 'outer;
                }
            }
            if bytes[i + 8] != b':' {
                continue;
            }
            if i + 12 >= s.len() {
                continue;
            }
            for j in 0..3 {
                if !bytes[i + 9 + j].is_ascii_digit() {
                    continue 'outer;
                }
            }
            if bytes[i + 12] != b':' {
                continue;
            }
            return Some((i, i + 13));
        }
        None
    };

    if let Some((start, end)) = re_find(line) {
        let hash = &line[start..start + 8];
        let index_str = &line[start + 9..start + 12];
        let chunk = &line[end..];
        if let Ok(index) = index_str.parse::<usize>() {
            return Some(ParsedFragment {
                hash: hash.to_string(),
                index,
                chunk: chunk.to_string(),
            });
        }
    }
    None
}

/// 1番目（0始まり）のchunkからメタ情報を抽出
fn extract_meta(chunk: &str) -> Option<Meta> {
    let parts: Vec<&str> = chunk.splitn(4, ':').collect();
    if parts.len() < 4 {
        return None;
    }
    // 総数は外部入力なので、範囲外の値は不正として捨てる
    let qr_num: usize = parts[0].parse().ok()?;
    if !(1..=MAX_FRAGMENTS).contains(&qr_num) {
        return None;
    }
    let filename_enc = parts[1];
    let comp_flag = parts[2];
    let filename =
        percent_decode_str(filename_enc).decode_utf8().ok()?.to_string();
    let compressed = comp_flag == "xv";
    Some(Meta { qr_num, filename, compressed })
}

/// 完全なHashEntryからデータを復元
pub fn reconstruct(entry: &HashEntry) -> Result<Vec<u8>> {
    let meta = entry.meta.as_ref().ok_or(Error::UnknownQrCount)?;

    let mut qr_data = String::new();
    for i in 1..=meta.qr_num {
        let chunk =
            entry.fragments.get(&i).ok_or(Error::MissingFragment(i))?;
        qr_data.push_str(chunk);
    }

    let colon1 = qr_data.find(':').ok_or(Error::Format)?;
    let rest = &qr_data[colon1 + 1..];

    // 欠けや破損を検出する
    let actual = hex::encode(&Sha256::digest(rest.as_bytes())[..4]);
    if !actual.eq_ignore_ascii_case(&entry.hash) {
        return Err(Error::HashMismatch);
    }

    let colon2 = rest.find(':').ok_or(Error::Format)?;
    let rest2 = &rest[colon2 + 1..];
    let colon3 = rest2.find(':').ok_or(Error::Format)?;
    let b64 = &rest2[colon3 + 1..];

    let decoded = STANDARD.decode(b64).map_err(Error::Base64)?;

    if meta.compressed {
        decompress_xz(&decoded, MAX_DATA_BYTES)
    } else {
        Ok(decoded)
    }
}

/// QR データ中のファイル名は外部入力なので、出力先の外に書けないようにする
pub fn safe_file_name(name: &str) -> Result<&str> {
    let bad = matches!(name, "" | "." | "..")
        || name.contains(['/', '\\', '\0'])
        || (cfg!(windows) && name.contains(':'));
    if bad { Err(Error::UnsafeFileName(name.to_string())) } else { Ok(name) }
}

/// 解凍後のサイズが `limit` を超えたら中断する
fn decompress_xz(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    use std::io::Read;
    use xz2::read::XzDecoder;
    use xz2::stream::Stream;

    // 解凍に使うメモリの上限 (このアプリが作るデータは 10 MB 程度)
    const MEMORY_LIMIT: u64 = 256 << 20;

    let stream = Stream::new_stream_decoder(MEMORY_LIMIT, 0)
        .map_err(|e| Error::Decompress(e.into()))?;
    let mut decoder =
        XzDecoder::new_stream(data, stream).take(limit as u64 + 1);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).map_err(Error::Decompress)?;
    if out.len() > limit {
        return Err(Error::DataTooLarge);
    }
    Ok(out)
}
