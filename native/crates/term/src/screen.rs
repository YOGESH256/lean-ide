//! What is on a terminal's screen, in a form that is easy to draw.
//!
//! A snapshot is a copy: rows of cells, each with its character, its colours and how it is
//! written. Whoever draws it holds no lock and needs to know nothing about the emulator.
//!
//! Colours stay names where the program used names ("red", "the usual text colour"). Which red
//! that is belongs to the window's look, not to the terminal.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::{Cell as GridCell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape as GridCursor, NamedColor};
use std::ops::Range;

/// A colour by its red, green and blue parts.
pub type Rgb = (u8, u8, u8);

/// A colour on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    /// The colour of ordinary text.
    Text,
    /// The colour behind ordinary text: the terminal's own background.
    Back,
    /// One of the sixteen colours programs ask for by name. 0 to 7 are black, red, green,
    /// yellow, blue, magenta, cyan and white; 8 to 15 are their bright versions.
    Named(u8),
    /// A colour the program gave exactly.
    Exact(Rgb),
}

/// How a piece of text is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub colour: Colour,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Fainter than usual.
    pub dim: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look { colour: Colour::Text, bold: false, italic: false, underline: false, strike: false, dim: false }
    }
}

/// One cell of the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The character; a space when the cell is empty.
    pub c: char,
    /// Accents and other marks that sit on the character. Almost always none.
    pub marks: Vec<char>,
    pub look: Look,
    /// The colour behind the character.
    pub back: Colour,
    /// The character is two cells wide (many Chinese, Japanese and Korean characters, and most
    /// emoji). The cell after it is its `spacer`.
    pub wide: bool,
    /// The second half of a wide character: nothing of its own to draw.
    pub spacer: bool,
    /// Part of what the user has marked with the mouse.
    pub selected: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Cell { c: ' ', marks: Vec::new(), look: Look::default(), back: Colour::Back, wide: false, spacer: false, selected: false }
    }
}

impl Cell {
    /// An empty cell needs no drawing, unless a line goes under or through it.
    fn draws_nothing(&self) -> bool {
        self.c == ' ' && self.marks.is_empty() && !self.look.underline && !self.look.strike
    }
}

/// The shapes a program can give the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    /// A thin bar in front of the character.
    Bar,
    /// The outline of a block.
    Hollow,
}

/// Where the cursor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    /// Counted from 0, from the top of what is shown.
    pub row: usize,
    pub column: usize,
    pub shape: CursorShape,
    /// It sits on a character that is two cells wide.
    pub wide: bool,
}

/// What the program running in the terminal has switched on. Keys, pastes and the wheel are
/// sent differently for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    /// The arrow keys send their other bytes.
    pub app_cursor: bool,
    /// Pasted text goes between marks.
    pub bracketed_paste: bool,
    /// The program draws on a screen of its own (vim, less, htop), which has no lines above it.
    pub full_screen: bool,
    /// On that screen, the wheel may press the arrow keys.
    pub wheel_as_arrows: bool,
    /// The program wants to hear about the mouse.
    pub mouse: bool,
    /// It wants to hear in the newer form, which can name any cell.
    pub mouse_sgr: bool,
    /// It also wants to hear where the pointer goes while a button is held down.
    pub mouse_drag: bool,
}

impl Modes {
    pub(crate) fn of(mode: TermMode) -> Modes {
        Modes {
            app_cursor: mode.contains(TermMode::APP_CURSOR),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
            full_screen: mode.contains(TermMode::ALT_SCREEN),
            wheel_as_arrows: mode.contains(TermMode::ALTERNATE_SCROLL),
            mouse: mode.intersects(TermMode::MOUSE_MODE),
            mouse_sgr: mode.contains(TermMode::SGR_MOUSE),
            mouse_drag: mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION),
        }
    }
}

/// The screen at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub columns: usize,
    /// The rows in view, top to bottom; each has `columns` cells.
    pub rows: Vec<Vec<Cell>>,
    /// The cursor, when it is in view and the program shows it.
    pub cursor: Option<Cursor>,
    /// How many lines the view is moved back from the newest line; 0 when it shows the end.
    pub scrolled_back: usize,
    /// How many lines have scrolled off the top and can be scrolled back to.
    pub history: usize,
    pub modes: Modes,
}

impl Snapshot {
    /// The text of each row, without the empty cells at its end.
    pub fn text(&self) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| {
                let mut text = String::new();
                for cell in row.iter().filter(|cell| !cell.spacer) {
                    text.push(cell.c);
                    text.extend(&cell.marks);
                }
                text.trim_end().to_string()
            })
            .collect()
    }

    /// Whether any row contains `text`.
    pub fn shows(&self, text: &str) -> bool {
        self.text().iter().any(|row| row.contains(text))
    }
}

