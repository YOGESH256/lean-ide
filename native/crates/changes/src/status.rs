//! What git reports about a repository, as a small model, and the reader that builds it.
//!
//! The reader takes the answer of `git status --porcelain=v2 --branch -z`. That form is made
//! for programs: it does not change between git versions or with the user's settings, and with
//! `-z` every name comes exactly as it is on disk, ended by a zero byte (without `-z`, git
//! puts names with spaces or non-English letters in quotes and escapes them).

use crate::pieces::Pieces;
use std::path::PathBuf;

/// How many changed files are kept. A folder of a hundred thousand generated files that nobody
/// told git to ignore would otherwise be a list nobody reads and memory nobody gets back. The
/// rest is counted (`Status::more`).
pub const KEEP_ENTRIES: usize = 2000;

/// The longest one record of git's answer may be. A record is a few fixed words and a path;
/// this only keeps a broken answer from growing without end.
const RECORD_LIMIT: usize = 64 * 1024;

/// Where the repository stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    /// On this branch.
    Branch(String),
    /// On this branch, which has no commit yet: the repository was only just made.
    Unborn(String),
    /// On no branch: at one commit, named by the first letters of its id (empty when git
    /// did not say).
    Detached(String),
}

impl Head {
    /// The branch as people call it; "no branch" when there is none.
    pub fn label(&self) -> String {
        match self {
            Head::Branch(name) | Head::Unborn(name) => name.clone(),
            Head::Detached(_) => "no branch".to_string(),
        }
    }
}

/// What happened to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Change {
    Modified,
    /// The file is new to git: it is in no commit yet.
    Added,
    Deleted,
    Renamed,
    /// git has never been told about this file.
    New,
    /// Two sides changed the file in ways git could not put together.
    Conflict,
}

impl Change {
    /// The one letter shown in front of the file's name.
    pub fn letter(self) -> char {
        match self {
            Change::Modified => 'M',
            Change::Added => 'A',
            Change::Deleted => 'D',
            Change::Renamed => 'R',
            Change::New => '?',
            Change::Conflict => '!',
        }
    }

    /// Whether the file is (still) there to be opened.
    pub fn has_file(self) -> bool {
        self != Change::Deleted
    }
}

/// The groups the changed files are shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// Files that two sides changed and git could not put together. Shown first: nothing can
    /// be committed before they are settled.
    Conflicts,
    /// What the next commit would hold.
    Staged,
    /// Changed, but not part of the next commit yet.
    Changed,
    /// Files git has never been told about.
    New,
}

impl Group {
    /// Every group, in the order they are shown.
    pub const ALL: [Group; 4] = [Group::Conflicts, Group::Staged, Group::Changed, Group::New];

    pub fn title(self) -> &'static str {
        match self {
            Group::Conflicts => "Conflicts",
            Group::Staged => "Staged",
            Group::Changed => "Changes",
            Group::New => "New files",
        }
    }
}

/// One changed file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Where the file is, counted from the top folder of the repository, with `/` between
    /// folders on every system (that is how git writes it and wants it back).
    pub path: PathBuf,
    /// For a renamed file: the name it had before.
    pub was: Option<PathBuf>,
    /// What is staged: how the next commit would differ from the last one.
    pub staged: Option<Change>,
    /// What is not staged: how the file on disk differs from what is staged.
    pub unstaged: Option<Change>,
    /// The names git gives the file's content in the last commit and in what is staged. They
    /// are made from the content itself, so other names mean other content. Nobody reads them;
    /// they are compared, to see whether the changes of a file have to be read again.
    pub ids: String,
}

impl Entry {
    /// What happened to the file as far as this group is concerned; None when the file does
    /// not belong in the group. A file can be in two groups: part of its changes staged, part
    /// not.
    pub fn in_group(&self, group: Group) -> Option<Change> {
        match group {
            Group::Conflicts => self.unstaged.filter(|change| *change == Change::Conflict),
            Group::Staged => self.staged,
            Group::Changed => self.unstaged.filter(|change| !matches!(change, Change::New | Change::Conflict)),
            Group::New => self.unstaged.filter(|change| *change == Change::New),
        }
    }

    /// git names a folder instead of a file in one case: a new folder that is a repository of
    /// its own. It ends in `/`.
    pub fn is_folder(&self) -> bool {
        self.path.as_os_str().as_encoded_bytes().ends_with(b"/")
    }

