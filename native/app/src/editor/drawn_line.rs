//! A line as it was drawn last: where on screen its letters are.
//!
//! To know where letters go, a line is handed to the system, which looks at every one of them.
//! For a usual line that takes no time to speak of. A file packed into one line of 5 MB took
//! three seconds, again for every key. So of a long line only a piece around the part in view
//! is laid out (`lay_out_piece`).
//!
//! How wide the letters before the piece are is then not known, and must not be guessed anew for
//! every drawing: with Chinese letters, twice as wide as others, each guess would come out
//! somewhere else, and the text would jump about. So the piece that was drawn last is held on
//! to. As long as it covers the view and holds the cursor, it is used again as it is. When the
//! view gets to its edge, a new piece is laid out so that the letter in the middle of the view
//! stays exactly where it was. A guess is made only for a jump to a part of the line of which
//! nothing was laid out, where there is nothing on screen that could move.
//!
//! ```text
//!   the line   ........................................................
//!   last piece               [===================]
//!   the view                             |--------|      still covered: the same piece
//!   the view                                  |--------| at the edge: a new piece around it,
//!   new piece                          [===================]    with one letter kept in place
//! ```

use gpui::{App, Pixels, Point, ShapedLine, TextAlign, Window, px};
use std::ops::Range;

/// A line longer than this (in bytes) is laid out only around the part in view.
pub const LONG_LINE: usize = 10_000;

/// A piece reaches at least so many bytes to both sides of the letter it is laid out around.
const REACH: usize = 1_000;

/// How often a piece is laid out again when the one before did not cover the view. (Once is
/// nearly always enough. More is needed for letters without any width, of which many fit.)
const TRIES: usize = 8;

/// Letters that were laid out: where each of them is, counted from the first. Columns are bytes.
/// (The tests use letters of made-up widths in place of the system's.)
pub trait Letters {
    fn width(&self) -> f32;
    /// Where the letter at `col` starts; the end of the text for a column behind the last.
    fn x_of(&self, col: usize) -> f32;
    /// The column whose place is nearest to `x`.
    fn col_near(&self, x: f32) -> usize;
}

impl Letters for ShapedLine {
    fn width(&self) -> f32 {
        f32::from(self.width)
    }
    fn x_of(&self, col: usize) -> f32 {
        f32::from(self.x_for_index(col))
    }
    fn col_near(&self, x: f32) -> usize {
        self.closest_index_for_x(px(x))
    }
}

/// A line, or the piece of a long line that is around the view. Columns are bytes in the whole
/// line, and places are counted from where the whole line starts, whichever of the two it is.
pub struct DrawnLine<L = ShapedLine> {
    letters: L,
    /// The columns that are laid out.
    cols: Range<usize>,
    /// The piece goes on to the end of the line.
    to_end: bool,
    /// The place at which the piece starts. For one that starts with the line it is 0.
    left: f32,
    /// How wide the whole line is; about so wide, when only a piece of it is laid out.
    width: f32,
}

impl<L: Letters> DrawnLine<L> {
    /// The columns that were laid out. All that is in view is in them.
    pub fn cols(&self) -> Range<usize> {
        self.cols.clone()
    }

    fn x_of(&self, col: usize) -> f32 {
        self.left + self.letters.x_of(col.saturating_sub(self.cols.start))
    }

    fn col_near(&self, x: f32) -> usize {
        self.cols.start + self.letters.col_near(x - self.left)
    }

    fn right(&self) -> f32 {
        self.left + self.letters.width()
    }

    /// How wide a letter is here, for each byte it takes.
    fn width_of_a_byte(&self) -> f32 {
        self.letters.width() / self.cols.len().max(1) as f32
    }

    /// Whether everything of the line that is between two places is laid out. Before the start
    /// of the line and behind its end there is nothing to lay out.
    fn covers(&self, from: f32, to: f32) -> bool {
        (self.cols.start == 0 || self.left <= from) && (self.to_end || self.right() >= to)
    }
}

impl DrawnLine {
    pub fn whole(shaped: ShapedLine) -> Self {
        Self { cols: 0..shaped.text.len(), to_end: true, left: 0.0, width: Letters::width(&shaped), letters: shaped }
    }

    pub fn width(&self) -> Pixels {
        px(self.width)
    }

    /// Where a column is. One outside the piece is put at the piece's edge, which is out of view.
    pub fn x_for_index(&self, col: usize) -> Pixels {
        px(self.x_of(col))
    }

    /// The column nearest to a place.
    pub fn closest_index_for_x(&self, x: Pixels) -> usize {
        self.col_near(f32::from(x))
    }

