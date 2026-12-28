//! The text as it is at one moment.
//!
//! The buffer changes with every key; a `Snapshot` of it never does. Making one costs nothing
//! to speak of, however long the text is, because it is a second pointer to the same tree (see
//! `rope.rs`). It can be kept, sent to another thread, and compared with a later one.

use crate::Pos;
use crate::rope::{Lines, Rope};
use std::borrow::Cow;
use std::io::{self, Write};
use std::ops::Range;

/// An unchanging view of a text. `Snapshot::from("...")` makes one of any text, and
/// `Buffer::snapshot` one of the text being edited.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// The text with `\n` between lines.
    pub(crate) text: Rope,
    /// The file has Windows line ends (CR LF) and is saved with them.
    pub(crate) crlf: bool,
    /// The buffer's version at that moment.
    pub(crate) version: u64,
}

/// Where a later text differs from an earlier one: one stretch that holds all the changes made
/// in between. Above and below it the two are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Difference {
    /// Where the stretch starts, in both texts.
    pub start: Pos,
    /// Where it ends in the earlier text.
    pub old_end: Pos,
    /// Where it ends in the later text.
    pub new_end: Pos,
}

impl From<&str> for Snapshot {
    /// The text of a file, with whatever line ends it has.
    fn from(file_text: &str) -> Self {
        let (text, crlf) = plain_line_ends(file_text);
        Self { text: Rope::from(&*text), crlf, version: 0 }
    }
}

impl Snapshot {
    /// The buffer's version at that moment.
    pub fn version(&self) -> u64 {
        self.version
    }

    // ---- reading ----

    /// How many lines there are: at least one.
    pub fn line_count(&self) -> usize {
        self.text.totals().line_ends + 1
    }

