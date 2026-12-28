//! Where the words of every line are, and in which colour. Kept from one text to the next: a
//! letter typed in a long file changes one line, and only that line is worked out again.

use std::hash::{DefaultHasher, Hash, Hasher};
use syntax::{LineState, Rules, Span, TokenKind};

/// How many columns of a line are in the map. What is further right is left out: it is off
/// the screen in the editor too, mostly.
pub const COLUMNS: usize = 120;
/// How far a tab reaches: to the next column that this number divides.
const TAB: usize = 4;

/// Files with more lines, or more text, than this get bars without colours. To know the colour
/// of a line, all lines above it must have been read (one of them may open a comment), and
/// that would be felt when such a file is opened.
pub const MOST_COLOURED_LINES: usize = 100_000;
pub const MOST_COLOURED_BYTES: usize = 8 * 1024 * 1024;

/// The colour of a bar, as the kind of text it stands for. None is plain text.
pub type Tone = Option<TokenKind>;

/// One run of letters without a space, in one colour. Counted in columns, `to` not included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub from: u16,
    pub to: u16,
    pub tone: Tone,
}

/// The bars of one line. `spans` are its colours as `syntax::highlight_line` gives them; text
/// between them is plain. Spaces and tabs are gaps, so the indent can be seen.
pub fn line_bars(line: &str, spans: &[Span]) -> Vec<Bar> {
    let mut bars: Vec<Bar> = Vec::new();
    let mut spans = spans.iter().peekable();
    let mut column = 0;
    for (at, letter) in line.char_indices() {
        if column >= COLUMNS {
            break;
        }
        if letter == '\t' {
            column = (column / TAB + 1) * TAB;
            continue;
        }
        if !letter.is_whitespace() {
            while spans.next_if(|span| span.range.end <= at).is_some() {}
            let tone = spans.peek().filter(|span| span.range.start <= at).map(|span| span.kind);
            let here = column as u16;
            match bars.last_mut() {
                Some(bar) if bar.to == here && bar.tone == tone => bar.to += 1,
                _ => bars.push(Bar { from: here, to: here + 1, tone }),
            }
        }
        column += 1;
    }
    bars
}

/// What is kept of one line.
struct Line {
    /// A number made from the line's text: another number means another text.
    mark: u64,
    /// What the line leaves open for the next one (a comment that is not closed yet).
    leaves: LineState,
    bars: Vec<Bar>,
}

/// The bars of every line of a file.
#[derive(Default)]
pub struct FileBars {
    lines: Vec<Line>,
}

