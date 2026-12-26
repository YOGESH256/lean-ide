//! The bars to paint, row by row. Where several lines share a row, they are laid over each
//! other: in every column the colour that most of them have there wins, and the bar is the
//! stronger the more of them have text there. So a dense stretch of a long file looks dense, a
//! sparse one looks thin, and no text disappears altogether.

use crate::bars::{Bar, COLUMNS, FileBars, Tone, line_bars};
use crate::fit::Fit;
use std::borrow::Cow;
use syntax::TokenKind;

/// The most bars one picture has. A tall map of a dense file could need more; it is then drawn
/// more coarsely, so that painting it stays quick.
pub const MOST_BARS: usize = 12_000;
/// How many steps of strength there are. Few, so that neighbouring columns mostly have the
/// same one and make one bar together.
pub const STRENGTHS: u8 = 4;
/// In a file too long for colours, at most this many lines are looked at for one row, spread
/// evenly over those that share it. The work is then the same however long the file is.
pub const MOST_LINES_LOOKED_AT: usize = 32;

/// All tones. When two have the same number of lines in a column, the earlier one here wins:
/// the ones that stand out in the text before operators and plain text.
const TONES: [Tone; 10] = [
    Some(TokenKind::Keyword),
    Some(TokenKind::String),
    Some(TokenKind::Comment),
    Some(TokenKind::Number),
    Some(TokenKind::Definition),
    Some(TokenKind::Call),
    Some(TokenKind::Builtin),
    Some(TokenKind::Decorator),
    Some(TokenKind::Operator),
    None,
];

fn index_of(tone: Tone) -> usize {
    TONES.iter().position(|known| *known == tone).unwrap_or(TONES.len() - 1)
}

/// One bar to paint, in columns, `to` not included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowBar {
    pub row: u32,
    pub from: u16,
    pub to: u16,
    pub tone: Tone,
    /// From 1 (few of the lines in this row have text here) to `STRENGTHS` (all of them).
    pub strength: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub bars: Vec<RowBar>,
}

impl Picture {
    /// The picture of a file whose colours are known.
    pub fn coloured(file: &FileBars, fit: &Fit) -> Self {
        Self::new(fit, usize::MAX, |line| Cow::Borrowed(file.bars(line)))
    }

