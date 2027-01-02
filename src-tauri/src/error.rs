//! Tauri コマンドのエラー型。画面には `Display` の文字列を渡す。

use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Core(#[from] file2qr_core::Error),
    #[error("不明なエラー訂正レベル: {0}")]
    UnknownLevel(String),
    #[error("QRコードがありません")]
    NoQrCode,
    #[error("範囲外の番号です")]
    IndexOutOfRange,
    #[error("復元エラー ({0}): データがありません")]
    NoData(String),
    #[error("内部状態が壊れています")]
    StatePoisoned,
    #[error("PNG 変換エラー: {0}")]
    Png(#[from] image::ImageError),
    #[error("フォルダを開けません: {0}")]
    OpenFolder(#[source] std::io::Error),
    #[error(transparent)]
    Tauri(#[from] tauri::Error),
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