    /// The file's own name, for the row.
    pub fn name(&self) -> String {
        let name = self.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| self.path.to_string_lossy().into_owned());
        if self.is_folder() { format!("{name}/") } else { name }
    }

    /// The folder the file is in, counted from the top of the repository; empty for a file at
    /// the top.
    pub fn folder(&self) -> String {
        self.path.parent().map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// One row of the list of changes, by what stays the same from one look to the next: the group
/// it is shown in and the file's path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub group: Group,
    pub path: PathBuf,
}

/// One line of the list as it is shown: the groups one under the other, each with its name
/// above its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// The name of a group, and how many files it has.
    Heading { group: Group, count: usize },
    /// A file: its place in `Status::entries`, and what happened to it as this group sees it.
    File { group: Group, entry: usize, change: Change },
    /// So many more files changed than are listed.
    More(usize),
}

/// What has changed in a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// The top folder of the repository. Every path of an entry is counted from here.
    pub top: PathBuf,
    pub head: Head,
    /// The branch on the server (or elsewhere) that this branch follows, when it follows one.
    pub upstream: Option<String>,
    /// How many commits this branch has that its upstream has not, and the other way round.
    pub ahead: usize,
    pub behind: usize,
    /// The changed files, in git's order: by path, files it knows first, new files after.
    pub entries: Vec<Entry>,
    /// How many more files changed than `entries` holds.
    pub more: usize,
}

impl Default for Status {
    fn default() -> Self {
        Self { top: PathBuf::new(), head: Head::Detached(String::new()), upstream: None, ahead: 0, behind: 0, entries: Vec::new(), more: 0 }
    }
}

impl Status {
    /// The files of one group, each with what happened to it.
    pub fn group(&self, group: Group) -> impl Iterator<Item = (usize, &Entry, Change)> {
        self.entries.iter().enumerate().filter_map(move |(index, entry)| Some((index, entry, entry.in_group(group)?)))
    }

    /// Nothing has changed.
    pub fn is_clean(&self) -> bool {
        self.entries.is_empty() && self.more == 0
    }

    /// The list as it is shown. A group without files is left out, name and all.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for group in Group::ALL {
            let files: Vec<Row> = self.group(group).map(|(entry, _, change)| Row::File { group, entry, change }).collect();
            if !files.is_empty() {
                rows.push(Row::Heading { group, count: files.len() });
                rows.extend(files);
            }
        }
        if self.more > 0 {
            rows.push(Row::More(self.more));
        }
        rows
    }

    /// The row a pick stands for, if it is in the list: the entry and what happened to it as
    /// the pick's group sees it.
    pub fn find(&self, pick: &Pick) -> Option<(&Entry, Change)> {
        self.entries.iter().find_map(|entry| Some((entry, entry.in_group(pick.group).filter(|_| entry.path == pick.path)?)))
    }

    /// A few quiet words to go after the branch's name: how far it is from the branch it
    /// follows, or why there is nothing to compare. Empty when there is nothing to say.
    pub fn standing(&self) -> String {
        match &self.head {
            Head::Unborn(_) => "no commit yet".to_string(),
            Head::Detached(commit) if commit.is_empty() => String::new(),
            Head::Detached(commit) => format!("at {commit}"),
            Head::Branch(_) => {
                let mut parts = Vec::new();
                if self.ahead > 0 {
                    parts.push(format!("{} ahead", self.ahead));
                }
                if self.behind > 0 {
                    parts.push(format!("{} behind", self.behind));
                }
                parts.join(", ")
            }
        }
    }
}

/// Reads git's answer, which may arrive in pieces that end anywhere.
pub(crate) struct Reader {
    pieces: Pieces,
    found: Found,
}

/// What has been read so far.
#[derive(Default)]
struct Found {
    status: Status,
    /// A renamed file whose next record is still to come: the name it had before.
    renamed: Option<Entry>,
    /// The commit and the branch as git names them. What they mean is clear once both are in.
    commit: Option<String>,
    branch: Option<String>,
}

impl Default for Reader {
    fn default() -> Self {
        // With `-z`, every record ends in a zero byte.
        Self { pieces: Pieces::new(0, RECORD_LIMIT), found: Found::default() }
    }
}

impl Reader {
    pub fn push(&mut self, bytes: &[u8]) {
        self.pieces.push(bytes, &mut |record, _| self.found.record(record));
    }

