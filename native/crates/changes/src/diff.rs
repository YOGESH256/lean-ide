//! The changes of one file, as lines ready to show.
//!
//! git describes a change as a "unified diff": the lines that were taken out start with `-`,
//! the lines that were put in start with `+`, and a few lines around them that stayed the same
//! start with a space. Each run of such lines has a header above it (`@@ -12,7 +12,9 @@`)
//! that says where in the file it is. The reader here turns that text into lines tagged with
//! what they are, and notes the first line of the file, as it is now, that changed.
//!
//! However large the change, only so much of it is kept: a generated file of a million lines
//! is not read by anyone, and must not fill the memory. The rest is counted.

use crate::pieces::Pieces;
use crate::status::{Entry, Group};
use crate::Problem;
use std::io::Read;
use std::path::Path;

/// How many lines of one file's changes are kept.
pub const KEEP_LINES: usize = 5000;
/// How much text is kept in all, in bytes, however few lines it is.
const ROOM: usize = 2 * 1024 * 1024;
/// The longest a line gets, in letters. What is longer is cut and ends in "…".
const LINE_LIMIT: usize = 2000;
/// How many bytes of a line are collected to get that many letters: a letter is at most four.
const LINE_BYTES: usize = LINE_LIMIT * 4 + 16;
/// A tab moves to the next multiple of this many letters.
const TAB: usize = 4;
/// A new file is taken for text unless one of its first bytes is a zero byte. This many are
/// looked at; it is git's own rule of thumb.
const BINARY_LOOK: usize = 8000;

/// What a line of a diff is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// The line was put in.
    Added,
    /// The line was taken out.
    Removed,
    /// The line stayed as it was; it is there to show where the change is.
    Context,
    /// The header above a run of lines, which says where in the file they are.
    Hunk,
    /// A remark of git's about the lines, such as "No newline at end of file".
    Note,
}

/// One line of a diff, without the sign in front of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: LineKind,
    pub text: String,
}

/// The changes of one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diff {
    pub lines: Vec<Line>,
    /// How many more lines there are than `lines` holds.
    pub more: usize,
    /// The file is not text, so there are no lines to show.
    pub binary: bool,
    /// The first line that changed, counted from 1 in the file as it is now; where lines were
    /// only taken out, the line that follows them. None when no line changed.
    pub first_change: Option<usize>,
}

impl Diff {
    /// Which line is the longest. Whoever shows the lines in a font where every letter is as
    /// wide as every other needs to measure only this one to know how wide they all are.
    pub fn widest(&self) -> Option<usize> {
        let mut widest: Option<(usize, usize)> = None;
        for (index, line) in self.lines.iter().enumerate() {
            let width = line.text.chars().count();
            if widest.is_none_or(|(_, most)| width > most) {
                widest = Some((index, width));
            }
        }
        widest.map(|(index, _)| index)
    }

    /// What to say in place of lines when there are none to show; None when there are lines.
    pub fn instead(&self, entry: &Entry, group: Group) -> Option<&'static str> {
        if self.binary {
            return Some("Binary file");
        }
        if !self.lines.is_empty() {
            return None;
        }
        Some(if entry.is_folder() {
            "A folder that is a repository of its own"
        } else if group == Group::New {
            "An empty file"
        } else if group == Group::Conflicts {
            "A conflict with no text to compare"
        } else if group == Group::Staged && entry.was.is_some() {
            "Renamed; the text is the same"
        } else {
            "No change in the text"
        })
    }
}

/// The lines that are kept, and the count of those that are not.
#[derive(Default)]
struct Kept {
    diff: Diff,
    /// How many bytes of text the kept lines hold.
    bytes: usize,
    /// No more lines are kept. Once a line was left out, every later one is too: lines with a
    /// gap in the middle would read as if they belonged together.
    full: bool,
}

impl Kept {
    fn add(&mut self, kind: LineKind, bytes: &[u8], cut: bool) {
        if !self.full && self.diff.lines.len() < KEEP_LINES {
            let text = shown(bytes, cut);
            if self.bytes + text.len() <= ROOM {
                self.bytes += text.len();
                self.diff.lines.push(Line { kind, text });
                return;
            }
        }
        self.full = true;
        self.diff.more += 1;
    }
}