/// Copies what the emulator shows right now.
pub(crate) fn snapshot<L: EventListener>(term: &Term<L>) -> Snapshot {
    let content = term.renderable_content();
    let (columns, row_count) = (term.columns(), term.screen_lines());
    let scrolled_back = content.display_offset;
    // The emulator counts lines from the top of the newest screen; lines above it are negative.
    let row_of = |line: i32| usize::try_from(line + scrolled_back as i32).ok().filter(|row| *row < row_count);

    let mut rows = vec![Vec::with_capacity(columns); row_count];
    for indexed in content.display_iter {
        let Some(row) = row_of(indexed.point.line.0) else { continue };
        let selected = content.selection.is_some_and(|range| range.contains(indexed.point));
        rows[row].push(cell_of(indexed.cell, content.colors, selected));
    }

    let shape = match content.cursor.shape {
        GridCursor::Block => Some(CursorShape::Block),
        GridCursor::Underline => Some(CursorShape::Underline),
        GridCursor::Beam => Some(CursorShape::Bar),
        GridCursor::HollowBlock => Some(CursorShape::Hollow),
        GridCursor::Hidden => None,
    };
    let cursor = shape.zip(row_of(content.cursor.point.line.0)).map(|(shape, row)| {
        let column = content.cursor.point.column.0;
        let wide = rows[row].get(column).is_some_and(|cell| cell.wide);
        Cursor { row, column, shape, wide }
    });

    Snapshot { columns, rows, cursor, scrolled_back, history: term.history_size(), modes: Modes::of(content.mode) }
}

fn cell_of(cell: &GridCell, changed: &Colors, selected: bool) -> Cell {
    let flags = cell.flags;
    let (mut colour, mut back) = (colour_of(cell.fg, changed), colour_of(cell.bg, changed));
    // "Inverse" is how programs draw a bar or their own cursor: text and background swap.
    if flags.contains(Flags::INVERSE) {
        std::mem::swap(&mut colour, &mut back);
    }
    let spacer = flags.contains(Flags::WIDE_CHAR_SPACER);
    let hidden = flags.contains(Flags::HIDDEN);
    // The emulator keeps a tab in its cell so that copied text has it; on screen it is the
    // space it looks like. No other character without a shape is expected in a cell, and
    // none is passed on: whoever draws a row draws it as one line.
    let empty = hidden || spacer || cell.c.is_control() || flags.contains(Flags::LEADING_WIDE_CHAR_SPACER);
    Cell {
        c: if empty { ' ' } else { cell.c },
        marks: if empty { Vec::new() } else { cell.zerowidth().map(<[char]>::to_vec).unwrap_or_default() },
        look: Look {
            colour,
            bold: flags.contains(Flags::BOLD),
            italic: flags.contains(Flags::ITALIC),
            underline: flags.intersects(Flags::ALL_UNDERLINES),
            strike: flags.contains(Flags::STRIKEOUT),
            dim: flags.contains(Flags::DIM),
        },
        back,
        wide: flags.contains(Flags::WIDE_CHAR),
        spacer,
        selected,
    }
}

/// The emulator's colour as ours. `changed` holds the colours a program has redefined while it
/// runs; those are exact from then on.
fn colour_of(colour: Color, changed: &Colors) -> Colour {
    let exact = |rgb: alacritty_terminal::vte::ansi::Rgb| Colour::Exact((rgb.r, rgb.g, rgb.b));
    match colour {
        Color::Spec(rgb) => exact(rgb),
        Color::Indexed(index) => match changed[index as usize] {
            Some(rgb) => exact(rgb),
            None if index < 16 => Colour::Named(index),
            None => Colour::Exact(fixed_colour(index)),
        },
        Color::Named(name) => match changed[name] {
            Some(rgb) => exact(rgb),
            None => match name {
                NamedColor::Background => Colour::Back,
                NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::DimForeground | NamedColor::Cursor => Colour::Text,
                // The dim colours are the eight plain ones again; "dim" is told by the look.
                dim if dim as usize >= NamedColor::DimBlack as usize => Colour::Named((dim as usize - NamedColor::DimBlack as usize) as u8),
                plain => Colour::Named(plain as u8),
            },
        },
    }
}

/// The colours 16 to 255 are the same in every terminal: 216 mixed from six steps of red,
/// green and blue, then 24 greys. (The first sixteen are the named ones and have no fixed value.)
pub(crate) fn fixed_colour(index: u8) -> Rgb {
    let step = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
    match index {
        0..=15 => (0, 0, 0),
        16..=231 => {
            let n = index - 16;
            (step(n / 36), step(n / 6 % 6), step(n % 6))
        }
        _ => {
            let grey = 8 + 10 * (index - 232);
            (grey, grey, grey)
        }
    }
}

