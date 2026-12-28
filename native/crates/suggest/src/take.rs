//! What taking a suggestion does to the text.

use crate::Spot;
use lsp::{Place, Suggestion, TextChange};
use std::ops::Range;
use text::{Buffer, Pos};

/// One change to the text: `text` takes the place of `range`, and the cursor goes to `cursor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub range: Range<Pos>,
    pub text: String,
    pub cursor: Pos,
}

impl Change {
    /// Whether the text would be the same afterwards: the word is there in full already.
    pub fn changes_nothing(&self, buffer: &Buffer) -> bool {
        buffer.slice(self.range.clone()) == self.text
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
/// the top) are part of the same single change, so that one Undo takes back all of it.
pub(crate) fn take(suggestion: &Suggestion, spot: &Spot, buffer: &Buffer, cursor: Pos) -> Change {
    let word = replaced(suggestion, spot, buffer, cursor);
    let also = changes_before(&suggestion.also, buffer, word.start);
    // From the first change to the word: the old text, with the changes made in it.
    let start = also.first().map_or(word.start, |(range, _)| range.start);
    let mut text = String::new();
    let mut done = start;
    for (range, new) in &also {
        text.push_str(&buffer.slice(done..range.start));
        text.push_str(new);
        done = range.end;
    }
    text.push_str(&buffer.slice(done..word.start));
    let before_cursor = suggestion.cursor.and_then(|at| suggestion.text.get(..at)).unwrap_or(&suggestion.text);
    let cursor = end_of(start, &format!("{text}{before_cursor}"));
    text.push_str(&suggestion.text);
    Change { range: start..word.end, text, cursor }
}

/// The changes that lie before the word, in the order of the text. Import lines do. One behind
/// the word, or one that overlaps another, is left out.
fn changes_before<'a>(changes: &'a [TextChange], buffer: &Buffer, word: Pos) -> Vec<(Range<Pos>, &'a str)> {
    let mut ranges: Vec<(Range<Pos>, &str)> = changes.iter().map(|change| (to_pos(buffer, change.start)..to_pos(buffer, change.end), change.text.as_str())).collect();
    ranges.sort_by_key(|(range, _)| range.start);
    let mut done = Pos::default();
    ranges.retain(|(range, _)| {
        let fits = done <= range.start && range.start <= range.end && range.end <= word;
        if fits {
            done = range.end;
        }
        fits
    });
    ranges
}

/// A helper's place as a position in the text.
fn to_pos(buffer: &Buffer, (line, utf16): Place) -> Pos {
    if line >= buffer.line_count() {
        return buffer.clamp(Pos::new(line, usize::MAX));
    }
    Pos::new(line, lsp::utf16_to_byte(buffer.line(line), utf16))
}

/// The position behind `text` when it is put in at `start`.
fn end_of(start: Pos, text: &str) -> Pos {
    match text.rsplit_once('\n') {
        None => Pos::new(start.line, start.col + text.len()),
        Some((before, last)) => Pos::new(start.line + before.matches('\n').count() + 1, last.len()),
    }
}
