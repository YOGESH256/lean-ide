//! How the lines of a file share the height of the minimap: which row a line is in, where the
//! frame for the part in view lies, and which line a height means.

use std::ops::Range;

/// The most height a line gets, in pixels. A short file is not stretched: it simply ends.
const TALLEST_LINE: f32 = 3.0;
/// The least height of a row, in pixels. When the lines would be lower than this, several of
/// them share one row.
const LOWEST_ROW: f32 = 2.0;
/// The least height of the frame for the part in view. In a file of 50,000 lines the true
/// height would be less than a pixel, and nobody could see where they are.
const LOWEST_FRAME: f32 = 8.0;

/// How a number of lines fits into a height. Heights are in pixels, from the top of the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    lines: usize,
    rows: usize,
    height: f32,
}

impl Fit {
    pub fn new(lines: usize, room: f32) -> Self {
        // An empty text still has one (empty) line; a room without height still has one row.
        let lines = lines.max(1);
        let room = room.max(1.0);
        let height = room.min(lines as f32 * TALLEST_LINE);
        let rows = lines.min((height / LOWEST_ROW) as usize).max(1);
        Self { lines, rows, height }
    }

    pub fn lines(&self) -> usize {
        self.lines
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    /// How high the whole map is. Less than the room it was given when the file is short.
    pub fn height(&self) -> f32 {
        self.height
    }

    pub fn row_height(&self) -> f32 {
        self.height / self.rows as f32
    }

    /// Where a row begins.
    pub fn top(&self, row: usize) -> f32 {
        row as f32 * self.row_height()
    }

    /// The row a line is drawn in.
    pub fn row_of(&self, line: usize) -> usize {
        line.min(self.lines - 1) * self.rows / self.lines
    }

    /// The lines that share a row. Every line is in exactly one row, and every row has a line.
    pub fn lines_of(&self, row: usize) -> Range<usize> {
        // The first line of a row is the first one that `row_of` puts there.
        let first = |row: usize| (row * self.lines).div_ceil(self.rows);
        first(row)..first(row + 1)
    }

    /// The place in the text that a height means, counted in lines: 10.5 is the middle of the
    /// line with ten lines above it. A height above or below the map means the nearest end.
    pub fn place_at(&self, y: f32) -> f32 {
        (y / self.height * self.lines as f32).clamp(0.0, self.lines as f32)
    }

    /// The line at a height: what a click there means.
    pub fn line_at(&self, y: f32) -> usize {
        (self.place_at(y) as usize).min(self.lines - 1)
    }

    /// Where the frame for the part in view lies: its top and its height. `first` is how many
    /// lines are scrolled away above the view and `count` how many fit into it; both may end
    /// inside a line, so that the frame glides and does not jump from line to line.
    pub fn frame(&self, first: f32, count: f32) -> (f32, f32) {
        let y = |line: f32| line.clamp(0.0, self.lines as f32) / self.lines as f32 * self.height;
        let (top, bottom) = (y(first), y(first + count));
        let least = LOWEST_FRAME.min(self.height);
        if bottom - top >= least {
            return (top, bottom - top);
        }
        // Too low to be seen: made higher around its middle, but never past the map's ends.
        let top = ((top + bottom - least) / 2.0).clamp(0.0, self.height - least);
        (top, least)
    }

    /// The rows in which at least one of the given lines lies, as stretches of rows without a
    /// gap, from the top. Each stretch of lines is given as its first and its last line.
    pub fn marked(&self, stretches: impl IntoIterator<Item = (usize, usize)>) -> Vec<Range<usize>> {
        let mut rows = vec![false; self.rows];
        for (first, last) in stretches {
            for row in self.row_of(first)..=self.row_of(last.max(first)) {
                rows[row] = true;
            }
        }
        let mut out: Vec<Range<usize>> = Vec::new();
        for row in (0..self.rows).filter(|row| rows[*row]) {
            match out.last_mut() {
                Some(stretch) if stretch.end == row => stretch.end = row + 1,
                _ => out.push(row..row + 1),
            }
        }
        out
    }
}

/// The last line of a stretch of text that really has something of it. A stretch that ends
/// before the first letter of a line (a whole line selected with its line end) has nothing on
/// that line.
pub fn last_line_touched(start_line: usize, end_line: usize, end_col: usize) -> usize {
    if end_col == 0 && end_line > start_line { end_line - 1 } else { end_line }
}

/// How far the editor must be scrolled for a place in the text (counted in lines) to be in the
/// middle of its view. Near the top there is nothing to scroll to above the first line.
pub fn middle_scroll(place: f32, line_h: f32, view_h: f32) -> f32 {
    (place * line_h - view_h / 2.0).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_file_is_not_stretched_and_simply_ends() {
        let fit = Fit::new(40, 800.0);
        assert_eq!((fit.rows(), fit.height(), fit.row_height()), (40, 120.0, 3.0));
        assert_eq!(fit.row_of(39), 39);
        assert_eq!(fit.top(39), 117.0);
    }

    #[test]
    fn a_file_that_just_fits_has_lower_lines_before_any_have_to_share() {
        // 320 lines in 800 pixels: two and a half pixels each, every line still in its own row.
        let fit = Fit::new(320, 800.0);
        assert_eq!((fit.rows(), fit.height(), fit.row_height()), (320, 800.0, 2.5));
        // One line more never makes the map jump to another height.
        for lines in 250..420 {
            let (one, next) = (Fit::new(lines, 800.0), Fit::new(lines + 1, 800.0));
            assert!((next.height() - one.height()).abs() <= 3.0, "at {lines} lines");
        }
    }

    #[test]
    fn a_long_file_is_squeezed_so_that_all_of_it_is_in_the_map() {
        let fit = Fit::new(50_000, 800.0);
        assert_eq!((fit.rows(), fit.height(), fit.row_height()), (400, 800.0, 2.0));
        assert_eq!((fit.row_of(0), fit.row_of(49_999)), (0, 399));
        assert_eq!(fit.lines_of(0), 0..125);
    }

    #[test]
    fn every_line_is_in_exactly_one_row_and_no_row_is_without_a_line() {
        for (lines, room) in [(1, 800.0), (7, 9.0), (399, 800.0), (401, 800.0), (1000, 333.0), (50_000, 777.0), (5, 0.0)] {
            let fit = Fit::new(lines, room);
            let mut next = 0;
            for row in 0..fit.rows() {
                let shared = fit.lines_of(row);
                assert_eq!(shared.start, next, "{lines} lines in {room}");
                assert!(!shared.is_empty());
                assert!(shared.clone().all(|line| fit.row_of(line) == row));
                next = shared.end;
            }
            assert_eq!(next, lines);
        }
    }

    #[test]
    fn a_click_at_a_height_means_the_line_drawn_there() {
        let short = Fit::new(40, 800.0);
        assert_eq!((short.line_at(0.0), short.line_at(2.9), short.line_at(3.1)), (0, 0, 1));
        // Below the end of a short file: its last line. Above the map: the first.
        assert_eq!((short.line_at(700.0), short.line_at(-20.0)), (39, 0));
        let long = Fit::new(50_000, 800.0);
        assert_eq!((long.line_at(400.0), long.line_at(800.0)), (25_000, 49_999));
        // The line a click means is in the row that was clicked.
        for row in 0..long.rows() {
            assert_eq!(long.row_of(long.line_at(long.top(row) + 1.0)), row);
        }
    }

    #[test]
    fn a_clicked_line_comes_to_the_middle_of_the_view() {
        // Lines 20 pixels high in a view of 400: the middle of line 100 is 2010 pixels down.
        assert_eq!(middle_scroll(100.5, 20.0, 400.0), 1810.0);
        // Near the top there is no room above: the text starts at its first line.
        assert_eq!(middle_scroll(3.5, 20.0, 400.0), 0.0);
    }

    #[test]
    fn the_frame_covers_the_lines_in_view_and_glides_with_them() {
        let fit = Fit::new(200, 800.0);
        assert_eq!(fit.frame(0.0, 20.0), (0.0, 60.0));
        assert_eq!(fit.frame(100.0, 20.0), (300.0, 60.0));
        // Half a line scrolled moves the frame by half a line.
        assert_eq!(fit.frame(100.5, 20.0), (301.5, 60.0));
        // Scrolled past the end of the text: the frame ends where the text does.
        assert_eq!(fit.frame(190.0, 20.0), (570.0, 30.0));
        // A file shorter than the view: all of it is in view.
        assert_eq!(Fit::new(10, 800.0).frame(0.0, 40.0), (0.0, 30.0));
    }

    #[test]
    fn the_frame_can_be_seen_in_the_longest_file_and_never_leaves_the_map() {
        let fit = Fit::new(50_000, 800.0);
        assert_eq!(fit.frame(0.0, 40.0), (0.0, 8.0));
        let (top, height) = fit.frame(25_000.0, 40.0);
        assert_eq!(height, 8.0);
        // Its middle is where the middle of the view is.
        assert!((top + 4.0 - 25_020.0 / 50_000.0 * 800.0).abs() < 0.01);
        assert_eq!(fit.frame(49_999.0, 40.0), (792.0, 8.0));
        // A map lower than the least frame: the frame is as high as the map.
        assert_eq!(Fit::new(1, 800.0).frame(0.0, 40.0), (0.0, 3.0));
    }

    #[test]
    fn marks_on_neighbouring_rows_are_one_mark() {
        let fit = Fit::new(100, 800.0);
        assert_eq!(fit.marked([(3, 3), (10, 12), (4, 4), (11, 11)]), vec![3..5, 10..13]);
        assert!(fit.marked([]).is_empty());
        // Many lines share a row: marks on two of them are one mark, and none is lost.
        let long = Fit::new(50_000, 800.0);
        assert_eq!(long.marked([(0, 0), (124, 124), (49_999, 49_999)]), vec![0..1, 399..400]);
        // A mark that the text has grown shorter than sits on the last line.
        assert_eq!(fit.marked([(400, 500)]), vec![99..100]);
    }

    #[test]
    fn a_line_selected_with_its_line_end_does_not_mark_the_next_line() {
        assert_eq!(last_line_touched(4, 5, 0), 4);
        assert_eq!(last_line_touched(4, 5, 1), 5);
        assert_eq!(last_line_touched(4, 4, 0), 4);
    }
}
