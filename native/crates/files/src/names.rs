//! Telling files with the same name apart, in a list that shows names only.

use std::path::{Component, Path};

/// For each file, the folder to show beside its name: None when no other file in the list has
/// that name. Only as much of the folder is given as it takes to tell the files apart, because
/// a list is narrow: `a/src/mod.rs` and `b/src/mod.rs` give `a/src` and `b/src`, but
/// `lib/mod.rs` and `app/mod.rs` just `lib` and `app`. A text that has no file yet has no
/// folder either.
pub fn folders_to_tell_apart(files: &[(&str, Option<&Path>)]) -> Vec<Option<String>> {
    files
        .iter()
        .map(|(name, path)| {
            let mine = folders(path.as_deref()?);
            let same_name: Vec<Vec<String>> = files.iter().filter(|(other, other_path)| other == name && other_path != path).map(|(_, path)| path.map(folders).unwrap_or_default()).collect();
            if same_name.is_empty() {
                return None;
            }
            // One folder more at a time, from the file upwards, until no other file has the same.
            let enough = (1..=mine.len()).find(|&count| same_name.iter().all(|other| last(other, count) != last(&mine, count))).unwrap_or(mine.len());
            Some(if mine.is_empty() { "/".to_string() } else { last(&mine, enough).join("/") })
        })
        .collect()
}

/// The names of the folders a file is in, from the top down.
fn folders(path: &Path) -> Vec<String> {
    let Some(parent) = path.parent() else { return Vec::new() };
    parent.components().filter(|part| matches!(part, Component::Normal(_))).map(|part| part.as_os_str().to_string_lossy().into_owned()).collect()
}

fn last(folders: &[String], count: usize) -> &[String] {
    &folders[folders.len().saturating_sub(count)..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(paths: &[&str]) -> Vec<Option<String>> {
        let files: Vec<_> = paths.iter().map(|path| (path.rsplit('/').next().unwrap(), Some(Path::new(*path)))).collect();
        folders_to_tell_apart(&files)
    }

    fn some(folder: &str) -> Option<String> {
        Some(folder.to_string())
    }

    #[test]
    fn a_name_that_is_there_once_needs_no_folder() {
        assert_eq!(shown(&["/p/a.rs", "/p/b.rs"]), [None, None]);
        assert_eq!(shown(&[]), []);
    }

    #[test]
    fn files_with_the_same_name_get_as_much_folder_as_it_takes() {
        assert_eq!(shown(&["/p/lib/mod.rs", "/p/app/mod.rs", "/p/lib/x.rs"]), [some("lib"), some("app"), None]);
        assert_eq!(shown(&["/p/a/src/mod.rs", "/p/b/src/mod.rs"]), [some("a/src"), some("b/src")]);
        // One of three needs less than the others.
        assert_eq!(shown(&["/p/a/src/mod.rs", "/p/b/src/mod.rs", "/p/lib/mod.rs"]), [some("a/src"), some("b/src"), some("lib")]);
        // A folder that is the end of the other one.
        assert_eq!(shown(&["/src/mod.rs", "/p/src/mod.rs", "/mod.rs"]), [some("src"), some("p/src"), some("/")]);
    }

    #[test]
    fn a_text_without_a_file_has_no_folder() {
        assert_eq!(folders_to_tell_apart(&[("Untitled", None), ("Untitled", None), ("Untitled", Some(Path::new("/p/Untitled")))]), [None, None, some("p")]);
    }
}
