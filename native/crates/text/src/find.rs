//! Finding text in a buffer, and replacing it. No screen code here.
//!
//! The text looked for is one line, so a place where it is found never runs over a line end.
//! Places are counted like everything else in this crate: a line number and a byte offset
//! inside the line (see `Pos`). The search walks the real text letter by letter and never a
//! changed copy of it, so the offsets it gives are always offsets into the real text.

use crate::{Buffer, Pos, Selection};
use std::ops::Range;

/// Past this many places the search stops counting. Nobody steps through that many, and a
/// search for one common letter in a big file must not hold up typing.
pub const MOST_MATCHES: usize = 10_000;

/// What to look for, and how.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    /// Capital and small letters must be the same. Off: `Name` also finds `name`.
    pub exact_case: bool,
    /// Only whole words: `cat` is not found inside `category`.
    pub whole_word: bool,
}

/// Where a query was found. Each place is a stretch of one line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The places, in the order they stand in the text; never more than `MOST_MATCHES`. They
    /// do not overlap: `aa` is found twice in `aaaa`.
    pub matches: Vec<Range<Pos>>,
    /// There are more places than are listed.
    pub more: bool,
}

/// Which place to go to from where the selection is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    /// The next place after the selection.
    Next,
    /// The last place before the selection.
    Previous,
    /// The first place at the start of the selection or after it. For when the text looked
    /// for has just changed: the place the cursor is on stays the chosen one for as long as
    /// it still fits what is typed.
    FromCursor,
}

/// What one press of "Replace" did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplaceStep {
    /// Whether a place got the new text.
    pub replaced: bool,
    /// What is selected afterwards: the next place; or, when there is none, the cursor
    /// behind the new text; or, when nothing happened at all, what was selected before.
    pub selection: Selection,
}

/// A byte that no text holds (text is UTF-8, where this byte is never used).
const NO_BYTE: u8 = 0xFF;

/// The text looked for, as single letters ready to be compared.
struct Needle {
    letters: Vec<char>,
    /// The plain English letters (one byte each) that a place can start with: the first
    /// letter looked for, as a small letter and as a capital. Both are `NO_BYTE` when no
    /// plain letter can start a place, as when looking for `日本`.
    plain_starts: (u8, u8),
    exact_case: bool,
    whole_word: bool,
}

impl Needle {
    fn new(query: &Query) -> Self {
        let letters: Vec<char> = query.text.chars().collect();
        let plain_starts = match letters.first() {
            Some(&first) if query.exact_case && first.is_ascii() => (first as u8, first as u8),
            Some(&first) if !query.exact_case => match small_plain_form(first) {
                Some(small) => (small, small.to_ascii_uppercase()),
                None => (NO_BYTE, NO_BYTE),
            },
            _ => (NO_BYTE, NO_BYTE),
        };
        Self { letters, plain_starts, exact_case: query.exact_case, whole_word: query.whole_word }
    }

    /// The first place in `line`, at byte `from` or later, where the text is found. `from`
    /// must be where a letter starts (0, or the end of an earlier place).
    ///
    /// This is where a search spends its time, so the line is walked byte by byte and most
    /// bytes are passed with two comparisons. Most text is plain English letters of one byte
    /// each; a place can start at such a byte only if it is one of `plain_starts`. A letter of
    /// several bytes is put together and compared as a letter. The walk gives exactly the
    /// places that comparing letter by letter from every letter of the line would give.
    fn next_in_line(&self, line: &str, from: usize) -> Option<Range<usize>> {
        // Nothing to look for is found nowhere.
        let first = *self.letters.first()?;
        let (small, capital) = self.plain_starts;
        let bytes = line.as_bytes();
        let mut start = from;
        while start < bytes.len() {
            let byte = bytes[start];
            let may_start = if byte < 0x80 {
                // A plain letter of one byte.
                byte == small || byte == capital
            } else if byte >= 0xC0 {
                // The first byte of a longer letter.
                line[start..].chars().next().is_some_and(|letter| same_letter(letter, first, self.exact_case))
            } else {
                // A later byte of a longer letter: no letter starts here.
                false
            };
            if may_start
                && let Some(len) = self.len_at(&line[start..])
                && (!self.whole_word || self.stands_alone(line, start..start + len))
            {
                return Some(start..start + len);
            }
            start += 1;
        }
        None
    }

    /// How many bytes of `rest` the text takes up, when `rest` starts with it. That is not
    /// always as many bytes as the text looked for has: the Kelvin sign `K` is found by `k`
    /// and is three bytes long.
    fn len_at(&self, rest: &str) -> Option<usize> {
        let mut letters = rest.chars();
        let mut len = 0;
        for &wanted in &self.letters {
            let letter = letters.next()?;
            if !same_letter(letter, wanted, self.exact_case) {
                return None;
            }
            len += letter.len_utf8();
        }
        Some(len)
    }

    /// Whether the place is a word of its own: no letter of a word touches it on either side.
    /// An end of the text looked for that is not a letter of a word itself (the `=` of `x =`)
    /// cannot be cut out of a longer word, so that end always passes.
    fn stands_alone(&self, line: &str, place: Range<usize>) -> bool {
        let before = line[..place.start].chars().next_back();
        let after = line[place.end..].chars().next();
        let (first, last) = (self.letters[0], self.letters[self.letters.len() - 1]);
        let open = !is_word_letter(first) || !before.is_some_and(is_word_letter);
        let close = !is_word_letter(last) || !after.is_some_and(is_word_letter);
        open && close
    }
}

/// Whether two letters count as the same. Without minding capitals they are the same when
/// their small forms are: `N` and `n`, `É` and `é`.
///
/// One letter is always compared with one letter. `İ` (a capital I with a dot) has a small
/// form of two letters; searching in a lower-cased copy of the line would therefore give
/// places one byte too far to the right for everything after it. Here it is simply not the
/// same letter as `i`.
fn same_letter(a: char, b: char, exact_case: bool) -> bool {
    if a == b {
        return true;
    }
    if exact_case {
        return false;
    }
    // Plain English letters, by far the most common, need no look at the big tables.
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(&b);
    }
    a.to_lowercase().eq(b.to_lowercase())
}

/// The small form of a letter as one plain byte, when it has such a form: `n` for `N` and for
/// `n`. Nearly every letter that has one is a plain English letter itself; the Kelvin sign `K`
/// is the exception (its small form is `k`).
fn small_plain_form(letter: char) -> Option<u8> {
    let mut small = letter.to_lowercase();
    match (small.next(), small.next()) {
        (Some(one), None) if one.is_ascii() => Some(one as u8),
        _ => None,
    }
}

