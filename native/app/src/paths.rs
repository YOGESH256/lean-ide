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

/// A folder as the title bar writes it: with `~` for the person's home folder, as a terminal
/// does. It is shorter, and a picture of the window does not carry the person's name around.
pub fn folder_words(folder: &Path) -> String {
    short_folder(folder, config::home_dir().as_deref())
}

/// `folder` with `~` in the place of `home` when it lies in it. A folder elsewhere, and one
/// that only starts with the same letters (`/Users/meera2` for the home `/Users/meera`),
/// stays as it is.
fn short_folder(folder: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| folder.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.to_string_lossy()),
        None => folder.to_string_lossy().into_owned(),
    }
}

/// The path a `file://` address names, as macOS hands them over when a folder is dropped on
/// the app's icon ("file:///Users/meera/My%20shop/"). None for any other kind of address.
/// `%20` and its like are turned back into the characters they stand for.
pub fn file_url_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    // Between the slashes a computer may be named; only this one makes sense here.
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let (mut bytes, mut letters) = (Vec::with_capacity(path.len()), path.bytes());
    while let Some(letter) = letters.next() {
        if letter != b'%' {
            bytes.push(letter);
            continue;
        }
        // Two hex digits follow a percent sign; anything else is not an address we can read.
        let digits = [letters.next()?, letters.next()?];
        let digits = std::str::from_utf8(&digits).ok()?;
        bytes.push(u8::from_str_radix(digits, 16).ok()?);
    }
    let path = String::from_utf8(bytes).ok()?;
    // A folder comes with a slash at its end; the path is the same without it.
    let path = if path.len() > 1 { path.trim_end_matches('/') } else { &path };
    Some(PathBuf::from(path))
}

/// A file name in `dir` that is not taken yet: `<stem>.<ending>`, or `<stem>-2.<ending>`,
/// `<stem>-3.<ending>` and so on when files of those names are there already.
pub fn free_name(dir: &Path, stem: &str, ending: &str) -> String {
    let mut name = format!("{stem}.{ending}");
    let mut number = 2;
    while dir.join(&name).exists() {
        name = format!("{stem}-{number}.{ending}");
        number += 1;
    }
    name
}

/// When a file was last changed and how long it is; None when it is not there. The same answer
/// twice means the file did not change in between. (The length is there for disks that keep
/// times only to the second.)
pub fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_folder_is_written_as_a_tilde() {
        let home = Some(Path::new("/Users/meera"));
        assert_eq!(short_folder(Path::new("/Users/meera/shop/src"), home), "~/shop/src");
        assert_eq!(short_folder(Path::new("/Users/meera"), home), "~");
        // Elsewhere, or only the same first letters: as it is.
        assert_eq!(short_folder(Path::new("/tmp/shop"), home), "/tmp/shop");
        assert_eq!(short_folder(Path::new("/Users/meera2/shop"), home), "/Users/meera2/shop");
        assert_eq!(short_folder(Path::new("/Users/meera/shop"), None), "/Users/meera/shop");
    }

    #[test]
    fn a_file_address_from_the_system_becomes_a_path() {
        assert_eq!(file_url_path("file:///Users/meera/shop/"), Some(PathBuf::from("/Users/meera/shop")));
        assert_eq!(file_url_path("file:///Users/meera/My%20shop/caf%C3%A9.py"), Some(PathBuf::from("/Users/meera/My shop/café.py")));
        assert_eq!(file_url_path("file://localhost/tmp/a.txt"), Some(PathBuf::from("/tmp/a.txt")));
        assert_eq!(file_url_path("file:///"), Some(PathBuf::from("/")));
        // Not a file, another computer, or a percent sign that is not followed by two hex digits.
        for wrong in ["https://example.com/a", "file://server/share/a", "file:///a%2", "file:///a%zz", "/Users/meera", ""] {
            assert_eq!(file_url_path(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_new_file_gets_a_name_that_is_not_taken() {
        let dir = std::env::temp_dir().join(format!("lean-free-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_name(&dir, "my-template", "json"), "my-template.json");
        std::fs::write(dir.join("my-template.json"), "{}").unwrap();
        assert_eq!(free_name(&dir, "my-template", "json"), "my-template-2.json");
        std::fs::write(dir.join("my-template-2.json"), "{}").unwrap();
        assert_eq!(free_name(&dir, "my-template", "json"), "my-template-3.json");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
