//! What a program printed, kept as lines ready to show.
//!
//! Programs do not print tidy lines. Text arrives in pieces that end anywhere; a carriage
//! return means "write this line again" (progress bars); and many tools add escape sequences
//! for colour, which are noise outside a terminal. `Log` sorts that out.

use std::collections::VecDeque;

/// One line of output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    /// The line came on the error stream.
    pub is_error: bool,
}

/// A tab moves to the next multiple of this many letters.
const TAB: usize = 8;
/// The longest a line gets, in letters. A program that never ends its line would otherwise
/// build one line without end; what does not fit goes on the next line.
const LINE_LIMIT: usize = 2000;
/// How much text is kept in all, in bytes, however many lines it is.
const ROOM: usize = 8 * 1024 * 1024;

pub struct Log {
    lines: VecDeque<Line>,
    /// The last line has no line end yet: the next text goes on it.
    open: bool,
    /// A carriage return was seen: the next text starts the open line over.
    restart: bool,
    /// The start of an escape sequence, while the rest has not arrived.
    escape: String,
    /// How many lines are kept, and how many bytes of text. Older lines are dropped, so a
    /// program that prints for ever cannot fill the memory.
    limit: usize,
    room: usize,
    /// How many bytes of text the lines hold now.
    bytes: usize,
    /// How many letters the open line has.
    width: usize,
    dropped: usize,
}

impl Log {
    /// A log that keeps the newest `limit` lines.
    pub fn new(limit: usize) -> Self {
        Self::with_room(limit, ROOM)
    }

    /// A log that keeps the newest `limit` lines, and no more than `room` bytes of text.
    pub fn with_room(limit: usize, room: usize) -> Self {
        Self { lines: VecDeque::new(), open: false, restart: false, escape: String::new(), limit: limit.max(1), room, bytes: 0, width: 0, dropped: 0 }
    }

