//! Cursor movement. Pure functions: a buffer and a position in, a position out.

use std::ops::Range;

use text::{Buffer, Pos};

mod jumps;
pub use jumps::{Jumps, Origin};

pub fn left(buf: &Buffer, pos: Pos) -> Pos {
    let pos = buf.clamp(pos);
    if pos.col > 0 {
        let line = buf.line(pos.line);
        let mut col = pos.col - 1;
        while !line.is_char_boundary(col) {
            col -= 1;
        }
        Pos::new(pos.line, col)
    } else if pos.line > 0 {
        Pos::new(pos.line - 1, buf.line(pos.line - 1).len())
    } else {
        pos
    }
}

pub fn right(buf: &Buffer, pos: Pos) -> Pos {
    let pos = buf.clamp(pos);
    let line = buf.line(pos.line);
    if pos.col < line.len() {
        let mut col = pos.col + 1;
        while !line.is_char_boundary(col) {
            col += 1;
        }
        Pos::new(pos.line, col)
    } else if pos.line + 1 < buf.line_count() {
        Pos::new(pos.line + 1, 0)
    } else {
        pos
    }
}

/// `goal_col` is the column the cursor wants to be in, kept while moving over shorter lines.
pub fn up(buf: &Buffer, pos: Pos, goal_col: usize) -> Pos {
    if pos.line == 0 { Pos::new(0, 0) } else { buf.clamp(Pos::new(pos.line - 1, goal_col)) }
}

pub fn down(buf: &Buffer, pos: Pos, goal_col: usize) -> Pos {
    let pos = buf.clamp(pos);
    if pos.line + 1 >= buf.line_count() {
        Pos::new(pos.line, buf.line(pos.line).len())
    } else {
        buf.clamp(Pos::new(pos.line + 1, goal_col))
    }
}

/// Home key: first non-blank character of the line, or column 0 if already there.
pub fn line_start_smart(buf: &Buffer, pos: Pos) -> Pos {
    let pos = buf.clamp(pos);
    let line = buf.line(pos.line);
    let first = line.len() - line.trim_start().len();
    if pos.col == first { Pos::new(pos.line, 0) } else { Pos::new(pos.line, first) }
}

/// Number of characters before byte offset `col` (clamped to the line).
pub fn col_to_chars(line: &str, col: usize) -> usize {
    let mut col = col.min(line.len());
    while !line.is_char_boundary(col) {
        col -= 1;
    }
    line[..col].chars().count()
}

/// Byte offset of character number `chars`, or the line length if the line is shorter.
pub fn chars_to_col(line: &str, chars: usize) -> usize {
    line.char_indices().nth(chars).map_or(line.len(), |(i, _)| i)
}

/// Like `up`, but the goal is a character column, so it works across non-ASCII lines.
pub fn up_chars(buf: &Buffer, pos: Pos, goal_chars: usize) -> Pos {
    let pos = buf.clamp(pos);
    if pos.line == 0 {
        Pos::new(0, 0)
    } else {
        let line = pos.line - 1;
        Pos::new(line, chars_to_col(buf.line(line), goal_chars))
    }
}

/// Like `down`, but the goal is a character column.
pub fn down_chars(buf: &Buffer, pos: Pos, goal_chars: usize) -> Pos {
    let pos = buf.clamp(pos);
    if pos.line + 1 >= buf.line_count() {
        Pos::new(pos.line, buf.line(pos.line).len())
    } else {
        let line = pos.line + 1;
        Pos::new(line, chars_to_col(buf.line(line), goal_chars))
    }
}

pub fn line_start(_buf: &Buffer, pos: Pos) -> Pos {
    Pos::new(pos.line, 0)
}

pub fn line_end(buf: &Buffer, pos: Pos) -> Pos {
    let pos = buf.clamp(pos);
    Pos::new(pos.line, buf.line(pos.line).len())
}

pub fn doc_start(_buf: &Buffer, _pos: Pos) -> Pos {
    Pos::new(0, 0)
}

pub fn doc_end(buf: &Buffer, _pos: Pos) -> Pos {
    let line = buf.line_count() - 1;
    Pos::new(line, buf.line(line).len())
}