/// A line of a file as it can be drawn: text whatever the bytes were, tabs as spaces, nothing
/// that draws nothing, and no longer than a line may be.
fn shown(bytes: &[u8], mut cut: bool) -> String {
    let mut text = String::new();
    let mut width = 0;
    for letter in String::from_utf8_lossy(bytes).chars() {
        if width >= LINE_LIMIT {
            cut = true;
            break;
        }
        match letter {
            '\t' => {
                let spaces = TAB - width % TAB;
                text.extend(std::iter::repeat_n(' ', spaces));
                width += spaces;
            }
            // The carriage return that ends a line in a file from Windows, and other control
            // characters, draw nothing.
            letter if letter.is_control() => {}
            letter => {
                text.push(letter);
                width += 1;
            }
        }
    }
    if cut {
        text.push('…');
    }
    text
}

/// Where in git's text the reader is.
enum Place {
    /// Above the first change of a file, where git names the file.
    Top,
    /// Among changed lines, each of which starts with this many signs. (One, except while a
    /// merge is being settled: then there is one sign for each side.)
    Lines(usize),
}

/// Reads a unified diff, which may arrive in pieces that end anywhere.
pub(crate) struct Reader {
    pieces: Pieces,
    found: Found,
}

struct Found {
    kept: Kept,
    place: Place,
    /// The number, in the file as it is now, of the next line that is not a removed one.
    new_line: usize,
}

impl Default for Reader {
    fn default() -> Self {
        Self { pieces: Pieces::new(b'\n', LINE_BYTES), found: Found { kept: Kept::default(), place: Place::Top, new_line: 1 } }
    }
}

impl Reader {
    pub fn push(&mut self, bytes: &[u8]) {
        self.pieces.push(bytes, &mut |line, cut| self.found.line(line, cut));
    }

    /// The diff is complete.
    pub fn finish(mut self) -> Diff {
        self.pieces.finish(&mut |line, cut| self.found.line(line, cut));
        self.found.kept.diff
    }
}

impl Found {
    fn line(&mut self, line: &[u8], cut: bool) {
        if line.starts_with(b"@@") {
            return self.header(line, cut);
        }
        let Place::Lines(signs) = self.place else {
            // Above the changes git names the file, which the list already does. One thing
            // said there matters: that the file is not text.
            if line.starts_with(b"Binary files ") || line == b"GIT binary patch" {
                self.kept.diff.binary = true;
            }
            return;
        };
        match line.first() {
            // "\ No newline at end of file": a remark about the line above.
            Some(b'\\') => self.kept.add(LineKind::Note, line[1..].trim_ascii_start(), cut),
            // A changed line, or one that stayed. (A line with nothing at all on it is an
            // empty line that stayed, written by a git that is set to leave the space out.)
            Some(b' ' | b'+' | b'-') | None => {
                let (signs, text) = line.split_at(signs.min(line.len()));
                let kind = if signs.contains(&b'-') {
                    LineKind::Removed
                } else if signs.contains(&b'+') {
                    LineKind::Added
                } else {
                    LineKind::Context
                };
                if kind != LineKind::Context && self.kept.diff.first_change.is_none() {
                    self.kept.diff.first_change = Some(self.new_line.max(1));
                }
                // A removed line is not in the file any more, so it has no number there.
                if kind != LineKind::Removed {
                    self.new_line += 1;
                }
                self.kept.add(kind, text, cut);
            }
            // Anything else is git naming another file: the lines of this one are over.
            Some(_) => {
                self.place = Place::Top;
                self.line(line, cut);
            }
        }
    }

