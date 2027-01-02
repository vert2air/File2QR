//! 復元するファイル名の検査と決定。QR データ中のファイル名は外部入力。

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};

/// 復元のしかた。既定はすべて無効
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOptions {
    /// 同名のファイルを上書きする (無効なら別名にする)
    pub overwrite: bool,
    /// 特殊な名前や紛らわしい名前も、そのまま保存する
    pub allow_unsafe_name: bool,
    /// ファイル名に含まれるパスを取り除いて保存する
    pub strip_path: bool,
    /// 保存できない名前のときは、代わりの名前で保存する
    pub fallback_name: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameProblem {
    pub reason: String,
    /// 利用者が選べば、そのままの名前で保存してよいか
    pub allowable: bool,
}

/// 保存できない名前の代わりに使う名前
pub fn fallback_file_name(hash: &str) -> String {
    format!("{hash}_contents.txt")
}

/// 表示の向きを変える文字や、見えない文字
fn is_deceptive(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{200B}'
            | '\u{2060}'
            | '\u{FEFF}'
    )
}

/// 画面表示用。制御文字や紛らわしい文字を `[U+202E]` の形にする
pub fn display_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_control() || is_deceptive(c) {
                format!("[U+{:04X}]", u32::from(c))
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// `name` が安全でない理由を返す。安全なら空
pub fn name_problems(name: &str) -> Vec<NameProblem> {
    problems(name, cfg!(windows))
}

fn problems(name: &str, windows: bool) -> Vec<NameProblem> {
    let mut found = Vec::new();
    let mut add = |allowable, reason: String| {
        found.push(NameProblem { reason, allowable })
    };

    // 以下は、どの設定でもそのままの名前では保存しない
    if matches!(name, "" | "." | "..") {
        add(false, "ファイル名として使えない".to_string());
        return found;
    }
    if name.contains(['/', '\\']) {
        add(
            false,
            "フォルダの指定 (「/」や「\\」) が含まれている".to_string(),
        );
    }
    if windows && name.contains(':') {
        add(false, "「:」は別のドライブや隠れたデータを指せる".to_string());
    }
    if name.chars().any(char::is_control) {
        add(false, "制御文字が含まれている".to_string());
    }
    if windows && name.contains(['<', '>', '"', '|', '?', '*']) {
        add(false, "Windows で使えない文字が含まれている".to_string());
    }
    let length =
        if windows { name.encode_utf16().count() } else { name.len() };
    if length > 250 {
        add(false, "名前が長すぎる".to_string());
    }

    // 以下は、利用者が選べばそのまま保存できる
    if name.chars().any(is_deceptive) {
        add(
            true,
            "表示の順序を変える文字や見えない文字があり、\
             別の名前や拡張子に見える"
                .to_string(),
        );
    }
    if name.contains('\u{FFFD}') {
        add(true, "文字コードが壊れている".to_string());
    }
    if windows {
        if let Some(device) = device_name(name) {
            add(true, format!("装置名 {device} として扱われる"));
        }
        if name.ends_with(['.', ' ']) {
            add(true, "末尾の「.」や空白は、通常は取り除かれる".to_string());
        }
    }
    found
}

/// 予約されている装置名なら、その名前を返す。拡張子が付いていても対象
fn device_name(name: &str) -> Option<String> {
    let base = name.split('.').next()?.trim_end_matches(' ').to_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|prefix| {
        base.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            matches!(chars.next(), Some('1'..='9' | '¹' | '²' | '³'))
                && chars.next().is_none()
        })
    });
    let fixed = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    (numbered || fixed.contains(&base.as_str())).then_some(base)
}

/// パスが含まれていれば、末尾のファイル名の部分を返す。
/// フォルダを指すパスは、空か `.` `..` になる
fn base_name(name: &str, windows: bool) -> Option<&str> {
    let bytes = name.as_bytes();
    let drive = windows
        && bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':';
    let rest = if drive { &name[2..] } else { name };
    let base = rest.rsplit(['/', '\\']).next().unwrap_or("");
    (base.len() != name.len()).then_some(base)
}

