//! The list of suggestions under the cursor, without the window: when the language helper is
//! asked, which of its suggestions are shown and in which order, and what taking one does to
//! the text.
//!
//! `Suggesting` is what an editor keeps of all this. It is told what happens (a letter was
//! typed, an answer came, the list was closed) and says what to do. The list itself is in
//! `list.rs`, the change to the text in `take.rs`, its place on screen in `place.rs`.

mod list;
mod place;
mod take;
pub use list::{List, MOST_ROWS, Row};
pub use place::{Placed, Room, place};
pub use take::Change;

use lsp::{Suggestions, Why};
use text::{Buffer, Pos};

/// The place a question was about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    /// Where the word begins that was being typed. The same as the cursor when there was none
    /// yet, as right after a ".".
    pub word: Pos,
    /// Where the cursor was.
    pub cursor: Pos,
    /// The cursor's column as helpers count it.
    pub utf16: usize,
    /// How many bytes stood behind the cursor on its line, and how many lines there were. When
    /// one of them is different later, more has changed than the word before the cursor, and
    /// the places the helper named may be wrong.
    behind: usize,
    lines: usize,
}

impl Spot {
    /// The spot with the cursor at `cursor`.
    pub fn at(buffer: &Buffer, cursor: Pos) -> Self {
        let cursor = buffer.clamp(cursor);
        let line = buffer.line(cursor.line);
        Self { word: motion::word_start(buffer, cursor), cursor, utf16: lsp::byte_to_utf16(line, cursor.col), behind: line.len() - cursor.col, lines: buffer.line_count() }
    }

    /// The spot in the way helpers name places.
    pub fn place(&self) -> lsp::Place {
        (self.cursor.line, self.utf16)
    }

    /// Whether an answer about this spot still helps with the cursor at `cursor`: the same
    /// word is being typed. A word that was taken back letter by letter is over, unless the
    /// question came before its first letter. So is one behind which the text changed (the
    /// Delete key).
    fn still_fits(&self, buffer: &Buffer, cursor: Pos) -> bool {
        if buffer.line_count() != self.lines || buffer.line(cursor.line).len() - cursor.col != self.behind {
            return false;
        }
        motion::word_start(buffer, cursor) == self.word && (cursor > self.word || self.cursor == self.word)
    }
}

/// A question that is with the helper.
#[derive(Debug)]
struct Question {
    id: u64,
    spot: Spot,
    /// It was asked because a sign was typed.
    after_sign: bool,
    /// The person asked with a key, and is told when there is nothing.
    by_hand: bool,
}

/// What came of an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answered {
    /// It was dropped: another question's, or the cursor has gone elsewhere meanwhile.
    Dropped,
    /// It was taken into the list.
    Taken,
    /// There is nothing to suggest. `by_hand`: the person asked with a key.
    Nothing { by_hand: bool },
}

/// What an editor keeps of its suggestions.
#[derive(Debug, Default)]
pub struct Suggesting {
    question: Option<Question>,
    /// The suggestions for the word being typed. The list can be there and show nothing, when
    /// no suggestion fits the letters: then the helper need not be asked for this word again.
    list: Option<List>,
    /// The word (by its start) whose list was closed with Escape. It stays closed while that
    /// word is typed.
    closed: Option<Pos>,
}

impl Suggesting {
    /// The list, when there is something in it to see.
    pub fn shown(&self) -> Option<&List> {
        self.list.as_ref().filter(|list| !list.is_empty())
    }

    /// The same, for moving the mark.
    pub fn shown_mut(&mut self) -> Option<&mut List> {
        self.list.as_mut().filter(|list| !list.is_empty())
    }

    /// The text changed, with the cursor now at `cursor`: the list is narrowed to the letters
    /// that stand there now, or put away when another word is being typed.
    pub fn follow(&mut self, buffer: &Buffer, cursor: Pos) {
        self.question.take_if(|question| !question.spot.still_fits(buffer, cursor));
        self.list.take_if(|list| !list.spot.still_fits(buffer, cursor));
        self.closed.take_if(|word| motion::word_start(buffer, cursor) != *word);
        if let Some(list) = &mut self.list {
            list.narrow(buffer, cursor);
        }
    }

