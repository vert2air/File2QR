//! コアのエラー型。`Display` の文言は、そのまま画面に表示する。

use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    // 入力
    #[error("ファイルパスを指定してください")]
    EmptyFilePath,
    #[error("テキストを入力してください")]
    EmptyText,
    #[error("出力ディレクトリを指定してください")]
    EmptyOutputDir,
    #[error("Downloadsディレクトリが見つかりません")]
    DownloadsNotFound,

    // ファイル入出力。`path` は、どのファイルかを文言に出すときだけ指定する
    #[error("ファイル読み込みエラー{}: {source}", in_parens(.path))]
    ReadFile { path: Option<String>, source: io::Error },
    #[error("ファイル書き込みエラー ({}): {source}", .path.display())]
    WriteFile { path: PathBuf, source: io::Error },

    // エンコード
    #[error(
        "データが大きすぎます: QRコードが {required} 枚必要です (上限 {max} 枚)"
    )]
    TooLarge { required: usize, max: usize },
    #[error("データが大きすぎます (上限 1 GB)")]
    DataTooLarge,
    #[error("xz圧縮エラー: {0}")]
    Compress(#[source] io::Error),
    #[error("xz圧縮完了エラー: {0}")]
    CompressFinish(#[source] io::Error),
    #[error("QRコード生成エラー: {0:?}")]
    QrImage(qrcodegen::DataTooLong),

    // デコード
    #[error("復元エラー ({hash}): {source}")]
    Restore { hash: String, source: Box<Error> },
    #[error("QRコード数が不明")]
    UnknownQrCount,
    #[error("フラグメント {0} が不足しています")]
    MissingFragment(usize),
    #[error("フォーマットエラー")]
    Format,
    #[error("ハッシュが一致しません (データが欠けているか壊れています)")]
    HashMismatch,
    #[error("Base64デコードエラー: {0}")]
    Base64(#[source] base64::DecodeError),
    #[error("xz解凍エラー: {0}")]
    Decompress(#[source] io::Error),
    #[error("UTF-8変換エラー: {0}")]
    Utf8(#[source] std::string::FromUtf8Error),
    #[error("安全でないファイル名です: {name} ({reason})")]
    UnsafeFileName { name: String, reason: String },
}

fn in_parens(path: &Option<String>) -> String {
    path.as_ref().map_or_else(String::new, |p| format!(" ({p})"))
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_file_message_shows_path_only_when_given() {
        let error =
            |path| Error::ReadFile { path, source: io::Error::other("x") };
        assert_eq!(error(None).to_string(), "ファイル読み込みエラー: x");
        assert_eq!(
            error(Some("a.txt".into())).to_string(),
            "ファイル読み込みエラー (a.txt): x"
        );
    }

    #[test]
    fn restore_message_includes_cause() {
        let error = Error::Restore {
            hash: "0011aabb".into(),
            source: Box::new(Error::MissingFragment(2)),
        };
        assert_eq!(
            error.to_string(),
            "復元エラー (0011aabb): フラグメント 2 が不足しています"
        );
    }
}