impl FileBars {
    /// Whether a file of this size gets colours, and so whether its bars are kept here.
    pub fn has_colours<'a>(count: usize, line: impl Fn(usize) -> &'a str) -> bool {
        count <= MOST_COLOURED_LINES && Self::has_colours_with(count, (0..count).map(|i| line(i).len()).sum())
    }

    /// The same when the length of all lines together is known.
    pub fn has_colours_with(count: usize, bytes: usize) -> bool {
        count <= MOST_COLOURED_LINES && bytes <= MOST_COLOURED_BYTES
    }

    pub fn bars(&self, line: usize) -> &[Bar] {
        self.lines.get(line).map_or(&[], |line| &line.bars)
    }

    /// Takes the text as it is now: `count` lines, read with `line`. `rules` are those of its
    /// language, None for plain text; they must be the same ones every time (for another
    /// language, start with a new `FileBars`). Returns how many lines had to be worked out.
    pub fn update<'a>(&mut self, count: usize, line: impl Fn(usize) -> &'a str, rules: Option<&Rules>) -> usize {
        let marks: Vec<u64> = (0..count).map(|i| mark_of(line(i))).collect();
        // The lines at the top and at the bottom that are the same as before.
        let head = self.lines.iter().zip(&marks).take_while(|(old, new)| old.mark == **new).count();
        let most = self.lines.len().min(count) - head;
        let tail = self.lines.iter().rev().zip(marks.iter().rev()).take(most).take_while(|(old, new)| old.mark == **new).count();

        self.work_out(count, head, tail, (head..count).map(line), rules)
    }

    /// The same when it is known already that the first `head` lines and the last `tail` lines
    /// are as they were at the last call: they are not even looked at. `lines` gives the lines
    /// of the text from line `head` on. After a letter typed in a long file, that is one line.
    pub fn work_out<L: AsRef<str>>(&mut self, count: usize, head: usize, tail: usize, lines: impl Iterator<Item = L>, rules: Option<&Rules>) -> usize {
        let leaves = |lines: &[Line]| lines.last().map_or(LineState::Normal, |line| line.leaves);
        let old_tail_at = self.lines.len() - tail;
        // What the old lines above the unchanged bottom left open for it.
        let mut before_old = leaves(&self.lines[..old_tail_at]);
        let mut old_tail = self.lines.split_off(old_tail_at).into_iter();
        self.lines.truncate(head);
        let mut state = leaves(&self.lines);
        let mut worked_out = 0;
        for (i, line) in (head..count).zip(lines) {
            let line = line.as_ref();
            if i >= count - tail {
                // The same text as before, and it starts in the same state: so does
                // everything below it, and all of it can stay.
                if state == before_old {
                    self.lines.extend(old_tail);
                    break;
                }
                // The change above opened or closed a comment: this line looks different now.
                if let Some(old) = old_tail.next() {
                    before_old = old.leaves;
                }
            }
            let (spans, after) = match rules {
                Some(rules) => syntax::highlight_line(line, state, rules),
                None => (Vec::new(), LineState::Normal),
            };
            self.lines.push(Line { mark: mark_of(line), leaves: after, bars: line_bars(line, &spans) });
            state = after;
            worked_out += 1;
        }
        worked_out
    }
}

