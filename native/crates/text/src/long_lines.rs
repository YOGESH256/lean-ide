//! Long lines, put together for reading.
//!
//! A line that fits in a leaf of the tree is handed out as it lies there. A longer one is in
//! pieces, and has to be put together before it can be handed out as one `&str`. It is kept
//! here then, so that asking for the same line again costs nothing. With the next change of
//! the text all of it is thrown away.

use std::sync::OnceLock;

/// The long lines that were asked for since the text last changed.
///
/// They are found by their number: its last binary digit says which way to go from the first
/// line kept, the digit before it which way from there, and so on. (A plain `HashMap` would not
/// do. A line has to be added while others are lent out, and a map may move what it holds when
/// it grows. Here nothing that is kept ever moves: a `OnceLock` is filled once and stays.)
#[derive(Default)]
pub struct LongLines(OnceLock<Box<LongLine>>);

struct LongLine {
    number: usize,
    text: String,
    ways: [LongLines; 2],
}

impl LongLines {
    /// The text of line `number`, put together by `glue` if it was not asked for before.
    pub fn get(&self, number: usize, glue: impl Fn() -> String) -> &str {
        let (mut place, mut digits) = (self, number);
        loop {
            let kept = place.0.get_or_init(|| Box::new(LongLine { number, text: glue(), ways: Default::default() }));
            if kept.number == number {
                return &kept.text;
            }
            place = &kept.ways[digits % 2];
            digits /= 2;
        }
    }

    /// Forgets all of them: the text has changed.
    pub fn clear(&mut self) {
        self.0.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_long_line_is_put_together_once() {
        let mut lines = LongLines::default();
        let glued = Cell::new(0);
        let get = |lines: &LongLines, number: usize| {
            let glue = || {
                glued.set(glued.get() + 1);
                format!("line {number}")
            };
            assert_eq!(lines.get(number, glue), format!("line {number}"));
        };
        for _ in 0..3 {
            (0..200).for_each(|number| get(&lines, number));
        }
        assert_eq!(glued.get(), 200);
        lines.clear();
        get(&lines, 7);
        assert_eq!(glued.get(), 201);
    }
}