    /// "@@ -12,7 +12,9 @@ fn name()": the lines that follow start at line 12 of the old file
    /// and at line 12 of the new one.
    fn header(&mut self, line: &[u8], cut: bool) {
        let ats = line.iter().take_while(|byte| **byte == b'@').count();
        let text = String::from_utf8_lossy(line);
        let start = text.split(' ').find_map(|word| word.strip_prefix('+')).and_then(|range| range.split(',').next()?.parse().ok());
        self.new_line = start.unwrap_or(1);
        // Two @ for a change between two states; one more for every further side of a merge.
        self.place = Place::Lines(ats.saturating_sub(1).max(1));
        self.kept.add(LineKind::Hunk, line, cut);
    }
}

/// The "diff" of a file git has never been told about: all of its text, added. git has nothing
/// to compare such a file with, so it is read here.
pub(crate) fn of_new_file(path: &Path) -> Result<Diff, Problem> {
    let unreadable = |err: std::io::Error| Problem::Failed(format!("The file could not be read: {err}"));
    let mut kept = Kept::default();
    let about = std::fs::symlink_metadata(path).map_err(unreadable)?;
    if about.file_type().is_symlink() {
        // For git a link is one line of text: the place it points to.
        let to = std::fs::read_link(path).map_err(unreadable)?;
        kept.add(LineKind::Added, to.to_string_lossy().as_bytes(), false);
    } else if about.is_file() {
        let mut file = std::fs::File::open(path).map_err(unreadable)?;
        let mut pieces = Pieces::new(b'\n', LINE_BYTES);
        let mut chunk = vec![0u8; 64 * 1024];
        let mut looked = 0;
        loop {
            let count = match file.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => count,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(unreadable(err)),
            };
            if looked < BINARY_LOOK {
                let start = &chunk[..count.min(BINARY_LOOK - looked)];
                if start.contains(&0) {
                    return Ok(Diff { binary: true, ..Diff::default() });
                }
                looked += start.len();
            }
            pieces.push(&chunk[..count], &mut |line, cut| kept.add(LineKind::Added, line, cut));
        }
        pieces.finish(&mut |line, cut| kept.add(LineKind::Added, line, cut));
    }
    // Anything else (a folder, a device) has no text: no lines.
    let mut diff = kept.diff;
    diff.first_change = (!diff.lines.is_empty()).then_some(1);
    Ok(diff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use LineKind::{Added, Context, Hunk, Note, Removed};

    fn read(text: &str) -> Diff {
        let mut reader = Reader::default();
        reader.push(text.as_bytes());
        reader.finish()
    }

    /// The lines of a diff as short text: the kind's sign, then the line.
    fn lines(diff: &Diff) -> Vec<String> {
        diff.lines
            .iter()
            .map(|line| {
                let sign = match line.kind {
                    Added => '+',
                    Removed => '-',
                    Context => ' ',
                    Hunk => '@',
                    Note => '\\',
                };
                format!("{sign}{}", line.text)
            })
            .collect()
    }

    const CHANGED: &str = "diff --git a/a.txt b/a.txt\nindex 4cb29ea..857ee27 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -1,5 +1,6 @@\n one\n-two\n+TWO\n+two and a half\n three\n four\n five\n";

    #[test]
    fn added_removed_and_unchanged_lines_are_told_apart() {
        let diff = read(CHANGED);
        assert_eq!(lines(&diff), ["@@@ -1,5 +1,6 @@", " one", "-two", "+TWO", "+two and a half", " three", " four", " five"]);
        assert_eq!((diff.more, diff.binary), (0, false));
    }

    #[test]
    fn the_lines_that_name_the_file_are_not_shown() {
        let diff = read(CHANGED);
        assert!(diff.lines.iter().all(|line| !line.text.contains("a/a.txt") && !line.text.contains("index")));
    }

    #[test]
    fn the_first_changed_line_is_counted_in_the_file_as_it_is_now() {
        // Line 1 stayed; the first change is at line 2.
        assert_eq!(read(CHANGED).first_change, Some(2));
        // The change is a few lines into a run that starts at line 40 of the new file.
        let later = "@@ -38,4 +40,5 @@ fn name()\n a\n b\n c\n+d\n e\n";
        assert_eq!(read(later).first_change, Some(43));
        // Two runs: the first one counts.
        let two = "@@ -3,2 +3,3 @@\n a\n+b\n c\n@@ -20,2 +21,3 @@\n x\n+y\n z\n";
        assert_eq!(read(two).first_change, Some(4));
    }

    #[test]
    fn where_lines_were_only_taken_out_the_first_change_is_the_line_after_them() {
        let diff = read("@@ -8,4 +8,2 @@\n seven\n-eight\n-nine\n ten\n");
        assert_eq!(diff.first_change, Some(9));
        // A file that was emptied or deleted has no line 0 to go to.
        assert_eq!(read("@@ -1,2 +0,0 @@\n-one\n-two\n").first_change, Some(1));
    }

    #[test]
    fn a_header_without_counts_is_read_too() {
        let diff = read("@@ -1 +1,2 @@\n-no end\n\\ No newline at end of file\n+no end\n+more\n\\ No newline at end of file\n");
        assert_eq!(lines(&diff), ["@@@ -1 +1,2 @@", "-no end", "\\No newline at end of file", "+no end", "+more", "\\No newline at end of file"]);
        assert_eq!(diff.first_change, Some(1));
    }

    #[test]
    fn a_new_file_in_a_diff_is_all_added() {
        let diff = read("diff --git a/n.txt b/n.txt\nnew file mode 100644\nindex 0000000..4cb29ea\n--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,3 @@\n+one\n+two\n+three\n");
        assert_eq!(lines(&diff), ["@@@ -0,0 +1,3 @@", "+one", "+two", "+three"]);
        assert_eq!(diff.first_change, Some(1));
    }

    #[test]
    fn a_binary_file_says_so_and_has_no_lines() {
        let diff = read("diff --git a/bin.dat b/bin.dat\nnew file mode 100644\nindex 0000000..8352675\nBinary files /dev/null and b/bin.dat differ\n");
        assert!(diff.binary && diff.lines.is_empty());
        assert_eq!(diff.first_change, None);
    }

    #[test]
    fn a_renamed_file_without_other_changes_has_no_lines() {
        let diff = read("diff --git a/a.txt b/b.txt\nsimilarity index 100%\nrename from a.txt\nrename to b.txt\n");
        assert!(diff.lines.is_empty() && !diff.binary);
        assert_eq!(diff.first_change, None);
    }

    #[test]
    fn a_conflict_has_one_sign_for_each_side() {
        let diff = read("diff --cc a.txt\nindex 0f0ae45,36747f9..0000000\n--- a/a.txt\n+++ b/a.txt\n@@@ -1,5 -1,5 +1,9 @@@\n  one\n++<<<<<<< HEAD\n +TWO main\n++=======\n+ TWO side\n++>>>>>>> side\n  three\n -gone\n");
        assert_eq!(lines(&diff), ["@@@@ -1,5 -1,5 +1,9 @@@", " one", "+<<<<<<< HEAD", "+TWO main", "+=======", "+TWO side", "+>>>>>>> side", " three", "-gone"]);
        assert_eq!(diff.first_change, Some(2));
    }

    #[test]
    fn lines_that_look_like_file_names_inside_the_changes_are_lines() {
        // A removed line "-- a/x" is written "--- a/x", like the line that names the old file.
        let diff = read("--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n--- a/x\n+++ b/x\n same\n");
        assert_eq!(lines(&diff), ["@@@ -1,2 +1,2 @@", "--- a/x", "+++ b/x", " same"]);
    }

    #[test]
    fn a_second_file_in_the_same_answer_starts_over() {
        let diff = read("diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-old\ndiff --git a/b.txt b/b.txt\n--- /dev/null\n+++ b/b.txt\n@@ -0,0 +1 @@\n+new\n");
        assert_eq!(lines(&diff), ["@@@ -1 +0,0 @@", "-old", "@@@ -0,0 +1 @@", "+new"]);
    }

    #[test]
    fn an_empty_line_that_git_wrote_without_its_space_is_a_line_that_stayed() {
        let diff = read("@@ -1,3 +1,4 @@\n a\n\n+b\n c\n");
        assert_eq!(lines(&diff), ["@@@ -1,3 +1,4 @@", " a", " ", "+b", " c"]);
        assert_eq!(diff.first_change, Some(3));
    }

    #[test]
    fn tabs_become_spaces_and_windows_line_ends_draw_nothing() {
        let diff = read("@@ -1 +1,2 @@\n+\tif x:\r\n+ab\tc\r\n");
        assert_eq!(lines(&diff)[1..], ["+    if x:", "+ab  c"]);
    }

    #[test]
    fn a_diff_that_arrives_in_pieces_reads_the_same() {
        let whole = read(CHANGED);
        let mut reader = Reader::default();
        for byte in CHANGED.as_bytes() {
            reader.push(&[*byte]);
        }
        assert_eq!(reader.finish(), whole);
    }

    #[test]
    fn only_so_many_lines_are_kept_and_the_rest_are_counted() {
        let mut text = String::from("@@ -0,0 +1,6000 @@\n");
        for number in 0..6000 {
            text.push_str(&format!("+line {number}\n"));
        }
        let diff = read(&text);
        assert_eq!(diff.lines.len(), KEEP_LINES);
        // The header is a line too.
        assert_eq!(diff.more, 6001 - KEEP_LINES);
        assert_eq!(diff.lines.last().map(|line| line.text.as_str()), Some("line 4998"));
        assert_eq!(diff.first_change, Some(1));
    }

    #[test]
    fn a_few_enormous_lines_do_not_fill_the_memory() {
        // One line of three megabytes: cut to what a line may be.
        let mut text = String::from("@@ -0,0 +1 @@\n+");
        text.push_str(&"x".repeat(3 * 1024 * 1024));
        text.push('\n');
        let diff = read(&text);
        assert_eq!(diff.lines[1].text.chars().count(), LINE_LIMIT + 1);
        assert!(diff.lines[1].text.ends_with('…'));

        // Many long lines: kept until the room is used up, then counted.
        let mut text = String::from("@@ -0,0 +1,4000 @@\n");
        for _ in 0..4000 {
            text.push_str(&format!("+{}\n", "y".repeat(1500)));
        }
        let diff = read(&text);
        let bytes: usize = diff.lines.iter().map(|line| line.text.len()).sum();
        assert!(bytes <= ROOM, "{bytes} bytes kept");
        assert_eq!(diff.lines.len() + diff.more, 4001);
        assert!(diff.more > 0);
    }

    #[test]
    fn the_widest_line_is_found_by_its_letters_not_its_bytes() {
        let diff = read("@@ -1,3 +1,3 @@\n+ünïcödé\n+plain text!\n+ab\n");
        // "@@ -1,3 +1,3 @@" has 15 letters, "plain text!" 11, "ünïcödé" 7 (and 11 bytes).
        assert_eq!(diff.widest(), Some(0));
        let diff = read("@@ -1 +1 @@\n+ünïcödé and more\n+plain text!\n");
        assert_eq!(diff.widest(), Some(1));
        assert_eq!(Diff::default().widest(), None);
    }

    #[test]
    fn a_diff_without_lines_says_why() {
        let entry = |path: &str, was: Option<&str>| Entry { path: path.into(), was: was.map(Into::into), staged: None, unstaged: None, ids: String::new() };
        let none = Diff::default();
        assert_eq!(Diff { binary: true, ..Diff::default() }.instead(&entry("a.png", None), Group::Changed), Some("Binary file"));
        assert_eq!(none.instead(&entry("a.txt", None), Group::New), Some("An empty file"));
        assert_eq!(none.instead(&entry("nested/", None), Group::New), Some("A folder that is a repository of its own"));
        assert_eq!(none.instead(&entry("b.txt", Some("a.txt")), Group::Staged), Some("Renamed; the text is the same"));
        assert_eq!(none.instead(&entry("a.txt", None), Group::Changed), Some("No change in the text"));
        assert_eq!(read(CHANGED).instead(&entry("a.txt", None), Group::Changed), None);
    }
}
