//! The past of one file: the commits that changed it, and what each of them changed in it.
//!
//! git keeps no history of a file, only one of the whole folder. `git log` walks back through
//! all of it and picks out the commits in which the file changed. When it comes to the commit
//! that gave the file its name, it looks for the file it was made from and goes on with that
//! one ("follow"), so the history does not end at a rename.
//!
//! Everything here goes through `git::ask`, with its guards. On top of that, `git log` has
//! switches of its own that a repository's settings can turn on and that start a program;
//! `LOG` turns every one of them off.

use crate::diff::{self, Diff};
use crate::pieces::Pieces;
use crate::status::{self, Change, Entry, Group, Head, Status};
use crate::{Problem, git, top_of};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// How many commits of one file are listed.
pub const KEEP_COMMITS: usize = 300;
/// The longest first line of a message, or name of an author, that is kept, in letters.
const WORDS_LIMIT: usize = 300;
/// The longest one piece of git's answer may be: a path, a name or the first line of a message.
const PIECE_LIMIT: usize = 64 * 1024;

/// The start of every `git log` here. What each switch is there for:
///
/// - `--no-pager`: never hand the answer to a program that shows it page by page.
/// - `--no-show-signature`: a repository's settings can ask for every commit's signature to be
///   checked, and name the program that checks it (`log.showSignature`, `gpg.program`).
/// - `--no-ext-diff`, `--no-textconv`: they can also name programs that compare files, or that
///   turn them into text first.
/// - `--ignore-submodules=all`: a repository inside this one has settings of its own, which
///   the guards do not reach, so it is not looked into.
/// - `--follow`: go on past a rename.
/// - `--root`: the very first commit counts as a change too, whatever the settings say.
/// - the rest keeps the user's settings from changing the form of the answer.
const LOG: [&str; 11] = ["--no-pager", "log", "--no-show-signature", "--no-ext-diff", "--no-textconv", "--ignore-submodules=all", "--follow", "--root", "--no-color", "--no-notes", "--encoding=UTF-8"];

/// What a commit did to the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    Changed,
    Added,
    Deleted,
    Renamed,
    /// The file was made as a copy of another one; what came before is that one's history.
    Copied,
}

/// One commit that changed the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    /// Its full name: forty letters and digits (or more, in a newer kind of repository).
    pub id: String,
    /// The first few of them, as many as git needs to tell it from every other.
    pub short: String,
    /// When the change was made, in seconds since the start of 1970.
    pub when: i64,
    /// The same moment in full, by this computer's clock: "26 December 2026, 17:09".
    pub date: String,
    pub author: String,
    /// The first line of the message.
    pub subject: String,
    pub did: Did,
    /// The file's name in this commit, counted from the repository's top folder.
    pub path: PathBuf,
    /// The name it had before, when this commit renamed or copied it.
    pub was: Option<PathBuf>,
}

/// The past of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    /// The top folder of the repository the file is in.
    pub top: PathBuf,
    /// The file's changes that are in no commit yet, when it has any.
    pub uncommitted: Option<Entry>,
    /// Newest first.
    pub commits: Vec<Commit>,
    /// There are more commits than `commits` holds.
    pub more: bool,
}

/// Reads the past of a file. The repository is the one the file lies in, whichever folder is
/// open in the window. A file that is in no commit has a history without commits.
pub fn history(file: &Path) -> Result<History, Problem> {
    let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else {
        return Err(Problem::Failed(format!("{} is not a file", file.display())));
    };
    let top = top_of(folder)?;
    // git is asked for the way from its top folder to the file's folder. Working it out here
    // from the two paths would go wrong where a folder is reached through a link.
    let path = status::path_of(&line_of(folder, &["rev-parse", "--show-prefix"])?).join(name);

    let now = status_of(&top, &path)?;
    let mut uncommitted = now.entries.into_iter().find(|entry| entry.path == path);
    if matches!(now.head, Head::Unborn(_)) {
        return Ok(History { top, uncommitted, commits: Vec::new(), more: false });
    }
    // Shown only this file, git cannot tell a new file from one that was renamed and not
    // committed yet. The whole repository is looked at to find the old name, and only then:
    // in a large one that takes a moment.
    if uncommitted.as_ref().is_some_and(|entry| entry.staged == Some(Change::Added))
        && let Some(renamed) = crate::status(&top)?.entries.into_iter().find(|entry| entry.path == path && entry.staged == Some(Change::Renamed))
    {
        uncommitted = Some(renamed);
    }
    // The commits know a file that was only just renamed by its old name.
    let known_as = uncommitted.as_ref().and_then(|entry| entry.was.as_ref()).unwrap_or(&path);

    // One more than is kept, to know whether there are more.
    let count = format!("--max-count={}", KEEP_COMMITS + 1);
    let mut args: Vec<&OsStr> = LOG.map(OsStr::new).to_vec();
    // Every piece ends in a zero byte, which can be in no name and in no message. The author is
    // taken as the commit has it (%an): looking up a better spelling (%aN) reads a file that
    // the settings can put anywhere.
    args.extend([count.as_str(), "--name-status", "-z", "--date=format-local:%d %B %Y, %H:%M", "--format=format:%x00%H%x00%h%x00%at%x00%ad%x00%an%x00%s%x00", "HEAD", "--"].map(OsStr::new));
    args.push(known_as.as_os_str());
    let mut reader = Reader::default();
    git::ask(&top, &args, &mut |bytes| reader.push(bytes))?;
    let mut commits = reader.finish();
    let more = commits.len() > KEEP_COMMITS;
    commits.truncate(KEEP_COMMITS);
    Ok(History { top, uncommitted, commits, more })
}