/// 安全な名前だけを通す。`allow_unsafe` なら、許可できる理由は無視する
pub fn check_file_name(name: &str, allow_unsafe: bool) -> Result<&str> {
    reject_reason(name, allow_unsafe, cfg!(windows)).map_or(
        Ok(name),
        |reason| {
            Err(Error::UnsafeFileName { name: display_name(name), reason })
        },
    )
}

fn reject_reason(
    name: &str,
    allow_unsafe: bool,
    windows: bool,
) -> Option<String> {
    problems(name, windows)
        .into_iter()
        .find(|p| !(allow_unsafe && p.allowable))
        .map(|p| p.reason)
}

pub fn safe_file_name(name: &str) -> Result<&str> {
    check_file_name(name, false)
}

/// 設定に従って、保存するファイル名を決める
pub fn target_file_name(
    name: &str,
    hash: &str,
    options: RestoreOptions,
) -> Result<String> {
    target(name, hash, options, cfg!(windows))
}

fn target(
    name: &str,
    hash: &str,
    options: RestoreOptions,
    windows: bool,
) -> Result<String> {
    let stripped = base_name(name, windows).filter(|_| options.strip_path);
    let candidate = stripped.unwrap_or(name);
    let reason = if stripped.is_some_and(|s| matches!(s, "" | "." | "..")) {
        Some("パスを取り除くとファイル名が残らない".to_string())
    } else {
        reject_reason(candidate, options.allow_unsafe_name, windows)
    };
    match reason {
        None => Ok(candidate.to_string()),
        Some(_) if options.fallback_name => Ok(fallback_file_name(hash)),
        Some(reason) => {
            Err(Error::UnsafeFileName { name: display_name(name), reason })
        }
    }
}

/// 各チェックボックスの説明文
#[derive(Debug, Serialize)]
pub struct NameHelp {
    pub allow_unsafe_name: String,
    pub strip_path: String,
    pub fallback_name: String,
}

const ALLOW_HELP: &str = "\
特殊な名前や紛らわしい名前でも、そのまま保存します。例:
・CON、NUL、COM1 などの装置名 (NUL.txt も含む。Windows)
・末尾が「.」や空白の名前 (Windows)
・表示の順序を変える文字 (U+202E など) や、見えない文字を使い、
  別の拡張子に見せかけた名前
そのまま保存したファイルは、開けない、削除できない、中身を誤解する、
などのことがあります。
ファイル名にフォルダの指定 (「..」や「\\」など) を含むものは、
このチェックだけでは保存しません。";

const STRIP_HELP: &str = "\
ファイル名にパスが含まれる場合、パスを取り除いて保存します。
例: 「..\\data\\report.txt」は「report.txt」になります。
「data\\」のようにフォルダを指すものは、名前が残らないのでエラーです。";

const FALLBACK_HELP: &str = "\
保存できない名前の場合に、<hash値>_contents.txt という名前で保存し、
データを取り出せるようにします。
拡張子が .txt でも、中身は元のデータのままです。
テキストでない場合は、保存後に正しい拡張子に直してください。";

/// `selected` は復元対象に選んだ (hash, ファイル名)
pub fn name_help<'a>(
    selected: impl IntoIterator<Item = (&'a str, &'a str)>,
    options: RestoreOptions,
) -> NameHelp {
    help(selected, options, cfg!(windows))
}