fn mark_of(line: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    line.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules {
        Rules {
            keywords: ["def", "return"].map(String::from).into(),
            comment: Some("#".into()),
            block_comment: Some(("/*".into(), "*/".into())),
            strings: vec!["\"".into()],
            ..Rules::default()
        }
    }

    fn update(bars: &mut FileBars, text: &str) -> usize {
        let lines: Vec<&str> = text.split('\n').collect();
        bars.update(lines.len(), |i| lines[i], Some(&rules()))
    }

    /// The bars are what they would be if the file had been opened with this text.
    fn assert_as_if_new(bars: &FileBars, text: &str) {
        let mut new = FileBars::default();
        update(&mut new, text);
        assert_eq!(bars.lines.len(), new.lines.len());
        for i in 0..new.lines.len() {
            assert_eq!(bars.bars(i), new.bars(i), "line {i} of {text:?}");
            assert_eq!(bars.lines[i].leaves, new.lines[i].leaves);
        }
    }

    fn bar(from: u16, to: u16, tone: Tone) -> Bar {
        Bar { from, to, tone }
    }

    #[test]
    fn a_line_has_a_bar_for_every_word_in_its_colour_and_keeps_its_indent() {
        let mut bars = FileBars::default();
        update(&mut bars, "    return \"a b\"  # why");
        let (keyword, string, comment) = (Some(TokenKind::Keyword), Some(TokenKind::String), Some(TokenKind::Comment));
        assert_eq!(bars.bars(0), [bar(4, 10, keyword), bar(11, 13, string), bar(14, 16, string), bar(18, 19, comment), bar(20, 23, comment)]);
        // An empty line, and one of spaces only, have none. Nor has a line that is not there.
        update(&mut bars, "\n    ");
        assert!(bars.bars(0).is_empty() && bars.bars(1).is_empty() && bars.bars(7).is_empty());
    }

    #[test]
    fn text_without_a_language_is_plain_and_letters_of_several_bytes_take_one_column() {
        assert_eq!(line_bars("  é日本 x", &[]), [bar(2, 5, None), bar(6, 7, None)]);
    }

    #[test]
    fn a_tab_reaches_to_the_next_stop() {
        assert_eq!(line_bars("\ta\tb", &[]), [bar(4, 5, None), bar(8, 9, None)]);
    }

    #[test]
    fn a_very_long_line_ends_at_the_edge_of_the_map() {
        assert_eq!(line_bars(&"x".repeat(100_000), &[]), [bar(0, COLUMNS as u16, None)]);
    }

    #[test]
    fn a_letter_typed_in_a_long_file_works_out_one_line() {
        let text: String = (0..1000).map(|i| format!("def f{i}(): return {i}\n")).collect();
        let mut bars = FileBars::default();
        assert_eq!(update(&mut bars, &text), 1001);
        // The same text again: nothing.
        assert_eq!(update(&mut bars, &text), 0);
        let typed = text.replace("def f500()", "def ff500()");
        assert_eq!(update(&mut bars, &typed), 1);
        assert_as_if_new(&bars, &typed);
        // A line added, and lines taken away.
        let added = typed.replace("def f700()", "x\ndef f700()");
        assert_eq!(update(&mut bars, &added), 1);
        assert_as_if_new(&bars, &added);
        assert_eq!(update(&mut bars, &typed), 0);
        assert_as_if_new(&bars, &typed);
    }

    #[test]
    fn a_comment_that_opens_changes_the_colours_below_it_until_it_closes() {
        let before = "a\nb\nc */\nd\ne";
        let mut bars = FileBars::default();
        update(&mut bars, before);
        let opened = "/* a\nb\nc */\nd\ne";
        // The changed line and the two below it that are inside the comment now.
        assert_eq!(update(&mut bars, opened), 3);
        assert_eq!(bars.bars(1), [bar(0, 1, Some(TokenKind::Comment))]);
        assert_eq!(bars.bars(3), [bar(0, 1, None)]);
        assert_as_if_new(&bars, opened);
        assert_eq!(update(&mut bars, before), 3);
        assert_as_if_new(&bars, before);
    }

    #[test]
    fn any_change_gives_the_same_bars_as_opening_the_file_anew() {
        let texts = ["", "a", "a\na\na", "a\na", "/*\na\na", "/*\na\n*/\na", "a\n*/\na", "\n\n\n", "/*\n/*\n*/\n*/", "a\n/*\na\na\n*/\na"];
        for from in texts {
            for to in texts {
                let mut bars = FileBars::default();
                update(&mut bars, from);
                update(&mut bars, to);
                assert_as_if_new(&bars, to);
            }
        }
    }

    #[test]
    fn lines_known_to_be_the_same_are_not_looked_at() {
        let mut bars = FileBars::default();
        update(&mut bars, "a\nb\nc */\nd\ne");
        // The second line opens a comment now: it and the one below it are worked out, and
        // reading stops at the first line that starts as it did before.
        let text = "a\n/* b\nc */\nd\ne";
        let read = std::cell::Cell::new(0);
        let lines = text.split('\n').skip(1).inspect(|_| read.set(read.get() + 1));
        assert_eq!(bars.work_out(5, 1, 3, lines, Some(&rules())), 2);
        assert_eq!(read.get(), 3);
        assert_as_if_new(&bars, text);
        // Lines gone, and a line put in at the very end.
        assert_eq!(bars.work_out(3, 1, 2, ["d", "e"].iter(), Some(&rules())), 0);
        assert_as_if_new(&bars, "a\nd\ne");
        assert_eq!(bars.work_out(4, 3, 0, ["f"].iter(), Some(&rules())), 1);
        assert_as_if_new(&bars, "a\nd\ne\nf");
    }

    #[test]
    fn a_file_with_too_many_lines_or_too_much_text_gets_no_colours() {
        assert!(FileBars::has_colours(MOST_COLOURED_LINES, |_| "x"));
        assert!(!FileBars::has_colours(MOST_COLOURED_LINES + 1, |_| "x"));
        let one_long_line = "x".repeat(MOST_COLOURED_BYTES + 1);
        assert!(!FileBars::has_colours(1, |_| one_long_line.as_str()));
    }
}