/// What one commit changed in the file.
pub fn commit_diff(top: &Path, commit: &Commit) -> Result<Diff, Problem> {
    // The same question as for the list, about this one commit: so the file is compared with
    // the very file the list says it was before.
    let mut args: Vec<&OsStr> = LOG.map(OsStr::new).to_vec();
    args.extend(["--max-count=1", "--patch", "--format=", commit.id.as_str(), "--"].map(OsStr::new));
    args.push(commit.path.as_os_str());
    read_diff(top, &args)
}

/// What is not committed yet in the file, staged or not: the file on disk next to the last
/// commit.
pub fn uncommitted_diff(top: &Path, entry: &Entry) -> Result<Diff, Problem> {
    // git does not know the file (any more), so it has nothing to compare it with.
    if entry.unstaged == Some(Change::New) {
        return diff::of_new_file(&top.join(&entry.path));
    }
    let mut args: Vec<&OsStr> = ["--no-pager", "diff", "--no-color", "--no-ext-diff", "--no-textconv", "--find-renames", "--ignore-submodules=all", "HEAD", "--"].map(OsStr::new).to_vec();
    if let Some(was) = &entry.was {
        args.push(was.as_os_str());
    }
    args.push(entry.path.as_os_str());
    read_diff(top, &args)
}

fn read_diff(top: &Path, args: &[&OsStr]) -> Result<Diff, Problem> {
    let mut reader = diff::Reader::default();
    git::ask(top, args, &mut |bytes| reader.push(bytes))?;
    Ok(reader.finish())
}

/// What to say in place of lines when a commit's diff has none; None when it has lines.
pub fn instead_of_commit(diff: &Diff, commit: &Commit) -> Option<&'static str> {
    if diff.binary {
        return Some("Binary file");
    }
    if !diff.lines.is_empty() {
        return None;
    }
    Some(match commit.did {
        Did::Renamed => "Renamed; the text is the same",
        Did::Copied => "Copied; the text is the same",
        Did::Added | Did::Deleted => "An empty file",
        Did::Changed => "No change in the text",
    })
}

/// The same for what is not committed yet.
pub fn instead_of_uncommitted(diff: &Diff, entry: &Entry) -> Option<&'static str> {
    let group = if entry.unstaged == Some(Change::New) {
        Group::New
    } else if entry.was.is_some() {
        Group::Staged
    } else {
        Group::Changed
    };
    diff.instead(entry, group)
}

/// How things stand with this one file. (`status` looks at every file of the repository.)
fn status_of(top: &Path, path: &Path) -> Result<Status, Problem> {
    let mut reader = status::Reader::default();
    let mut args: Vec<&OsStr> = ["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all", "--ignore-submodules=all", "--"].map(OsStr::new).to_vec();
    args.push(path.as_os_str());
    git::ask(top, &args, &mut |bytes| reader.push(bytes))?;
    Ok(reader.finish())
}

/// The one line git answers with, without its line end.
fn line_of(folder: &Path, args: &[&str]) -> Result<Vec<u8>, Problem> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let mut printed = Vec::new();
    git::ask(folder, &args, &mut |bytes| {
        if printed.len() < PIECE_LIMIT {
            printed.extend_from_slice(bytes);
        }
    })?;
    if printed.last() == Some(&b'\n') {
        printed.pop();
    }
    Ok(printed)
}