/// A stretch of a row that is written in one look on one background: drawn in one go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The column of its first cell.
    pub column: usize,
    /// How many cells it covers.
    pub cells: usize,
    pub text: String,
    pub look: Look,
    /// The colour behind the text. It is not drawn with the run (`fills` names the
    /// backgrounds); it is here so that the text's colour can be judged against it.
    pub back: Colour,
    /// It is a single character two cells wide.
    pub wide: bool,
}

/// Cuts a row into runs. Empty cells at the start and the end of a run are left out, so an
/// empty row costs nothing to draw; empty cells in the middle stay, so "ls -la" is one run.
///
/// A character two cells wide is always a run by itself: what follows it is then placed by its
/// own column, and cannot slip into the wide character's second half.
pub fn runs(row: &[Cell]) -> Vec<Run> {
    fn close(open: &mut Option<Run>, runs: &mut Vec<Run>) {
        let Some(mut run) = open.take() else { return };
        if !run.look.underline && !run.look.strike {
            while run.text.ends_with(' ') {
                run.text.pop();
                run.cells -= 1;
            }
        }
        if !run.text.is_empty() {
            runs.push(run);
        }
    }

    let mut runs = Vec::new();
    let mut open: Option<Run> = None;
    for (column, cell) in row.iter().enumerate() {
        if cell.spacer {
            continue;
        }
        let joins = open.as_ref().is_some_and(|run| run.look == cell.look && run.back == cell.back && !run.wide && !cell.wide && run.column + run.cells == column);
        if !joins {
            close(&mut open, &mut runs);
            if cell.draws_nothing() {
                continue;
            }
        }
        let run = open.get_or_insert_with(|| Run { column, cells: 0, text: String::new(), look: cell.look, back: cell.back, wide: cell.wide });
        run.text.push(cell.c);
        run.text.extend(&cell.marks);
        run.cells += if cell.wide { 2 } else { 1 };
    }
    close(&mut open, &mut runs);
    runs
}

/// A stretch of a row with a background of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fill {
    pub columns: Range<usize>,
    pub colour: Colour,
}

/// The backgrounds of a row that are not the terminal's own. Cells with the plain background
/// are not named: nothing is painted there, so whatever is behind the terminal (a picture, the
/// desktop through glass) keeps showing.
pub fn fills(row: &[Cell]) -> Vec<Fill> {
    stretches(row, |cell| (cell.back != Colour::Back).then_some(cell.back)).into_iter().map(|(columns, colour)| Fill { columns, colour }).collect()
}

/// The stretches of a row that the user has marked.
pub fn selections(row: &[Cell]) -> Vec<Range<usize>> {
    stretches(row, |cell| cell.selected.then_some(())).into_iter().map(|(columns, ())| columns).collect()
}

