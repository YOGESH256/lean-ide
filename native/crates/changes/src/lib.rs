//! Changes: what has changed in a project's git repository.
//!
//! Three jobs, and no screen code:
//!
//! 1. Asking git. `git` is run as a program, with its arguments as a list (see `git.rs`), in
//!    the folder that was asked about. No library stands in for it: what this shows is what
//!    the user's own git would say, with their settings and their version.
//! 2. Reading the answers into a small model: `Status` is the branch and the changed files,
//!    in groups; `Diff` is the changes of one file, as lines tagged added, removed or
//!    unchanged.
//! 3. The past of one file: the commits that changed it, and what each changed (`history.rs`).
//!
//! Every function here waits for git and can take a while in a large repository. Whoever
//! draws a window calls them from a thread that does not draw.

mod diff;
mod git;
mod history;
mod pieces;
mod status;

pub use diff::{Diff, KEEP_LINES, Line, LineKind};
pub use history::{Commit, Did, History, KEEP_COMMITS, ago, commit_diff, history, instead_of_commit, instead_of_uncommitted, uncommitted_diff};
pub use status::{Change, Entry, Group, Head, KEEP_ENTRIES, Pick, Row, Status};

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Why there is nothing to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The folder is not inside a git repository.
    NotARepository,
    /// There is no git on this computer, or not where programs are looked for.
    NoGit,
    /// git ran and failed, or could not be run. The text says why, in a line.
    Failed(String),
    /// The repository's own settings name programs that git would start by itself, on every
    /// look at what changed and on every staging. git is not asked anything until the person
    /// has allowed them (`trust`). `programs` says what would run, a line each; `mark` stands
    /// for exactly these settings, so that an answer holds only while they stay as they are.
    Asks { top: PathBuf, programs: Vec<String>, mark: String },
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::NotARepository => f.write_str("This folder is not a git repository"),
            Problem::NoGit => f.write_str("git was not found"),
            Problem::Failed(why) => f.write_str(why),
            Problem::Asks { .. } => f.write_str("This folder's git settings name programs that git would start by itself"),
        }
    }
}

/// Allows the repository at `top` to run the programs its own settings name, as they are now:
/// the answer to `Problem::Asks`. It holds until the app ends; whoever calls this keeps it
/// longer if it should last.
pub fn trust(top: &Path, mark: &str) {
    git::trust(top, mark);
}

/// Whether the repository at `top` was allowed to run the programs of exactly these settings.
/// This only looks into the memory; git is not asked.
pub fn is_trusted(top: &Path, mark: &str) -> bool {
    git::is_trusted(top, mark)
}

/// What has changed in the repository that `folder` is in: the branch, and the changed files.
/// `folder` may be anywhere inside the repository; the files of all of it are reported, each
/// by its path from the repository's top folder (`Status::top`).
pub fn status(folder: &Path) -> Result<Status, Problem> {
    let top = top_of(folder)?;
    let mut reader = status::Reader::default();
    // New files are listed one by one, also inside a new folder ("all"): each one can then
    // be looked at and staged on its own.
    // A repository inside this one (a "submodule") is not looked into: git would start another
    // git there, under that repository's own settings, which the guards in `git::ask` do not reach.
    let args = ["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all", "--ignore-submodules=all"].map(OsStr::new);
    git::ask(folder, &args, &mut |bytes| reader.push(bytes))?;
    let mut status = reader.finish();
    status.top = top;
    Ok(status)
}

/// The top folder of the repository that `folder` is in.
fn top_of(folder: &Path) -> Result<PathBuf, Problem> {
    let mut printed = Vec::new();
    git::ask(folder, &["rev-parse", "--show-toplevel"].map(OsStr::new), &mut |bytes| {
        // A path, not a book: a broken answer is not collected without end.
        if printed.len() < 64 * 1024 {
            printed.extend_from_slice(bytes);
        }
    })?;
    // One line end closes the answer. Only that is taken off: a folder's name may end in a space.
    let path = printed.strip_suffix(b"\n").unwrap_or(&printed);
    let path = path.strip_suffix(b"\r").unwrap_or(path);
    if path.is_empty() {
        return Err(Problem::Failed("git did not say where the repository's folder is".into()));
    }
    Ok(status::path_of(path))
}

