//! Text storage. No screen code here.
//!
//! `Buffer` is the text being edited, with its Undo. To whoever uses it, the text is a list of
//! lines, and a position is a line number and a byte offset inside that line, always on a
//! character boundary. Inside, the text is a tree of small pieces, so that a change costs the
//! same in a file of a million lines as in one of ten: `rope.rs` explains how, with a picture.
//!
//! `Buffer::snapshot` gives the text of this moment to whoever needs it for longer.

use std::ops::Range;

#[cfg(test)]
mod dice;
pub mod find;
mod long_lines;
#[cfg(test)]
mod old_buffer;
#[cfg(test)]
mod random_tests;
mod rope;
mod snapshot;

use long_lines::LongLines;
pub use rope::{Lines, Rope};
pub use snapshot::{Difference, Snapshot};
use snapshot::plain_line_ends;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    /// Byte offset inside the line.
    pub col: usize,
}

impl Pos {
    pub fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

/// A selection runs from where it started (`anchor`) to where the cursor is (`head`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Selection {
    pub fn at(pos: Pos) -> Self {
        Self { anchor: pos, head: pos }
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
    /// The selected range, start first.
    pub fn range(&self) -> Range<Pos> {
        if self.anchor <= self.head { self.anchor..self.head } else { self.head..self.anchor }
    }
}

/// One recorded change: at `at`, `removed` was taken out and `inserted` put in.
/// Edits with the same `group` are undone and redone together.
///
/// The two texts are ropes: they share their leaves with the text they were taken from or put
/// into, so remembering that half a file was deleted does not take half a file of memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub at: Pos,
    pub removed: Rope,
    pub inserted: Rope,
    /// Edits sharing this number form one undo step.
    pub group: u64,
}

impl Edit {
    /// Where the inserted text ends.
    fn inserted_end(&self) -> Pos {
        end_of(self.at, &self.inserted)
    }
    /// Where the removed text ended, before it was removed.
    fn removed_end(&self) -> Pos {
        end_of(self.at, &self.removed)
    }
    /// A single character put in, nothing taken out (typing).
    fn is_typed_char(&self) -> bool {
        self.removed.is_empty() && single_char(&self.inserted).is_some()
    }
    /// A single character taken out, nothing put in (backspace or delete key).
    fn is_deleted_char(&self) -> bool {
        self.inserted.is_empty() && single_char(&self.removed).is_some()
    }
    /// A selection replaced by a single typed character (typing over a selection).
    fn is_char_over_selection(&self) -> bool {
        !self.removed.is_empty() && single_char(&self.inserted).is_some()
    }
}