    /// Letters were typed (`follow` has been told already). Says why the helper should be
    /// asked now, or None when it should not. `wanted_sign`: the helper wants to be asked
    /// after what was typed.
    pub fn typed(&self, letters: &str, wanted_sign: bool, buffer: &Buffer, cursor: Pos) -> Option<Why> {
        if wanted_sign {
            // The dot of a number ("3.") is not the dot before a name.
            let sign_at = Pos::new(cursor.line, cursor.col.saturating_sub(letters.len()));
            let before = motion::word_start(buffer, sign_at);
            return (!starts_with_digit(buffer, before)).then(|| Why::Sign(letters.to_string()));
        }
        self.why_for_word(buffer, cursor)
    }

    /// Why the helper should be asked about the word at the cursor, or None when there is no
    /// word, or when what is known already, or asked already, is enough.
    fn why_for_word(&self, buffer: &Buffer, cursor: Pos) -> Option<Why> {
        let word = motion::word_start(buffer, cursor);
        // Only a word is suggested for, and a number is none.
        if word == cursor || starts_with_digit(buffer, word) || self.closed == Some(word) {
            return None;
        }
        // The answer to an open question is narrowed to these letters when it comes.
        if self.question.is_some() {
            return None;
        }
        match &self.list {
            None => Some(Why::Asked),
            // Nothing that was said after the sign fits. About a word the helper can have more
            // to say than about a sign, so it is asked once more, now about the word.
            Some(list) if list.after_sign && list.is_empty() => Some(Why::Asked),
            // Letters were taken away again. The names were picked for the longer word, also when
            // the helper called them complete: for the shorter one there can be more.
            Some(list) if cursor < list.spot.cursor => Some(Why::Asked),
            Some(list) => list.incomplete.then_some(Why::MoreLetters),
        }
    }

    /// The person asks for the list with a key: also for a word whose list they had closed.
    pub fn asked_by_hand(&mut self) {
        self.closed = None;
    }

    /// The helper was asked about `spot`, for the reason `why`; the answer will have the
    /// number `id`.
    pub fn asked(&mut self, id: u64, spot: Spot, why: &Why, by_hand: bool) {
        self.question = Some(Question { id, spot, after_sign: matches!(why, Why::Sign(_)), by_hand });
    }

    /// Whether the answer with this number is waited for here.
    pub fn waits_for(&self, id: u64) -> bool {
        self.question.as_ref().is_some_and(|question| question.id == id)
    }

    /// An answer came. Afterwards `more_to_ask` says whether to ask again, because more was
    /// typed since the question.
    pub fn answer(&mut self, id: u64, found: Suggestions, buffer: &Buffer, cursor: Pos) -> Answered {
        let Some(question) = self.question.take_if(|question| question.id == id) else { return Answered::Dropped };
        if !question.spot.still_fits(buffer, cursor) {
            return Answered::Dropped;
        }
        let mut list = List::new(question.spot, question.after_sign, found, buffer, cursor);
        if let Some(old) = &self.list {
            list.keep_mark_of(old);
        }
        let empty = list.is_empty();
        self.list = Some(list);
        if empty { Answered::Nothing { by_hand: question.by_hand } } else { Answered::Taken }
    }

    /// Why the helper should be asked once more after its answer, if it should: the answer was
    /// about fewer or more letters than stand there now, and is not enough for them.
    pub fn more_to_ask(&self, buffer: &Buffer, cursor: Pos) -> Option<Why> {
        let other_letters = self.list.as_ref().is_some_and(|list| list.spot.cursor != cursor);
        other_letters.then(|| self.why_for_word(buffer, cursor)).flatten()
    }

    /// Escape: the list goes away and stays away for the word at the cursor.
    pub fn close_for_word(&mut self, buffer: &Buffer, cursor: Pos) {
        self.close();
        self.closed = Some(motion::word_start(buffer, cursor));
    }

    /// The list goes away, and an answer that is still on its way is not waited for any more.
    pub fn close(&mut self) {
        *self = Self::default();
    }
}

/// Whether a digit stands at `pos`.
fn starts_with_digit(buffer: &Buffer, pos: Pos) -> bool {
    buffer.line(pos.line)[pos.col..].starts_with(|first: char| first.is_ascii_digit())
}

#[cfg(test)]
mod tests;