fn help<'a>(
    selected: impl IntoIterator<Item = (&'a str, &'a str)>,
    options: RestoreOptions,
    windows: bool,
) -> NameHelp {
    let mut unsafe_lines = Vec::new();
    let mut strip_lines = Vec::new();
    let mut fallback_lines = Vec::new();
    for (hash, name) in selected {
        let shown = display_name(name);
        for p in problems(name, windows) {
            let note = if p.allowable {
                ""
            } else {
                " (このチェックでは保存できません)"
            };
            unsafe_lines.push(format!("・「{shown}」: {}{note}", p.reason));
        }
        match base_name(name, windows) {
            Some("" | "." | "..") => strip_lines.push(format!(
                "・「{shown}」: ファイル名が残らないため保存できません"
            )),
            Some(base) => strip_lines
                .push(format!("・「{shown}」→「{}」", display_name(base))),
            None => {}
        }
        // 他の設定のままでは保存できないものが、代わりの名前になる
        let others = RestoreOptions { fallback_name: false, ..options };
        if target(name, hash, others, windows).is_err() {
            fallback_lines.push(format!(
                "・「{shown}」→「{}」",
                fallback_file_name(hash)
            ));
        }
    }
    let text = |title: &str, mut lines: Vec<String>, default: &str| {
        if lines.is_empty() {
            return default.to_string();
        }
        lines.sort();
        format!("{title}:\n{}", lines.join("\n"))
    };
    NameHelp {
        allow_unsafe_name: text(
            "選択中の安全でない名前",
            unsafe_lines,
            ALLOW_HELP,
        ),
        strip_path: text("選択中のパスを含む名前", strip_lines, STRIP_HELP),
        fallback_name: text(
            "今の設定では保存できない名前",
            fallback_lines,
            FALLBACK_HELP,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRIP: RestoreOptions = RestoreOptions {
        overwrite: false,
        allow_unsafe_name: false,
        strip_path: true,
        fallback_name: false,
    };

    #[test]
    fn device_names_are_allowable_on_windows() {
        for name in ["CON", "nul.txt", "COM1", "lpt9.tar.gz", "AUX .log"] {
            let found = problems(name, true);
            assert!(found.iter().all(|p| p.allowable), "{name}");
            assert!(!found.is_empty(), "{name}");
            assert!(problems(name, false).is_empty(), "{name}");
        }
        for name in ["CONTENT", "COM10", "null.txt", "a.con"] {
            assert!(problems(name, true).is_empty(), "{name}");
        }
    }

    #[test]
    fn trailing_dot_or_space_is_allowable_on_windows() {
        for name in ["a.txt.", "a.txt "] {
            assert!(problems(name, true)[0].allowable, "{name}");
            assert!(problems(name, false).is_empty(), "{name}");
        }
    }

    #[test]
    fn deceptive_names_need_permission() {
        let name = "photo\u{202E}gpj.exe";
        assert!(reject_reason(name, false, false).is_some());
        assert!(reject_reason(name, true, false).is_none());
        assert_eq!(display_name(name), "photo[U+202E]gpj.exe");
        // 日本語や絵文字の結合はそのまま
        assert!(problems("報告👨\u{200D}👩.txt", true).is_empty());
    }

    #[test]
    fn escaping_names_are_never_allowed() {
        for name in ["", "..", "../a", "a/b", "a\\b", "a\nb"] {
            assert!(check_file_name(name, true).is_err(), "{name}");
        }
    }

    #[test]
    fn strip_path_keeps_file_name() {
        for name in ["../a.txt", "/etc/a.txt", "x\\y\\a.txt", "C:a.txt"] {
            assert_eq!(target(name, "h", STRIP, true).unwrap(), "a.txt");
        }
        for name in ["dir/", "dir\\..", "C:\\", "a/."] {
            assert!(target(name, "h", STRIP, true).is_err(), "{name}");
        }
        assert!(target("a/b", "h", RestoreOptions::default(), true).is_err());
    }

    #[test]
    fn fallback_is_used_only_for_rejected_names() {
        let options =
            RestoreOptions { fallback_name: true, ..Default::default() };
        let name = |n| target(n, "0011aabb", options, true).unwrap();
        assert_eq!(name("ok.bin"), "ok.bin");
        for bad in ["dir/", "NUL", "a\nb", "a?b", &"x".repeat(300)] {
            assert_eq!(name(bad), "0011aabb_contents.txt", "{bad}");
        }
    }

    #[test]
    fn help_follows_selection_and_options() {
        let none = help([("h", "ok.txt")], RestoreOptions::default(), true);
        assert_eq!(none.allow_unsafe_name, ALLOW_HELP);
        assert_eq!(none.strip_path, STRIP_HELP);
        assert_eq!(none.fallback_name, FALLBACK_HELP);

        let chosen = [("h1", "d/a.txt"), ("h2", "d/")];
        let text = help(chosen, STRIP, true);
        assert!(text.strip_path.contains("「d/a.txt」→「a.txt」"));
        assert!(text.strip_path.contains("「d/」: ファイル名が残らない"));
        assert!(text.fallback_name.contains("h2_contents.txt"));
        assert!(!text.fallback_name.contains("h1_contents.txt"));
    }
}