    /// Adds a piece of output, from the normal stream or from the error stream.
    pub fn push(&mut self, text: &str, is_error: bool) {
        for c in text.chars() {
            if !self.escape.is_empty() {
                self.escape.push(c);
                if escape_is_complete(&self.escape) {
                    self.escape.clear();
                }
                continue;
            }
            match c {
                '\u{1b}' => self.escape.push(c),
                '\n' => {
                    // A line end closes the open line; with none open, it is an empty line.
                    if !self.open {
                        self.lines.push_back(Line { text: String::new(), is_error });
                    }
                    self.open = false;
                    self.restart = false;
                }
                '\r' => self.restart = self.open,
                c => {
                    // The two streams never share a line.
                    if self.open && self.lines.back().is_some_and(|line| line.is_error != is_error) {
                        self.open = false;
                        self.restart = false;
                    }
                    // A line that is full goes on as a new line.
                    if self.open && self.width >= LINE_LIMIT && !self.restart {
                        self.open = false;
                    }
                    if !self.open {
                        self.lines.push_back(Line { text: String::new(), is_error });
                        self.open = true;
                        self.width = 0;
                    }
                    let Some(line) = self.lines.back_mut() else { continue };
                    if self.restart {
                        self.bytes -= line.text.len();
                        line.text.clear();
                        self.width = 0;
                        self.restart = false;
                    }
                    match c {
                        '\t' => {
                            let spaces = TAB - self.width % TAB;
                            line.text.extend(std::iter::repeat_n(' ', spaces));
                            self.width += spaces;
                            self.bytes += spaces;
                        }
                        // Other control characters (bell, backspace) draw nothing.
                        c if c.is_control() => {}
                        c => {
                            line.text.push(c);
                            self.width += 1;
                            self.bytes += c.len_utf8();
                        }
                    }
                }
            }
        }
        // The oldest lines make room; the newest line always stays.
        while self.lines.len() > self.limit || (self.bytes > self.room && self.lines.len() > 1) {
            if let Some(line) = self.lines.pop_front() {
                self.bytes -= line.text.len();
            }
            self.dropped += 1;
        }
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn line(&self, index: usize) -> Option<&Line> {
        self.lines.get(index)
    }

    /// How many of the oldest lines were dropped to stay within the limit.
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    pub fn clear(&mut self) {
        *self = Self::with_room(self.limit, self.room);
    }
}

/// Whether an escape sequence (starting with the escape character) has reached its end.
fn escape_is_complete(sequence: &str) -> bool {
    let mut chars = sequence.chars().skip(1);
    match chars.next() {
        None => false,
        // Colour and cursor commands: ESC [ ... and one final letter or sign.
        Some('[') => chars.last().is_some_and(|c| ('\u{40}'..='\u{7e}').contains(&c)),
        // Titles and links: ESC ] ... ended by a bell, or by ESC \.
        Some(']') => sequence.ends_with('\u{7}') || sequence.ends_with("\u{1b}\\"),
        // Choosing a character set and a few others take one more character: ESC ( B.
        Some('(' | ')' | '*' | '+' | '#' | '%' | ' ') => sequence.chars().count() >= 3,
        // Every other escape is two characters long.
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(log: &Log) -> Vec<String> {
        (0..log.len()).map(|i| log.line(i).unwrap().text.clone()).collect()
    }

    #[test]
    fn pieces_that_end_anywhere_become_whole_lines() {
        let mut log = Log::new(100);
        log.push("one\ntw", false);
        assert_eq!(shown(&log), ["one", "tw"]);
        log.push("o\n\nfour", false);
        assert_eq!(shown(&log), ["one", "two", "", "four"]);
        log.push("\n", false);
        assert_eq!(shown(&log), ["one", "two", "", "four"]);
        // Windows line ends are one line end, also when cut in the middle.
        log.push("five\r", false);
        log.push("\nsix\r\n", false);
        assert_eq!(shown(&log), ["one", "two", "", "four", "five", "six"]);
    }

    #[test]
    fn a_carriage_return_writes_the_line_again() {
        let mut log = Log::new(100);
        log.push("10%\r50%\r", false);
        log.push("100%\ndone\n", false);
        assert_eq!(shown(&log), ["100%", "done"]);
    }

    #[test]
    fn colour_codes_are_left_out_even_when_cut_in_pieces() {
        let mut log = Log::new(100);
        log.push("\u{1b}[1;31merror\u{1b}[0m: bad\n", true);
        log.push("ok \u{1b}[3", false);
        log.push("2mgreen\u{1b}[0m\n", false);
        log.push("\u{1b}]0;window title\u{7}after title\n", false);
        log.push("a\u{1b}(Bb\u{8}\u{7}c\n", false);
        assert_eq!(shown(&log), ["error: bad", "ok green", "after title", "abc"]);
        assert!(log.line(0).unwrap().is_error);
        assert!(!log.line(1).unwrap().is_error);
    }

    #[test]
    fn the_two_streams_never_share_a_line() {
        let mut log = Log::new(100);
        log.push("working...", false);
        log.push("warning: slow\n", true);
        log.push(" done\n", false);
        assert_eq!(shown(&log), ["working...", "warning: slow", " done"]);
        assert_eq!((0..3).map(|i| log.line(i).unwrap().is_error).collect::<Vec<_>>(), [false, true, false]);
    }

    #[test]
    fn tabs_line_up() {
        let mut log = Log::new(100);
        log.push("a\tb\n\tc\n12345678\tx\n", false);
        assert_eq!(shown(&log), ["a       b", "        c", "12345678        x"]);
    }

    #[test]
    fn output_without_a_line_end_is_cut_into_lines() {
        let mut log = Log::new(100);
        for _ in 0..5 {
            log.push(&".".repeat(1000), false);
        }
        // Five thousand dots and never a line end: lines of two thousand, not one of five.
        assert_eq!(shown(&log).iter().map(String::len).collect::<Vec<_>>(), [2000, 2000, 1000]);
        log.push("\nnext\n", false);
        assert_eq!(shown(&log)[3], "next");
        // A progress bar that keeps rewriting its line stays one line.
        let mut log = Log::new(100);
        for i in 0..5000 {
            log.push(&format!("\r{i} of 5000"), false);
        }
        assert_eq!(shown(&log), ["4999 of 5000"]);
    }

    #[test]
    fn the_text_kept_has_a_largest_size_whatever_the_number_of_lines() {
        // Room for a thousand letters: of fifty lines of a hundred, the newest ten stay.
        let mut log = Log::with_room(10_000, 1000);
        for i in 0..50 {
            log.push(&format!("{i:0>99}\n"), false);
        }
        assert_eq!(log.len(), 10);
        assert_eq!(log.dropped(), 40);
        assert!(log.line(9).unwrap().text.ends_with("49"));
        // One line larger than the room is still shown.
        let mut log = Log::with_room(10_000, 10);
        log.push("a line longer than the room\n", false);
        assert_eq!(shown(&log), ["a line longer than the room"]);
    }

    #[test]
    fn only_the_newest_lines_are_kept() {
        let mut log = Log::new(3);
        for i in 0..10 {
            log.push(&format!("line {i}\n"), false);
        }
        assert_eq!(shown(&log), ["line 7", "line 8", "line 9"]);
        assert_eq!(log.dropped(), 7);
        log.clear();
        assert!(log.is_empty());
        assert_eq!(log.dropped(), 0);
        log.push("fresh", false);
        assert_eq!(shown(&log), ["fresh"]);
    }
}