    /// The answer is complete.
    pub fn finish(mut self) -> Status {
        self.pieces.finish(&mut |record, _| self.found.record(record));
        let mut found = self.found;
        if let Some(entry) = found.renamed.take() {
            found.keep(entry);
        }
        found.status.head = match (found.branch, found.commit) {
            // The first seven letters are what git itself shows for a commit.
            (Some(branch), commit) if branch == "(detached)" => Head::Detached(commit.unwrap_or_default().chars().take(7).collect()),
            (Some(branch), Some(commit)) if commit == "(initial)" => Head::Unborn(branch),
            (Some(branch), _) => Head::Branch(branch),
            (None, _) => Head::Detached(String::new()),
        };
        found.status
    }
}

impl Found {
    fn record(&mut self, record: &[u8]) {
        // The record after a renamed file is the name it had before, and nothing else.
        if let Some(mut entry) = self.renamed.take() {
            entry.was = Some(path_of(record));
            self.keep(entry);
            return;
        }
        match record.first() {
            Some(b'#') => self.heading(&String::from_utf8_lossy(record)),
            // "1 XY sub mH mI mW hH hI path": a file git knows.
            Some(b'1') => {
                if let Some(entry) = entry_of(record, 9, 6..8, false) {
                    self.keep(entry);
                }
            }
            // "2 XY sub mH mI mW hH hI Xscore path": a renamed or copied file.
            Some(b'2') => self.renamed = entry_of(record, 10, 6..8, false),
            // "u XY sub m1 m2 m3 mW h1 h2 h3 path": a file with a conflict.
            Some(b'u') => {
                if let Some(entry) = entry_of(record, 11, 7..10, true) {
                    self.keep(entry);
                }
            }
            // "? path": a file git has never been told about.
            Some(b'?') if record.len() > 2 => self.keep(Entry { path: path_of(&record[2..]), was: None, staged: None, unstaged: Some(Change::New), ids: String::new() }),
            // Ignored files ("!") are not asked for; anything else is from a git newer than
            // this code and is left alone.
            _ => {}
        }
    }

    /// A line about the branch: "# branch.head main".
    fn heading(&mut self, line: &str) {
        let mut words = line.split(' ').skip(1);
        match (words.next(), words.next()) {
            (Some("branch.oid"), Some(commit)) => self.commit = Some(commit.to_string()),
            (Some("branch.head"), Some(branch)) => self.branch = Some(branch.to_string()),
            (Some("branch.upstream"), Some(upstream)) => self.status.upstream = Some(upstream.to_string()),
            // "# branch.ab +2 -1"
            (Some("branch.ab"), Some(ahead)) => {
                self.status.ahead = ahead.trim_start_matches('+').parse().unwrap_or(0);
                self.status.behind = words.next().and_then(|behind| behind.trim_start_matches('-').parse().ok()).unwrap_or(0);
            }
            _ => {}
        }
    }

    fn keep(&mut self, entry: Entry) {
        if self.status.entries.len() < KEEP_ENTRIES {
            self.status.entries.push(entry);
        } else {
            self.status.more += 1;
        }
    }
}

/// Reads one record about a file git knows. The record has `count` fields with spaces between
/// them. The second is two letters, for "staged" and "not staged"; the last is the path, which
/// may itself have spaces; `ids` are the fields that name the content.
fn entry_of(record: &[u8], count: usize, ids: std::ops::Range<usize>, conflict: bool) -> Option<Entry> {
    let fields: Vec<&[u8]> = record.splitn(count, |byte| *byte == b' ').collect();
    if fields.len() != count {
        return None;
    }
    let (marks, path) = (fields[1], fields[count - 1]);
    let ids = fields[ids].iter().map(|id| String::from_utf8_lossy(id)).collect::<Vec<_>>().join(" ");
    let (staged, unstaged) = if conflict { (None, Some(Change::Conflict)) } else { (change_of(*marks.first()?), change_of(*marks.get(1)?)) };
    Some(Entry { path: path_of(path), was: None, staged, unstaged, ids })
}

/// What one of git's letters means. `.` is "nothing".
fn change_of(letter: u8) -> Option<Change> {
    match letter {
        // T: the file became another kind of thing (a link, say). For people that is a change.
        b'M' | b'T' => Some(Change::Modified),
        // C: a copy, which is a new file that happens to look like another one.
        b'A' | b'C' => Some(Change::Added),
        b'D' => Some(Change::Deleted),
        b'R' => Some(Change::Renamed),
        b'U' => Some(Change::Conflict),
        _ => None,
    }
}

