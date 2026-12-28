//! Thousands of changes thrown by chance, made to the buffer and to the simple one it has
//! replaced. After every single one the two must agree.

use crate::dice::Dice;
use crate::find::{Query, find_all, replace_all};
use crate::old_buffer::OldBuffer;
use crate::{Buffer, Pos, Snapshot};

/// What is typed and pasted: letters of one to four bytes, spaces, line ends, a stray CR.
const BITS: [&str; 14] = ["a", "Z", " ", "é", "日", "😀", "e\u{301}", "\n", "x\ny", "\n\n", "né😀w\n", "नमस्ते", "a\rb", "\r\n"];

/// The texts it starts from.
fn starts() -> Vec<String> {
    let usual: String = (0..400).map(|i| format!("{}line {i} é日😀\n", " ".repeat(i % 7 * 4))).collect();
    vec![
        String::new(),
        "one line without an end".into(),
        "a\n\n\nb\n".into(),
        "windows\r\nline ends\r\n\r\nhere\r\n".into(),
        "mixed\r\nline\nends\r\nno last one".into(),
        usual.trim_end().into(),
        usual.replace('\n', "\r\n"),
        // One line far longer than a leaf, alone and between usual ones.
        "function(é){😀};".repeat(1500),
        format!("{usual}{}\n{usual}", "日本,".repeat(4000)),
    ]
}

/// The two buffers, and the cursor of somebody who types in them.
struct Pair {
    new: Buffer,
    old: OldBuffer,
    cursor: Pos,
    dice: Dice,
}

impl Pair {
    /// A place anywhere in the text; now and then one that is not valid.
    fn anywhere(&mut self) -> Pos {
        let line = self.dice.below(self.old.line_count() + 1);
        let len = if line < self.old.line_count() { self.old.line(line).len() } else { 9 };
        Pos::new(line, self.dice.below(len + 3))
    }

    /// A place not far behind `from`, or now and then anywhere.
    fn near(&mut self, from: Pos) -> Pos {
        match self.dice.below(12) {
            0 => self.anywhere(),
            1..=3 => Pos::new(from.line + self.dice.below(4), self.dice.below(20)),
            _ => Pos::new(from.line, from.col + self.dice.below(12)),
        }
    }

    fn bit(&mut self) -> String {
        match self.dice.below(40) {
            // A paste: many lines, or a lot without any line end.
            0 => "pasted é\n".repeat(self.dice.below(120)),
            1 => "日x".repeat(self.dice.below(1500)),
            _ => BITS[self.dice.below(BITS.len())].to_string(),
        }
    }

    /// Does one thing to both, and compares what they answer.
    fn step(&mut self) {
        match self.dice.below(20) {
            // Typing goes on where the cursor is, as at a keyboard: that is what joins the
            // undo groups.
            0..=6 => {
                let (at, bit) = (self.cursor, self.bit());
                self.put(|new| new.insert(at, &bit), |old| old.insert(at, &bit));
            }
            // Backspace, and the Delete key.
            7..=9 => {
                let from = self.new.clamp(Pos::new(self.cursor.line, self.cursor.col.saturating_sub(1)));
                self.take(from, self.cursor);
                self.cursor = from;
            }
            10 | 11 => self.take(self.cursor, Pos::new(self.cursor.line, self.cursor.col + 1)),
            12 => {
                let from = self.anywhere();
                let to = self.near(from);
                self.take(from, to);
                self.cursor = self.new.clamp(from);
            }
            13 => {
                let from = self.anywhere();
                let (to, bit) = (self.near(from), self.bit());
                self.put(|new| new.replace(from..to, &bit), |old| old.replace(from..to, &bit));
            }
            14 => {
                let changes: Vec<_> = (0..self.dice.below(4)).map(|_| (self.anywhere()..self.anywhere(), self.bit())).collect();
                self.new.replace_in_turn(&changes);
                self.old.replace_in_turn(&changes);
            }
            15 | 16 => {
                let (new, old) = (self.new.undo(), self.old.undo());
                assert_eq!(new, old, "the cursor after an undo");
                self.cursor = self.new.clamp(new.unwrap_or(self.cursor));
            }
            17 => {
                let (new, old) = (self.new.redo(), self.old.redo());
                assert_eq!(new, old, "the cursor after a redo");
                self.cursor = self.new.clamp(new.unwrap_or(self.cursor));
            }
            18 => {
                self.new.break_undo_group();
                self.old.break_undo_group();
                self.cursor = self.anywhere();
                self.cursor = self.new.clamp(self.cursor);
            }
            _ => {
                self.new.mark_saved();
                self.old.mark_saved();
            }
        }
    }

    /// Puts a text in on both; the cursor goes behind it.
    fn put(&mut self, new: impl Fn(&mut Buffer) -> Pos, old: impl Fn(&mut OldBuffer) -> Pos) {
        let (after, wanted) = (new(&mut self.new), old(&mut self.old));
        assert_eq!(after, wanted, "the end of what was put in");
        self.cursor = after;
    }

    /// Takes a stretch out of both.
    fn take(&mut self, from: Pos, to: Pos) {
        assert_eq!(self.new.delete(from..to), self.old.delete(from..to), "what was taken out");
    }