/// Letters, digits and the underscore make up words, in any writing: `é` and `日` are letters.
/// Everything else stands between words, also the signs that are not plain English: a curly
/// quote, a long dash, three dots in one sign, a space that does not break. (Counting those
/// as letters would hide `cat` in `“cat”` from a search for whole words.)
fn is_word_letter(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The same search for a line of text that is in no buffer: a line of a file that is not open.
/// It is made once and used for many lines, because getting a query ready takes a moment.
pub struct LineFinder(Needle);

impl LineFinder {
    pub fn new(query: &Query) -> Self {
        Self(Needle::new(query))
    }

    /// The places in `line` (one line, without its line end), from left to right, as byte
    /// offsets. They are the ones `find_all` gives for that line in a buffer.
    pub fn places<'a>(&'a self, line: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        let mut from = 0;
        std::iter::from_fn(move || {
            let place = self.0.next_in_line(line, from)?;
            from = place.end;
            Some(place)
        })
    }
}

/// Every place in the buffer where the query is found, up to `MOST_MATCHES` of them.
pub fn find_all(buffer: &Buffer, query: &Query) -> Found {
    let needle = Needle::new(query);
    let mut found = Found::default();
    for (line, text) in buffer.lines_from(0).enumerate() {
        let mut from = 0;
        while let Some(cols) = needle.next_in_line(&text, from) {
            if found.matches.len() == MOST_MATCHES {
                found.more = true;
                return found;
            }
            found.matches.push(Pos::new(line, cols.start)..Pos::new(line, cols.end));
            // The next place starts after this one: places do not overlap.
            from = cols.end;
        }
    }
    found
}

/// One place as a stretch of the text, from the columns it has on its line.
fn place(line: usize, cols: Range<usize>) -> Range<Pos> {
    Pos::new(line, cols.start)..Pos::new(line, cols.end)
}

/// Every place on the lines `lines`, found by looking at those lines themselves. On each line
/// the places are the same ones a search of the whole text gives: they are counted off from
/// the start of the line and do not overlap.
fn places_on_lines(buffer: &Buffer, needle: &Needle, lines: Range<usize>) -> Vec<Range<Pos>> {
    let mut places = Vec::new();
    for (line, text) in lines.clone().zip(buffer.lines_from(lines.start)) {
        let mut from = 0;
        while let Some(cols) = needle.next_in_line(&text, from) {
            from = cols.end;
            places.push(place(line, cols));
        }
    }
    places
}

/// The first place that starts at `from` or later, found by reading on from there. None when
/// there is none before the end of the text.
fn first_from(buffer: &Buffer, needle: &Needle, from: Pos) -> Option<Range<Pos>> {
    (from.line..buffer.line_count()).find_map(|line| places_on_lines(buffer, needle, line..line + 1).into_iter().find(|place| place.start >= from))
}

/// The last place that ends at `before` or earlier, found by reading back from there. None
/// when there is none after the start of the text.
fn last_before(buffer: &Buffer, needle: &Needle, before: Pos) -> Option<Range<Pos>> {
    let last_line = before.line.min(buffer.line_count().saturating_sub(1));
    (0..=last_line).rev().find_map(|line| places_on_lines(buffer, needle, line..line + 1).into_iter().rev().find(|place| place.end <= before))
}

/// Going forwards from `from`: the first place that starts there or later. After the last
/// place it goes round to the first. None only when there are no places.
pub fn next_from(matches: &[Range<Pos>], from: Pos) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let ix = matches.partition_point(|place| place.start < from);
    Some(if ix == matches.len() { 0 } else { ix })
}

/// Going backwards from `from`: the last place that ends there or earlier. Before the first
/// place it goes round to the last. None only when there are no places.
pub fn previous_from(matches: &[Range<Pos>], from: Pos) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let ix = matches.partition_point(|place| place.end <= from);
    Some(if ix == 0 { matches.len() - 1 } else { ix - 1 })
}

/// Which place the selection is exactly on, if any.
pub fn current(matches: &[Range<Pos>], selection: &Selection) -> Option<usize> {
    let selected = selection.range();
    let ix = matches.binary_search_by(|place| place.start.cmp(&selected.start)).ok()?;
    (matches[ix].end == selected.end).then_some(ix)
}

/// The places that are on the lines `lines`, for drawing: only the lines in view are drawn.
pub fn in_lines(matches: &[Range<Pos>], lines: Range<usize>) -> &[Range<Pos>] {
    let from = matches.partition_point(|place| place.start.line < lines.start);
    let to = matches.partition_point(|place| place.start.line < lines.end);
    &matches[from..to.max(from)]
}

/// Of the places on ONE line, those that touch the columns from `first` to `last` (byte
/// offsets, both counted in). A line can be very long (a file packed into one line) and hold
/// thousands of places; only those in the part of the line that is in view are drawn.
pub fn in_columns(on_one_line: &[Range<Pos>], first: usize, last: usize) -> &[Range<Pos>] {
    let from = on_one_line.partition_point(|place| place.end.col < first);
    let to = on_one_line.partition_point(|place| place.start.col <= last);
    &on_one_line[from..to.max(from)]
}

/// The text to look for when the find bar opens: what is selected, when that is part of one
/// line. A selection over several lines is not something to look for (the text looked for is
/// one line), and neither is no selection at all.
pub fn selected_line(buffer: &Buffer, selection: &Selection) -> Option<String> {
    let range = selection.range();
    let (start, end) = (buffer.clamp(range.start), buffer.clamp(range.end));
    let text = (start.line == end.line && start < end).then(|| buffer.slice(start..end))?;
    // The find bar's input holds one line of plain letters: a tab typed or pasted into it
    // becomes a space. A selection with a tab in it would so be looked for as another text
    // than the one selected, found elsewhere or nowhere. Better to open the bar with what it
    // held before.
    (!text.chars().any(char::is_control)).then_some(text)
}

/// Places closer together than this many bytes are exchanged in one go by `replace_all`.
const NEAR: usize = 16 * 1024;