/// The character that `text` is, when it is exactly one.
fn single_char(text: &Rope) -> Option<char> {
    // (No character is longer than four bytes, so a long text need not be read.)
    let text = (text.len() <= 4).then(|| text.read(0..text.len()))?;
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

/// The position just after `text` if it were inserted at `at`.
fn end_of(at: Pos, text: &Rope) -> Pos {
    match text.totals().line_ends {
        0 => Pos::new(at.line, at.col + text.len()),
        ends => Pos::new(at.line + ends, text.len() - text.line_start(ends)),
    }
}

pub struct Buffer {
    /// The text as it is now, with its version and the kind of line end its file has.
    now: Snapshot,
    /// Lines too long for one piece of the tree, put together because somebody read them.
    long_lines: LongLines,
    /// Length of `undo_list` when the text was last saved, or `None` when that state can no
    /// longer be reached by undo or redo (the user undid past it and then made a new edit).
    saved_len: Option<usize>,
    /// Changes that can be undone, oldest first.
    undo_list: Vec<Edit>,
    /// Changes that were undone and can be redone; the next one to redo is last.
    redo_list: Vec<Edit>,
    /// Number for the next new undo group.
    next_group: u64,
    /// Whether the next edit may join the last undo group.
    group_open: bool,
}

impl From<&Buffer> for Snapshot {
    fn from(buffer: &Buffer) -> Self {
        buffer.snapshot()
    }
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self { now: Snapshot::from(text), long_lines: LongLines::default(), saved_len: Some(0), undo_list: Vec::new(), redo_list: Vec::new(), next_group: 0, group_open: false }
    }

    /// The text as it is now, to be kept: later changes of the buffer do not touch it. This
    /// costs nothing to speak of, and it can be read on another thread.
    pub fn snapshot(&self) -> Snapshot {
        self.now.clone()
    }

    /// Whether the text of a file holds the same lines as this buffer, whatever line ends the
    /// file uses.
    pub fn same_lines(&self, file_text: &str) -> bool {
        Rope::from(&*plain_line_ends(file_text).0) == self.now.text
    }

    /// Saves with the kind of line end that `file_text` uses, from now on. For when another
    /// program changed nothing in the file but its line ends.
    pub fn take_line_ends_from(&mut self, file_text: &str) {
        self.now.crlf = plain_line_ends(file_text).1;
    }

    /// Takes on the text of the file as another program left it. What is different is replaced
    /// in one step, which one Undo takes back; the kind of line end becomes that of the new
    /// text; and the new text counts as saved, since it is what is on disk.
    pub fn take_from_file(&mut self, file_text: &str) {
        let (new, crlf) = plain_line_ends(file_text);
        self.now.crlf = crlf;
        let new = Rope::from(&*new);
        // Only the stretch from the first difference to the last: a formatter that moved one
        // line of a long file leaves the rest as it is, here and in what Undo keeps.
        if let Some((old_part, new_part)) = self.now.text.difference(&new) {
            let (start, end) = (self.now.pos_at(old_part.start), self.now.pos_at(old_part.end));
            self.break_undo_group();
            self.change(start..end, Rope::from(&*new.read(new_part)));
            self.break_undo_group();
        }
        self.mark_saved();
    }

    /// Forgets which state was the saved one: the text counts as changed until it is saved
    /// again, whatever is undone. For when the file on disk is no longer what was saved from
    /// here.
    pub fn forget_saved(&mut self) {
        self.saved_len = None;
    }

    /// The whole text with `\n` between lines. This is a full copy; to read the text or hand it
    /// on, `lines` and `snapshot` do without one.
    pub fn text(&self) -> String {
        self.now.text()
    }

    /// Replaces the text in `range` with `text` (the range may run either way).
    /// Returns the position after the new text.
    ///
    /// This is one undo step: one undo puts the old text back (and returns the end of the
    /// restored text as the cursor), one redo puts the new text in again. With an empty range it
    /// behaves exactly like `insert`, with empty `text` exactly like `delete`.
    /// Typing a single character over a selection starts an undo group that the following typed
    /// characters join, so one undo takes back the whole word and restores the selection's text.
    pub fn replace(&mut self, range: Range<Pos>, text: &str) -> Pos {
        let start = self.clamp(range.start.min(range.end));
        // (A place on a line behind the last one can come to lie before the start.)
        let end = self.clamp(range.start.max(range.end)).max(start);
        let new = Rope::from(text);
        let after = end_of(start, &new);
        self.change(start..end, new);
        after
    }

    /// Makes several replacements, one after the other, as a single undo step. Each range is
    /// about the text as the replacements before it left it. One undo takes back all of them
    /// and puts the cursor where the first one was made.
    pub fn replace_in_turn(&mut self, changes: &[(Range<Pos>, String)]) {
        self.break_undo_group();
        let before = self.undo_list.len();
        for (range, text) in changes {
            self.replace(range.clone(), text);
            self.break_undo_group();
        }
        // (With nothing undone or redone in between, everything from here on is new.)
        if let Some(group) = self.undo_list.get(before).map(|edit| edit.group) {
            self.undo_list[before..].iter_mut().for_each(|edit| edit.group = group);
        }
    }

    /// Remembers the current text as the saved one. Also ends the current undo group, so undo
    /// can always come back to exactly this text.
    pub fn mark_saved(&mut self) {
        self.saved_len = Some(self.undo_list.len());
        self.group_open = false;
    }

    /// Whether the text differs from the saved one. Undoing back to the saved text makes this
    /// false again; redoing forward makes it true. If the saved text was undone and then a new
    /// edit was made, it stays true until the next `mark_saved`.
    pub fn is_modified(&self) -> bool {
        self.saved_len != Some(self.undo_list.len())
    }

    /// The whole text as it should be written to disk: with the line ends the file came with.
    /// This is a full copy; `Snapshot::write_to` writes the same without one.
    pub fn text_for_file(&self) -> String {
        self.now.text_for_file()
    }

    pub fn line_count(&self) -> usize {
        self.now.line_count()
    }

    /// The length of the whole text in bytes, a line end counting as one.
    pub fn len(&self) -> usize {
        self.now.len()
    }

    pub fn is_empty(&self) -> bool {
        self.now.is_empty()
    }

    /// Text of line `i` without its line end. Panics when `i` is out of range.
    ///
    /// Each call walks down the tree: for many lines in a row `lines_from` is quicker. A line
    /// longer than a piece of the tree is put together the first time it is asked for after a
    /// change; for its length alone there is `line_len`.
    pub fn line(&self, i: usize) -> &str {
        assert!(i < self.line_count(), "line {i} of {}", self.line_count());
        let (mut leaf, mut leaf_start, mut at) = self.now.text.leaf_before_line(i);
        if at == leaf.len() {
            // It starts with the next leaf (or is the empty line at the end of the text).
            let start = leaf_start + at;
            (leaf, leaf_start) = self.now.text.leaf_at(start);
            at = start - leaf_start;
        }
        let rest = &leaf[at..];
        match rest.find('\n') {
            Some(end) => &rest[..end],
            // The last line of all ends with the text.
            None if leaf_start + leaf.len() == self.len() => rest,
            None => self.long_lines.get(i, || self.now.text.read(self.now.line_bytes(i)).into_owned()),
        }
    }

    /// The length of line `i` in bytes, without its line end.
    pub fn line_len(&self, i: usize) -> usize {
        self.now.line_len(i)
    }

    /// The lines from line `first` on, without their line ends.
    pub fn lines_from(&self, first: usize) -> Lines<'_> {
        self.now.lines_from(first)
    }

    /// Goes up by one on every change.
    pub fn version(&self) -> u64 {
        self.now.version
    }

    /// The nearest valid position to `pos`.
    pub fn clamp(&self, pos: Pos) -> Pos {
        self.now.clamp(pos)
    }

    /// How many UTF-16 units the whole text before `pos` is, a line end counting as one. (This
    /// is how macOS counts places in a text.)
    pub fn utf16_before(&self, pos: Pos) -> usize {
        self.now.utf16_before(pos)
    }

    /// The position with so many UTF-16 units before it: the way back of `utf16_before`.
    pub fn pos_at_utf16(&self, units: usize) -> Pos {
        self.now.pos_at_utf16(units)
    }

    /// Inserts `text` (may contain line ends) at `at`. Returns the position after it.
    pub fn insert(&mut self, at: Pos, text: &str) -> Pos {
        self.replace(at..at, text)
    }

    /// Removes the text in `range` and returns it.
    pub fn delete(&mut self, range: Range<Pos>) -> String {
        let (start, end) = (self.clamp(range.start), self.clamp(range.end));
        if start >= end {
            return String::new();
        }
        self.change(start..end, Rope::default()).to_string()
    }

    /// The text in `range`.
    pub fn slice(&self, range: Range<Pos>) -> String {
        self.now.slice(range)
    }

    /// Takes back the last change. Returns where the cursor should go,
    /// or `None` when there is nothing to undo.
    ///
    /// The cursor goes to the end of the text that was put back (for a replace: the end of the
    /// restored old text; for a run of Delete-key presses: the end of all the restored characters).
    pub fn undo(&mut self) -> Option<Pos> {
        let group = self.undo_list.last()?.group;
        let mut cursor = None;
        let mut count = 0;
        while let Some(edit) = self.undo_list.pop_if(|edit| edit.group == group) {
            self.swap(edit.at..edit.inserted_end(), &edit.removed);
            cursor = Some(edit.removed_end());
            self.redo_list.push(edit);
            count += 1;
        }
        // A run of forward deletes all share one `at`; the restored text is all of them together.
        let undone = &self.redo_list[self.redo_list.len() - count..];
        if count > 1 && undone.iter().all(|e| e.inserted.is_empty() && e.at == undone[0].at) {
            cursor = Some(undone.iter().rev().fold(undone[0].at, |end, edit| end_of(end, &edit.removed)));
        }
        self.group_open = false;
        cursor
    }

    /// Redoes the change last undone. Returns where the cursor should go,
    /// or `None` when there is nothing to redo.
    pub fn redo(&mut self) -> Option<Pos> {
        let group = self.redo_list.last()?.group;
        let mut cursor = None;
        while let Some(edit) = self.redo_list.pop_if(|edit| edit.group == group) {
            self.swap(edit.at..edit.removed_end(), &edit.inserted);
            cursor = Some(edit.inserted_end());
            self.undo_list.push(edit);
        }
        self.group_open = false;
        cursor
    }

    /// Ends the current undo group, so the next edit starts a new one.
    /// The editor calls this when the cursor moves by anything other than typing.
    pub fn break_undo_group(&mut self) {
        self.group_open = false;
    }

    /// Number of undo steps available.
    pub fn history_len(&self) -> usize {
        self.undo_list.chunk_by(|one, next| one.group == next.group).count()
    }

    /// Every change that can be undone, oldest first.
    pub fn history(&self) -> &[Edit] {
        &self.undo_list
    }

    /// Makes one change and remembers it for Undo. Returns what was taken out. Taking nothing
    /// out and putting nothing in is no change. The two ends of the range are valid positions.
    fn change(&mut self, range: Range<Pos>, inserted: Rope) -> Rope {
        if range.is_empty() && inserted.is_empty() {
            return Rope::default();
        }
        let removed = self.swap(range.clone(), &inserted);
        self.record(Edit { at: range.start, removed: removed.clone(), inserted, group: 0 });
        removed
    }

    /// Puts `with` in the place of the text in `range`, without touching the history. Returns
    /// what was there. Every change of the text goes through here.
    fn swap(&mut self, range: Range<Pos>, with: &Rope) -> Rope {
        let bytes = self.now.byte_at(range.start)..self.now.byte_at(range.end);
        let (text, removed) = self.now.text.replace(bytes, with);
        self.now.text = text;
        self.now.version += 1;
        self.long_lines.clear();
        removed
    }

    /// Adds a new edit to the history, joining the last group when it continues it,
    /// and forgets anything that could have been redone.
    fn record(&mut self, mut edit: Edit) {
        self.redo_list.clear();
        // The saved text was undone and is now gone for good.
        if self.saved_len.is_some_and(|n| n > self.undo_list.len()) {
            self.saved_len = None;
        }
        let joins = match self.undo_list.last() {
            Some(last) if self.group_open => {
                // Typing, also right after typing over a selection.
                ((last.is_typed_char() || last.is_char_over_selection())
                    && edit.is_typed_char()
                    && edit.at == last.inserted_end())
                    // Backspace: each deleted character ends where the last one started.
                    || (last.is_deleted_char() && edit.is_deleted_char() && edit.removed_end() == last.at)
                    // Delete key: each deleted character starts where the last one did.
                    || (last.is_deleted_char() && edit.is_deleted_char() && edit.at == last.at)
            }
            _ => false,
        };
        if joins {
            edit.group = self.undo_list.last().unwrap().group;
        } else {
            edit.group = self.next_group;
            self.next_group += 1;
        }
        // A single character keeps the group open, typed (also over a selection) or deleted.
        // Whitespace closes the group it ends, so one undo takes back about a word. (Typing
        // over a selection only looks at what was typed, not at what it replaced.)
        let character = single_char(&edit.inserted).or_else(|| single_char(&edit.removed).filter(|_| edit.inserted.is_empty()));
        self.group_open = character.is_some_and(|character| !character.is_whitespace());
        self.undo_list.push(edit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacements_made_in_turn_are_one_undo_step() {
        let mut buffer = Buffer::new("one\ntwo");
        buffer.insert(Pos::new(0, 3), "!");
        buffer.replace_in_turn(&[(Pos::new(0, 0)..Pos::new(0, 3), "1".into()), (Pos::new(1, 0)..Pos::new(1, 3), "2".into()), (Pos::new(1, 1)..Pos::new(1, 1), "?".into())]);
        assert_eq!(buffer.text(), "1!\n2?");
        // The cursor goes to the first one.
        assert_eq!(buffer.undo(), Some(Pos::new(0, 3)));
        assert_eq!(buffer.text(), "one!\ntwo");
        buffer.redo();
        assert_eq!(buffer.text(), "1!\n2?");
        // What was done before, and what is typed after, are steps of their own.
        buffer.insert(Pos::new(0, 0), "a");
        buffer.undo();
        assert_eq!(buffer.text(), "1!\n2?");
        buffer.undo();
        buffer.undo();
        assert_eq!(buffer.text(), "one\ntwo");
        // Nothing to do is no step.
        let steps = buffer.history_len();
        buffer.replace_in_turn(&[]);
        assert_eq!(buffer.history_len(), steps);
    }

    #[test]
    fn the_file_keeps_the_line_end_most_lines_have() {
        // One Windows line in a Unix file: saved as Unix, the other lines untouched.
        assert_eq!(Buffer::new("a\nb\r\nc\nd\n").text_for_file(), "a\nb\nc\nd\n");
        // Mostly Windows: saved as Windows.
        assert_eq!(Buffer::new("a\r\nb\r\nc\nd").text_for_file(), "a\r\nb\r\nc\r\nd");
        // A CR that is not part of a line end is text and stays where it is.
        let b = Buffer::new("a\rb\nc");
        assert_eq!((b.line(0), b.text_for_file().as_str()), ("a\rb", "a\rb\nc"));
        assert_eq!(Buffer::new("a\nb\r").text_for_file(), "a\nb\r");
    }

    #[test]
    fn windows_line_ends_survive_a_save() {
        let mut b = Buffer::new("a\r\nb\r\n");
        assert_eq!(b.text(), "a\nb\n");
        b.insert(Pos::new(0, 1), "X");
        assert_eq!(b.text_for_file(), "aX\r\nb\r\n");
        assert_eq!(Buffer::new("a\nb").text_for_file(), "a\nb");
    }

    #[test]
    fn insert_and_delete_across_lines() {
        let mut b = Buffer::new("ab\ncd");
        let end = b.insert(Pos::new(0, 1), "X\nY");
        assert_eq!(b.text(), "aX\nYb\ncd");
        assert_eq!(end, Pos::new(1, 1));
        assert_eq!(b.delete(Pos::new(0, 1)..Pos::new(1, 1)), "X\nY");
        assert_eq!(b.text(), "ab\ncd");
    }

    /// Types `s` one character at a time, like a person at the keyboard.
    fn type_text(b: &mut Buffer, mut at: Pos, s: &str) -> Pos {
        for c in s.chars() {
            at = b.insert(at, &c.to_string());
        }
        at
    }

    #[test]
    fn undo_and_redo_multi_line_insert() {
        let mut b = Buffer::new("ab\ncd");
        b.insert(Pos::new(0, 1), "X\nY\nZ");
        assert_eq!(b.text(), "aX\nY\nZb\ncd");
        assert_eq!(b.undo(), Some(Pos::new(0, 1)));
        assert_eq!(b.text(), "ab\ncd");
        assert_eq!(b.redo(), Some(Pos::new(2, 1)));
        assert_eq!(b.text(), "aX\nY\nZb\ncd");
        assert_eq!(b.redo(), None);
    }

    #[test]
    fn undo_and_redo_multi_line_delete() {
        let mut b = Buffer::new("one\ntwo\nthree");
        assert_eq!(b.delete(Pos::new(0, 1)..Pos::new(2, 2)), "ne\ntwo\nth");
        assert_eq!(b.text(), "oree");
        assert_eq!(b.undo(), Some(Pos::new(2, 2)));
        assert_eq!(b.text(), "one\ntwo\nthree");
        assert_eq!(b.redo(), Some(Pos::new(0, 1)));
        assert_eq!(b.text(), "oree");
    }

    #[test]
    fn nothing_to_undo_or_redo() {
        let mut b = Buffer::new("x");
        assert_eq!(b.undo(), None);
        assert_eq!(b.redo(), None);
        assert_eq!(b.history_len(), 0);
        assert_eq!(b.version(), 0);
    }

    #[test]
    fn typing_a_word_is_one_undo() {
        let mut b = Buffer::new("");
        type_text(&mut b, Pos::new(0, 0), "hello");
        assert_eq!(b.history_len(), 1);
        assert_eq!(b.undo(), Some(Pos::new(0, 0)));
        assert_eq!(b.text(), "");
        assert_eq!(b.redo(), Some(Pos::new(0, 5)));
        assert_eq!(b.text(), "hello");
    }

    #[test]
    fn whitespace_ends_a_group() {
        let mut b = Buffer::new("");
        type_text(&mut b, Pos::new(0, 0), "hello world");
        assert_eq!(b.history_len(), 2);
        b.undo();
        assert_eq!(b.text(), "hello ");
        b.undo();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn newline_ends_a_group() {
        let mut b = Buffer::new("");
        type_text(&mut b, Pos::new(0, 0), "ab\ncd");
        assert_eq!(b.history_len(), 2);
        assert_eq!(b.undo(), Some(Pos::new(1, 0)));
        assert_eq!(b.text(), "ab\n");
    }

    #[test]
    fn jump_or_kind_change_ends_a_group() {
        let mut b = Buffer::new("");
        type_text(&mut b, Pos::new(0, 0), "ab");
        type_text(&mut b, Pos::new(0, 0), "x"); // jumped back to the start
        assert_eq!(b.text(), "xab");
        assert_eq!(b.history_len(), 2);
        b.delete(Pos::new(0, 2)..Pos::new(0, 3)); // a delete after typing
        assert_eq!(b.history_len(), 3);
        b.undo();
        assert_eq!(b.text(), "xab");
        b.undo();
        assert_eq!(b.text(), "ab");
    }

    #[test]
    fn text_from_the_file_replaces_everything_in_one_undoable_step() {
        let mut b = Buffer::new("x=1\ny=2\n");
        type_text(&mut b, Pos::new(0, 3), "0");
        b.mark_saved();
        b.take_from_file("x = 10\ny = 2\n");
        assert_eq!(b.text(), "x = 10\ny = 2\n");
        // It is what is on disk, so nothing is unsaved.
        assert!(!b.is_modified());
        // One Undo brings back the text from before, and that is then unsaved.
        b.undo();
        assert_eq!(b.text(), "x=10\ny=2\n");
        assert!(b.is_modified());
        // The same text again changes nothing and adds no step to undo.
        b.redo();
        let steps = b.history_len();
        b.take_from_file("x = 10\ny = 2\n");
        assert_eq!(b.history_len(), steps);
    }

    #[test]
    fn the_kind_of_line_end_follows_the_file() {
        let mut b = Buffer::new("a\r\nb\r\n");
        assert_eq!(b.text_for_file(), "a\r\nb\r\n");
        // A formatter rewrote the file with Unix line ends and changed nothing else.
        assert!(b.same_lines("a\nb\n"));
        b.take_line_ends_from("a\nb\n");
        assert_eq!(b.text_for_file(), "a\nb\n");
        assert!(!b.is_modified());
        // New text takes its line ends along.
        b.take_from_file("a\r\nb\r\nc\r\n");
        assert_eq!(b.text_for_file(), "a\r\nb\r\nc\r\n");
        assert!(!b.same_lines("a\nb\n"));
    }

    #[test]
    fn a_forgotten_saved_state_cannot_be_undone_back_to() {
        let mut b = Buffer::new("saved");
        type_text(&mut b, Pos::new(0, 5), "!");
        // The file on disk changed meanwhile: "saved" is no longer what is there.
        b.forget_saved();
        b.undo();
        assert_eq!(b.text(), "saved");
        assert!(b.is_modified());
        b.mark_saved();
        assert!(!b.is_modified());
    }

    #[test]
    fn break_undo_group_forces_a_boundary() {
        let mut b = Buffer::new("");
        let at = type_text(&mut b, Pos::new(0, 0), "ab");
        b.break_undo_group();
        type_text(&mut b, at, "cd");
        assert_eq!(b.history_len(), 2);
        b.undo();
        assert_eq!(b.text(), "ab");
    }

    #[test]
    fn backspaces_group_together() {
        let mut b = Buffer::new("hello");
        for col in (2..5).rev() {
            b.delete(Pos::new(0, col)..Pos::new(0, col + 1));
        }
        assert_eq!(b.text(), "he");
        assert_eq!(b.history_len(), 1);
        assert_eq!(b.undo(), Some(Pos::new(0, 5)));
        assert_eq!(b.text(), "hello");
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut b = Buffer::new("");
        type_text(&mut b, Pos::new(0, 0), "abc");
        b.undo();
        b.insert(Pos::new(0, 0), "z");
        assert_eq!(b.redo(), None);
        assert_eq!(b.text(), "z");
    }

    #[test]
    fn version_rises_on_undo_and_redo() {
        let mut b = Buffer::new("");
        b.insert(Pos::new(0, 0), "a");
        let v1 = b.version();
        b.undo();
        let v2 = b.version();
        assert!(v2 > v1);
        b.redo();
        assert!(b.version() > v2);
    }

    #[test]
    fn non_ascii_typing_and_undo() {
        let mut b = Buffer::new("");
        let end = type_text(&mut b, Pos::new(0, 0), "héllo नमस्ते");
        assert_eq!(end, Pos::new(0, "héllo नमस्ते".len()));
        assert_eq!(b.history_len(), 2);
        b.undo();
        assert_eq!(b.text(), "héllo ");
        b.undo();
        assert_eq!(b.text(), "");
        b.redo();
        b.redo();
        assert_eq!(b.text(), "héllo नमस्ते");
    }

    #[test]
    fn non_ascii_never_split() {
        let mut b = Buffer::new("héllo\nनमस्ते");
        // Column 2 is inside "é"; it clamps back to 1.
        assert_eq!(b.clamp(Pos::new(0, 2)), Pos::new(0, 1));
        // Column 4 is inside "म" (each Devanagari char is 3 bytes); clamps to 3.
        assert_eq!(b.clamp(Pos::new(1, 4)), Pos::new(1, 3));
        assert_eq!(b.slice(Pos::new(0, 2)..Pos::new(1, 4)), "éllo\nन");
        assert_eq!(b.delete(Pos::new(0, 2)..Pos::new(1, 4)), "éllo\nन");
        assert_eq!(b.text(), "hमस्ते");
        b.undo();
        assert_eq!(b.text(), "héllo\nनमस्ते");
    }

    #[test]
    fn clamp_behaviour() {
        let b = Buffer::new("ab\ncdef");
        assert_eq!(b.clamp(Pos::new(0, 9)), Pos::new(0, 2));
        assert_eq!(b.clamp(Pos::new(9, 1)), Pos::new(1, 1));
        assert_eq!(b.clamp(Pos::new(9, 9)), Pos::new(1, 4));
        assert_eq!(b.clamp(Pos::new(1, 3)), Pos::new(1, 3));
    }

    #[test]
    fn history_is_readable() {
        let mut b = Buffer::new("");
        b.insert(Pos::new(0, 0), "hi");
        b.delete(Pos::new(0, 0)..Pos::new(0, 1));
        let h = b.history();
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].inserted, "hi");
        assert_eq!(h[1].removed, "h");
        assert_eq!(h[1].at, Pos::new(0, 0));
    }

    #[test]
    fn replace_round_trips_multi_line_and_non_ascii() {
        let mut b = Buffer::new("héllo\nनमस्ते\nend");
        let end = b.replace(Pos::new(0, 1)..Pos::new(1, 6), "ü\nza\n→");
        assert_eq!(b.text(), "hü\nza\n→स्ते\nend");
        assert_eq!(end, Pos::new(2, "→".len()));
        assert_eq!(b.history_len(), 1);
        assert_eq!(b.undo(), Some(Pos::new(1, 6)));
        assert_eq!(b.text(), "héllo\nनमस्ते\nend");
        assert_eq!(b.redo(), Some(end));
        assert_eq!(b.text(), "hü\nza\n→स्ते\nend");
        assert_eq!(b.undo(), Some(Pos::new(1, 6)));
        assert_eq!(b.text(), "héllo\nनमस्ते\nend");
    }

    #[test]
    fn replace_is_one_undo() {
        let mut b = Buffer::new("one two three");
        b.replace(Pos::new(0, 4)..Pos::new(0, 7), "2");
        assert_eq!(b.text(), "one 2 three");
        assert_eq!(b.history_len(), 1);
        assert_eq!(b.history()[0].removed, "two");
        assert_eq!(b.history()[0].inserted, "2");
        assert_eq!(b.undo(), Some(Pos::new(0, 7)));
        assert_eq!(b.text(), "one two three");
        assert_eq!(b.undo(), None);
    }

    #[test]
    fn replace_accepts_a_backwards_range_and_empty_parts() {
        let mut b = Buffer::new("abcd");
        assert_eq!(b.replace(Pos::new(0, 3)..Pos::new(0, 1), "X"), Pos::new(0, 2));
        assert_eq!(b.text(), "aXd");
        assert_eq!(b.replace(Pos::new(0, 1)..Pos::new(0, 2), ""), Pos::new(0, 1));
        assert_eq!(b.text(), "ad");
        assert_eq!(b.replace(Pos::new(0, 1)..Pos::new(0, 1), "bc"), Pos::new(0, 3));
        assert_eq!(b.text(), "abcd");
        let v = b.version();
        b.replace(Pos::new(0, 1)..Pos::new(0, 1), "");
        assert_eq!(b.version(), v);
        assert_eq!(b.history_len(), 3);
    }

    #[test]
    fn typing_over_a_selection_then_on_is_one_undo() {
        let mut b = Buffer::new("say hello there");
        let at = b.replace(Pos::new(0, 4)..Pos::new(0, 9), "w");
        type_text(&mut b, at, "orld");
        assert_eq!(b.text(), "say world there");
        assert_eq!(b.history_len(), 1);
        assert_eq!(b.undo(), Some(Pos::new(0, 9)));
        assert_eq!(b.text(), "say hello there");
    }

    #[test]
    fn version_rises_on_replace_and_its_undo() {
        let mut b = Buffer::new("abc");
        let v0 = b.version();
        b.replace(Pos::new(0, 0)..Pos::new(0, 1), "z");
        let v1 = b.version();
        assert!(v1 > v0);
        b.undo();
        let v2 = b.version();
        assert!(v2 > v1);
        b.redo();
        assert!(b.version() > v2);
    }

    #[test]
    fn modified_follows_the_history() {
        let mut b = Buffer::new("a");
        assert!(!b.is_modified());
        type_text(&mut b, Pos::new(0, 1), "bc");
        assert!(b.is_modified());
        b.mark_saved();
        assert!(!b.is_modified());
        type_text(&mut b, Pos::new(0, 3), "d"); // must not join the group from before the save
        assert!(b.is_modified());
        b.undo();
        assert_eq!(b.text(), "abc");
        assert!(!b.is_modified());
        b.undo();
        assert_eq!(b.text(), "a");
        assert!(b.is_modified());
        b.redo();
        assert!(!b.is_modified());
        b.redo();
        assert!(b.is_modified());
        b.undo();
        assert!(!b.is_modified());
    }

    #[test]
    fn undo_past_save_then_edit_stays_modified() {
        let mut b = Buffer::new("");
        b.insert(Pos::new(0, 0), "saved");
        b.mark_saved();
        b.undo();
        assert!(b.is_modified());
        b.insert(Pos::new(0, 0), "other");
        assert!(b.is_modified());
        b.undo();
        assert_eq!(b.text(), "");
        assert!(b.is_modified());
        b.insert(Pos::new(0, 0), "x"); // back to the saved history length, but not the saved text
        assert!(b.is_modified());
        b.mark_saved();
        assert!(!b.is_modified());
    }

    #[test]
    fn forward_deletes_group_together() {
        let mut b = Buffer::new("hello world");
        for _ in 0..3 {
            b.delete(Pos::new(0, 2)..Pos::new(0, 3));
        }
        assert_eq!(b.text(), "he world");
        assert_eq!(b.history_len(), 1);
        assert_eq!(b.undo(), Some(Pos::new(0, 5)));
        assert_eq!(b.text(), "hello world");
        assert_eq!(b.redo(), Some(Pos::new(0, 2)));
        assert_eq!(b.text(), "he world");
    }

    #[test]
    fn forward_deletes_stop_at_whitespace_and_handle_non_ascii() {
        let mut b = Buffer::new("éé ab");
        let e = "é".len();
        b.delete(Pos::new(0, 0)..Pos::new(0, e));
        b.delete(Pos::new(0, 0)..Pos::new(0, e));
        b.delete(Pos::new(0, 0)..Pos::new(0, 1)); // the space joins, then closes the group
        b.delete(Pos::new(0, 0)..Pos::new(0, 1));
        assert_eq!(b.text(), "b");
        assert_eq!(b.history_len(), 2);
        b.undo();
        assert_eq!(b.text(), "ab");
        assert_eq!(b.undo(), Some(Pos::new(0, 2 * e + 1)));
        assert_eq!(b.text(), "éé ab");
    }
}