/// Reads the list of commits, which may arrive in pieces that end anywhere.
///
/// For each commit come six pieces about it, then what happened to the file (`M`, or `R087`
/// for a rename that kept 87 percent), then the file's name; for a rename or a copy two names,
/// the old one first.
struct Reader {
    pieces: Pieces,
    found: Found,
}

#[derive(Default)]
struct Found {
    commits: Vec<Commit>,
    /// The pieces of the commit that is being read.
    parts: Vec<Vec<u8>>,
}

impl Default for Reader {
    fn default() -> Self {
        Self { pieces: Pieces::new(0, PIECE_LIMIT), found: Found::default() }
    }
}

impl Reader {
    fn push(&mut self, bytes: &[u8]) {
        self.pieces.push(bytes, &mut |piece, _| self.found.piece(piece));
    }

    fn finish(mut self) -> Vec<Commit> {
        self.pieces.finish(&mut |piece, _| self.found.piece(piece));
        self.found.commits
    }
}

impl Found {
    fn piece(&mut self, piece: &[u8]) {
        // A commit starts with its name. Until one comes, there is nothing to read; and since
        // the name goes back to git later, nothing but letters and digits is taken for one.
        if self.parts.is_empty() && (piece.len() < 40 || !piece.iter().all(u8::is_ascii_hexdigit)) {
            return;
        }
        self.parts.push(piece.to_vec());
        if self.parts.len() < 8 {
            return;
        }
        // A line end stands between the message and what happened to the file.
        let did = match self.parts[6].trim_ascii_start().first() {
            Some(b'A') => Did::Added,
            Some(b'D') => Did::Deleted,
            Some(b'R') => Did::Renamed,
            Some(b'C') => Did::Copied,
            _ => Did::Changed,
        };
        let two_names = matches!(did, Did::Renamed | Did::Copied);
        if two_names && self.parts.len() < 9 {
            return;
        }
        let parts = std::mem::take(&mut self.parts);
        let text = |ix: usize| String::from_utf8_lossy(&parts[ix]).into_owned();
        self.commits.push(Commit {
            id: text(0),
            short: text(1),
            when: text(2).parse().unwrap_or(0),
            // "05 December" is written "5 December".
            date: text(3).trim_start_matches('0').to_string(),
            author: words(&text(4)),
            subject: words(&text(5)),
            did,
            path: status::path_of(&parts[parts.len() - 1]),
            was: two_names.then(|| status::path_of(&parts[7])),
        });
    }
}

/// Text from a commit as one line that can be drawn: whoever made the commit wrote it, and it
/// may hold anything.
fn words(text: &str) -> String {
    let mut words: String = text.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).take(WORDS_LIMIT).collect();
    if text.chars().nth(WORDS_LIMIT).is_some() {
        words.push('…');
    }
    words.trim().to_string()
}

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// How long ago something was, in plain words: "3 days ago", "last year". Both times are in
/// seconds since the start of 1970.
pub fn ago(then: i64, now: i64) -> String {
    // The other computer's clock may have been a little ahead of this one: that is "just now".
    // A day or more ahead is a clock that was plain wrong, and is not hidden.
    let passed = now.saturating_sub(then);
    if passed <= -DAY {
        return "in the future".to_string();
    }
    let days = passed / DAY;
    let (count, one, many) = match passed {
        ..MINUTE => return "just now".to_string(),
        ..HOUR => (passed / MINUTE, "a minute ago", "minutes"),
        ..DAY => (passed / HOUR, "an hour ago", "hours"),
        _ if days < 14 => (days, "a day ago", "days"),
        _ if days < 61 => (days / 7, "a week ago", "weeks"),
        // A month is a little over thirty days: 365 of them are twelve months, not thirteen.
        _ if days < 365 => ((days * 12 / 365).min(11), "a month ago", "months"),
        // "Last year" is the year before this one, not anything a year old: said in January,
        // a November fourteen months back is not last year.
        _ if days < 730 && year_of(now) - year_of(then) == 1 => return "last year".to_string(),
        _ => (days * 100 / 36525, "a year ago", "years"),
    };
    if count <= 1 { one.to_string() } else { format!("{count} {many} ago") }
}