/// The changes of one file: what is staged (`staged`), or what is not staged yet. `top` is the
/// repository's top folder, from `Status::top`.
pub fn diff(top: &Path, entry: &Entry, staged: bool) -> Result<Diff, Problem> {
    // A file git has never been told about has nothing to be compared with: its text, as it
    // is, all of it added.
    if !staged && entry.unstaged == Some(Change::New) {
        return diff::of_new_file(&top.join(&entry.path));
    }
    // The answer must not depend on the user's settings for colours or for outside programs
    // that compare or convert files (and looking must not start such programs).
    let mut args: Vec<&OsStr> = ["diff", "--no-color", "--no-ext-diff", "--no-textconv", "--find-renames", "--ignore-submodules=all"].map(OsStr::new).to_vec();
    if staged {
        args.push(OsStr::new("--cached"));
    }
    args.push(OsStr::new("--"));
    // Only when git is shown both names does it compare a renamed file with what it was;
    // given the new name alone, it shows a new file.
    if let Some(was) = entry.was.as_ref().filter(|_| staged) {
        args.push(was.as_os_str());
    }
    args.push(entry.path.as_os_str());
    let mut reader = diff::Reader::default();
    git::ask(top, &args, &mut |bytes| reader.push(bytes))?;
    Ok(reader.finish())
}

/// Stages a file: all of its changes become part of the next commit. For a deleted file, the
/// deletion is staged.
pub fn stage(top: &Path, entry: &Entry) -> Result<(), Problem> {
    git::ask(top, &[OsStr::new("add"), OsStr::new("--"), entry.path.as_os_str()], &mut |_| {})
}

/// Takes a file out of what is staged. The file on disk is not touched: its changes are still
/// there, only not part of the next commit any more.
pub fn unstage(top: &Path, entry: &Entry) -> Result<(), Problem> {
    let mut args: Vec<&OsStr> = if entry.staged == Some(Change::Added) {
        // The file is in no commit, so there is no earlier state to go back to (and in a
        // repository without any commit, nothing to go back to at all): it is taken out of
        // what is staged. `--force` because git otherwise refuses when the file was changed
        // again after it was staged; with `--cached`, nothing on disk is removed either way.
        ["rm", "--cached", "--force", "--quiet", "--"].map(OsStr::new).to_vec()
    } else {
        ["restore", "--staged", "--"].map(OsStr::new).to_vec()
    };
    // A rename is staged as two things, the old name gone and the new name there: both go.
    // Only a rename: a copy names the file it was copied from too, and that file must stay
    // staged as it is (taking it out would stage its deletion).
    if let Some(was) = entry.was.as_ref().filter(|_| entry.staged == Some(Change::Renamed)) {
        args.push(was.as_os_str());
    }
    args.push(entry.path.as_os_str());
    git::ask(top, &args, &mut |_| {})
}

/// What a diff was made from. While two marks are equal, the diff has not changed and need not
/// be read again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    /// git's report about the file, with its names for the staged content.
    entry: Entry,
    group: Group,
    /// For what is not staged: when the file on disk was last changed, and how long it is.
    file: Option<(SystemTime, u64)>,
}

impl Mark {
    fn of(top: &Path, entry: &Entry, group: Group) -> Mark {
        let on_disk = || {
            let about = std::fs::metadata(top.join(&entry.path)).ok()?;
            Some((about.modified().ok()?, about.len()))
        };
        Mark { entry: entry.clone(), group, file: if group == Group::Staged { None } else { on_disk() } }
    }
}

/// What one look at the repository found.
#[derive(Debug)]
pub struct Look {
    pub status: Result<Status, Problem>,
    /// What became of the row whose changes were asked for.
    pub picked: Picked,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Picked {
    /// No row was asked about.
    Nothing,
    /// The file is not in the list any more: it was committed, or put back as it was.
    Gone,
    /// Nothing the diff is made from has changed: the one already read still holds.
    Same,
    /// The changes as they are now. `pick` is where the file is in the list now: when it has
    /// left its group (it was staged, say), it is followed to the group it went to.
    Read { pick: Pick, mark: Mark, diff: Result<Diff, Problem> },
}

/// One look: the status and, when a row is picked, the changes of its file. `have` is the mark
/// of the diff the caller already holds for that row; with it, the diff is read only when
/// something it is made from has changed. Without it, it is read in any case.
pub fn look(folder: &Path, pick: Option<&Pick>, have: Option<&Mark>) -> Look {
    let status = match status(folder) {
        Ok(status) => status,
        Err(problem) => return Look { status: Err(problem), picked: if pick.is_some() { Picked::Gone } else { Picked::Nothing } },
    };
    let picked = match pick {
        None => Picked::Nothing,
        Some(pick) => {
            // The row itself; or, when the file has left that group, its row in another one.
            let groups = std::iter::once(pick.group).chain(Group::ALL);
            let found = groups.into_iter().find_map(|group| status.find(&Pick { group, path: pick.path.clone() }).map(|(entry, _)| (group, entry)));
            match found {
                None => Picked::Gone,
                Some((group, entry)) => {
                    let mark = Mark::of(&status.top, entry, group);
                    if have == Some(&mark) {
                        Picked::Same
                    } else {
                        let diff = diff(&status.top, entry, group == Group::Staged);
                        Picked::Read { pick: Pick { group, path: pick.path.clone() }, mark, diff }
                    }
                }
            }
        }
    };
    Look { status: Ok(status), picked }
}

#[cfg(test)]
mod tests;