    /// The two hold the same and answer the same.
    fn compare(&mut self) {
        assert!(self.new.text() == self.old.text(), "the texts are not the same");
        assert_eq!(self.new.line_count(), self.old.line_count());
        assert_eq!(self.new.is_modified(), self.old.is_modified());
        for _ in 0..4 {
            let (from, to) = (self.anywhere(), self.anywhere());
            let at = self.new.clamp(from);
            assert_eq!(at, self.old.clamp(from));
            assert_eq!(self.new.line(at.line), self.old.line(at.line));
            assert_eq!(self.new.line_len(at.line), self.old.line(at.line).len());
            assert_eq!(self.new.slice(from..to), self.old.slice(from..to));
        }
    }

    /// The same for what takes longer to compare.
    fn compare_all(&self) {
        assert_eq!(self.new.text_for_file(), self.old.text_for_file());
        assert_eq!(self.new.history_len(), self.old.history_len());
        let mut written = Vec::new();
        self.new.snapshot().write_to(&mut written).unwrap();
        assert!(written == self.old.text_for_file().as_bytes());
        let mut units = 0;
        for (number, line) in self.new.lines_from(0).enumerate() {
            assert_eq!(line, self.old.line(number));
            assert_eq!(self.new.utf16_before(Pos::new(number, 0)), units);
            assert_eq!(self.new.pos_at_utf16(units), Pos::new(number, 0));
            units += line.encode_utf16().count() + 1;
        }
    }
}

#[test]
fn the_buffer_does_what_the_simple_one_did() {
    for (seed, start) in starts().iter().enumerate() {
        let mut pair = Pair { new: Buffer::new(start), old: OldBuffer::new(start), cursor: Pos::default(), dice: Dice::new(seed as u64) };
        pair.compare_all();
        for turn in 0..1500 {
            pair.step();
            pair.compare();
            if turn % 100 == 0 {
                pair.compare_all();
            }
        }
        // All the way back, and all the way forward again.
        while pair.new.undo().is_some() {
            assert!(pair.old.undo().is_some());
        }
        assert!(pair.old.undo().is_none());
        pair.compare_all();
        assert!(pair.new.text() == Buffer::new(start).text(), "undoing everything gives the text of the start");
        while pair.new.redo().is_some() {
            pair.old.redo();
        }
        pair.compare_all();
    }
}

/// Makes the change that a language helper is told of, the way a helper does it: with a list
/// of lines and columns in UTF-16 units.
fn as_a_helper_does(told: &str, start: (usize, usize), end: (usize, usize), with: &str) -> String {
    let byte = |(line, units): (usize, usize)| {
        let line_start: usize = told.split('\n').take(line).map(|line| line.len() + 1).sum();
        let mut seen = 0;
        let in_line = told[line_start..].char_indices().find(|(_, letter)| {
            let here = seen >= units;
            seen += letter.len_utf16();
            here
        });
        in_line.map_or(told.len(), |(at, _)| line_start + at)
    };
    format!("{}{with}{}", &told[..byte(start)], &told[byte(end)..])
}

#[test]
fn the_differences_between_snapshots_lead_from_one_text_to_the_next() {
    for (seed, start) in starts().iter().enumerate() {
        let mut pair = Pair { new: Buffer::new(start), old: OldBuffer::new(start), cursor: Pos::default(), dice: Dice::new(100 + seed as u64) };
        let mut last = pair.new.snapshot();
        let mut told = last.text();
        for _ in 0..200 {
            // Some changes, as between two messages to a helper.
            for _ in 0..pair.dice.below(5) {
                pair.step();
            }
            let now = pair.new.snapshot();
            assert_eq!(last.text(), told, "a snapshot does not change with the buffer");
            if let Some(change) = now.difference_from(&last) {
                let (start, end) = ((change.start.line, last.utf16_col(change.start)), (change.old_end.line, last.utf16_col(change.old_end)));
                assert_eq!(start.1, now.utf16_col(change.start));
                told = as_a_helper_does(&told, start, end, &now.slice(change.start..change.new_end));
            }
            assert!(told == now.text(), "the helper has another text than the editor");
            last = now;
        }
    }
}

#[test]
fn text_from_the_file_and_replacing_all_give_the_right_text() {
    let mut dice = Dice::new(7);
    for start in starts() {
        let mut buffer = Buffer::new(&start);
        for (word, with) in [("li", "日"), ("é", ""), ("日", "é\nx"), ("x", "xx"), ("nowhere", "?")] {
            let before = buffer.text();
            let steps = buffer.history_len();
            let query = Query { text: word.into(), exact_case: true, whole_word: false };
            let found = find_all(&buffer, &query).matches.len();
            assert_eq!(replace_all(&mut buffer, &query, with), found);
            assert_eq!(buffer.text(), before.replace(word, with));
            assert_eq!(buffer.history_len(), steps + usize::from(found > 0));
            if found > 0 {
                buffer.undo();
                assert_eq!(buffer.text(), before);
                buffer.redo();
            }
            // Another program changes a line of the file.
            let mut lines: Vec<String> = buffer.text().split('\n').map(String::from).collect();
            let line = dice.below(lines.len());
            lines[line].push_str("😀 new");
            let before = buffer.text();
            let on_disk = lines.join("\r\n");
            buffer.take_from_file(&on_disk);
            assert_eq!(buffer.text(), Snapshot::from(on_disk.as_str()).text());
            assert!(buffer.same_lines(&on_disk) && !buffer.is_modified());
            // Only what is new is remembered for Undo.
            assert!(buffer.history().last().unwrap().inserted.len() <= "😀 new".len());
            buffer.undo();
            assert_eq!(buffer.text(), before);
            buffer.redo();
        }
    }
}
