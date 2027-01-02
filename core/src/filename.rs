//! 復元するファイル名の検査。QR データ中のファイル名は外部入力。

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameProblem {
    pub reason: String,
    /// 利用者が選べば、そのままの名前で保存してよいか
    pub allowable: bool,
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

    // 出力先の外に書ける名前は、どの設定でも保存しない
    if matches!(name, "" | "." | "..") {
        add(false, "ファイル名として使えない".to_string());
        return found;
    }
    if name.contains(['/', '\\', '\0']) {
        add(
            false,
            "フォルダの指定 (「/」や「\\」) が含まれている".to_string(),
        );
    }
    if windows && name.contains(':') {
        add(false, "「:」は別のドライブや隠れたデータを指せる".to_string());
    }

    // 以下は Windows で特殊な扱いになる名前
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

/// 安全な名前だけを通す。`allow_unsafe` なら、許可できる理由は無視する
pub fn check_file_name(name: &str, allow_unsafe: bool) -> Result<&str> {
    let problem = name_problems(name)
        .into_iter()
        .find(|p| !(allow_unsafe && p.allowable));
    match problem {
        Some(p) => Err(Error::UnsafeFileName {
            name: name.to_string(),
            reason: p.reason,
        }),
        None => Ok(name),
    }
}

pub fn safe_file_name(name: &str) -> Result<&str> {
    check_file_name(name, false)
}

const DEFAULT_HELP: &str = "\
Windows で特殊な扱いになる名前でも、そのまま保存します。例:
・CON、NUL、COM1 などの装置名 (NUL.txt も含む)
・末尾が「.」や空白の名前
そのまま保存したファイルは、エクスプローラーで開けない、
削除できない、などのことがあります。
ファイル名にフォルダの指定 (「..」や「\\」など) を含むものは、
チェックしても保存しません。";

/// チェックボックスの説明。`names` は復元対象に選んだファイル名
pub fn unsafe_name_help<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> String {
    help(names, cfg!(windows))
}

fn help<'a>(
    names: impl IntoIterator<Item = &'a str>,
    windows: bool,
) -> String {
    let mut lines = Vec::new();
    for name in names {
        for p in problems(name, windows) {
            let note = if p.allowable {
                ""
            } else {
                " (チェックしても保存できません)"
            };
            lines.push(format!("・「{name}」: {}{note}", p.reason));
        }
    }
    if lines.is_empty() {
        return DEFAULT_HELP.to_string();
    }
    lines.sort();
    format!("選択中の安全でない名前:\n{}", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn escaping_names_are_never_allowed() {
        for name in ["", "..", "../a", "a/b", "a\\b"] {
            assert!(check_file_name(name, true).is_err(), "{name}");
        }
    }

    #[test]
    fn help_shows_reasons_only_for_unsafe_names() {
        assert_eq!(help(["ok.txt"], true), DEFAULT_HELP);
        let text = help(["NUL", "a/b", "ok.txt"], true);
        assert!(text.contains("「NUL」: 装置名 NUL"));
        assert!(text.contains("「a/b」"));
        assert!(text.contains("保存できません"));
        assert!(!text.contains("ok.txt"));
    }
}