    /// The column of the letter that is right at a place; None behind the last one.
    pub fn index_for_x(&self, x: Pixels) -> Option<usize> {
        Some(self.cols.start + self.letters.index_for_x(x - px(self.left))?)
    }

    /// The column after the letter at `col`; None when there is none there.
    pub fn next_col(&self, col: usize) -> Option<usize> {
        let letter = self.letters.text.get(col.checked_sub(self.cols.start)?..)?.chars().next()?;
        Some(col + letter.len_utf8())
    }

    /// Draws the line with its start (not that of the piece) at `origin`.
    pub fn paint(&self, origin: Point<Pixels>, line_height: Pixels, window: &mut Window, cx: &mut App) {
        let _ = self.letters.paint(Point::new(origin.x + px(self.left), origin.y), line_height, TextAlign::Left, None, window, cx);
    }
}

/// What is to be seen of a long line.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// How far the text is scrolled to the right, and how much of it is seen at once.
    pub scroll_x: f32,
    pub width: f32,
    /// The column of the cursor, when it has just moved and has to be brought into view.
    pub cursor: Option<usize>,
    /// How much room the cursor needs beside it, and how wide it is itself.
    pub room: f32,
    pub cursor_w: f32,
    /// This line decides how far the text is scrolled. (Several long lines can be in view, and
    /// they are all scrolled together: only one of them may move the others.)
    pub leads: bool,
}

