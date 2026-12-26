//! Where the notes of a project are kept: not in the project, where they would show up in git,
//! but in the user's own folder.

use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// The notes file of a project: `data/notes/app-1f2e3d4c.md` in the user's folder. The name of
/// the project's folder is there for people; the mark after it is made from the whole path, so
/// that two projects named `app` do not share their notes. The same path always gives the same
/// file. (A project that is moved therefore starts with empty notes; the old file stays.)
pub fn notes_file(user_dir: &Path, project: Option<&Path>) -> PathBuf {
    let name = match project {
        // No project can have this name: theirs all end in a mark.
        None => "no-project".to_string(),
        Some(project) => {
            // The system allows only so many letters in a file's name.
            let folder: String = project.file_name().map(|name| name.to_string_lossy().chars().take(60).collect()).unwrap_or_else(|| "project".to_string());
            format!("{folder}-{}", mark(project))
        }
    };
    user_dir.join("data").join("notes").join(format!("{name}.md"))
}

/// Eight letters and digits made from a path. Worked out here (it is the known "FNV-1a" way)
/// and not with Rust's own hasher, which may give other numbers in the next version of Rust:
/// every project would then have lost its notes.
fn mark(path: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.as_os_str().as_encoded_bytes() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:08x}", (hash ^ (hash >> 32)) as u32)
}

/// Copies a file beside itself under a name that is free (`app-1f2e3d4c.kept-1.md`), before
/// something else is written over it. Returns the copy.
pub fn keep_copy(file: &Path) -> Result<PathBuf> {
    let free = (1..1000).map(|number| file.with_extension(format!("kept-{number}.md"))).find(|copy| !copy.exists());
    let copy = free.ok_or_else(|| Error::new(ErrorKind::AlreadyExists, "too many kept copies"))?;
    fs::copy(file, &copy)?;
    Ok(copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_always_gets_the_same_file() {
        let user = Path::new("/home/ada/.lean");
        // Written out on purpose: if this ever changes, everybody's notes are gone.
        assert_eq!(notes_file(user, Some(Path::new("/home/ada/app"))), user.join("data/notes/app-46665e97.md"));
    }

    #[test]
    fn two_projects_of_the_same_name_do_not_share_their_notes() {
        let user = Path::new("/u");
        let (one, other) = (notes_file(user, Some(Path::new("/work/app"))), notes_file(user, Some(Path::new("/home/app"))));
        assert_ne!(one, other);
        assert_eq!(one.parent(), other.parent());
    }

    #[test]
    fn without_a_project_the_notes_have_a_file_of_their_own() {
        let user = Path::new("/u");
        assert_eq!(notes_file(user, None), Path::new("/u/data/notes/no-project.md"));
        assert_ne!(notes_file(user, Some(Path::new("/no-project"))), notes_file(user, None));
        // The top of the disk has no name.
        assert!(notes_file(user, Some(Path::new("/"))).to_string_lossy().starts_with("/u/data/notes/project-"));
    }

    #[test]
    fn a_very_long_folder_name_still_gives_a_name_a_file_can_have() {
        let file = notes_file(Path::new("/u"), Some(&Path::new("/p").join("日".repeat(80))));
        assert!(file.file_name().unwrap().len() < 220);
    }

    #[test]
    fn a_kept_copy_never_takes_the_place_of_an_earlier_one() {
        let dir = std::env::temp_dir().join(format!("notes-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("app-1.md");
        fs::write(&file, "one").unwrap();
        let first = keep_copy(&file).unwrap();
        fs::write(&file, "two").unwrap();
        let second = keep_copy(&file).unwrap();
        assert_eq!((fs::read_to_string(&first).unwrap(), fs::read_to_string(&second).unwrap()), ("one".to_string(), "two".to_string()));
        assert_eq!(first.file_name().unwrap(), "app-1.kept-1.md");
        fs::remove_dir_all(&dir).unwrap();
    }
}