/// What kind of character this is, for word movement.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Space,
    /// Letters, digits, underscore. Any non-ASCII character counts too,
    /// so scripts with combining marks (Devanagari and the like) stay one word.
    Word,
    Punct,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' || !c.is_ascii() {
        Class::Word
    } else {
        Class::Punct
    }
}

/// The character starting at byte `col`, if any.
fn char_after(line: &str, col: usize) -> Option<char> {
    line[col..].chars().next()
}

/// The character ending at byte `col`, if any.
fn char_before(line: &str, col: usize) -> Option<char> {
    line[..col].chars().next_back()
}

/// Moves right from `col` while characters are of class `k`.
fn skip_right(line: &str, mut col: usize, k: Class) -> usize {
    while let Some(c) = char_after(line, col) {
        if class(c) != k {
            break;
        }
        col += c.len_utf8();
    }
    col
}

/// Moves left from `col` while characters are of class `k`.
fn skip_left(line: &str, mut col: usize, k: Class) -> usize {
    while let Some(c) = char_before(line, col) {
        if class(c) != k {
            break;
        }
        col -= c.len_utf8();
    }
    col
}

/// Start of the word before `pos` (alt+left). Skips whitespace, then one run of
/// word characters or one run of punctuation. At a line start, goes to the end of the previous line.
pub fn word_left(buf: &Buffer, pos: Pos) -> Pos {
    let pos = buf.clamp(pos);
    if pos.col == 0 {
        return left(buf, pos);
    }
    let line = buf.line(pos.line);
    let col = skip_left(line, pos.col, Class::Space);
    let col = match char_before(line, col) {
        Some(c) => skip_left(line, col, class(c)),
        None => col,
    };
    Pos::new(pos.line, col)
}

/// End of the word after `pos` (alt+right). Skips whitespace, then one run of
/// word characters or one run of punctuation. At a line end, goes to the start of the next line.
pub fn word_right(buf: &Buffer, pos: Pos) -> Pos {
    let pos = buf.clamp(pos);
    let line = buf.line(pos.line);
    if pos.col == line.len() {
        return right(buf, pos);
    }
    let col = skip_right(line, pos.col, Class::Space);
    let col = match char_after(line, col) {
        Some(c) => skip_right(line, col, class(c)),
        None => col,
    };
    Pos::new(pos.line, col)
}

/// The run under `pos` for double-click: a word, a punctuation run or a whitespace run.
/// Uses the character after `pos`, or the one before it at the line end. Empty on an empty line.
pub fn word_at(buf: &Buffer, pos: Pos) -> Range<Pos> {
    let pos = buf.clamp(pos);
    let line = buf.line(pos.line);
    let k = match char_after(line, pos.col).or_else(|| char_before(line, pos.col)) {
        Some(c) => class(c),
        None => return pos..pos,
    };
    let start = skip_left(line, pos.col, k);
    let end = skip_right(line, pos.col, k);
    Pos::new(pos.line, start)..Pos::new(pos.line, end)
}

/// Where the word begins that is being typed, with the cursor at `pos`: the letters, digits
/// and underscores right before it. `pos` itself when there are none.
pub fn word_start(buf: &Buffer, pos: Pos) -> Pos {
    let pos = buf.clamp(pos);
    Pos::new(pos.line, skip_left(buf.line(pos.line), pos.col, Class::Word))
}

/// The name that `pos` is in or touches, for looking it up. None where there is no name:
/// between spaces, on signs, on a number.
pub fn name_at(buf: &Buffer, pos: Pos) -> Option<Range<Pos>> {
    let pos = buf.clamp(pos);
    let line = buf.line(pos.line);
    let start = skip_left(line, pos.col, Class::Word);
    let end = skip_right(line, pos.col, Class::Word);
    let is_name = char_after(line, start).is_some_and(|first| start < end && !first.is_ascii_digit());
    is_name.then(|| Pos::new(pos.line, start)..Pos::new(pos.line, end))
}

#[cfg(test)]
mod tests;
