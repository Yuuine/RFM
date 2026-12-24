//! Pure helpers for remote POSIX paths (SFTP always uses `/`).

use crate::sftp::error::{FsError, FsErrorKind};

/// Collapses empty segments, `.` and `..` and guarantees a leading `/`.
///
/// Input is treated as an absolute path (a missing leading `/` is added);
/// `..` at the root stays at the root. Returns `"/"` for the root itself.
pub fn normalize_remote(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", parts.join("/"))
    }
}

/// Joins a directory and a single entry name (no `/` allowed in `name`).
pub fn join_remote(dir: &str, name: &str) -> String {
    let dir = normalize_remote(dir);
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// Parent directory of a normalized absolute path; `None` for the root.
pub fn parent_remote(path: &str) -> Option<String> {
    let path = normalize_remote(path);
    if path == "/" {
        return None;
    }
    let raw = path
        .rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("");
    Some(if raw.is_empty() {
        "/".to_string()
    } else {
        raw.to_string()
    })
}

/// Last path segment (`""` for the root).
pub fn file_name_remote(path: &str) -> String {
    let path = normalize_remote(path);
    if path == "/" {
        return String::new();
    }
    path.rsplit('/').next().unwrap_or("").to_string()
}

/// `.`-prefixed entries (Linux dotfiles).
pub fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// Validates a single new entry name per `docs/product.md` (US-501/US-502):
/// non-empty, no `/`, not `.` or `..`, no NUL.
pub fn validate_entry_name(name: &str) -> Result<(), FsError> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        Err(FsError::new(FsErrorKind::InvalidName))
    } else {
        Ok(())
    }
}

/// Why the address-bar input could not be turned into a remote path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathInputError {
    /// Empty or whitespace-only input.
    Empty,
    /// Relative input other than `~` / `~/…`.
    NotAbsolute,
}

impl PathInputError {
    /// Simplified Chinese message for inline display.
    pub fn user_message(self) -> &'static str {
        match self {
            PathInputError::Empty => "请输入路径",
            PathInputError::NotAbsolute => "请输入绝对路径或以 ~ 开头的路径",
        }
    }
}

/// Turns the address-bar input into a normalized absolute remote path:
/// accepts `~`, `~/…` (relative to `home_dir`) and absolute `/…` paths only.
pub fn expand_path_input(input: &str, home_dir: &str) -> Result<String, PathInputError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(PathInputError::Empty);
    }
    let home = normalize_remote(home_dir);
    if trimmed == "~" {
        return Ok(home);
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return Ok(if home == "/" {
            normalize_remote(&format!("/{rest}"))
        } else {
            normalize_remote(&format!("{home}/{rest}"))
        });
    }
    if trimmed.starts_with('/') {
        return Ok(normalize_remote(trimmed));
    }
    Err(PathInputError::NotAbsolute)
}

/// Resolves a symlink target (absolute, or relative to the link's directory)
/// into a normalized absolute remote path.
pub fn resolve_link_target(link_path: &str, target: &str) -> String {
    if target.starts_with('/') {
        normalize_remote(target)
    } else {
        let parent = parent_remote(link_path).unwrap_or_else(|| "/".to_string());
        normalize_remote(&format!("{parent}/{target}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_collapses_segments() {
        assert_eq!(normalize_remote("/"), "/");
        assert_eq!(normalize_remote(""), "/");
        assert_eq!(normalize_remote("/home//user/./docs/"), "/home/user/docs");
        assert_eq!(
            normalize_remote("/home/user/../user/docs"),
            "/home/user/docs"
        );
        assert_eq!(normalize_remote("/../../etc"), "/etc");
        assert_eq!(normalize_remote("relative/path"), "/relative/path");
    }

    #[test]
    fn join_parent_and_name() {
        assert_eq!(join_remote("/", "tmp"), "/tmp");
        assert_eq!(join_remote("/home/user", "docs"), "/home/user/docs");
        assert_eq!(join_remote("/home/user/", "docs"), "/home/user/docs");
        assert_eq!(
            parent_remote("/home/user/docs"),
            Some("/home/user".to_string())
        );
        assert_eq!(parent_remote("/home"), Some("/".to_string()));
        assert_eq!(parent_remote("/"), None);
        assert_eq!(file_name_remote("/home/user/docs"), "docs");
        assert_eq!(file_name_remote("/home/user/"), "user");
        assert_eq!(file_name_remote("/"), "");
    }

    #[test]
    fn hidden_names() {
        assert!(is_hidden(".bashrc"));
        assert!(is_hidden(".config"));
        assert!(!is_hidden("bashrc"));
        assert!(!is_hidden("a.b"));
    }

    #[test]
    fn name_validation_follows_product_rules() {
        assert!(validate_entry_name("notes.txt").is_ok());
        assert!(validate_entry_name("新建文件夹").is_ok());
        assert!(validate_entry_name("a b").is_ok());
        for bad in ["", ".", "..", "a/b", "/a", "a\0b"] {
            let err = validate_entry_name(bad).unwrap_err();
            assert_eq!(err.kind(), FsErrorKind::InvalidName, "{bad:?}");
        }
    }

    #[test]
    fn path_input_accepts_tilde_and_absolute_only() {
        assert_eq!(expand_path_input("~", "/home/user").unwrap(), "/home/user");
        assert_eq!(
            expand_path_input("~/project/src", "/home/user").unwrap(),
            "/home/user/project/src"
        );
        assert_eq!(
            expand_path_input(" ~/../etc ", "/home/user").unwrap(),
            "/home/etc"
        );
        assert_eq!(
            expand_path_input("/var/log/", "/home/user").unwrap(),
            "/var/log"
        );
        assert_eq!(expand_path_input("~/docs", "/").unwrap(), "/docs");
        assert_eq!(
            expand_path_input("", "/home/user"),
            Err(PathInputError::Empty)
        );
        assert_eq!(
            expand_path_input("  ", "/home/user"),
            Err(PathInputError::Empty)
        );
        assert_eq!(
            expand_path_input("project/src", "/home/user"),
            Err(PathInputError::NotAbsolute)
        );
        assert_eq!(
            expand_path_input("~other/docs", "/home/user"),
            Err(PathInputError::NotAbsolute)
        );
    }

    #[test]
    fn link_targets_resolve_relative_to_the_link_directory() {
        assert_eq!(
            resolve_link_target("/home/user/latest", "src"),
            "/home/user/src"
        );
        assert_eq!(
            resolve_link_target("/home/user/a/link", "../b/target"),
            "/home/user/b/target"
        );
        assert_eq!(resolve_link_target("/link", "/opt/app"), "/opt/app");
        assert_eq!(resolve_link_target("/link", "sub"), "/sub");
    }

    #[test]
    fn input_error_messages_are_chinese() {
        assert_eq!(PathInputError::Empty.user_message(), "请输入路径");
        assert_eq!(
            PathInputError::NotAbsolute.user_message(),
            "请输入绝对路径或以 ~ 开头的路径"
        );
    }
}
