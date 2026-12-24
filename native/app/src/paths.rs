//! Small helpers for file paths, shared by the blocks.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The one spelling of a path that the tree and the language server also use (macOS /tmp is
/// really /private/tmp). A file that does not exist yet is resolved through its parent folder.
pub fn canonical(path: &Path) -> PathBuf {
    if let Ok(p) = std::fs::canonicalize(path) {
        return p;
    }
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => std::fs::canonicalize(dir).map(|d| d.join(name)).unwrap_or_else(|_| path.to_path_buf()),
        _ => path.to_path_buf(),
    }
}

/// The file name of a path, for tabs and messages.
pub fn display_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// When a file was last changed and how long it is; None when it is not there. The same answer
/// twice means the file did not change in between. (The length is there for disks that keep
/// times only to the second.)
pub fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}
