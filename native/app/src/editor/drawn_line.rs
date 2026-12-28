//! A line as it was drawn last: where on screen its letters are.
//!
//! To know where letters go, a line is handed to the system, which looks at every one of them.
//! For a usual line that takes no time to speak of. A file packed into one line of 5 MB took
//! three seconds, again for every key. So of a long line only the piece around the part in view
//! is laid out. The letters before the piece are counted, not looked at, and each is taken to be
//! as wide as a letter of the code font usually is. In a long line with many letters that are
//! not (Chinese ones, say) the text can so jump a little when the view is moved a long way.

use gpui::{App, Pixels, Point, ShapedLine, TextAlign, Window, px};
use std::ops::Range;

/// A line longer than this (in bytes) is laid out only around the part in view.
pub const LONG_LINE: usize = 10_000;

/// A piece starts and ends at letters whose number this divides. So the piece stays the same
/// while the view moves a little, and what is drawn does not tremble.
const STEP: usize = 500;

/// A line, or the piece of a long line that is around the view. Columns are bytes in the whole
/// line, and places are counted from where the whole line starts, whichever of the two it is.
pub struct DrawnLine {
    shaped: ShapedLine,
    /// The column and the place at which the piece starts: 0 and 0 for a whole line.
    first_col: usize,
    left: Pixels,
    /// How wide the whole line is.
    width: Pixels,
}

impl DrawnLine {
    pub fn whole(shaped: ShapedLine) -> Self {
        Self { first_col: 0, left: px(0.), width: shaped.width(), shaped }
    }

    /// A piece that starts at column `first_col`, at the place `left`, of a line about so wide.
    pub fn piece(shaped: ShapedLine, first_col: usize, left: Pixels, line_width: Pixels) -> Self {
        Self { first_col, left, width: line_width.max(left + shaped.width()), shaped }
    }

    pub fn width(&self) -> Pixels {
        self.width
    }

    /// The columns that were laid out. All that is in view is in them.
    pub fn cols(&self) -> Range<usize> {
        self.first_col..self.first_col + self.shaped.text.len()
    }

    /// Where a column is. One outside the piece is put at the piece's edge, which is out of view.
    pub fn x_for_index(&self, col: usize) -> Pixels {
        self.left + self.shaped.x_for_index(col.saturating_sub(self.first_col))
    }

    /// The column nearest to a place.
    pub fn closest_index_for_x(&self, x: Pixels) -> usize {
        self.first_col + self.shaped.closest_index_for_x(x - self.left)
    }

    /// The column of the letter that is right at a place; None behind the last one.
    pub fn index_for_x(&self, x: Pixels) -> Option<usize> {
        Some(self.first_col + self.shaped.index_for_x(x - self.left)?)
    }

    /// The column after the letter at `col`; None when there is none there.
    pub fn next_col(&self, col: usize) -> Option<usize> {
        let letter = self.shaped.text.get(col.checked_sub(self.first_col)?..)?.chars().next()?;
        Some(col + letter.len_utf8())
    }

    /// Draws the line with its start (not that of the piece) at `origin`.
    pub fn paint(&self, origin: Point<Pixels>, line_height: Pixels, window: &mut Window, cx: &mut App) {
        let _ = self.shaped.paint(Point::new(origin.x + self.left, origin.y), line_height, TextAlign::Left, None, window, cx);
    }
}

/// Which letters of a line of `letters` are laid out, when the view starts `scroll_x` to the
/// right of the line's start and is `view_w` wide: what is in view and as much again on both
/// sides, because letters can be narrower than `letter_w`.
pub fn letters_to_lay_out(letters: usize, letter_w: f32, scroll_x: f32, view_w: f32) -> Range<usize> {
    let letters_in = |width: f32| (width / letter_w.max(1.0)).max(0.0) as usize;
    let first = letters_in(scroll_x - view_w) / STEP * STEP;
    let last = letters_in(scroll_x + 2.0 * view_w).div_ceil(STEP) * STEP + STEP;
    // At least the last letters, for a view that is scrolled past the end.
    first.min(letters.saturating_sub(1) / STEP * STEP)..last.min(letters)
}

/// The colours of a line cut to a piece of it.
pub fn spans_in(spans: &[syntax::Span], cols: Range<usize>) -> Vec<syntax::Span> {
    let from = spans.partition_point(|span| span.range.end <= cols.start);
    let to = spans.partition_point(|span| span.range.start < cols.end);
    let cut = |span: &syntax::Span| syntax::Span { range: span.range.start.max(cols.start) - cols.start..span.range.end.min(cols.end) - cols.start, kind: span.kind };
    spans[from..to.max(from)].iter().map(cut).collect()
}

/// How far to scroll sideways so that the cursor at `x` is in view with some room beside it.
pub fn scrolled_to_caret(scroll_x: f32, x: f32, caret_w: f32, view_w: f32, room: f32) -> f32 {
    let room = room.min(view_w / 3.0);
    if x - scroll_x < room {
        x - room
    } else if x + caret_w - scroll_x > view_w - room {
        x + caret_w - view_w + room
    } else {
        scroll_x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syntax::{Span, TokenKind};

    #[test]
    fn of_a_long_line_what_is_in_view_is_laid_out_and_some_more() {
        // Letters 8 wide in a view of 800: a hundred letters are in view.
        let laid_out = |scroll_x: f32| letters_to_lay_out(5_000_000, 8.0, scroll_x, 800.0);
        assert_eq!(laid_out(0.0), 0..1000);
        assert_eq!(laid_out(8.0 * 1_000_000.0), 999_500..1_001_000);
        // A little scrolling lays out the same letters.
        assert_eq!(laid_out(8.0 * 1_000_010.0), 999_500..1_001_000);
        // At the end, and past it, the last letters; and never past the end.
        assert_eq!(laid_out(8.0 * 4_999_950.0), 4_999_500..5_000_000);
        assert_eq!(laid_out(8.0 * 9_000_000.0), 4_999_500..5_000_000);
        assert_eq!(letters_to_lay_out(0, 8.0, 0.0, 800.0), 0..0);
        // Whatever the view shows is in it.
        for first in (0..4_999_900).step_by(1_234) {
            let letters = laid_out(first as f32 * 8.0);
            assert!(letters.start <= first && first + 100 <= letters.end, "{first} in {letters:?}");
            assert!(letters.len() <= 1500);
        }
    }

    #[test]
    fn colours_are_cut_to_the_piece() {
        let span = |range: Range<usize>| Span { range, kind: TokenKind::Number };
        let spans = [span(0..4), span(8..12), span(12..20), span(30..40)];
        assert_eq!(spans_in(&spans, 10..32), [span(0..2), span(2..10), span(20..22)]);
        assert_eq!(spans_in(&spans, 4..8), []);
        assert_eq!(spans_in(&spans, 0..40), spans);
    }

    #[test]
    fn the_view_moves_sideways_only_when_the_cursor_would_leave_it() {
        let scrolled = |scroll_x: f32, x: f32| scrolled_to_caret(scroll_x, x, 2.0, 800.0, 32.0);
        assert_eq!(scrolled(0.0, 400.0), 0.0);
        assert_eq!(scrolled(0.0, 1000.0), 234.0);
        assert_eq!(scrolled(500.0, 510.0), 478.0);
    }
}