/// The stretches of neighbouring cells for which `of` gives the same answer, None excepted.
fn stretches<T: PartialEq>(row: &[Cell], of: impl Fn(&Cell) -> Option<T>) -> Vec<(Range<usize>, T)> {
    let mut found: Vec<(Range<usize>, T)> = Vec::new();
    for (column, cell) in row.iter().enumerate() {
        let Some(value) = of(cell) else { continue };
        match found.last_mut() {
            Some((columns, last)) if columns.end == column && *last == value => columns.end += 1,
            _ => found.push((column..column + 1, value)),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row with one cell per character, all in the usual look.
    fn row(text: &str) -> Vec<Cell> {
        text.chars().map(|c| Cell { c, ..Cell::default() }).collect()
    }

    fn red() -> Look {
        Look { colour: Colour::Named(1), ..Look::default() }
    }

    #[test]
    fn a_row_in_one_look_is_one_run_without_its_empty_ends() {
        let found = runs(&row("  ls -la   "));
        assert_eq!(found, [Run { column: 2, cells: 6, text: "ls -la".into(), look: Look::default(), back: Colour::Back, wide: false }]);
        assert_eq!(runs(&row("        ")), []);
        assert_eq!(runs(&[]), []);
    }

    #[test]
    fn a_change_of_look_starts_a_new_run_at_its_own_column() {
        let mut cells = row("error: no");
        for cell in &mut cells[..5] {
            cell.look = red();
        }
        cells[5].look.bold = true;
        let found = runs(&cells);
        assert_eq!(found.len(), 3);
        assert_eq!((found[0].column, found[0].text.as_str(), found[0].look), (0, "error", red()));
        assert_eq!((found[1].column, found[1].text.as_str(), found[1].look.bold), (5, ":", true));
        // The space after the colon starts nothing; the next run begins at the word.
        assert_eq!((found[2].column, found[2].cells, found[2].text.as_str()), (7, 2, "no"));
    }

    #[test]
    fn a_change_of_background_starts_a_new_run_too() {
        // The same text colour all along, on blue for the first two cells.
        let mut cells = row("abcd");
        cells[0].back = Colour::Named(4);
        cells[1].back = Colour::Named(4);
        let found = runs(&cells);
        assert_eq!(found.iter().map(|run| (run.column, run.text.as_str(), run.back)).collect::<Vec<_>>(), [(0, "ab", Colour::Named(4)), (2, "cd", Colour::Back)]);
    }

    #[test]
    fn empty_cells_are_kept_where_a_line_goes_under_them() {
        let mut cells = row("a  ");
        for cell in &mut cells {
            cell.look.underline = true;
        }
        assert_eq!(runs(&cells)[0].text, "a  ");
        // And an underlined gap is drawn even with nothing in it.
        let mut cells = row("  ");
        cells[1].look.underline = true;
        let found = runs(&cells);
        assert_eq!((found[0].column, found[0].cells, found[0].text.as_str()), (1, 1, " "));
    }

    #[test]
    fn a_wide_character_is_a_run_by_itself_and_what_follows_keeps_its_column() {
        // "a", a character two cells wide with its second half, then "b" in column 3.
        let mut cells = row("a日 b");
        cells[1].wide = true;
        cells[2].spacer = true;
        let found = runs(&cells);
        assert_eq!(found.iter().map(|run| (run.column, run.cells, run.text.as_str(), run.wide)).collect::<Vec<_>>(), [(0, 1, "a", false), (1, 2, "日", true), (3, 1, "b", false)]);
        // Two wide characters in a row are two runs.
        let mut cells = row("日 本 ");
        (cells[0].wide, cells[1].spacer, cells[2].wide, cells[3].spacer) = (true, true, true, true);
        assert_eq!(runs(&cells).iter().map(|run| run.column).collect::<Vec<_>>(), [0, 2]);
    }

    #[test]
    fn marks_stay_with_their_character() {
        let mut cells = row("e!");
        cells[0].marks = vec!['\u{301}'];
        let found = runs(&cells);
        assert_eq!(found[0].text, "e\u{301}!");
        assert_eq!(found[0].cells, 2);
    }

    #[test]
    fn only_backgrounds_that_are_not_the_plain_one_are_named() {
        let mut cells = row("ab cd e");
        for column in [0, 1, 2, 5] {
            cells[column].back = Colour::Named(4);
        }
        cells[6].back = Colour::Exact((1, 2, 3));
        assert_eq!(
            fills(&cells),
            [Fill { columns: 0..3, colour: Colour::Named(4) }, Fill { columns: 5..6, colour: Colour::Named(4) }, Fill { columns: 6..7, colour: Colour::Exact((1, 2, 3)) }]
        );
        assert_eq!(fills(&row("plain")), []);
    }

    #[test]
    fn marked_cells_are_found_as_stretches() {
        let mut cells = row("abcdef");
        for column in [1, 2, 3, 5] {
            cells[column].selected = true;
        }
        assert_eq!(selections(&cells), [1..4, 5..6]);
    }

    #[test]
    fn the_colours_after_the_named_ones_are_the_usual_ones() {
        assert_eq!(fixed_colour(16), (0, 0, 0));
        assert_eq!(fixed_colour(21), (0, 0, 255));
        assert_eq!(fixed_colour(196), (255, 0, 0));
        assert_eq!(fixed_colour(208), (255, 135, 0));
        assert_eq!(fixed_colour(231), (255, 255, 255));
        assert_eq!(fixed_colour(232), (8, 8, 8));
        assert_eq!(fixed_colour(255), (238, 238, 238));
    }

    #[test]
    fn a_colour_a_program_names_stays_a_name_until_it_is_redefined() {
        let mut changed = Colors::default();
        assert_eq!(colour_of(Color::Named(NamedColor::Red), &changed), Colour::Named(1));
        assert_eq!(colour_of(Color::Named(NamedColor::BrightCyan), &changed), Colour::Named(14));
        assert_eq!(colour_of(Color::Named(NamedColor::DimGreen), &changed), Colour::Named(2));
        assert_eq!(colour_of(Color::Named(NamedColor::Foreground), &changed), Colour::Text);
        assert_eq!(colour_of(Color::Named(NamedColor::Background), &changed), Colour::Back);
        assert_eq!(colour_of(Color::Indexed(3), &changed), Colour::Named(3));
        assert_eq!(colour_of(Color::Indexed(196), &changed), Colour::Exact((255, 0, 0)));
        // A program that redefines "red" gets its red, by name and by number.
        changed[1] = Some(alacritty_terminal::vte::ansi::Rgb { r: 9, g: 8, b: 7 });
        assert_eq!(colour_of(Color::Named(NamedColor::Red), &changed), Colour::Exact((9, 8, 7)));
        assert_eq!(colour_of(Color::Indexed(1), &changed), Colour::Exact((9, 8, 7)));
    }
}