/// Lays out the piece of a long line that `view` shows. The line has `len` bytes; `last` is what
/// was drawn of it the last time; `letter_w` is the usual width of a letter, for a first guess.
/// `shape` hands the columns of a piece to the system (and moves both ends to where a letter
/// starts, saying which columns it took).
///
/// Returns the piece and how far the text is scrolled now. The piece covers the view and holds
/// the cursor when that is to be seen. Asked again with the answer, it gives the same answer.
pub fn lay_out_piece<L: Letters>(len: usize, letter_w: f32, view: View, last: Option<&DrawnLine<L>>, shape: impl Fn(Range<usize>) -> (Range<usize>, L)) -> (DrawnLine<L>, f32) {
    let reach = REACH.max((3.0 * view.width / letter_w.max(1.0)) as usize);
    let around = |col: usize| col.saturating_sub(reach)..(col + reach).min(len);
    let mut scroll_x = view.scroll_x;
    let middle = |scroll_x: f32| scroll_x + view.width / 2.0;
    // The columns to lay out next, and a letter that must stay where it is: its column and place.
    let guess = |scroll_x: f32, width_of_a_byte: f32| around(((middle(scroll_x) / width_of_a_byte.max(0.01)) as usize).min(len));
    let (mut cols, mut pin) = match (last, view.cursor) {
        // The piece drawn last, as it is. Its end moves along when something is typed there.
        (Some(last), cursor) if last.cols.start < len && last.cols.len() <= 4 * reach && cursor.is_none_or(|col| last.cols.start <= col && col <= last.cols.end) => {
            (last.cols.start..if last.to_end { len } else { last.cols.end.min(len) }, Some((last.cols.start, last.left)))
        }
        // The cursor jumped to a part of the line that is not laid out.
        (_, Some(cursor)) => (around(cursor.min(len)), None),
        (_, None) => (guess(scroll_x, letter_w), None),
    };
    let mut tries = 0;
    loop {
        tries += 1;
        let (taken, letters) = shape(cols.clone());
        let mut piece = DrawnLine { to_end: taken.end >= len, cols: taken, left: 0.0, width: 0.0, letters };
        // About where the piece starts, if the letters before it are as wide as those in it.
        let about = piece.cols.start as f32 * piece.width_of_a_byte();
        piece.left = pin.map_or(about, |(col, x)| x - piece.letters.x_of(col - piece.cols.start));
        // The line starts at 0, and there must be room for the letters before the piece. When
        // that is not so, the line and the view are moved together: nothing moves on screen.
        let wrong_start = if piece.cols.start == 0 { piece.left != 0.0 } else { piece.left < 0.0 };
        if wrong_start && (view.leads || piece.cols.start == 0) {
            if view.leads {
                scroll_x += about - piece.left;
            }
            piece.left = about;
        }
        if let Some(cursor) = view.cursor {
            scroll_x = scrolled_to_caret(scroll_x, piece.x_of(cursor), view.cursor_w, view.width, view.room);
        }
        scroll_x = scroll_x.max(0.0);
        let (from, to) = (scroll_x, scroll_x + view.width);
        if piece.covers(from, to) || tries == TRIES {
            piece.width = piece.right() + (len - piece.cols.end) as f32 * piece.width_of_a_byte();
            return (piece, scroll_x);
        }
        if piece.right() <= from || piece.left >= to {
            // Nothing of it is in view: the text was scrolled a long way. Now that the width of
            // some letters is known, the guess is better than the one before.
            cols = guess(scroll_x, piece.width_of_a_byte());
            pin = None;
        } else if tries == 1 && last.is_some() {
            // The view has got to the edge of the piece drawn last: a new one around the letter
            // in the middle, or the nearest to it, which stays where it is.
            let col = piece.col_near(middle(scroll_x).clamp(piece.left, piece.right()));
            cols = around(col);
            pin = Some((col, piece.x_of(col)));
        } else {
            // The letters are so narrow that more of them are needed.
            pin = Some((piece.cols.start, piece.left));
            cols = piece.cols.start.saturating_sub(piece.cols.len())..(piece.cols.end + piece.cols.len()).min(len);
        }
    }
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

    /// How wide a view is in these tests, and a letter of the code font.
    const VIEW: f32 = 800.0;
    const LETTER: f32 = 8.0;
    /// How many letters the lines have.
    const LETTERS: usize = 20_000;

    /// Letters of which each has the width that `width_of` gives it: where each starts, as its
    /// column and place, and the end.
    struct MadeUp(Vec<(usize, f32)>);

    /// A code font: Chinese letters and emoji take two columns, all others one.
    fn width_of(letter: char) -> f32 {
        if letter < '\u{1100}' { LETTER } else { 2.0 * LETTER }
    }

    impl MadeUp {
        fn new(text: &str) -> Self {
            let mut x = 0.0;
            let mut places = Vec::new();
            for (col, letter) in text.char_indices() {
                places.push((col, x));
                x += width_of(letter);
            }
            places.push((text.len(), x));
            Self(places)
        }
    }

    impl Letters for MadeUp {
        fn width(&self) -> f32 {
            self.0.last().unwrap().1
        }
        fn x_of(&self, col: usize) -> f32 {
            self.0[self.0.partition_point(|(start, _)| *start < col).min(self.0.len() - 1)].1
        }
        fn col_near(&self, x: f32) -> usize {
            self.0.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).unwrap().0
        }
    }

    /// An editor that shows one long line, and draws it again and again.
    struct Editor<L> {
        text: String,
        shape: fn(&str) -> L,
        drawn: Option<DrawnLine<L>>,
        scroll_x: f32,
        cursor: usize,
    }

    impl<L: Letters> Editor<L> {
        fn new(text: String, shape: fn(&str) -> L) -> Self {
            Self { text, shape, drawn: None, scroll_x: 0.0, cursor: 0 }
        }

        /// The column at which letter `number` starts.
        fn col(&self, number: usize) -> usize {
            self.text.char_indices().nth(number).map_or(self.text.len(), |(col, _)| col)
        }

        fn piece(&self) -> &DrawnLine<L> {
            self.drawn.as_ref().expect("it was drawn")
        }

        /// One drawing. Whatever happened before, what is in view is laid out afterwards.
        fn draw(&mut self, cursor_moved: bool) {
            let view = View { scroll_x: self.scroll_x, width: VIEW, cursor: cursor_moved.then_some(self.cursor), room: 32.0, cursor_w: 2.0, leads: true };
            let shape = |cols: Range<usize>| {
                let cols = self.text.floor_char_boundary(cols.start)..self.text.floor_char_boundary(cols.end);
                (cols.clone(), (self.shape)(&self.text[cols]))
            };
            let (piece, scroll_x) = lay_out_piece(self.text.len(), LETTER, view, self.drawn.as_ref(), shape);
            assert!(piece.covers(scroll_x, scroll_x + VIEW), "{:?} at {} does not cover {scroll_x}", piece.cols, piece.left);
            assert!(piece.left >= 0.0 && (piece.cols.start > 0 || piece.left == 0.0), "{:?} starts at {}", piece.cols, piece.left);
            // (The paint code never scrolls further than the end of the line.)
            self.scroll_x = scroll_x.min((piece.width + 32.0 - VIEW).max(0.0));
            self.drawn = Some(piece);
        }

        /// Where on screen a column is.
        fn on_screen(&self, col: usize) -> f32 {
            self.piece().x_of(col) - self.scroll_x
        }

        /// Draws after the cursor moved; then draws again, as while the cursor glides. The cursor
        /// is in view, and from the second drawing on nothing moves.
        fn show_cursor(&mut self) {
            self.draw(true);
            let (cols, place, scroll_x) = (self.piece().cols(), self.on_screen(self.cursor), self.scroll_x);
            assert!(cols.start <= self.cursor && self.cursor <= cols.end, "the cursor {} is not in {cols:?}", self.cursor);
            assert!((0.0..VIEW).contains(&place), "the cursor is at {place}");
            for _ in 0..3 {
                self.draw(false);
                assert_eq!((self.piece().cols(), self.on_screen(self.cursor), self.scroll_x), (cols.clone(), place, scroll_x));
            }
        }

        fn go_to(&mut self, letter: usize) {
            self.cursor = self.col(letter);
            self.show_cursor();
        }

        /// Types a text letter by letter. The text before the cursor does not jump.
        fn type_in(&mut self, typed: &str) {
            for letter in typed.chars() {
                let before = self.text[..self.cursor].char_indices().rev().nth(5).map_or(0, |(col, _)| col);
                let (cursor_was, was) = (self.on_screen(self.cursor), self.on_screen(before));
                self.text.insert(self.cursor, letter);
                self.cursor += letter.len_utf8();
                self.show_cursor();
                // Either nothing before the cursor moved, or the view followed the cursor at
                // the right edge, by no more than one letter. (A cursor that was scrolled out of
                // view, or is at the edge of the room it needs, is brought back first.)
                assert!(!(32.0..VIEW).contains(&cursor_was) || (self.on_screen(before) - was).abs() <= 2.0 * LETTER + 0.5, "typed at {cursor_was}, it moved from {was} to {}", self.on_screen(before));
            }
        }

        /// Scrolls by hand, a little at a time. What is on screen moves by just as much.
        fn scroll(&mut self, by: f32, times: usize) {
            for _ in 0..times {
                let watched = self.piece().col_near(self.scroll_x + VIEW / 2.0);
                let (was, scroll_was) = (self.on_screen(watched), self.scroll_x);
                self.scroll_x = (self.scroll_x + by).max(0.0);
                let wanted = was - (self.scroll_x - scroll_was);
                self.draw(false);
                // At the very end there is no further to go.
                if self.scroll_x < self.piece().width + 32.0 - VIEW - 1.0 {
                    assert!((self.on_screen(watched) - wanted).abs() < 0.6, "it should be at {wanted} and is at {}", self.on_screen(watched));
                }
            }
        }
    }

    /// Lines of so many letters: narrow ones, wide ones, and two that mix them, letter by letter
    /// and in long stretches.
    fn lines() -> [(&'static str, String); 5] {
        let stretches = |number: usize| if number / 700 % 2 == 0 { 'x' } else { '\u{65e5}' };
        [
            ("narrow", "x".repeat(LETTERS)),
            ("Chinese", "\u{65e5}\u{672c}".repeat(LETTERS / 2)),
            ("emoji", "\u{1f600}".repeat(LETTERS)),
            ("a mix", "ab\u{65e5}\u{e9}\u{1f600}".repeat(LETTERS / 5)),
            ("long stretches", (0..LETTERS).map(stretches).collect()),
        ]
    }

    #[test]
    fn the_cursor_is_in_view_wherever_it_goes_and_then_nothing_moves() {
        for (name, text) in lines() {
            println!("{name}");
            let mut editor = Editor::new(text, MadeUp::new);
            // The start, the middle, the end, back again, and a little further each time.
            for letter in [0, LETTERS / 2, LETTERS, LETTERS / 2 + 40, 0, 1_450, 1_460, 1_600, LETTERS - 1, LETTERS - 300] {
                editor.go_to(letter);
                editor.type_in("a\u{65e5}b");
            }
        }
    }

    #[test]
    fn a_letter_typed_in_a_long_chinese_paragraph_does_not_lose_the_cursor() {
        let mut editor = Editor::new("\u{65e5}".repeat(3_300), MadeUp::new);
        editor.go_to(1_450);
        let piece = editor.piece().cols();
        editor.type_in("\u{672c}");
        // The very same piece as before the letter was typed.
        assert_eq!(editor.piece().cols().start, piece.start);
        editor.type_in(&"\u{672c}".repeat(200));
    }

    #[test]
    fn typing_goes_on_over_the_edge_of_a_piece_and_at_the_end_of_the_line() {
        for (name, text) in lines() {
            println!("{name}");
            let mut editor = Editor::new(text, MadeUp::new);
            editor.go_to(LETTERS / 2);
            editor.type_in(&"x\u{65e5}".repeat(800));
            editor.go_to(LETTERS + 1_600);
            editor.type_in(&"x\u{65e5}".repeat(800));
        }
    }

    #[test]
    fn scrolled_by_hand_the_text_moves_as_far_as_the_hand_and_the_cursor_stays() {
        for (name, text) in lines() {
            println!("{name}");
            let mut editor = Editor::new(text, MadeUp::new);
            editor.go_to(LETTERS / 2);
            let cursor = editor.cursor;
            // Far enough to need new pieces several times, both ways.
            editor.scroll(37.0, 1_000);
            editor.scroll(-90.0, 800);
            assert_eq!(editor.cursor, cursor);
            // The next key brings the cursor back into view.
            editor.type_in("x");
        }
    }

    #[test]
    fn the_start_and_the_end_can_be_reached_by_hand() {
        for (name, text) in lines() {
            println!("{name}");
            let mut editor = Editor::new(text, MadeUp::new);
            editor.go_to(LETTERS / 2);
            editor.scroll(-300.0, 3_000);
            assert_eq!((editor.piece().cols.start, editor.scroll_x), (0, 0.0));
            editor.scroll(300.0, 3_000);
            assert!(editor.piece().to_end);
            assert!((editor.on_screen(editor.text.len()) - (VIEW - 32.0)).abs() < 0.6);
            // In one go, as with a flick or the bar of a mouse.
            editor.scroll_x = 0.0;
            for _ in 0..3 {
                editor.draw(false);
            }
            assert_eq!(editor.piece().cols.start, 0);
        }
    }

    #[test]
    fn of_five_megabytes_only_a_little_is_laid_out() {
        let shape = |cols: Range<usize>| (cols.clone(), MadeUp::new(&"x".repeat(cols.len())));
        for scroll_x in [0.0, 1_000_000.0, 20_000_000.0, 39_999_000.0] {
            let view = View { scroll_x, width: VIEW, cursor: None, room: 32.0, cursor_w: 2.0, leads: true };
            let (piece, _) = lay_out_piece(5_000_000, LETTER, view, None, shape);
            assert!(piece.covers(scroll_x, scroll_x + VIEW) && piece.cols.len() <= 2 * REACH, "{:?}", piece.cols);
            // Narrow letters are where they would be in the whole line.
            assert_eq!(piece.left, piece.cols.start as f32 * LETTER);
        }
    }

    #[test]
    fn a_line_that_does_not_lead_leaves_the_view_alone() {
        let text = "\u{65e5}".repeat(5_000);
        let shape = |cols: Range<usize>| {
            let cols = text.floor_char_boundary(cols.start)..text.floor_char_boundary(cols.end);
            (cols.clone(), MadeUp::new(&text[cols]))
        };
        let mut last = None;
        for scroll_x in [0.0, 100.0, 9_000.0, 9_500.0, 60_000.0, 200_000.0, 300.0, 0.0] {
            let view = View { scroll_x, width: VIEW, cursor: None, room: 32.0, cursor_w: 2.0, leads: false };
            let (piece, scrolled) = lay_out_piece(text.len(), LETTER, view, last.as_ref(), shape);
            assert_eq!(scrolled, scroll_x);
            assert!(piece.covers(scroll_x, scroll_x + VIEW));
            last = Some(piece);
        }
        assert_eq!(last.unwrap().cols.start, 0);
    }

    /// Lets the system lay out a text in the code font, as the window does. No window is opened.
    #[cfg(target_os = "macos")]
    fn by_the_system(text: &str) -> ShapedLine {
        use gpui::{TextRun, TextSystem, WindowTextSystem, font};
        use std::sync::Arc;
        thread_local! {
            static SYSTEM: WindowTextSystem = WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(gpui_apple::AppleTextSystem::new()))));
        }
        let run = TextRun { len: text.len(), font: font("Menlo"), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
        SYSTEM.with(|system| system.shape_line(text.to_string().into(), px(13.0), &[run], None))
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn letters_laid_out_by_the_system_stay_where_they_are_too() {
        // They are laid out for real: a Chinese letter is a good deal wider than an x.
        assert!(by_the_system("\u{65e5}").width() > 1.3 * by_the_system("x").width());
        for (name, text) in lines() {
            println!("{name}");
            let mut editor = Editor::new(text, by_the_system);
            for letter in [0, 1_450, LETTERS / 2, LETTERS] {
                editor.go_to(letter);
                editor.type_in("a\u{65e5}b");
            }
            editor.go_to(LETTERS / 2);
            editor.scroll(37.0, 300);
            editor.scroll(-90.0, 300);
            editor.type_in("x");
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