/// Puts `with` in every place where the query is found, all of them (not only the first
/// `MOST_MATCHES`), and returns how many places that was.
///
/// It is one undo step: one undo brings every place back. Places that are near each other are
/// exchanged by changing the text once: the stretch from the first of them to the last is taken
/// out, and the same stretch with every place exchanged is put in. Where no place is for a long
/// while, the text is left alone, and Undo does not have to remember it.
pub fn replace_all(buffer: &mut Buffer, query: &Query, with: &str) -> usize {
    let needle = Needle::new(query);
    let text = buffer.snapshot();
    let mut count = 0;
    // The stretches with their new text, and the byte at which the last of them ends so far.
    let mut stretches: Vec<(Range<Pos>, String)> = Vec::new();
    let mut last_end = 0;
    let mut line_start = 0;
    for (line, line_text) in text.lines().enumerate() {
        let mut from = 0;
        while let Some(cols) = needle.next_in_line(&line_text, from) {
            let (here, start) = (place(line, cols.clone()), line_start + cols.start);
            match stretches.last_mut().filter(|_| start - last_end < NEAR) {
                // What stands between the place before and this one stays as it is.
                Some((stretch, new_text)) => {
                    new_text.push_str(&text.text.read(last_end..start));
                    new_text.push_str(with);
                    stretch.end = here.end;
                }
                None => stretches.push((here, with.to_string())),
            }
            last_end = line_start + cols.end;
            count += 1;
            from = cols.end;
        }
        line_start += line_text.len() + 1;
    }
    // From the last to the first, so that no change moves the places still to come. It is
    // never joined to the typing before it or after it: it is a step of its own.
    stretches.reverse();
    buffer.replace_in_turn(&stretches);
    count
}

/// What the find bar says about the places found: "3 of 12" with the cursor on the third,
/// "12 results" with the cursor on none of them, "No results", and "10,000+" in place of the
/// number when the search stopped counting.
pub fn count_label(current: Option<usize>, found: &Found) -> String {
    let total = found.matches.len();
    if total == 0 {
        return "No results".to_string();
    }
    let all = if found.more { format!("{}+", grouped(MOST_MATCHES)) } else { grouped(total) };
    match current {
        Some(ix) => format!("{} of {all}", grouped(ix + 1)),
        None if found.more => all,
        None if total == 1 => "1 result".to_string(),
        None => format!("{all} results"),
    }
}

/// A number the way people write it: 12345 as "12,345".
pub fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Remembers where a query was found in a buffer, and searches again only when the text has
/// changed since. The editor asks for the places every time it draws; without this, every
/// frame would search the whole file.
pub struct Search {
    query: Query,
    found: Found,
    /// The version of the buffer that `found` belongs to. None: not searched yet.
    version: Option<u64>,
    /// How often the text was really searched.
    searches: usize,
}

impl Search {
    pub fn new(query: Query) -> Self {
        Self { query, found: Found::default(), version: None, searches: 0 }
    }

    pub fn query(&self) -> &Query {
        &self.query
    }

    /// Where the query is found in `buffer` as it is now.
    pub fn found(&mut self, buffer: &Buffer) -> &Found {
        if self.version != Some(buffer.version()) {
            self.found = find_all(buffer, &self.query);
            self.version = Some(buffer.version());
            self.searches += 1;
        }
        &self.found
    }

    /// How often the text was really searched, so that a test can see that asking again
    /// costs nothing.
    pub fn searches(&self) -> usize {
        self.searches
    }

    /// The place to go to from the selection. After the last place comes the first again,
    /// and the other way round. None only when the text is found nowhere.
    pub fn step(&mut self, buffer: &Buffer, selection: &Selection, go: Go) -> Option<Range<Pos>> {
        let selected = selection.range();
        if self.found(buffer).more {
            // There are more places than are listed (the list stops at `MOST_MATCHES`). The
            // list alone would send a cursor far down the file back to the top, past every
            // place below it. So the next place is found by reading on from the cursor, in
            // the text itself; with that many places it is never far.
            let needle = Needle::new(&self.query);
            let end_of_text = Pos::new(buffer.line_count(), 0);
            return match go {
                Go::Next => first_from(buffer, &needle, selected.end).or_else(|| first_from(buffer, &needle, Pos::new(0, 0))),
                Go::FromCursor => first_from(buffer, &needle, selected.start).or_else(|| first_from(buffer, &needle, Pos::new(0, 0))),
                Go::Previous => last_before(buffer, &needle, selected.start).or_else(|| last_before(buffer, &needle, end_of_text)),
            };
        }
        let places = &self.found(buffer).matches;
        let ix = match go {
            // Looking on from the end of a selected place gives the place after it.
            Go::Next => next_from(places, selected.end),
            Go::Previous => previous_from(places, selected.start),
            Go::FromCursor => next_from(places, selected.start),
        };
        ix.map(|ix| places[ix].clone())
    }

    /// The places on the lines `lines`, for drawing. Past the end of the list (when there
    /// are more places than are listed) the lines themselves are looked at, so that a place
    /// far down a file full of them is marked like any other.
    pub fn in_lines(&mut self, buffer: &Buffer, lines: Range<usize>) -> Vec<Range<Pos>> {
        let found = self.found(buffer);
        let listed_to = found.matches.last().map_or(0, |last| last.start.line);
        if found.more && lines.end > listed_to {
            return places_on_lines(buffer, &Needle::new(&self.query), lines);
        }
        in_lines(&found.matches, lines).to_vec()
    }

    /// Whether the selection is exactly on a place: one of the listed ones, or one past the
    /// end of the list.
    fn is_on_a_place(&mut self, buffer: &Buffer, selection: &Selection) -> bool {
        let found = self.found(buffer);
        if current(&found.matches, selection).is_some() {
            return true;
        }
        let selected = selection.range();
        found.more && selected.start.line == selected.end.line && places_on_lines(buffer, &Needle::new(&self.query), selected.start.line..selected.start.line + 1).contains(&selected)
    }