/// A path as git wrote it. On Unix a file name is any bytes at all, so they are taken as they
/// are; elsewhere git writes UTF-8.
pub(crate) fn path_of(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// git's answer from lines of text: every line end stands for the zero byte that ends a
    /// record.
    fn answer(text: &str) -> Vec<u8> {
        text.replace('\n', "\0").into_bytes()
    }

    fn read(text: &str) -> Status {
        let mut reader = Reader::default();
        reader.push(&answer(text));
        reader.finish()
    }

    const ID: &str = "4cb29ea38f70d7c61b2a3a25b02e3bdf44905402";

    #[test]
    fn a_branch_with_an_upstream_says_how_far_ahead_and_behind_it_is() {
        let status = read("# branch.oid 8179b7c7690f1ae3ccbdb136afc46dbae4676a80\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -1\n");
        assert_eq!(status.head, Head::Branch("main".into()));
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!((status.ahead, status.behind), (2, 1));
        assert_eq!(status.standing(), "2 ahead, 1 behind");
        assert!(status.is_clean());
    }

    #[test]
    fn a_branch_without_an_upstream_is_neither_ahead_nor_behind() {
        let status = read("# branch.oid 8179b7c7690f1ae3ccbdb136afc46dbae4676a80\n# branch.head side\n");
        assert_eq!(status.head, Head::Branch("side".into()));
        assert_eq!(status.standing(), "");
        assert_eq!((status.upstream, status.ahead, status.behind), (None, 0, 0));
    }

    #[test]
    fn a_repository_without_any_commit_is_on_an_unborn_branch() {
        let status = read(&format!("# branch.oid (initial)\n# branch.head main\n1 A. N... 000000 100644 100644 0000000000000000000000000000000000000000 {ID} a.txt\n"));
        assert_eq!(status.head, Head::Unborn("main".into()));
        assert_eq!(status.head.label(), "main");
        assert_eq!(status.standing(), "no commit yet");
        assert_eq!(status.entries[0].staged, Some(Change::Added));
    }

    #[test]
    fn a_detached_head_is_named_by_the_start_of_its_commit() {
        let status = read("# branch.oid 3fa48a80e8bf1be0073d16a5f719516152309093\n# branch.head (detached)\n");
        assert_eq!(status.head, Head::Detached("3fa48a8".into()));
        assert_eq!(status.head.label(), "no branch");
        assert_eq!(status.standing(), "at 3fa48a8");
    }

    #[test]
    fn each_kind_of_change_lands_in_its_group() {
        let status = read(&format!(
            "# branch.oid {ID}\n# branch.head main\n\
             1 M. N... 100644 100644 100644 {ID} {ID} staged.txt\n\
             1 .M N... 100644 100644 100644 {ID} {ID} changed.txt\n\
             1 MM N... 100644 100644 100644 {ID} {ID} both.txt\n\
             1 .D N... 100644 100644 000000 {ID} {ID} gone.txt\n\
             1 D. N... 100644 000000 000000 {ID} {ID} removed.txt\n\
             u UU N... 100644 100644 100644 100644 {ID} {ID} {ID} fight.txt\n\
             ? new.txt\n"
        ));
        let names = |group| status.group(group).map(|(_, entry, change)| format!("{} {}", change.letter(), entry.name())).collect::<Vec<_>>();
        assert_eq!(names(Group::Staged), ["M staged.txt", "M both.txt", "D removed.txt"]);
        assert_eq!(names(Group::Changed), ["M changed.txt", "M both.txt", "D gone.txt"]);
        assert_eq!(names(Group::New), ["? new.txt"]);
        assert_eq!(names(Group::Conflicts), ["! fight.txt"]);
    }

    #[test]
    fn a_renamed_file_shows_its_new_name_and_remembers_the_old_one() {
        let status = read(&format!("# branch.oid {ID}\n# branch.head main\n2 R. N... 100644 100644 100644 {ID} {ID} R100 src/new name.txt\nold name.txt\n1 .M N... 100644 100644 100644 {ID} {ID} after.txt\n"));
        let renamed = &status.entries[0];
        assert_eq!(renamed.path, PathBuf::from("src/new name.txt"));
        assert_eq!(renamed.was, Some(PathBuf::from("old name.txt")));
        assert_eq!(renamed.staged, Some(Change::Renamed));
        assert_eq!((renamed.name(), renamed.folder()), ("new name.txt".to_string(), "src".to_string()));
        // The record after the old name is read as a file of its own again.
        assert_eq!(status.entries[1].path, PathBuf::from("after.txt"));
        assert_eq!(status.entries.len(), 2);
    }

    #[test]
    fn names_with_spaces_quotes_and_other_letters_come_through_as_they_are() {
        let status = read("# branch.oid (initial)\n# branch.head main\n? quo\"te's.txt\n? sub dir/with space.txt\n? ünï/日本語.txt\n");
        let paths: Vec<_> = status.entries.iter().map(|entry| entry.path.to_string_lossy().into_owned()).collect();
        assert_eq!(paths, ["quo\"te's.txt", "sub dir/with space.txt", "ünï/日本語.txt"]);
        assert_eq!(status.entries[2].name(), "日本語.txt");
        assert_eq!(status.entries[2].folder(), "ünï");
    }

    #[test]
    fn an_answer_that_arrives_in_pieces_reads_the_same() {
        let text = format!("# branch.oid {ID}\n# branch.head main\n# branch.ab +3 -4\n2 R. N... 100644 100644 100644 {ID} {ID} R100 b ü.txt\na.txt\n? new.txt\n");
        let whole = read(&text);
        let mut reader = Reader::default();
        for byte in answer(&text) {
            reader.push(&[byte]);
        }
        assert_eq!(reader.finish(), whole);
        assert_eq!(whole.entries.len(), 2);
    }

    #[test]
    fn an_empty_group_is_not_shown_and_the_others_keep_their_order() {
        let status = read(&format!("# branch.oid {ID}\n# branch.head main\n1 M. N... 100644 100644 100644 {ID} {ID} a.txt\n? b.txt\n? c.txt\n"));
        assert_eq!(
            status.rows(),
            [
                Row::Heading { group: Group::Staged, count: 1 },
                Row::File { group: Group::Staged, entry: 0, change: Change::Modified },
                Row::Heading { group: Group::New, count: 2 },
                Row::File { group: Group::New, entry: 1, change: Change::New },
                Row::File { group: Group::New, entry: 2, change: Change::New },
            ]
        );
        assert!(read("# branch.oid (initial)\n# branch.head main\n").rows().is_empty());
    }

    #[test]
    fn a_pick_is_found_only_in_its_own_group() {
        let status = read(&format!("# branch.oid {ID}\n# branch.head main\n1 M. N... 100644 100644 100644 {ID} {ID} a.txt\n"));
        let pick = |group| Pick { group, path: "a.txt".into() };
        assert_eq!(status.find(&pick(Group::Staged)).map(|(_, change)| change), Some(Change::Modified));
        assert!(status.find(&pick(Group::Changed)).is_none());
        assert!(status.find(&Pick { group: Group::Staged, path: "b.txt".into() }).is_none());
    }

    #[test]
    fn more_files_than_are_kept_are_counted() {
        let mut reader = Reader::default();
        reader.push(&answer("# branch.oid (initial)\n# branch.head main\n"));
        for number in 0..KEEP_ENTRIES + 25 {
            reader.push(&answer(&format!("? generated/{number}.txt\n")));
        }
        let status = reader.finish();
        assert_eq!((status.entries.len(), status.more), (KEEP_ENTRIES, 25));
        assert_eq!(status.rows().last(), Some(&Row::More(25)));
        assert!(!status.is_clean());
    }

    #[test]
    fn a_new_folder_that_is_a_repository_of_its_own_is_shown_as_a_folder() {
        let status = read("# branch.oid (initial)\n# branch.head main\n? nested/\n");
        assert!(status.entries[0].is_folder());
        assert_eq!(status.entries[0].name(), "nested/");
    }

    #[test]
    fn records_this_code_does_not_know_are_left_alone() {
        let status = read(&format!("# branch.oid {ID}\n# branch.head main\n# stash 3\n! ignored.txt\nx something new\n1 .M\n? ok.txt\n"));
        assert_eq!(status.entries.len(), 1);
        assert_eq!(status.entries[0].path, PathBuf::from("ok.txt"));
    }
}
