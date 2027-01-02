//! Path-bar recognition and completion for the remote console commands
//! (`cmd`, `cmd.exe`, `powershell`, `powershell.exe`), plus the window-title
//! sanitizer used when opening a console window.

/// Description shown next to a console-command suggestion under the path bar.
pub(crate) const CONSOLE_SUGGESTION_HINT: &str = "在当前目录打开远程终端";

/// True when the path-bar input asks for a remote console window:
/// `cmd`, `cmd.exe`, `powershell` or `powershell.exe` (case-insensitive,
/// surrounding whitespace ignored). Both keywords behave identically: the
/// session runs the server's login shell.
pub(crate) fn console_keyword(input: &str) -> bool {
    matches!(
        input.trim().to_ascii_lowercase().as_str(),
        "cmd" | "cmd.exe" | "powershell" | "powershell.exe"
    )
}

/// Completion candidate for the path bar's console commands.
///
/// Without a dot the canonical names are offered (`c` → `cmd`, `po` →
/// `powershell`); once the input contains `.` the `.exe` spelling is
/// completed (`cmd.e` → `cmd.exe`). At most one candidate matches because the
/// two command families share no prefix.
pub(crate) fn console_suggestion(input: &str) -> Option<&'static str> {
    let query = input.trim().to_ascii_lowercase();
    if query.is_empty() {
        return None;
    }
    let with_exe = query.contains('.');
    for (canonical, exe) in [("cmd", "cmd.exe"), ("powershell", "powershell.exe")] {
        let candidate = if with_exe { exe } else { canonical };
        if candidate.starts_with(&query) {
            return Some(candidate);
        }
    }
    None
}

/// Makes a window title safe: control characters become spaces and an empty
/// title falls back to the product name.
pub(crate) fn sanitize_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "RFM".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_keyword_matches_only_the_four_names() {
        for input in [
            "cmd",
            " CMD ",
            "cmd.exe",
            "PowerShell",
            "powershell.exe",
            "\tCMD.EXE\n",
        ] {
            assert!(console_keyword(input), "{input:?}");
        }
        for input in [
            "cmd/",
            "cmd2",
            "cmd .exe",
            "/cmd",
            "powershell -c",
            "pwsh",
            "c",
            "",
            "C:\\Windows\\cmd.exe",
        ] {
            assert!(!console_keyword(input), "{input:?}");
        }
    }

    #[test]
    fn console_suggestions_complete_prefixes_and_dot_forms() {
        assert_eq!(console_suggestion("c"), Some("cmd"));
        assert_eq!(console_suggestion(" CM "), Some("cmd"));
        assert_eq!(console_suggestion("cm"), Some("cmd"));
        assert_eq!(console_suggestion("p"), Some("powershell"));
        assert_eq!(console_suggestion("Power"), Some("powershell"));
        assert_eq!(console_suggestion("cmd"), Some("cmd"));
        assert_eq!(console_suggestion("cmd."), Some("cmd.exe"));
        assert_eq!(console_suggestion("CMD.E"), Some("cmd.exe"));
        assert_eq!(console_suggestion("cmd.exe"), Some("cmd.exe"));
        assert_eq!(console_suggestion("powershell.e"), Some("powershell.exe"));
        assert_eq!(console_suggestion("powershell.exe"), Some("powershell.exe"));
        for input in [
            "", "   ", "/home", "~", "cmd/", "cmd2", "cmd.x", "po w", "pwsh", ".",
        ] {
            assert_eq!(console_suggestion(input), None, "{input:?}");
        }
    }

    #[test]
    fn sanitize_title_replaces_control_characters() {
        assert_eq!(sanitize_title("user@host — /srv"), "user@host — /srv");
        assert_eq!(sanitize_title("a\r\nb\tc"), "a  b c");
        assert_eq!(sanitize_title(" \n "), "RFM");
        assert_eq!(sanitize_title(""), "RFM");
    }
}