    /// The length of the text in bytes, a line end counting as one.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// All lines from the top, without their line ends. The quick way to read many lines:
    /// asking for them one by one walks down the tree for each.
    pub fn lines(&self) -> Lines<'_> {
        self.lines_from(0)
    }

    /// The lines from line `first` on.
    pub fn lines_from(&self, first: usize) -> Lines<'_> {
        self.text.lines_from(first)
    }

    /// The text piece by piece, `\n` between lines, without copying anything. A piece may start
    /// and end anywhere between two letters.
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.text.chunks(0..self.len())
    }

    /// The whole text as one string, with `\n` between lines. This is a full copy.
    pub fn text(&self) -> String {
        self.text.to_string()
    }

    /// The text in `range`; nothing when it runs backwards.
    pub fn slice(&self, range: Range<Pos>) -> String {
        let range = self.byte_at(range.start)..self.byte_at(range.end);
        if range.is_empty() { String::new() } else { self.text.read(range).into_owned() }
    }

    /// Writes the text the way it belongs in its file, with the line ends the file came with.
    /// Piece by piece: the whole text is never put together.
    pub fn write_to(&self, out: &mut impl Write) -> io::Result<()> {
        self.chunks().try_for_each(|chunk| out.write_all(self.for_file(chunk).as_bytes()))
    }

    /// The whole text as `write_to` writes it. This is a full copy.
    pub fn text_for_file(&self) -> String {
        self.chunks().map(|chunk| self.for_file(chunk)).collect()
    }

    /// A piece of the text with the file's line ends.
    fn for_file<'a>(&self, chunk: &'a str) -> Cow<'a, str> {
        if self.crlf { Cow::Owned(chunk.replace('\n', "\r\n")) } else { Cow::Borrowed(chunk) }
    }

    /// Whether a carriage return stands somewhere in a line. (Those of Windows line ends do
    /// not count: they are not part of the text here.) Other programs may take such a sign for
    /// a line end, and then count lines differently.
    pub fn has_stray_returns(&self) -> bool {
        self.text.totals().returns > 0
    }

    // ---- places ----

    /// The length of a line in bytes, without its line end. Found without reading the line.
    pub fn line_len(&self, line: usize) -> usize {
        self.line_bytes(line).len()
    }

    /// The nearest valid position to `pos`.
    pub fn clamp(&self, pos: Pos) -> Pos {
        let line = pos.line.min(self.line_count() - 1);
        let bytes = self.line_bytes(line);
        let at = bytes.start + pos.col.min(bytes.len());
        Pos { line, col: self.text.letter_start(at) - bytes.start }
    }

    /// Which bytes of the text a line is, without its line end.
    pub(crate) fn line_bytes(&self, line: usize) -> Range<usize> {
        let start = self.text.line_start(line);
        let is_last = line + 1 >= self.line_count();
        start..if is_last { self.len() } else { self.text.line_start(line + 1) - 1 }
    }

    /// How many bytes are before the position nearest to `pos`.
    pub(crate) fn byte_at(&self, pos: Pos) -> usize {
        let pos = self.clamp(pos);
        self.text.line_start(pos.line) + pos.col
    }

    /// The position with so many bytes before it.
    pub(crate) fn pos_at(&self, byte: usize) -> Pos {
        let line = self.text.totals_before(byte).line_ends;
        Pos { line, col: byte - self.text.line_start(line) }
    }

    /// How many UTF-16 units the whole text before `pos` is, a line end counting as one.
    pub fn utf16_before(&self, pos: Pos) -> usize {
        self.text.totals_before(self.byte_at(pos)).utf16
    }

    /// The position with so many UTF-16 units before it: the way back of `utf16_before`.
    pub fn pos_at_utf16(&self, units: usize) -> Pos {
        self.pos_at(self.text.byte_at_utf16(units))
    }

    /// The column of `pos` in UTF-16 units, the way language helpers count.
    pub fn utf16_col(&self, pos: Pos) -> usize {
        self.utf16_before(pos) - self.utf16_before(Pos::new(pos.line, 0))
    }

    // ---- comparing ----

    /// Where this text differs from an earlier one; None when it is the same. Between two
    /// snapshots of one buffer this costs about as much as the changes made in between; of
    /// two texts that have nothing to do with each other, everything has to be read.
    pub fn difference_from(&self, earlier: &Snapshot) -> Option<Difference> {
        let (old, new) = earlier.text.difference(&self.text)?;
        Some(Difference { start: self.pos_at(new.start), old_end: earlier.pos_at(old.end), new_end: self.pos_at(new.end) })
    }
}

/// The text of a file with plain line ends (LF), and whether the file uses Windows ones (CR LF).
///
/// A line end is LF or CR LF. Only the one CR that belongs to a line end is taken off; any
/// other CR stays in the line as it is. The file counts as using the line end most of its lines
/// have, so one stray Windows line in a Unix file (or the other way round) does not rewrite
/// every line.
pub(crate) fn plain_line_ends(file_text: &str) -> (Cow<'_, str>, bool) {
    // Most files have no CR at all, and are taken as they are.
    if !file_text.contains('\r') {
        return (Cow::Borrowed(file_text), false);
    }
    let line_ends = file_text.matches('\n').count();
    let crlf_ends = file_text.matches("\r\n").count();
    (Cow::Owned(file_text.replace("\r\n", "\n")), crlf_ends * 2 > line_ends)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Buffer;

    #[test]
    fn a_snapshot_is_read_on_another_thread_while_the_typing_goes_on() {
        let mut buffer = Buffer::new(&"line\r\n".repeat(20_000));
        let snapshot = buffer.snapshot();
        let reader = std::thread::spawn(move || (snapshot.line_count(), snapshot.lines().filter(|line| line == "line").count(), snapshot.text_for_file()));
        for line in 0..2_000 {
            buffer.insert(Pos::new(line, 0), "x");
        }
        assert_eq!(reader.join().unwrap(), (20_001, 20_000, "line\r\n".repeat(20_000)));
        assert_eq!(buffer.line(1_999), "xline");
    }
}
