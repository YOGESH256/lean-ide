//! Text storage. No screen code here.
//!
//! The text is a list of lines. A position is a line number and a byte offset inside that line,
//! always on a character boundary.

use std::ops::Range;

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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub at: Pos,
    pub removed: String,
    pub inserted: String,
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
        self.removed.is_empty() && self.inserted.chars().count() == 1
    }
    /// A single character taken out, nothing put in (backspace or delete key).
    fn is_deleted_char(&self) -> bool {
        self.inserted.is_empty() && self.removed.chars().count() == 1
    }
}

/// The position just after `text` if it were inserted at `at`.
fn end_of(at: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        None => Pos::new(at.line, at.col + text.len()),
        Some(i) => Pos::new(at.line + text.matches('\n').count(), text.len() - i - 1),
    }
}

pub struct Buffer {
    lines: Vec<String>,
    /// The file used Windows line ends (CR LF) when it was opened; it is saved the same way.
    crlf: bool,
    version: u64,
    /// Changes that can be undone, oldest first.
    undo_list: Vec<Edit>,
    /// Changes that were undone and can be redone; the next one to redo is last.
    redo_list: Vec<Edit>,
    /// Number for the next new undo group.
    next_group: u64,
    /// Whether the next edit may join the last undo group.
    group_open: bool,
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        let mut lines: Vec<String> = text.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        Self { lines, crlf: text.contains("\r\n"), version: 0, undo_list: Vec::new(), redo_list: Vec::new(), next_group: 0, group_open: false }
    }

    /// The whole text with `\n` between lines. This is what the editor works with.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// The whole text as it should be written to disk: with the line ends the file came with.
    pub fn text_for_file(&self) -> String {
        self.lines.join(if self.crlf { "\r\n" } else { "\n" })
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Text of line `i` without its line end. Panics when `i` is out of range.
    pub fn line(&self, i: usize) -> &str {
        &self.lines[i]
    }

    /// Goes up by one on every change.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The nearest valid position to `pos`.
    pub fn clamp(&self, pos: Pos) -> Pos {
        let line = pos.line.min(self.lines.len() - 1);
        let text = &self.lines[line];
        let mut col = pos.col.min(text.len());
        while !text.is_char_boundary(col) {
            col -= 1;
        }
        Pos { line, col }
    }

    /// Inserts `text` (may contain line ends) at `at`. Returns the position after it.
    pub fn insert(&mut self, at: Pos, text: &str) -> Pos {
        let at = self.clamp(at);
        let end = self.raw_insert(at, text);
        if !text.is_empty() {
            self.record(Edit { at, removed: String::new(), inserted: text.to_string(), group: 0 });
        }
        end
    }

    /// Removes the text in `range` and returns it.
    pub fn delete(&mut self, range: Range<Pos>) -> String {
        let start = self.clamp(range.start);
        let removed = self.raw_delete(range);
        if !removed.is_empty() {
            self.record(Edit { at: start, removed: removed.clone(), inserted: String::new(), group: 0 });
        }
        removed
    }

    /// The text in `range`.
    pub fn slice(&self, range: Range<Pos>) -> String {
        let (start, end) = (self.clamp(range.start), self.clamp(range.end));
        if start >= end {
            return String::new();
        }
        if start.line == end.line {
            return self.lines[start.line][start.col..end.col].to_string();
        }
        let mut out = self.lines[start.line][start.col..].to_string();
        for line in &self.lines[start.line + 1..end.line] {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        out.push_str(&self.lines[end.line][..end.col]);
        out
    }

    /// Takes back the last change. Returns where the cursor should go,
    /// or `None` when there is nothing to undo.
    pub fn undo(&mut self) -> Option<Pos> {
        let group = self.undo_list.last()?.group;
        let mut cursor = None;
        while self.undo_list.last().is_some_and(|e| e.group == group) {
            let edit = self.undo_list.pop().unwrap();
            self.raw_delete(edit.at..edit.inserted_end());
            self.raw_insert(edit.at, &edit.removed);
            cursor = Some(edit.removed_end());
            self.redo_list.push(edit);
        }
        self.group_open = false;
        cursor
    }

    /// Redoes the change last undone. Returns where the cursor should go,
    /// or `None` when there is nothing to redo.
    pub fn redo(&mut self) -> Option<Pos> {
        let group = self.redo_list.last()?.group;
        let mut cursor = None;
        while self.redo_list.last().is_some_and(|e| e.group == group) {
            let edit = self.redo_list.pop().unwrap();
            self.raw_delete(edit.at..edit.removed_end());
            self.raw_insert(edit.at, &edit.inserted);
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
        let mut steps = 0;
        let mut last_group = None;
        for edit in &self.undo_list {
            if last_group != Some(edit.group) {
                steps += 1;
                last_group = Some(edit.group);
            }
        }
        steps
    }

    /// Every change that can be undone, oldest first.
    pub fn history(&self) -> &[Edit] {
        &self.undo_list
    }

    /// Adds a new edit to the history, joining the last group when it continues it,
    /// and forgets anything that could have been redone.
    fn record(&mut self, mut edit: Edit) {
        self.redo_list.clear();
        let joins = match self.undo_list.last() {
            Some(last) if self.group_open => {
                (last.is_typed_char() && edit.is_typed_char() && edit.at == last.inserted_end())
                    || (last.is_deleted_char() && edit.is_deleted_char() && edit.removed_end() == last.at)
            }
            _ => false,
        };
        if joins {
            edit.group = self.undo_list.last().unwrap().group;
        } else {
            edit.group = self.next_group;
            self.next_group += 1;
        }
        // Whitespace closes the group it ends, so one undo takes back about a word.
        let ends_word = edit.inserted.chars().chain(edit.removed.chars()).any(char::is_whitespace);
        self.group_open = !ends_word && (edit.is_typed_char() || edit.is_deleted_char());
        self.undo_list.push(edit);
    }

    /// Inserts without touching the history.
    fn raw_insert(&mut self, at: Pos, text: &str) -> Pos {
        let at = self.clamp(at);
        let tail = self.lines[at.line].split_off(at.col);
        let mut parts = text.split('\n');
        self.lines[at.line].push_str(parts.next().unwrap_or(""));
        let mut line = at.line;
        for part in parts {
            line += 1;
            self.lines.insert(line, part.to_string());
        }
        let end = Pos { line, col: self.lines[line].len() };
        self.lines[line].push_str(&tail);
        self.version += 1;
        end
    }

    /// Deletes without touching the history.
    fn raw_delete(&mut self, range: Range<Pos>) -> String {
        let (start, end) = (self.clamp(range.start), self.clamp(range.end));
        if start >= end {
            return String::new();
        }
        let removed = self.slice(start..end);
        let tail = self.lines[end.line].split_off(end.col);
        self.lines.drain(start.line + 1..=end.line);
        self.lines[start.line].truncate(start.col);
        self.lines[start.line].push_str(&tail);
        self.version += 1;
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
