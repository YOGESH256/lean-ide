//! Small helpers for file paths, shared by the blocks.

use std::path::{Path, PathBuf};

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
