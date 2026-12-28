//! The buffer as it was before the rope: one `String` per line, in one `Vec`. It is slow for a
//! very long file and for a very long line, and so simple that it is surely right. It is kept
//! only for the tests: whatever is done to it and to `Buffer` must give the same.

use crate::Pos;
use std::ops::Range;

/// One recorded change: at `at`, `removed` was taken out and `inserted` put in.
/// Edits with the same `group` are undone and redone together.
struct Edit {
    at: Pos,
    removed: String,
    inserted: String,
    /// Edits sharing this number form one undo step.
    group: u64,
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
    /// A selection replaced by a single typed character (typing over a selection).
    fn is_char_over_selection(&self) -> bool {
        !self.removed.is_empty() && self.inserted.chars().count() == 1
    }
}

/// The position just after `text` if it were inserted at `at`.
fn end_of(at: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        None => Pos::new(at.line, at.col + text.len()),
        Some(i) => Pos::new(at.line + text.matches('\n').count(), text.len() - i - 1),
    }
}

pub struct OldBuffer {
    lines: Vec<String>,
    /// The file used Windows line ends (CR LF) when it was opened; it is saved the same way.
    crlf: bool,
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

impl OldBuffer {
    pub fn new(text: &str) -> Self {
        let (lines, crlf) = split_lines(text);
        Self { lines, crlf, saved_len: Some(0), undo_list: Vec::new(), redo_list: Vec::new(), next_group: 0, group_open: false }
    }

    /// The whole text with `\n` between lines. This is what the editor works with.
    pub fn text(&self) -> String {
        self.lines.join("\n")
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
        let end = self.clamp(range.start.max(range.end));
        let removed = self.raw_delete(start..end);
        let after = if text.is_empty() { start } else { self.raw_insert(start, text) };
        if !removed.is_empty() || !text.is_empty() {
            self.record(Edit { at: start, removed, inserted: text.to_string(), group: 0 });
        }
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
    ///
    /// The cursor goes to the end of the text that was put back (for a replace: the end of the
    /// restored old text; for a run of Delete-key presses: the end of all the restored characters).
    pub fn undo(&mut self) -> Option<Pos> {
        let group = self.undo_list.last()?.group;
        let mut cursor = None;
        let mut count = 0;
        while self.undo_list.last().is_some_and(|e| e.group == group) {
            let edit = self.undo_list.pop().unwrap();
            self.raw_delete(edit.at..edit.inserted_end());
            self.raw_insert(edit.at, &edit.removed);
            cursor = Some(edit.removed_end());
            self.redo_list.push(edit);
            count += 1;
        }
        // A run of forward deletes all share one `at`; the restored text is all of them together.
        let undone = &self.redo_list[self.redo_list.len() - count..];
        if count > 1 && undone.iter().all(|e| e.inserted.is_empty() && e.at == undone[0].at) {
            let restored: String = undone.iter().rev().map(|e| e.removed.as_str()).collect();
            cursor = Some(end_of(undone[0].at, &restored));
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
        // Whitespace closes the group it ends, so one undo takes back about a word.
        // (Typing over a selection only looks at what was typed, not at what it replaced.)
        let ends_word = if edit.is_char_over_selection() {
            edit.inserted.chars().any(char::is_whitespace)
        } else {
            edit.inserted.chars().chain(edit.removed.chars()).any(char::is_whitespace)
        };
        self.group_open =
            !ends_word && (edit.is_typed_char() || edit.is_deleted_char() || edit.is_char_over_selection());
        self.undo_list.push(edit);
    }

    /// Inserts without touching the history.
    fn raw_insert(&mut self, at: Pos, text: &str) -> Pos {
        let at = self.clamp(at);
        let tail = self.lines[at.line].split_off(at.col);
        let mut parts = text.split('\n');
        self.lines[at.line].push_str(parts.next().unwrap_or(""));
        // The further lines go in all at once. Put in one by one, each would push every line
        // after it along again: 25,000 lines into the middle of a file of 50,000 (a Replace
        // All, a big paste, their undo) took a third of a second that way.
        let more: Vec<String> = parts.map(String::from).collect();
        let line = at.line + more.len();
        self.lines.splice(at.line + 1..at.line + 1, more);
        let end = Pos { line, col: self.lines[line].len() };
        self.lines[line].push_str(&tail);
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
        removed
    }
}

/// The lines of a file's text, and whether the file uses Windows line ends (CR LF).
///
/// A line end is LF or CR LF. Only the one CR that belongs to a line end is taken off; any
/// other CR stays in the line as it is. The last piece has no line end after it. The file
/// counts as using the line end most of its lines have, so one stray Windows line in a Unix
/// file (or the other way round) does not rewrite every line.
fn split_lines(text: &str) -> (Vec<String>, bool) {
    let pieces: Vec<&str> = text.split('\n').collect();
    let line_ends = pieces.len() - 1;
    let mut crlf_ends = 0;
    let lines: Vec<String> = pieces
        .iter()
        .enumerate()
        .map(|(i, piece)| match piece.strip_suffix('\r') {
            Some(rest) if i < line_ends => {
                crlf_ends += 1;
                rest.to_string()
            }
            _ => piece.to_string(),
        })
        .collect();
    (lines, crlf_ends * 2 > line_ends)
}
