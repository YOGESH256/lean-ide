//! What taking a suggestion does to the text.

use crate::Spot;
use lsp::{Place, Suggestion, TextChange};
use std::ops::Range;
use text::{Buffer, Pos};

/// What taking a suggestion does: `text` takes the place of `range`, and the cursor goes to
/// `cursor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub range: Range<Pos>,
    pub text: String,
    /// Where the cursor is afterwards.
    pub cursor: Pos,
    /// What changes behind the word, the last place first, such as an import line further down.
    /// The places are those after the word was put in.
    behind: Vec<(Range<Pos>, String)>,
    /// A change elsewhere that belongs to the suggestion could not be made, because it would
    /// change the word itself or the same text as another one. The person should know: an
    /// import may be missing.
    pub left_out: bool,
}

impl Change {
    /// Whether the text would be the same afterwards: the word is there in full already.
    pub fn changes_nothing(&self, buffer: &Buffer) -> bool {
        self.behind.is_empty() && buffer.slice(self.range.clone()) == self.text
    }

    /// Makes the change, as an undo step of its own.
    pub fn make(&self, buffer: &mut Buffer) {
        // The word comes first, so that Undo brings the cursor back to it.
        let mut changes = vec![(self.range.clone(), self.text.clone())];
        changes.extend(self.behind.iter().cloned());
        buffer.replace_in_turn(&changes);
    }
}

/// The stretch of the text that a suggestion takes the place of, with the cursor at `cursor`:
/// the part the helper named, or else the word from its start to the cursor.
///
/// The helper spoke about the text as it was when it was asked (`spot`). Since then letters
/// were only added or taken away right before the cursor. So its start still holds, and its
/// end is as far behind the cursor now as it was then.
pub(crate) fn replaced(suggestion: &Suggestion, spot: &Spot, buffer: &Buffer, cursor: Pos) -> Range<Pos> {
    let line = buffer.line(cursor.line);
    if let Some((start, end)) = suggestion.replaces
        && start.0 == cursor.line
        && end.0 == cursor.line
        && start.1 <= spot.utf16
    {
        let behind = end.1.saturating_sub(spot.utf16);
        let start = lsp::utf16_to_byte(line, start.1).min(cursor.col);
        let end = lsp::utf16_to_byte(line, lsp::byte_to_utf16(line, cursor.col) + behind);
        return Pos::new(cursor.line, start)..Pos::new(cursor.line, end);
    }
    // A name can begin with a sign that is not part of a word here ("$total"). When that sign
    // is typed already, it is replaced too, so that it does not stand there twice.
    let mut start = spot.word;
    if let Some(sign) = suggestion.text.chars().next().filter(|sign| "$@#".contains(*sign))
        && line[..start.col].ends_with(sign)
    {
        start.col -= sign.len_utf8();
    }
    start..cursor
}

/// What taking `suggestion` does. The changes elsewhere that belong to it (an import line at
/// the top, or further down) are part of it.
pub(crate) fn take(suggestion: &Suggestion, spot: &Spot, buffer: &Buffer, cursor: Pos) -> Change {
    let word = replaced(suggestion, spot, buffer, cursor);
    let elsewhere = changes_elsewhere(&suggestion.also, spot, buffer, cursor, &word);
    // From the first change to the word: the old text, with the changes made in it.
    let start = elsewhere.before.first().map_or(word.start, |(range, _)| range.start);
    let mut text = String::new();
    let mut done = start;
    for (range, new) in &elsewhere.before {
        text.push_str(&buffer.slice(done..range.start));
        text.push_str(new);
        done = range.end;
    }
    text.push_str(&buffer.slice(done..word.start));
    let before_cursor = suggestion.cursor.and_then(|at| suggestion.text.get(..at)).unwrap_or(&suggestion.text);
    let cursor = end_of(start, &format!("{text}{before_cursor}"));
    text.push_str(&suggestion.text);
    // What stands behind the word moves along with its new end. The last change is made first,
    // so that none of them moves the place of another.
    let new_end = end_of(start, &text);
    let moved = |pos: Pos| if pos.line == word.end.line { Pos::new(new_end.line, new_end.col + pos.col - word.end.col) } else { Pos::new(new_end.line + pos.line - word.end.line, pos.col) };
    let behind = elsewhere.behind.iter().rev().map(|(range, new)| (moved(range.start)..moved(range.end), new.to_string())).collect();
    Change { range: start..word.end, text, cursor, behind, left_out: elsewhere.left_out }
}

/// The changes elsewhere that belong to a suggestion, in the order of the text.
#[derive(Default)]
struct Elsewhere<'a> {
    before: Vec<(Range<Pos>, &'a str)>,
    behind: Vec<(Range<Pos>, &'a str)>,
    /// One of them could not be made (see `Change::left_out`).
    left_out: bool,
}

/// Sorts the changes into those before the word and those behind it. One that overlaps the
/// word or another change cannot be made.
fn changes_elsewhere<'a>(changes: &'a [TextChange], spot: &Spot, buffer: &Buffer, cursor: Pos, word: &Range<Pos>) -> Elsewhere<'a> {
    let now = |place: Place| place_now(place, spot, buffer, cursor);
    let mut ranges: Vec<(Range<Pos>, &str)> = changes.iter().map(|change| (now(change.start)..now(change.end), change.text.as_str())).collect();
    // Of two at one place, the one that only puts something in comes first.
    ranges.sort_by_key(|(range, _)| (range.start, range.end));
    let mut sorted = Elsewhere::default();
    let mut done = Pos::default();
    for (range, text) in ranges {
        let fits = done <= range.start && range.start <= range.end;
        if fits && range.end <= word.start {
            done = range.end;
            sorted.before.push((range, text));
        } else if fits && range.start >= word.end {
            done = range.end;
            sorted.behind.push((range, text));
        } else {
            sorted.left_out = true;
        }
    }
    sorted
}

/// A place the helper named, as a position in the text of now. The helper spoke about the text
/// as it was when it was asked; letters typed since then moved what stands behind the cursor.
fn place_now((line, utf16): Place, spot: &Spot, buffer: &Buffer, cursor: Pos) -> Pos {
    if line >= buffer.line_count() {
        return buffer.clamp(Pos::new(line, usize::MAX));
    }
    let text = buffer.line(line);
    let utf16 = if line == cursor.line && utf16 >= spot.utf16 { lsp::byte_to_utf16(text, cursor.col) + (utf16 - spot.utf16) } else { utf16 };
    Pos::new(line, lsp::utf16_to_byte(text, utf16))
}

/// The position behind `text` when it is put in at `start`.
fn end_of(start: Pos, text: &str) -> Pos {
    match text.rsplit_once('\n') {
        None => Pos::new(start.line, start.col + text.len()),
        Some((before, last)) => Pos::new(start.line + before.matches('\n').count() + 1, last.len()),
    }
}