/// The year a moment is in. Counted from the first of March of the year 0, so that the day a
/// leap year adds is the last one of its year and shifts nothing after it.
fn year_of(seconds: i64) -> i64 {
    let days = seconds.div_euclid(DAY) + 719_468;
    // The calendar repeats every 400 years, which are 146097 days.
    let (round, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day_of_year = day - (365 * year + year / 4 - year / 100);
    // January and February, at the end of such a year, belong to the next one.
    round * 400 + year + i64::from(day_of_year >= 306)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 26 December 2026, 12:00.
    const NOW: i64 = 1_798_286_400;

    #[test]
    fn the_year_of_a_moment_is_right_on_both_sides_of_new_year() {
        assert_eq!(year_of(0), 1970);
        assert_eq!(year_of(-1), 1969);
        assert_eq!((year_of(1_767_225_599), year_of(1_767_225_600)), (2025, 2026));
        // 29 February 2024, and the last second of that year.
        assert_eq!((year_of(1_709_164_800), year_of(1_735_689_599), year_of(1_735_689_600)), (2024, 2024, 2025));
        assert_eq!(year_of(NOW), 2026);
    }

    #[test]
    fn how_long_ago_is_said_in_plain_words() {
        let said = |passed: i64| ago(NOW - passed, NOW);
        assert_eq!(said(0), "just now");
        assert_eq!(said(59), "just now");
        assert_eq!(said(MINUTE), "a minute ago");
        assert_eq!(said(59 * MINUTE), "59 minutes ago");
        assert_eq!(said(HOUR), "an hour ago");
        assert_eq!(said(23 * HOUR), "23 hours ago");
        assert_eq!(said(DAY), "a day ago");
        assert_eq!(said(3 * DAY), "3 days ago");
        assert_eq!(said(14 * DAY), "2 weeks ago");
        assert_eq!(said(60 * DAY), "8 weeks ago");
        assert_eq!(said(61 * DAY), "2 months ago");
        assert_eq!(said(364 * DAY), "11 months ago");
        assert_eq!(said(365 * DAY), "last year");
        assert_eq!(said(730 * DAY), "a year ago");
        assert_eq!(said(731 * DAY), "2 years ago");
        assert_eq!(said(3653 * DAY), "10 years ago");
    }

    #[test]
    fn last_year_is_only_said_of_the_year_before_this_one() {
        // 10 January 2026, and 14 months before it: November 2024.
        let january = 1_768_003_200;
        assert_eq!(ago(january - 425 * DAY, january), "a year ago");
        assert_eq!(ago(january - 370 * DAY, january), "last year");
    }

    #[test]
    fn a_clock_that_was_ahead_is_no_trouble() {
        assert_eq!(ago(NOW + 300, NOW), "just now");
        assert_eq!(ago(NOW + 40 * DAY, NOW), "in the future");
        // Whatever number a broken commit holds, nothing breaks.
        let _ = (ago(i64::MIN, NOW), ago(i64::MAX, NOW));
    }

    #[test]
    fn a_list_of_commits_that_arrives_in_pieces_reads_the_same() {
        let (one, two) = ("a".repeat(40), "b".repeat(40));
        let text = format!("\0{one}\0aaaaaaa\x001700000000\x0005 December 2026, 10:00\0Ann\0Second\tline\0\nR087\0old name.txt\0new.txt\0\0{two}\0bbbbbbb\x001600000000\x0013 September 2020, 14:26\0\0\0\nA\0old name.txt\0");
        let read = |chunk: usize| {
            let mut reader = Reader::default();
            for part in text.as_bytes().chunks(chunk) {
                reader.push(part);
            }
            reader.finish()
        };
        let whole = read(text.len());
        assert_eq!(whole.len(), 2);
        assert_eq!((whole[0].did, whole[0].path.as_path(), whole[0].was.as_deref()), (Did::Renamed, Path::new("new.txt"), Some(Path::new("old name.txt"))));
        assert_eq!((whole[0].subject.as_str(), whole[0].date.as_str(), whole[0].when), ("Second line", "5 December 2026, 10:00", 1_700_000_000));
        // Without a message and without a name of its author, a commit is still one.
        assert_eq!((whole[1].did, whole[1].author.as_str(), whole[1].subject.as_str(), whole[1].was.as_ref()), (Did::Added, "", "", None));
        for chunk in [1, 2, 3, 7, 50] {
            assert_eq!(read(chunk), whole, "in chunks of {chunk}");
        }
    }

    #[test]
    fn only_letters_and_digits_are_taken_for_the_name_of_a_commit() {
        let mut reader = Reader::default();
        reader.push(b"\0--output=/somewhere/that/is/forty/letters/long\0x\x001\0d\0a\0s\0M\0a.txt\0");
        assert!(reader.finish().is_empty());
    }

    #[test]
    fn a_very_long_first_line_is_cut() {
        let cut = words(&"x".repeat(5000));
        assert_eq!(cut.chars().count(), WORDS_LIMIT + 1);
        assert!(cut.ends_with('…'));
    }
}
