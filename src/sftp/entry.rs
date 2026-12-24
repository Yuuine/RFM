//! Plain data model for one remote directory entry returned by `list_dir`.

use russh_sftp::protocol::FileAttributes;

/// Kind of a remote directory entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// Directory (`d` in the permissions column).
    Directory,
    /// Regular file (`-`).
    File,
    /// Symbolic link (`l`); never followed when listing.
    Symlink,
    /// FIFO, socket, device, etc.
    Other,
}

impl EntryKind {
    /// Simplified Chinese label shown in the "类型" column.
    pub fn label(self) -> &'static str {
        match self {
            EntryKind::Directory => "文件夹",
            EntryKind::File => "文件",
            EntryKind::Symlink => "符号链接",
            EntryKind::Other => "其他",
        }
    }

    /// Type character used in the rwx permissions string.
    pub fn mode_char(self) -> char {
        match self {
            EntryKind::Directory => 'd',
            EntryKind::File => '-',
            EntryKind::Symlink => 'l',
            EntryKind::Other => '-',
        }
    }
}

/// One entry of a remote directory listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsEntry {
    /// Entry name (last path segment, never `.` or `..`).
    pub name: String,
    /// Normalized absolute remote path (directory + `/` + name).
    pub path: String,
    /// Entry kind (from `lstat`-style attributes; symlinks are not followed).
    pub kind: EntryKind,
    /// Size in bytes for regular files; `None` for directories, links and other.
    pub size: Option<u64>,
    /// Modification time as Unix seconds (UTC); formatted in local time by the UI.
    pub modified: Option<u64>,
    /// Permission bits (`st_mode`, may include the file-type bits) when the
    /// server reported them.
    pub mode: Option<u32>,
    /// Raw symlink target as stored on the server (symlinks only, best effort).
    pub symlink_target: Option<String>,
    /// Symlink target resolved to a normalized absolute remote path (best effort).
    pub symlink_resolved: Option<String>,
    /// Whether the symlink target is a directory (checked with a following
    /// `stat`; `false` for broken links or when the check failed).
    pub symlink_is_dir: bool,
}

impl FsEntry {
    /// Builds an entry from SFTP attributes (no symlink resolution yet).
    pub fn from_attributes(name: &str, path: &str, attributes: &FileAttributes) -> Self {
        let kind = if attributes.is_dir() {
            EntryKind::Directory
        } else if attributes.is_symlink() {
            EntryKind::Symlink
        } else if attributes.is_regular() {
            EntryKind::File
        } else {
            EntryKind::Other
        };
        let size = if kind == EntryKind::File {
            attributes.size
        } else {
            None
        };
        Self {
            name: name.to_string(),
            path: path.to_string(),
            kind,
            size,
            modified: attributes.mtime.map(u64::from),
            mode: attributes.permissions,
            symlink_target: None,
            symlink_resolved: None,
            symlink_is_dir: false,
        }
    }

    /// Path to navigate to when the entry is opened (double-click / Enter):
    /// directories open themselves; symlinks pointing to a directory open the
    /// resolved target path (US-201 AC4); everything else is not enterable.
    pub fn enter_path(&self) -> Option<&str> {
        match self.kind {
            EntryKind::Directory => Some(self.path.as_str()),
            EntryKind::Symlink if self.symlink_is_dir => self.symlink_resolved.as_deref(),
            _ => None,
        }
    }

    /// Whether the entry counts towards the "selected file size" total
    /// (directories are excluded, per US-208 AC2).
    pub fn is_file(&self) -> bool {
        self.kind == EntryKind::File
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attrs(size: u64, mode: u32, dir: bool, link: bool) -> FileAttributes {
        let mut attrs = FileAttributes {
            size: Some(size),
            permissions: Some(mode),
            mtime: Some(1_700_000_000),
            ..FileAttributes::default()
        };
        if dir {
            attrs.set_dir(true);
        } else if link {
            attrs.set_symlink(true);
        } else {
            attrs.set_regular(true);
        }
        attrs
    }

    #[test]
    fn file_entry_keeps_size_and_mode() {
        let entry =
            FsEntry::from_attributes("a.txt", "/docs/a.txt", &attrs(12, 0o100_644, false, false));
        assert_eq!(entry.kind, EntryKind::File);
        assert_eq!(entry.size, Some(12));
        assert_eq!(entry.mode, Some(0o100_644));
        assert_eq!(entry.modified, Some(1_700_000_000));
        assert_eq!(entry.enter_path(), None);
        assert!(entry.is_file());
        assert_eq!(entry.kind.label(), "文件");
    }

    #[test]
    fn directory_entry_has_no_size_and_is_enterable() {
        let entry =
            FsEntry::from_attributes("src", "/docs/src", &attrs(4096, 0o040_755, true, false));
        assert_eq!(entry.kind, EntryKind::Directory);
        assert_eq!(entry.size, None);
        assert_eq!(entry.enter_path(), Some("/docs/src"));
        assert!(!entry.is_file());
        assert_eq!(entry.kind.label(), "文件夹");
    }

    #[test]
    fn symlink_entry_navigates_only_when_target_is_a_directory() {
        let mut entry =
            FsEntry::from_attributes("latest", "/docs/latest", &attrs(10, 0o120_777, false, true));
        assert_eq!(entry.kind, EntryKind::Symlink);
        assert_eq!(entry.size, None);
        assert_eq!(entry.enter_path(), None);
        assert_eq!(entry.kind.label(), "符号链接");

        entry.symlink_target = Some("src".to_string());
        entry.symlink_resolved = Some("/docs/src".to_string());
        entry.symlink_is_dir = true;
        assert_eq!(entry.enter_path(), Some("/docs/src"));

        entry.symlink_is_dir = false;
        assert_eq!(entry.enter_path(), None);
    }

    #[test]
    fn other_entry_kind() {
        let mut attrs = FileAttributes {
            size: Some(0),
            permissions: Some(0o010_644),
            ..FileAttributes::default()
        };
        attrs.set_type(russh_sftp::protocol::FileMode::FIFO);
        let entry = FsEntry::from_attributes("pipe", "/pipe", &attrs);
        assert_eq!(entry.kind, EntryKind::Other);
        assert_eq!(entry.size, None);
        assert_eq!(entry.kind.label(), "其他");
    }

    #[test]
    fn missing_attributes_are_tolerated() {
        let attrs = FileAttributes::default();
        let entry = FsEntry::from_attributes("x", "/x", &attrs);
        assert_eq!(entry.kind, EntryKind::Other);
        assert_eq!(entry.size, None);
        assert_eq!(entry.modified, None);
        assert_eq!(entry.mode, None);
    }
}