    /// One press of "Replace". With the selection exactly on a place, that place gets `with`
    /// (as one undo step of its own) and the next place is gone to. With the selection
    /// anywhere else, the first place from there on is only gone to: nothing is replaced
    /// that was not looked at first, and the press after this one replaces it.
    pub fn replace_step(&mut self, buffer: &mut Buffer, selection: &Selection, with: &str) -> ReplaceStep {
        let on_a_place = self.is_on_a_place(buffer, selection);
        let mut after = *selection;
        if on_a_place {
            // Never joined to typing before or after it.
            buffer.break_undo_group();
            after = Selection::at(buffer.replace(selection.range(), with));
            buffer.break_undo_group();
        }
        // After a replacement the cursor is behind the new text, and the search goes on from
        // there: a new text that holds the old one ("a" to "aa") is not found in itself.
        let selection = match self.step(buffer, &after, Go::FromCursor) {
            Some(place) => Selection { anchor: place.start, head: place.end },
            None => after,
        };
        ReplaceStep { replaced: on_a_place, selection }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(text: &str) -> Query {
        Query { text: text.to_string(), ..Query::default() }
    }

    fn exact(text: &str) -> Query {
        Query { exact_case: true, ..query(text) }
    }

    fn word(text: &str) -> Query {
        Query { whole_word: true, ..query(text) }
    }

    /// The places as (line, first byte, byte after the last), which is short to write down.
    fn places(text: &str, query: &Query) -> Vec<(usize, usize, usize)> {
        find_all(&Buffer::new(text), query).matches.iter().map(|place| (place.start.line, place.start.col, place.end.col)).collect()
    }

    #[test]
    fn every_place_is_found_with_its_line_and_column() {
        let text = "let name = 1\nprint(name)\n\nrename(name, name)";
        assert_eq!(places(text, &query("name")), [(0, 4, 8), (1, 6, 10), (3, 2, 6), (3, 7, 11), (3, 13, 17)]);
        // At the very start and the very end of a line.
        assert_eq!(places("ab--ab", &query("ab")), [(0, 0, 2), (0, 4, 6)]);
        assert_eq!(places("nothing here", &query("xyz")), []);
    }

    #[test]
    fn capital_letters_are_not_minded_unless_asked() {
        let text = "Name name NAME nAmE";
        assert_eq!(places(text, &query("name")).len(), 4);
        assert_eq!(places(text, &query("NAME")).len(), 4);
        assert_eq!(places(text, &exact("name")), [(0, 5, 9)]);
        assert_eq!(places(text, &exact("Name")), [(0, 0, 4)]);
        // Letters with accents have capitals too.
        assert_eq!(places("École école", &query("école")), [(0, 0, 6), (0, 7, 13)]);
        assert_eq!(places("École école", &exact("école")), [(0, 7, 13)]);
    }

    #[test]
    fn an_empty_search_text_finds_nothing() {
        assert_eq!(find_all(&Buffer::new("some text\nmore"), &query("")), Found::default());
        assert_eq!(find_all(&Buffer::new(""), &query("")), Found::default());
        assert_eq!(count_label(None, &Found::default()), "No results");
    }

    #[test]
    fn places_do_not_overlap() {
        assert_eq!(places("aaaa", &query("aa")), [(0, 0, 2), (0, 2, 4)]);
        assert_eq!(places("aaa", &query("aa")), [(0, 0, 2)]);
        assert_eq!(places("abababa", &query("aba")), [(0, 0, 3), (0, 4, 7)]);
    }

    #[test]
    fn a_place_never_runs_over_a_line_end() {
        // "ab" is there only if the line end did not count.
        assert_eq!(places("a\nb", &query("ab")), []);
        // And a search text with a line end in it is found nowhere.
        assert_eq!(places("a\nb", &query("a\nb")), []);
        assert_eq!(places("one\ntwo", &query("e\nt")), []);
    }

    #[test]
    fn columns_are_right_after_letters_of_several_bytes() {
        // "é" is two bytes, "日", "本" and "語" three each, "😀" four.
        let text = "café 日本語 😀 日本";
        assert_eq!(places(text, &query("日本")), [(0, 6, 12), (0, 21, 27)]);
        assert_eq!(places(text, &query("😀")), [(0, 16, 20)]);
        assert_eq!(places(text, &query("é ")), [(0, 3, 6)]);
        assert_eq!(places("😀😀😀", &query("😀")), [(0, 0, 4), (0, 4, 8), (0, 8, 12)]);
        // Every place can be cut out of its line: it starts and ends where a letter does.
        let buffer = Buffer::new(text);
        for q in ["日本", "😀", "é", " ", "f"] {
            for place in find_all(&buffer, &query(q)).matches {
                assert_eq!(buffer.slice(place).to_lowercase(), q.to_lowercase());
            }
        }
    }

    #[test]
    fn a_letter_whose_small_form_is_longer_does_not_shift_the_places_after_it() {
        // The small form of "İ" is "i" and a dot above: three bytes where "İ" has two. In a
        // lower-cased copy of this line, "stan" would start at byte 3; in the real line it
        // starts at byte 2.
        let text = "İstanbul is big";
        assert_eq!("İ".len(), 2);
        assert_eq!("İ".to_lowercase().len(), 3);
        assert_eq!(places(text, &query("stan")), [(0, 2, 6)]);
        assert_eq!(places(text, &query("is")), [(0, 10, 12)]);
        assert_eq!(places(text, &query("BIG")), [(0, 13, 16)]);
        // It is found as itself.
        assert_eq!(places(text, &query("İs")), [(0, 0, 3)]);
        // A place can be longer than the text looked for: the Kelvin sign (three bytes) has
        // the small form "k" (one byte).
        assert_eq!(places("1\u{212A} or 1k", &query("k")), [(0, 1, 4), (0, 9, 10)]);
        assert_eq!(places("1\u{212A} or 1k", &exact("k")), [(0, 9, 10)]);
    }

    #[test]
    fn a_line_outside_a_buffer_gives_the_same_places() {
        for (line, query) in [("Name name rename", query("name")), ("Name name rename", exact("name")), ("Name name rename", word("name")), ("aaaa", query("aa")), ("é日本é", query("É")), ("abc", query(""))] {
            let of_line: Vec<_> = LineFinder::new(&query).places(line).map(|place| (0, place.start, place.end)).collect();
            assert_eq!(of_line, places(line, &query), "{query:?}");
        }
    }

    /// The places in one line, found the plain way: try every letter of the line in turn.
    /// Slow, and so simple that it is surely right; the quick walk must give the same.
    fn places_the_plain_way(line: &str, query: &Query) -> Vec<Range<usize>> {
        let needle = Needle::new(query);
        let mut places = Vec::new();
        let mut free_from = 0;
        for (start, _) in line.char_indices() {
            if start < free_from || needle.letters.is_empty() {
                continue;
            }
            if let Some(len) = needle.len_at(&line[start..])
                && (!needle.whole_word || needle.stands_alone(line, start..start + len))
            {
                places.push(start..start + len);
                free_from = start + len;
            }
        }
        places
    }

    #[test]
    fn the_quick_walk_finds_what_trying_every_letter_finds() {
        let lines = ["", "name Name NAME", "İstanbul is in Türkiye, İİ ii", "1\u{212A} 1k 1K kk", "日本語 日本 にほん", "é😀É😀e\u{301}", "aaaa_aa aa", "x = y += z", "ÀÉÎõü àéîÕÜ", "ǅ ǆ Ǆ ß ẞ ss", "Σίσυφος ΣΊΣΥΦΟΣ σς"];
        let texts = ["", "a", "aa", "name", "is", "i", "İ", "k", "\u{212A}", "K", "日本", "😀", "é", "É", "e", "+=", " ", "ü", "ǆ", "ß", "σ", "ς", "Σ", "ss"];
        for line in lines {
            for text in texts {
                for (exact_case, whole_word) in [(false, false), (true, false), (false, true), (true, true)] {
                    let query = Query { text: text.to_string(), exact_case, whole_word };
                    let needle = Needle::new(&query);
                    let mut quick = Vec::new();
                    let mut from = 0;
                    while let Some(place) = needle.next_in_line(line, from) {
                        from = place.end;
                        quick.push(place);
                    }
                    assert_eq!(quick, places_the_plain_way(line, &query), "{query:?} in {line:?}");
                    // Every place starts and ends where a letter does.
                    assert!(quick.iter().all(|place| line.is_char_boundary(place.start) && line.is_char_boundary(place.end)));
                }
            }
        }
    }

    #[test]
    fn whole_words_only_leaves_out_parts_of_longer_words() {
        let text = "cat category concat cat_ (cat) Cat. cat";
        assert_eq!(places(text, &word("cat")), [(0, 0, 3), (0, 26, 29), (0, 31, 34), (0, 36, 39)]);
        assert_eq!(places(text, &Query { exact_case: true, ..word("cat") }), [(0, 0, 3), (0, 26, 29), (0, 36, 39)]);
        // Digits and the underscore belong to words.
        assert_eq!(places("x1 x x_ _x", &word("x")), [(0, 3, 4)]);
        // An end that is not a letter of a word cannot be cut out of one.
        assert_eq!(places("a+=b a += b", &word("+=")), [(0, 1, 3), (0, 7, 9)]);
        // A part of a longer word that was passed over does not hide the word after it.
        assert_eq!(places("catcat cat", &word("cat")), [(0, 7, 10)]);
        // Letters outside plain English make up words too.
        assert_eq!(places("日本語 日本", &word("日本")), [(0, 10, 16)]);
    }

    #[test]
    fn counting_stops_after_ten_thousand_places() {
        // 10,000 places exactly: all are listed and nothing more is claimed.
        let found = find_all(&Buffer::new(&"x\n".repeat(MOST_MATCHES)), &query("x"));
        assert_eq!((found.matches.len(), found.more), (MOST_MATCHES, false));
        assert_eq!(count_label(None, &found), "10,000 results");
        // One more: the list stays at 10,000 and says there are more.
        let found = find_all(&Buffer::new(&"x\n".repeat(MOST_MATCHES + 1)), &query("x"));
        assert_eq!((found.matches.len(), found.more), (MOST_MATCHES, true));
        assert_eq!(count_label(None, &found), "10,000+");
        assert_eq!(count_label(Some(2), &found), "3 of 10,000+");
    }

    #[test]
    fn the_count_says_which_place_the_cursor_is_on() {
        let found = find_all(&Buffer::new(&"word ".repeat(12)), &query("word"));
        assert_eq!(count_label(Some(2), &found), "3 of 12");
        assert_eq!(count_label(Some(11), &found), "12 of 12");
        assert_eq!(count_label(None, &found), "12 results");
        let one = find_all(&Buffer::new("word"), &query("word"));
        assert_eq!(count_label(None, &one), "1 result");
        assert_eq!(count_label(Some(0), &one), "1 of 1");
        assert_eq!(count_label(None, &find_all(&Buffer::new("word"), &query("none"))), "No results");
        assert_eq!([0, 7, 999, 1000, 12345, 1234567].map(grouped), ["0", "7", "999", "1,000", "12,345", "1,234,567"]);
    }

    #[test]
    fn next_and_previous_go_round_at_the_ends() {
        let buffer = Buffer::new("ab ab\nab");
        let found = find_all(&buffer, &query("ab")).matches;
        assert_eq!(found.len(), 3);
        // Forwards: a place that starts right at the cursor counts.
        assert_eq!(next_from(&found, Pos::new(0, 0)), Some(0));
        assert_eq!(next_from(&found, Pos::new(0, 1)), Some(1));
        assert_eq!(next_from(&found, Pos::new(0, 5)), Some(2));
        // After the last one: round to the first.
        assert_eq!(next_from(&found, Pos::new(1, 1)), Some(0));
        // Backwards: a place that ends right at the cursor counts.
        assert_eq!(previous_from(&found, Pos::new(1, 2)), Some(2));
        assert_eq!(previous_from(&found, Pos::new(1, 0)), Some(1));
        assert_eq!(previous_from(&found, Pos::new(0, 4)), Some(0));
        // Before the first one: round to the last.
        assert_eq!(previous_from(&found, Pos::new(0, 0)), Some(2));
        assert_eq!(previous_from(&found, Pos::new(0, 1)), Some(2));
        // With nothing found there is nowhere to go.
        assert_eq!(next_from(&[], Pos::new(0, 0)), None);
        assert_eq!(previous_from(&[], Pos::new(0, 0)), None);
    }

    #[test]
    fn stepping_from_a_selected_place_visits_every_place_in_turn() {
        let buffer = Buffer::new("ab ab\nab");
        let found = find_all(&buffer, &query("ab")).matches;
        // Next starts looking where the selected place ends, previous where it starts.
        let mut at = 0;
        let mut seen = Vec::new();
        for _ in 0..4 {
            at = next_from(&found, found[at].end).unwrap();
            seen.push(at);
        }
        assert_eq!(seen, [1, 2, 0, 1]);
        seen.clear();
        for _ in 0..4 {
            at = previous_from(&found, found[at].start).unwrap();
            seen.push(at);
        }
        assert_eq!(seen, [0, 2, 1, 0]);
    }

    #[test]
    fn the_place_the_selection_is_on_is_known() {
        let buffer = Buffer::new("ab ab\nab");
        let found = find_all(&buffer, &query("ab")).matches;
        let selected = |from: (usize, usize), to: (usize, usize)| Selection { anchor: Pos::new(from.0, from.1), head: Pos::new(to.0, to.1) };
        assert_eq!(current(&found, &selected((0, 3), (0, 5))), Some(1));
        // Selected backwards, it is the same place.
        assert_eq!(current(&found, &selected((1, 2), (1, 0))), Some(2));
        // A cursor inside a place, or a selection that is only part of one, is on none.
        assert_eq!(current(&found, &Selection::at(Pos::new(0, 3))), None);
        assert_eq!(current(&found, &selected((0, 3), (0, 4))), None);
        assert_eq!(current(&found, &selected((0, 0), (0, 5))), None);
    }

    #[test]
    fn only_the_places_on_the_lines_in_view_are_handed_out_for_drawing() {
        let buffer = Buffer::new("ab\n\nab ab\nab\n\nab");
        let found = find_all(&buffer, &query("ab")).matches;
        let lines_of = |lines: Range<usize>| in_lines(&found, lines).iter().map(|place| place.start.line).collect::<Vec<_>>();
        assert_eq!(lines_of(0..6), [0, 2, 2, 3, 5]);
        assert_eq!(lines_of(2..4), [2, 2, 3]);
        assert_eq!(lines_of(1..2), []);
        assert_eq!(lines_of(4..9), [5]);
        assert_eq!(lines_of(6..9), []);
        assert_eq!(lines_of(3..3), []);
    }

    #[test]
    fn only_the_places_in_the_columns_in_view_are_handed_out_for_drawing() {
        // One long line with a place every ten bytes: at 0, 10, 20, ... 90.
        let buffer = Buffer::new(&"ab________".repeat(10));
        let found = find_all(&buffer, &query("ab")).matches;
        let starts = |first: usize, last: usize| in_columns(&found, first, last).iter().map(|place| place.start.col).collect::<Vec<_>>();
        assert_eq!(starts(0, 100), [0, 10, 20, 30, 40, 50, 60, 70, 80, 90]);
        assert_eq!(starts(25, 55), [30, 40, 50]);
        // A place that is cut by the edge of the view still counts, at either edge.
        assert_eq!(starts(11, 30), [10, 20, 30]);
        assert_eq!(starts(12, 29), [10, 20]);
        assert_eq!(starts(13, 19), []);
        assert_eq!(starts(95, 400), []);
        assert_eq!(in_columns(&[], 0, 10), []);
    }

    #[test]
    fn one_line_of_selected_text_becomes_the_search_text() {
        let buffer = Buffer::new("let total = 日本\nnext line");
        let selected = |from: (usize, usize), to: (usize, usize)| Selection { anchor: Pos::new(from.0, from.1), head: Pos::new(to.0, to.1) };
        assert_eq!(selected_line(&buffer, &selected((0, 4), (0, 9))).as_deref(), Some("total"));
        // Selected from right to left, it is the same text.
        assert_eq!(selected_line(&buffer, &selected((0, 9), (0, 4))).as_deref(), Some("total"));
        assert_eq!(selected_line(&buffer, &selected((0, 12), (0, 18))).as_deref(), Some("日本"));
        // Nothing selected, or more than one line: the search text stays what it was.
        assert_eq!(selected_line(&buffer, &Selection::at(Pos::new(0, 4))), None);
        assert_eq!(selected_line(&buffer, &selected((0, 4), (1, 4))), None);
        // A whole line picked with three clicks reaches into the next line.
        assert_eq!(selected_line(&buffer, &selected((0, 0), (1, 0))), None);
    }

    #[test]
    fn replace_all_is_one_undo_step() {
        let before = "let name = 1\nprint(name)\n\nrename(name, Name)";
        let mut buffer = Buffer::new(before);
        // Some typing first, so that there is a step before it to keep apart from.
        let end = buffer.insert(Pos::new(0, 12), "0");
        buffer.insert(end, "0");
        let typed = buffer.text();
        let steps = buffer.history_len();
        assert_eq!(replace_all(&mut buffer, &query("name"), "title"), 5);
        assert_eq!(buffer.text(), "let title = 100\nprint(title)\n\nretitle(title, title)");
        assert_eq!(buffer.history_len(), steps + 1);
        // One undo brings every place back, and nothing else with it.
        buffer.undo();
        assert_eq!(buffer.text(), typed);
        buffer.redo();
        assert_eq!(buffer.text(), "let title = 100\nprint(title)\n\nretitle(title, title)");
        // The typing before it is a step of its own.
        buffer.undo();
        buffer.undo();
        assert_eq!(buffer.text(), before);
    }

    #[test]
    fn replace_all_keeps_to_the_switches_and_counts_past_ten_thousand() {
        let mut buffer = Buffer::new("cat Cat category");
        assert_eq!(replace_all(&mut buffer, &Query { exact_case: true, ..word("cat") }, "dog"), 1);
        assert_eq!(buffer.text(), "dog Cat category");
        // Nothing found: nothing changes, and there is nothing to undo.
        let steps = buffer.history_len();
        assert_eq!(replace_all(&mut buffer, &query("bird"), "x"), 0);
        assert_eq!(replace_all(&mut buffer, &query(""), "x"), 0);
        assert_eq!((buffer.text().as_str(), buffer.history_len()), ("dog Cat category", steps));
        // The new text may hold the old one: each place is exchanged once, not again and again.
        let mut buffer = Buffer::new("a a");
        assert_eq!(replace_all(&mut buffer, &query("a"), "aa"), 2);
        assert_eq!(buffer.text(), "aa aa");
        // With nothing, the places are simply taken out. Letters of several bytes around them stay whole.
        let mut buffer = Buffer::new("é-日本-😀\n-");
        assert_eq!(replace_all(&mut buffer, &query("-"), ""), 3);
        assert_eq!(buffer.text(), "é日本😀\n");
        buffer.undo();
        assert_eq!(buffer.text(), "é-日本-😀\n-");
        // More places than the search lists: all of them are exchanged.
        let mut buffer = Buffer::new(&"x\n".repeat(MOST_MATCHES + 5));
        assert_eq!(replace_all(&mut buffer, &query("x"), "yz"), MOST_MATCHES + 5);
        assert_eq!(buffer.text(), "yz\n".repeat(MOST_MATCHES + 5));
        buffer.undo();
        assert_eq!(buffer.text(), "x\n".repeat(MOST_MATCHES + 5));
    }

    #[test]
    fn replace_all_in_a_file_of_fifty_thousand_lines_does_not_hold_up_the_window() {
        // The places are in the first half only. That is the hard case: the lines of the
        // second half must not be moved along once for every line put in before them.
        let line = |i: usize| if i < 25_000 { format!("    let value_{i} = old(input, {i});") } else { format!("    let other_{i} = keep(input, {i});") };
        let text: String = (0..50_000).map(|i| line(i) + "\n").collect();
        let mut buffer = Buffer::new(&text);
        let start = std::time::Instant::now();
        assert_eq!(replace_all(&mut buffer, &query("old("), "new_name("), 25_000);
        let replaced = start.elapsed();
        assert_eq!(buffer.line(24_999), "    let value_24999 = new_name(input, 24999);");
        assert_eq!(buffer.line(25_000), "    let other_25000 = keep(input, 25000);");
        let start = std::time::Instant::now();
        buffer.undo();
        let undone = start.elapsed();
        assert_eq!(buffer.text(), text);
        eprintln!("replace all in 50,000 lines: {replaced:?}, undo: {undone:?}");
        // A loose limit again; what was measured is far below it.
        for took in [replaced, undone] {
            assert!(took.as_millis() < 1000, "it took {took:?}");
        }
    }

    #[test]
    fn replace_goes_to_a_place_first_and_replaces_it_on_the_next_press() {
        let mut buffer = Buffer::new("one cat, two cats\nno cat");
        let mut search = Search::new(query("cat"));
        let place = |line: usize, from: usize, to: usize| Selection { anchor: Pos::new(line, from), head: Pos::new(line, to) };
        // The cursor is at the top, on no place: the first press only goes to the first place.
        let step = search.replace_step(&mut buffer, &Selection::at(Pos::new(0, 0)), "dog");
        assert_eq!(step, ReplaceStep { replaced: false, selection: place(0, 4, 7) });
        assert_eq!(buffer.text(), "one cat, two cats\nno cat");
        // The second press replaces it and goes on to the next place.
        let step = search.replace_step(&mut buffer, &step.selection, "dog");
        assert_eq!(step, ReplaceStep { replaced: true, selection: place(0, 13, 16) });
        assert_eq!(buffer.text(), "one dog, two cats\nno cat");
        // A selection that is only part of a place is not on it: the place is gone to, and
        // only the press after that replaces it.
        let step = search.replace_step(&mut buffer, &place(0, 13, 15), "dog");
        assert_eq!(step, ReplaceStep { replaced: false, selection: place(0, 13, 16) });
        assert_eq!(buffer.text(), "one dog, two cats\nno cat");
        let step = search.replace_step(&mut buffer, &step.selection, "dog");
        assert_eq!(step, ReplaceStep { replaced: true, selection: place(1, 3, 6) });
        assert_eq!(buffer.text(), "one dog, two dogs\nno cat");
        // Replacing the very last one leaves the cursor behind the new text.
        let step = search.replace_step(&mut buffer, &step.selection, "dog");
        assert_eq!(step, ReplaceStep { replaced: true, selection: Selection::at(Pos::new(1, 6)) });
        assert_eq!(buffer.text(), "one dog, two dogs\nno dog");
        // With nothing left to find, a press changes nothing.
        let steps = buffer.history_len();
        let step = search.replace_step(&mut buffer, &step.selection, "dog");
        assert_eq!(step, ReplaceStep { replaced: false, selection: Selection::at(Pos::new(1, 6)) });
        assert_eq!(buffer.history_len(), steps);
        // Every press that replaced is an undo step of its own.
        assert_eq!(steps, 3);
        buffer.undo();
        assert_eq!(buffer.text(), "one dog, two dogs\nno cat");
        // Replacing the last place goes round to one that is left before it.
        let mut buffer = Buffer::new("cat cat");
        let step = Search::new(query("cat")).replace_step(&mut buffer, &place(0, 4, 7), "dog");
        assert_eq!(step, ReplaceStep { replaced: true, selection: place(0, 0, 3) });
        assert_eq!(buffer.text(), "cat dog");
    }

    #[test]
    fn a_new_text_that_holds_the_old_one_is_not_replaced_again_in_the_same_round() {
        let mut buffer = Buffer::new("a b a");
        let mut search = Search::new(query("a"));
        let mut selection = Selection::at(Pos::new(0, 0));
        // Go to the first place, then replace twice: once for each "a" that was there.
        for _ in 0..3 {
            selection = search.replace_step(&mut buffer, &selection, "aa").selection;
        }
        assert_eq!(buffer.text(), "aa b aa");
        // Typing right after a replacement does not become part of its undo step.
        let mut buffer = Buffer::new("x.");
        let mut search = Search::new(query("x"));
        let on_it = Selection { anchor: Pos::new(0, 0), head: Pos::new(0, 1) };
        let step = search.replace_step(&mut buffer, &on_it, "y");
        buffer.insert(step.selection.head, "z");
        assert_eq!(buffer.text(), "yz.");
        buffer.undo();
        assert_eq!(buffer.text(), "y.");
        buffer.undo();
        assert_eq!(buffer.text(), "x.");
    }

    #[test]
    fn going_to_a_place_from_the_selection_goes_round_at_the_ends() {
        let buffer = Buffer::new("ab ab\nab");
        let mut search = Search::new(query("ab"));
        let cols = |place: Option<Range<Pos>>| place.map(|place| (place.start.line, place.start.col, place.end.col));
        let on = |line: usize, from: usize, to: usize| Selection { anchor: Pos::new(line, from), head: Pos::new(line, to) };
        // From the last place, next is the first; from the first, previous is the last.
        assert_eq!(cols(search.step(&buffer, &on(1, 0, 2), Go::Next)), Some((0, 0, 2)));
        assert_eq!(cols(search.step(&buffer, &on(0, 0, 2), Go::Previous)), Some((1, 0, 2)));
        assert_eq!(cols(search.step(&buffer, &on(0, 0, 2), Go::Next)), Some((0, 3, 5)));
        // While the text looked for is typed, the place the cursor is on stays the chosen one.
        assert_eq!(cols(search.step(&buffer, &on(0, 3, 5), Go::FromCursor)), Some((0, 3, 5)));
        assert_eq!(cols(search.step(&buffer, &Selection::at(Pos::new(0, 1)), Go::FromCursor)), Some((0, 3, 5)));
        // Found nowhere: there is nowhere to go.
        assert_eq!(Search::new(query("zz")).step(&buffer, &on(0, 0, 2), Go::Next), None);
    }

    #[test]
    fn the_text_is_searched_again_only_when_it_has_changed() {
        let mut buffer = Buffer::new("one two one");
        let mut search = Search::new(query("one"));
        assert_eq!(search.searches(), 0);
        // Asked many times, as the screen does on every frame: searched once.
        for _ in 0..100 {
            assert_eq!(search.found(&buffer).matches.len(), 2);
        }
        assert_eq!(search.searches(), 1);
        // The text changes: the next look searches again, and only that one.
        buffer.insert(Pos::new(0, 11), " one");
        assert_eq!(search.found(&buffer).matches.len(), 3);
        assert_eq!(search.found(&buffer).matches.len(), 3);
        assert_eq!(search.searches(), 2);
        // Undo is a change of the text too.
        buffer.undo();
        assert_eq!(search.found(&buffer).matches.len(), 2);
        assert_eq!(search.searches(), 3);
    }

    #[test]
    fn a_file_of_fifty_thousand_lines_is_searched_in_a_blink() {
        // Lines like those of a program, about 40 letters each: some two million letters.
        let line = |i: usize| format!("    let value_{i} = compute(input, {i}) + Offset; // note");
        let text: String = (0..50_000).map(|i| line(i) + "\n").collect();
        let buffer = Buffer::new(&text);
        let timed = |query: &Query| {
            let start = std::time::Instant::now();
            let found = find_all(&buffer, query);
            (found, start.elapsed())
        };
        // Found on every line, so the search stops at 10,000 places.
        let (found, common) = timed(&query("value"));
        assert!(found.more);
        // Found once, on the last line, so every line is walked through to its end.
        let (found, rare) = timed(&query("VALUE_49999 "));
        assert_eq!(found.matches.len(), 1);
        // Found nowhere, although its first letter is on every line.
        let (found, nowhere) = timed(&word("offse"));
        assert!(found.matches.is_empty());
        eprintln!("searching 50,000 lines: common {common:?}, rare {rare:?}, nowhere {nowhere:?}");
        // A loose limit, so that a busy machine does not fail the test. What was measured is
        // far below it (see DESIGN.md, "Find and replace in the editor").
        for took in [common, rare, nowhere] {
            assert!(took.as_millis() < 500, "a search took {took:?}");
        }
    }

    #[test]
    fn a_whole_word_can_stand_next_to_signs_that_are_not_plain_english() {
        // Curly quotes, a long dash, three dots in one sign, a space that does not break.
        assert_eq!(places("“cat” — cat… cat\u{a0}cat", &word("cat")).len(), 4);
        // Letters of other writings are still letters: no whole word here.
        assert_eq!(places("écat caté 日cat cat日", &word("cat")), []);
        assert_eq!(places("日本 日本語", &word("日本")), [(0, 0, 6)]);
    }

    /// A text with one `value` on each of `lines` lines: more places than are listed.
    fn many_places(lines: usize) -> Buffer {
        Buffer::new(&vec!["x = value"; lines].join("\n"))
    }

    fn at(line: usize) -> Selection {
        Selection::at(Pos::new(line, 0))
    }

    #[test]
    fn far_down_a_file_full_of_places_the_next_one_is_the_one_below_the_cursor() {
        let buffer = many_places(MOST_MATCHES + 2000);
        let mut search = Search::new(query("value"));
        assert!(search.found(&buffer).more);
        let last = MOST_MATCHES + 1999;
        // Below the end of the list: on to the place on this line, not back to the top.
        assert_eq!(search.step(&buffer, &at(11_000), Go::FromCursor).unwrap().start, Pos::new(11_000, 4));
        let on_it = Selection { anchor: Pos::new(11_000, 4), head: Pos::new(11_000, 9) };
        assert_eq!(search.step(&buffer, &on_it, Go::Next).unwrap().start, Pos::new(11_001, 4));
        assert_eq!(search.step(&buffer, &on_it, Go::Previous).unwrap().start, Pos::new(10_999, 4));
        // After the very last place comes the first; before the first, the very last (not
        // the last one listed).
        let on_last = Selection { anchor: Pos::new(last, 4), head: Pos::new(last, 9) };
        assert_eq!(search.step(&buffer, &on_last, Go::Next).unwrap().start, Pos::new(0, 4));
        assert_eq!(search.step(&buffer, &at(0), Go::Previous).unwrap().start, Pos::new(last, 4));
        // Among the listed places nothing is different.
        assert_eq!(search.step(&buffer, &at(5), Go::FromCursor).unwrap().start, Pos::new(5, 4));
        // All of that without searching the text again.
        assert_eq!(search.searches(), 1);
    }

    #[test]
    fn places_past_the_end_of_the_list_are_marked_and_can_be_replaced() {
        let mut buffer = many_places(MOST_MATCHES + 2000);
        let mut search = Search::new(query("value"));
        // Marked: ten lines far down have their ten places; so have ten lines near the top.
        assert_eq!(search.in_lines(&buffer, 11_000..11_010).len(), 10);
        assert_eq!(search.in_lines(&buffer, 11_000..11_010)[0], Pos::new(11_000, 4)..Pos::new(11_000, 9));
        assert_eq!(search.in_lines(&buffer, 100..110).len(), 10);
        // Lines past the end of the text have none.
        assert_eq!(search.in_lines(&buffer, 20_000..20_010), []);
        // Replaced: with the selection on such a place, Replace puts the new text there and
        // goes to the place below.
        let on_it = Selection { anchor: Pos::new(11_000, 4), head: Pos::new(11_000, 9) };
        let step = search.replace_step(&mut buffer, &on_it, "number");
        assert!(step.replaced);
        assert_eq!(buffer.line(11_000), "x = number");
        assert_eq!(step.selection.range(), Pos::new(11_001, 4)..Pos::new(11_001, 9));
        // A selection that is on no place is only moved on, as everywhere.
        let step = search.replace_step(&mut buffer, &at(11_500), "number");
        assert!(!step.replaced);
        assert_eq!(step.selection.range(), Pos::new(11_500, 4)..Pos::new(11_500, 9));
    }

    #[test]
    fn a_selection_with_a_tab_in_it_is_not_taken_as_the_text_to_look_for() {
        let buffer = Buffer::new("a\tb = 1\n\tfoo()");
        let select = |from: (usize, usize), to: (usize, usize)| Selection { anchor: Pos::new(from.0, from.1), head: Pos::new(to.0, to.1) };
        // Plain letters on one line: taken.
        assert_eq!(selected_line(&buffer, &select((1, 1), (1, 4))), Some("foo".to_string()));
        // With a tab in it: not taken (the input would turn the tab into a space).
        assert_eq!(selected_line(&buffer, &select((0, 0), (0, 3))), None);
        assert_eq!(selected_line(&buffer, &select((1, 0), (1, 4))), None);
    }
}