    /// The picture of a file too long for colours, straight from its text.
    pub fn plain<'a>(line: impl Fn(usize) -> &'a str, fit: &Fit) -> Self {
        Self::new(fit, MOST_LINES_LOOKED_AT, |i| Cow::Owned(line_bars(line(i), &[])))
    }

    fn new<'a>(fit: &Fit, most_lines: usize, bars: impl Fn(usize) -> Cow<'a, [Bar]>) -> Self {
        // Every column by itself first; then two columns as one, four as one, and so on, until
        // there are few enough bars. (A row that is one single cell has at most one bar.)
        let mut cell = 1;
        loop {
            let picture = Self::with_cells(fit, most_lines, cell, &bars);
            if picture.bars.len() <= MOST_BARS || cell >= COLUMNS {
                return picture;
            }
            cell *= 2;
        }
    }

    fn with_cells<'a>(fit: &Fit, most_lines: usize, cell: usize, bars: &impl Fn(usize) -> Cow<'a, [Bar]>) -> Self {
        let cells = COLUMNS.div_ceil(cell);
        let mut out: Vec<RowBar> = Vec::new();
        // For each cell and tone, how many bars begin there less how many have ended. Adding
        // these up from the left gives how many lines have that tone in a cell, without
        // touching every cell of every line.
        let mut steps = vec![[0i32; TONES.len()]; cells + 1];
        for row in 0..fit.rows() {
            steps.fill([0; TONES.len()]);
            let shared = fit.lines_of(row);
            let step = shared.len().div_ceil(most_lines).max(1);
            let mut looked_at = 0;
            for line in shared.step_by(step) {
                looked_at += 1;
                for bar in bars(line).iter() {
                    let tone = index_of(bar.tone);
                    steps[bar.from as usize / cell][tone] += 1;
                    steps[(bar.to as usize).div_ceil(cell)][tone] -= 1;
                }
            }
            let mut now = [0i32; TONES.len()];
            for (at, step) in steps[..cells].iter().enumerate() {
                let (mut total, mut most, mut winner) = (0, 0, 0);
                for (tone, count) in now.iter_mut().enumerate() {
                    *count += step[tone];
                    total += *count;
                    if *count > most {
                        (most, winner) = (*count, tone);
                    }
                }
                if total == 0 {
                    continue;
                }
                // (In a wide cell one line can have several bars: more than "all" is all.)
                let strength = (total as usize * STRENGTHS as usize).div_ceil(looked_at).min(STRENGTHS as usize) as u8;
                let (from, to, tone) = ((at * cell) as u16, ((at + 1) * cell).min(COLUMNS) as u16, TONES[winner]);
                match out.last_mut() {
                    Some(bar) if bar.row == row as u32 && bar.to == from && bar.tone == tone && bar.strength == strength => bar.to = to,
                    _ => out.push(RowBar { row: row as u32, from, to, tone, strength }),
                }
            }
        }
        Self { bars: out }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bars::MOST_COLOURED_LINES;
    use std::time::Instant;
    use syntax::Rules;

    fn rules() -> Rules {
        Rules {
            keywords: ["def", "return", "if"].map(String::from).into(),
            comment: Some("#".into()),
            strings: vec!["\"".into()],
            ..Rules::default()
        }
    }

    fn file(lines: &[&str]) -> FileBars {
        let mut bars = FileBars::default();
        bars.update(lines.len(), |i| lines[i], Some(&rules()));
        bars
    }

    const FULL: u8 = STRENGTHS;

    #[test]
    fn a_line_with_a_row_of_its_own_is_drawn_as_it_is() {
        let lines = ["def f", "", "  # why"];
        let picture = Picture::coloured(&file(&lines), &Fit::new(3, 800.0));
        let (keyword, name, comment) = (Some(TokenKind::Keyword), None, Some(TokenKind::Comment));
        assert_eq!(
            picture.bars,
            [
                RowBar { row: 0, from: 0, to: 3, tone: keyword, strength: FULL },
                RowBar { row: 0, from: 4, to: 5, tone: name, strength: FULL },
                RowBar { row: 2, from: 2, to: 3, tone: comment, strength: FULL },
                RowBar { row: 2, from: 4, to: 7, tone: comment, strength: FULL },
            ]
        );
    }

    #[test]
    fn in_a_shared_row_the_colour_most_lines_have_wins_and_few_lines_make_a_faint_bar() {
        // Four lines in a room for one row.
        let lines = ["def", "def", "###", "x  yy"];
        let fit = Fit::new(4, 2.0);
        assert_eq!(fit.rows(), 1);
        let picture = Picture::coloured(&file(&lines), &fit);
        assert_eq!(
            picture.bars,
            [
                // All four lines have text in the first column, three of them in the next two.
                RowBar { row: 0, from: 0, to: 1, tone: Some(TokenKind::Keyword), strength: 4 },
                RowBar { row: 0, from: 1, to: 3, tone: Some(TokenKind::Keyword), strength: 3 },
                // Only one line reaches further: a faint bar, but it is there.
                RowBar { row: 0, from: 3, to: 5, tone: None, strength: 1 },
            ]
        );
    }

    #[test]
    fn on_a_tie_the_colour_that_stands_out_wins_over_plain_text() {
        let picture = Picture::coloured(&file(&["xxx", "def"]), &Fit::new(2, 2.0));
        assert_eq!(picture.bars, [RowBar { row: 0, from: 0, to: 3, tone: Some(TokenKind::Keyword), strength: FULL }]);
    }

    #[test]
    fn a_picture_with_too_many_bars_is_drawn_more_coarsely() {
        // Sixty words of one letter in every line, a thousand lines, each in a row of its own.
        let dense = "x ".repeat(60);
        let lines = vec![dense.as_str(); 1000];
        let fit = Fit::new(1000, 3000.0);
        assert_eq!(fit.rows(), 1000);
        let picture = Picture::coloured(&file(&lines), &fit);
        assert!(!picture.bars.is_empty() && picture.bars.len() <= MOST_BARS);
        // Still every row, and still as far to the right.
        assert_eq!(picture.bars.last().map(|bar| (bar.row, bar.to)), Some((999, COLUMNS as u16)));
    }

    #[test]
    fn a_file_too_long_for_colours_still_shows_its_shape_from_top_to_bottom() {
        let count = 1_000_000;
        // The upper half is indented, the lower half is not.
        let line = |i: usize| if i < count / 2 { "        inside" } else { "outside" };
        let picture = Picture::plain(line, &Fit::new(count, 800.0));
        assert_eq!(picture.bars.len(), 400);
        assert!(picture.bars.iter().all(|bar| bar.tone.is_none() && bar.strength == FULL));
        assert_eq!((picture.bars[0].from, picture.bars[199].from, picture.bars[200].from), (8, 8, 0));
        assert_eq!(picture.bars[399].row, 399);
    }

    /// Lines as code has them: some seventy letters, words of several colours, a few empty.
    fn code(count: usize) -> Vec<String> {
        (0..count)
            .map(|i| match i % 8 {
                0 => format!("def handler_{i}(request, answer):"),
                1 => format!("    # what the caller of number {i} wants to know, in one line"),
                7 => String::new(),
                _ => format!("        if value_{i} > {i}: return format(\"case {i}\", request.name, {i} + 1)"),
            })
            .collect()
    }

    /// Prints how long each step takes (`cargo test -p minimap -- --nocapture`, and with
    /// `--release` for what a person will feel). The limit is far above what was measured, so
    /// that a busy machine does not fail the test; it is there to catch work that grows with
    /// the square of the file.
    #[test]
    fn a_very_long_file_is_worked_out_quickly() {
        for count in [50_000, MOST_COLOURED_LINES] {
            let mut lines = code(count);
            let rules = rules();
            let fit = Fit::new(count, 1000.0);
            let mut bars = FileBars::default();
            let start = Instant::now();
            assert!(FileBars::has_colours(count, |i| &lines[i]));
            assert_eq!(bars.update(count, |i| &lines[i], Some(&rules)), count);
            let opened = start.elapsed();
            lines[count / 2].push('x');
            let start = Instant::now();
            assert_eq!(bars.update(count, |i| &lines[i], Some(&rules)), 1);
            let typed = start.elapsed();
            let start = Instant::now();
            let picture = Picture::coloured(&bars, &fit);
            let drawn = start.elapsed();
            println!("{count} lines: opened {opened:?}, a letter typed {typed:?}, picture {drawn:?} with {} bars", picture.bars.len());
            assert!(picture.bars.len() <= MOST_BARS);
            assert!((opened + typed + drawn).as_secs() < 10);
        }
        let lines = code(1_000_000);
        let start = Instant::now();
        assert!(!FileBars::has_colours(lines.len(), |i| &lines[i]));
        let picture = Picture::plain(|i| &lines[i], &Fit::new(lines.len(), 1000.0));
        println!("{} lines without colours: {:?} with {} bars", lines.len(), start.elapsed(), picture.bars.len());
        assert!(start.elapsed().as_secs() < 10);
    }
}
