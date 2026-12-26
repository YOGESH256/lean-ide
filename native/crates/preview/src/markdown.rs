//! Reading Markdown: a text into a list of blocks to draw one under the other.
//!
//! This is not all of Markdown, only what the files people keep beside their code use. What it
//! does not know (HTML, footnotes) stays on the page as the plain text it is.
//!
//! The list is flat. A paragraph in a list in a quote is one block that knows what it is
//! inside of (`Block::frames`). So a long file is a long list, and whoever draws it needs to
//! draw only the part in view, however the file is nested.

use crate::inline::{self, Span};
use std::sync::Arc;

/// Lists and quotes deeper than this inside each other are read as text. No real file comes
/// near it; a file made to be nasty could otherwise use up all the room the program has.
const DEEPEST: usize = 24;
/// Code is handed out in blocks of this many lines at most, for the same reason the list is
/// flat: a file of code pasted into the page must not be drawn whole for the few lines in view.
const CODE_LINES: usize = 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// The quotes and list entries this block is inside of, from the outside in.
    pub frames: Vec<Frame>,
    /// How many of them, from the outside, also hold the block before this one.
    pub shared: usize,
    /// No empty line before it: an entry of a list whose entries stand close together, say.
    pub close: bool,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    Quote,
    Entry {
        /// The sign before the entry; only the first block of an entry has it.
        sign: Option<Sign>,
        /// How many characters the widest sign of this list has, so that all entries of a list
        /// begin at the same place, the ninth and the tenth alike.
        room: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sign {
    Bullet,
    /// With the dot or bracket after it: `3.`
    Number(String),
    Task { done: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The level is 1 (the largest) to 6.
    Heading { level: usize, text: Vec<Span> },
    /// Line breaks in it are meant; all other lines were joined.
    Text(Vec<Span>),
    Code {
        text: String,
        /// What the language is called after the three backticks; empty when nothing is said.
        language: String,
        /// Which part of the code this is (0 is the first), and whether it is the last one.
        part: usize,
        last: bool,
        /// The width of the widest line of the whole code, in characters.
        widest: usize,
    },
    /// A line across the page.
    Rule,
    /// A picture that is a file beside this one.
    Picture { file: String, words: String, link: Option<String> },
    /// One row of a table. All rows of a table have the same columns.
    Row { cells: Vec<Vec<Span>>, columns: Arc<Vec<Column>>, heading: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub side: Side,
    /// The length of its longest text, in characters.
    pub longest: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Left,
    Middle,
    Right,
}

pub fn read(text: &str) -> Vec<Block> {
    let text = crate::without_mark(text);
    // A tab counts as blanks up to the next fourth place. In front of a line that decides what
    // the line belongs to; further on it does not matter here.
    let lines: Vec<String> = text.lines().map(untab).collect();
    let mut lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut reader = Reader { blocks: Vec::new(), frames: Vec::new(), shared: 0, blank: true };
    if let Some(end) = facts(&lines) {
        reader.code(&lines[1..end], String::new());
        lines.drain(..=end);
    }
    reader.lines(&lines);
    reader.blocks
}

/// Many files begin with facts about themselves between two lines of `---` (a title, a date),
/// for the program that makes a web site of them. That is no text of the page; it is shown as
/// code. Gives the line it ends with.
fn facts(lines: &[&str]) -> Option<usize> {
    let is_edge = |line: &str| line.trim_end() == "---";
    if !is_edge(lines.first()?) {
        return None;
    }
    // Only when a fact ("title: …") follows at once: a page may just begin with a line across.
    let (name, _) = lines.get(1)?.split_once(':')?;
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    (2..lines.len()).find(|at| is_edge(lines[*at]))
}

fn untab(line: &str) -> String {
    let front = line.len() - line.trim_start_matches([' ', '\t']).len();
    if !line[..front].contains('\t') {
        return line.to_string();
    }
    let mut blanks = 0;
    for c in line[..front].chars() {
        blanks += if c == '\t' { 4 - blanks % 4 } else { 1 };
    }
    format!("{}{}", " ".repeat(blanks), &line[front..])
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// The line without up to `count` blanks at its front.
fn outdent(line: &str, count: usize) -> &str {
    &line[indent(line).min(count)..]
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// The sign a list entry begins with, on its line.
struct Marker {
    /// Blanks before the sign.
    indent: usize,
    /// Where the text of the entry begins.
    content: usize,
    /// The bullet, or what stands after the number. Another one begins another list.
    kind: char,
    number: Option<usize>,
}

fn marker(line: &str) -> Option<Marker> {
    let indent = indent(line);
    let rest = &line[indent..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let kind = rest[digits..].chars().next()?;
    let number = match digits {
        0 if "-*+".contains(kind) => None,
        1..=9 if ".)".contains(kind) => rest[..digits].parse().ok(),
        _ => return None,
    };
    let sign = digits + 1;
    let after = &rest[sign..];
    let blanks = crate::markdown::indent(after);
    if !after.is_empty() && blanks == 0 && !after.starts_with('\t') {
        return None;
    }
    // The text may stand up to four blanks away. Further away it is code inside the entry, and
    // an entry without text begins right after its sign.
    let gap = if is_blank(after) || blanks > 4 { 1 } else { blanks.max(1) };
    Some(Marker { indent, content: indent + sign + gap, kind, number })
}

/// The three or more signs that begin a block of code: which sign, how many, and the name of
/// the language after them.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let rest = line.trim_start_matches(' ');
    if indent(line) > 3 {
        return None;
    }
    let sign = rest.chars().next().filter(|c| "`~".contains(*c))?;
    let count = rest.chars().take_while(|c| *c == sign).count();
    let name = rest[count..].trim();
    // With a backtick further on it is code inside a line of text.
    (count >= 3 && !(sign == '`' && name.contains('`'))).then_some((sign, count, name))
}

fn is_fence_end(line: &str, sign: char, count: usize) -> bool {
    let rest = line.trim();
    indent(line) <= 3 && rest.len() >= count && rest.chars().all(|c| c == sign)
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let rest = line.trim_start_matches(' ');
    let level = rest.bytes().take_while(|byte| *byte == b'#').count();
    let text = &rest[level..];
    if indent(line) > 3 || !(1..=6).contains(&level) || !(text.is_empty() || text.starts_with([' ', '\t'])) {
        return None;
    }
    let text = text.trim();
    // Signs at the end are decoration, when a blank stands before them.
    let bare = text.trim_end_matches('#');
    Some((level, if bare.is_empty() || bare.ends_with([' ', '\t']) { bare.trim_end() } else { text }))
}

fn is_rule(line: &str) -> bool {
    let signs: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    indent(line) <= 3 && signs.len() >= 3 && "-*_".contains(signs[0]) && signs.iter().all(|c| *c == signs[0])
}

/// A line of `===` or `---` right under a text makes a heading of it. Strictly a single sign
/// would do, but that is also how a list begins, and a text must not jump to a heading for the
/// moment between typing the `-` and the blank after it.
fn underline(line: &str) -> Option<usize> {
    let rest = line.trim();
    let all = |sign: char, least: usize| rest.len() >= least && rest.chars().all(|c| c == sign);
    match () {
        _ if indent(line) > 3 => None,
        _ if all('=', 2) => Some(1),
        _ if all('-', 3) => Some(2),
        _ => None,
    }
}

fn is_quote(line: &str) -> bool {
    indent(line) <= 3 && line.trim_start_matches(' ').starts_with('>')
}

/// The cells of a row. A bar after a backslash is part of the text.
fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let cell = cells.last_mut().expect("there is always a cell");
        match c {
            '\\' if chars.peek() == Some(&'|') => cell.extend(chars.next()),
            // Any other sign after a backslash is for the reader of the cell's text.
            '\\' => {
                cell.push(c);
                cell.extend(chars.next());
            }
            '|' => cells.push(String::new()),
            _ => cell.push(c),
        }
    }
    // The bar at the end closes the last cell; it does not begin another.
    if cells.len() > 1 && cells.last().is_some_and(|cell| is_blank(cell)) {
        cells.pop();
    }
    cells.iter().map(|cell| cell.trim().to_string()).collect()
}

/// Whether a table begins here: a row, and under it a line such as `|---|:--:|` with as many
/// cells. Gives the sides its columns are set to.
fn table(lines: &[&str]) -> Option<Vec<Side>> {
    let (first, second) = (lines.first()?, lines.get(1)?);
    if !first.contains('|') || !second.contains('-') || !second.chars().all(|c| "|-: \t".contains(c)) || indent(first) > 3 {
        return None;
    }
    let sides: Option<Vec<Side>> = cells(second)
        .iter()
        .map(|cell| {
            let line = cell.strip_prefix(':').unwrap_or(cell);
            let line = line.strip_suffix(':').unwrap_or(line);
            let is_line = !line.is_empty() && line.chars().all(|c| c == '-');
            is_line.then_some(match (cell.starts_with(':'), cell.ends_with(':')) {
                (true, true) => Side::Middle,
                (false, true) => Side::Right,
                _ => Side::Left,
            })
        })
        .collect();
    sides.filter(|sides| sides.len() == cells(first).len())
}

/// Whether the first of these lines ends the paragraph above it by beginning something else.
fn begins_something(lines: &[&str]) -> bool {
    let line = lines[0];
    let begins_list = || {
        // Only a list that begins with 1: a line of text may well begin with "1984." And an
        // entry must have some text.
        marker(line).is_some_and(|marker| marker.indent <= 3 && marker.number.is_none_or(|number| number == 1) && line.len() > marker.content)
    };
    fence(line).is_some() || heading(line).is_some() || is_rule(line) || is_quote(line) || begins_list() || table(lines).is_some()
}

struct Reader {
    blocks: Vec<Block>,
    /// What the lines being read are inside of.
    frames: Vec<Frame>,
    /// How many of the frames already hold a block.
    shared: usize,
    /// An empty line came before the line being read.
    blank: bool,
}

impl Reader {
    fn push(&mut self, kind: Kind) {
        self.blocks.push(Block { frames: self.frames.clone(), shared: self.shared, close: !self.blank, kind });
        self.shared = self.frames.len();
        self.blank = false;
        // The sign of an entry is given to its first block only.
        for frame in &mut self.frames {
            if let Frame::Entry { sign, .. } = frame {
                *sign = None;
            }
        }
    }

    /// Reads lines that are inside of something.
    fn inside(&mut self, frame: Frame, lines: &[&str]) {
        self.frames.push(frame);
        let before = self.blocks.len();
        self.lines(lines);
        // An entry that has no text yet, or an empty quote, is still there.
        if self.blocks.len() == before {
            self.push(Kind::Text(Vec::new()));
        }
        self.frames.pop();
        self.shared = self.shared.min(self.frames.len());
    }

    fn lines(&mut self, lines: &[&str]) {
        let may_nest = self.frames.len() < DEEPEST;
        let mut at = 0;
        while at < lines.len() {
            let line = lines[at];
            let rest = &lines[at..];
            at += if is_blank(line) {
                self.blank = true;
                1
            } else if indent(line) > 3 {
                self.indented_code(rest)
            } else if let Some((sign, count, name)) = fence(line) {
                self.fenced_code(rest, sign, count, name)
            } else if let Some((level, text)) = heading(line) {
                self.push(Kind::Heading { level, text: inline::read(text) });
                1
            } else if is_rule(line) {
                self.push(Kind::Rule);
                1
            } else if may_nest && is_quote(line) {
                self.quote(rest)
            } else if may_nest && marker(line).is_some() {
                self.list(rest)
            } else if let Some(sides) = table(rest) {
                self.table(rest, sides)
            } else {
                self.paragraph(rest)
            };
        }
    }

    // Each of these reads what begins with the first line and gives how many lines it took.

    fn paragraph(&mut self, lines: &[&str]) -> usize {
        let mut text = String::new();
        let mut taken = 0;
        for (at, line) in lines.iter().enumerate() {
            if is_blank(line) {
                break;
            }
            if at > 0 {
                if let Some(level) = underline(line) {
                    self.push(Kind::Heading { level, text: inline::read(&text.replace('\n', " ")) });
                    return at + 1;
                }
                if begins_something(&lines[at..]) {
                    break;
                }
                // Lines are joined, unless the one before asked for a break: with two blanks
                // at its end or a backslash. A row of a table that is still being typed (its
                // second line is not there yet) also keeps a line of its own.
                let before = lines[at - 1];
                if before.ends_with('\\') {
                    text.pop();
                    text.push('\n');
                } else if before.ends_with("  ") || line.trim_start().starts_with('|') {
                    text.push('\n');
                } else {
                    text.push(' ');
                }
            }
            text.push_str(line.trim());
            taken = at + 1;
        }
        self.text(inline::read(&text));
        taken
    }

    /// A paragraph, with the pictures in it as blocks of their own between its parts.
    fn text(&mut self, spans: Vec<Span>) {
        let mut words: Vec<Span> = Vec::new();
        let has_words = |words: &[Span]| words.iter().any(|span| !is_blank(&span.text));
        for span in spans {
            match span.picture.as_deref().and_then(inline::picture_file) {
                Some(file) => {
                    if has_words(&words) {
                        self.push(Kind::Text(std::mem::take(&mut words)));
                    }
                    words.clear();
                    self.push(Kind::Picture { file, words: span.text, link: span.link });
                }
                // A picture that is not shown leaves its words.
                None => words.push(span),
            }
        }
        if has_words(&words) {
            self.push(Kind::Text(words));
        }
    }

    fn indented_code(&mut self, lines: &[&str]) -> usize {
        // Up to the first line that is not indented; empty lines at the end are not part of it.
        let end = lines.iter().position(|line| !is_blank(line) && indent(line) < 4).unwrap_or(lines.len());
        let end = lines[..end].iter().rposition(|line| !is_blank(line)).map_or(1, |last| last + 1);
        let code: Vec<&str> = lines[..end].iter().map(|line| outdent(line, 4)).collect();
        self.code(&code, String::new());
        end
    }

    fn fenced_code(&mut self, lines: &[&str], sign: char, count: usize, name: &str) -> usize {
        // Without an end (it is being typed) everything that follows is code.
        let end = (1..lines.len()).find(|at| is_fence_end(lines[*at], sign, count));
        let front = indent(lines[0]);
        let code: Vec<&str> = lines[1..end.unwrap_or(lines.len())].iter().map(|line| outdent(line, front)).collect();
        // After the language there can be more, for programs that make web pages.
        let language = name.split([' ', ',', '{']).next().unwrap_or_default().to_string();
        self.code(&code, language);
        end.map_or(lines.len(), |end| end + 1)
    }

    fn code(&mut self, lines: &[&str], language: String) {
        // Tabs are drawn as blanks, so that the width in characters is the width on screen.
        let lines: Vec<String> = lines.iter().map(|line| line.replace('\t', "    ")).collect();
        let widest = lines.iter().map(|line| line.chars().count()).max().unwrap_or(0);
        let parts = lines.len().div_ceil(CODE_LINES).max(1);
        for part in 0..parts {
            let piece = &lines[part * CODE_LINES..lines.len().min((part + 1) * CODE_LINES)];
            self.push(Kind::Code { text: piece.join("\n"), language: language.clone(), part, last: part + 1 == parts, widest });
        }
    }

    fn quote(&mut self, lines: &[&str]) -> usize {
        let mut inside = Vec::new();
        // Code that is still open inside the quote: a line without `>` does not belong to it.
        let mut code: Option<(char, usize)> = None;
        for (at, line) in lines.iter().enumerate() {
            let content = if is_quote(line) {
                let rest = &line.trim_start_matches(' ')[1..];
                rest.strip_prefix(' ').unwrap_or(rest)
            } else if code.is_none() && goes_on(&inside, &lines[at..]) {
                line.trim_start()
            } else {
                break;
            };
            follow_code(&mut code, content);
            inside.push(content);
        }
        self.inside(Frame::Quote, &inside);
        inside.len()
    }

    fn list(&mut self, lines: &[&str]) -> usize {
        // First the lines are shared out among the entries, then the entries are read: the
        // room for the signs is known only when all of them are.
        let mut entries: Vec<(Marker, Vec<&str>, bool)> = Vec::new();
        let mut at = 0;
        let mut blank = self.blank;
        while at < lines.len() {
            if is_blank(lines[at]) {
                blank = true;
                at += 1;
                continue;
            }
            let Some(marker) = marker(lines[at]) else { break };
            let same_list = entries.first().is_none_or(|(first, _, _)| first.kind == marker.kind && first.number.is_some() == marker.number.is_some());
            if !same_list || marker.indent > 3 || is_rule(lines[at]) {
                break;
            }
            let (inside, taken) = entry(&lines[at..], &marker);
            entries.push((marker, inside, blank));
            // Empty lines after an entry are read again by the loop: they say how far apart
            // the entries stand, or they end the list.
            at += taken;
            blank = false;
        }
        let first = entries.first().and_then(|(marker, _, _)| marker.number);
        // In a list people often number every entry "1." and leave the counting to the reader.
        let signs: Vec<Option<String>> = entries.iter().enumerate().map(|(place, (marker, _, _))| first.map(|first| format!("{}{}", first + place, marker.kind))).collect();
        let room = signs.iter().flatten().map(String::len).max().unwrap_or(1);
        for ((_, mut inside, blank), number) in entries.into_iter().zip(signs) {
            let mut sign = number.map_or(Sign::Bullet, Sign::Number);
            // `[ ]` and `[x]` make the entry a task.
            let task = [("[ ]", false), ("[x]", true), ("[X]", true)].into_iter().find_map(|(box_, done)| {
                let rest = inside.first()?.strip_prefix(box_)?;
                (rest.is_empty() || rest.starts_with(' ')).then_some((rest.trim_start(), done))
            });
            if let Some((rest, done)) = task {
                sign = Sign::Task { done };
                inside[0] = rest;
            }
            self.blank = blank;
            self.inside(Frame::Entry { sign: Some(sign), room }, &inside);
        }
        // The empty lines at the end were passed over; what follows stands apart from the list.
        self.blank = blank;
        at
    }

    fn table(&mut self, lines: &[&str], sides: Vec<Side>) -> usize {
        // Up to an empty line or the beginning of something else.
        let end = (2..lines.len()).find(|at| is_blank(lines[*at]) || (!lines[*at].trim_start().starts_with('|') && begins_something(&lines[*at..]))).unwrap_or(lines.len());
        let rows: Vec<Vec<Vec<Span>>> = lines[..end].iter().enumerate().filter(|(at, _)| *at != 1).map(|(_, line)| cells(line).iter().map(|cell| inline::read(cell)).collect()).collect();
        // A row may have more cells than the heading: they get columns too, so that nothing
        // of the file is missing.
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        let columns: Vec<Column> = (0..count)
            .map(|column| Column {
                side: sides.get(column).copied().unwrap_or_default(),
                longest: rows.iter().filter_map(|row| row.get(column)).map(|cell| cell.iter().map(|span| span.text.chars().count()).sum()).max().unwrap_or(0),
            })
            .collect();
        let columns = Arc::new(columns);
        for (at, mut cells) in rows.into_iter().enumerate() {
            cells.resize(count, Vec::new());
            self.push(Kind::Row { cells, columns: columns.clone(), heading: at == 0 });
        }
        end
    }
}

/// Whether a line that lacks the sign (or the indent) of what is above it still goes on the
/// paragraph there: people leave out the `>` of a quote's later lines.
fn goes_on(above: &[&str], lines: &[&str]) -> bool {
    let is_text = |line: &str| !is_blank(line) && heading(line).is_none() && !is_rule(line) && fence(line).is_none();
    !is_blank(lines[0]) && above.last().is_some_and(|line| is_text(line)) && !begins_something(lines) && marker(lines[0]).is_none()
}

/// Keeps track of whether the lines so far leave a block of code open.
fn follow_code(open: &mut Option<(char, usize)>, line: &str) {
    match *open {
        Some((sign, count)) if is_fence_end(line, sign, count) => *open = None,
        Some(_) => {}
        None => *open = fence(line).map(|(sign, count, _)| (sign, count)),
    }
}

/// The lines of the list entry that begins with the first line, without the indent they have as
/// part of it, and how many lines that are.
fn entry<'a>(lines: &[&'a str], marker: &Marker) -> (Vec<&'a str>, usize) {
    let first = lines[0].get(marker.content..).unwrap_or_default();
    let mut inside = vec![first];
    let mut code = None;
    follow_code(&mut code, first);
    // Up to the last line that is not empty.
    let mut taken = 1;
    // How far the lines of the entry are indented.
    let mut front = marker.content;
    for (at, line) in lines.iter().enumerate().skip(1) {
        let content = if is_blank(line) {
            ""
        } else if indent(line) >= front {
            &line[front..]
        } else if code.is_none() && indent(line) >= marker.indent + 2 && self::marker(line).is_some() {
            // Strictly, a list inside "10. text" has to be indented by four. Many people
            // indent by two whatever the sign is, and what they mean is plain to see. The lines that follow are measured from there.
            front = indent(line);
            &line[front..]
        } else if code.is_none() && taken == at && goes_on(&inside, &lines[at..]) {
            line.trim_start()
        } else {
            break;
        };
        follow_code(&mut code, content);
        inside.push(content);
        if !is_blank(line) {
            taken = at + 1;
        }
    }
    inside.truncate(taken);
    (inside, taken)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The blocks as text, a line for each: what it is inside of, then what it is.
    fn shown(text: &str) -> Vec<String> {
        read(text)
            .iter()
            .map(|block| {
                let mut line = String::new();
                for frame in &block.frames {
                    match frame {
                        Frame::Quote => line.push_str("> "),
                        Frame::Entry { sign: None, .. } => line.push_str("  "),
                        Frame::Entry { sign: Some(Sign::Bullet), .. } => line.push_str("- "),
                        Frame::Entry { sign: Some(Sign::Number(number)), .. } => line.push_str(&format!("{number} ")),
                        Frame::Entry { sign: Some(Sign::Task { done }), .. } => line.push_str(if *done { "[x] " } else { "[ ] " }),
                    }
                }
                line + &match &block.kind {
                    Kind::Heading { level, text } => format!("h{level}({})", inline::plain(text)),
                    Kind::Text(text) => inline::plain(text),
                    Kind::Code { text, language, .. } => format!("code {language}({text})"),
                    Kind::Rule => "rule".into(),
                    Kind::Picture { file, words, .. } => format!("picture({file}, {words})"),
                    Kind::Row { cells, heading, .. } => format!("{}{}", if *heading { "head" } else { "row" }, cells.iter().map(|cell| format!("|{}", inline::plain(cell))).collect::<String>()),
                }
            })
            .collect()
    }

    #[test]
    fn headings_have_six_sizes() {
        assert_eq!(shown("# One\n## Two ##\n### Three\n#### Four\n##### Five\n###### Six"), ["h1(One)", "h2(Two)", "h3(Three)", "h4(Four)", "h5(Five)", "h6(Six)"]);
        // Seven signs, or no blank after them, make no heading.
        assert_eq!(shown("####### x\n\n#tag\n\n# C#\n\n#"), ["####### x", "#tag", "h1(C#)", "h1()"]);
    }

    #[test]
    fn a_line_under_a_text_makes_it_a_heading() {
        assert_eq!(shown("Title\n=====\n\nPart\n---\ntext"), ["h1(Title)", "h2(Part)", "text"]);
        // One sign is not enough: that is a list being typed.
        assert_eq!(shown("text\n-"), ["text -"]);
    }

    #[test]
    fn lines_of_a_paragraph_are_joined_and_an_empty_line_ends_it() {
        assert_eq!(shown("one\ntwo\n\n\nthree"), ["one two", "three"]);
        assert_eq!(shown("one  \ntwo\\\nthree"), ["one\ntwo\nthree"]);
        assert_eq!(shown("one\r\ntwo\r\n"), ["one two"]);
        assert_eq!(shown(""), Vec::<String>::new());
    }

    #[test]
    fn a_line_across_the_page_is_known_in_its_three_ways() {
        assert_eq!(shown("a\n\n---\n***\n_ _ _\n--"), ["a", "rule", "rule", "rule", "--"]);
    }

    #[test]
    fn lists_are_nested_by_their_indent() {
        assert_eq!(shown("- a\n  - b\n    - c\n- d"), ["- a", "  - b", "    - c", "- d"]);
        assert_eq!(shown("* a\n    * b\n* c"), ["- a", "  - b", "- c"]);
        assert_eq!(shown("- a\n\t- b"), ["- a", "  - b"]);
        assert_eq!(shown("1. a\n   - b\n2. c"), ["1. a", "  - b", "2. c"]);
        // Indented by two where strictly three are needed.
        assert_eq!(shown("1. a\n  - b\n    - c\n2. d"), ["1. a", "  - b", "    - c", "2. d"]);
        assert_eq!(shown("- - a"), ["- - a"]);
    }

    #[test]
    fn numbered_lists_count_from_their_first_number() {
        assert_eq!(shown("1. a\n1. b\n1. c"), ["1. a", "2. b", "3. c"]);
        assert_eq!(shown("9) a\n10) b"), ["9) a", "10) b"]);
        let rooms: Vec<Frame> = read("9. a\n9. b").iter().map(|block| block.frames[0].clone()).collect();
        assert!(rooms.iter().all(|frame| matches!(frame, Frame::Entry { room: 3, .. })));
        // A number at the start of a later line of a text begins no list.
        assert_eq!(shown("It was in\n1984. Then"), ["It was in 1984. Then"]);
    }

    #[test]
    fn an_entry_can_hold_more_than_one_paragraph_and_code() {
        assert_eq!(shown("- a\nstill a\n\n  more\n\n  ```\n  x\n\n   y\n  ```\n- b\n\nafter"), ["- a still a", "  more", "  code (x\n\n y)", "- b", "after"]);
        let blocks = read("- a\n- b\n\n- c\n\nd");
        assert_eq!(blocks.iter().map(|block| block.close).collect::<Vec<_>>(), [false, true, false, false]);
    }

    #[test]
    fn tasks_have_a_box() {
        assert_eq!(shown("- [ ] a\n- [x] b\n- [X] c\n- [ ]\n- [y] d\n- [x](z)"), ["[ ] a", "[x] b", "[x] c", "[ ] ", "- [y] d", "- x"]);
    }

    #[test]
    fn a_list_that_is_being_typed_shows_every_entry() {
        assert_eq!(shown("- a\n- "), ["- a", "- "]);
        assert_eq!(shown("- a\n-"), ["- a", "- "]);
        assert_eq!(shown("1."), ["1. "]);
        assert_eq!(shown("text\n- a"), ["text", "- a"]);
        assert_eq!(shown("-a"), ["-a"]);
    }

    #[test]
    fn quotes_hold_any_other_block() {
        assert_eq!(shown("> a\n> b\nstill b\n>\n> - c\n> > d\n\ne"), ["> a b still b", "> - c", "> > d", "e"]);
        assert_eq!(shown(">"), ["> "]);
        assert_eq!(shown("- a\n  > b"), ["- a", "  > b"]);
        assert_eq!(shown("> ```\n> x\ny"), ["> code (x)", "y"]);
    }

    #[test]
    fn a_block_knows_what_it_shares_with_the_one_before() {
        let shared = |text: &str| read(text).iter().map(|block| block.shared).collect::<Vec<_>>();
        assert_eq!(shared("> a\n>\n> b\n\n---\n\n> c"), [0, 1, 0, 0]);
        // Two quotes with an empty line between them are two.
        assert_eq!(shared("> a\n\n> b"), [0, 0]);
        // In a quote, another entry of a list shares the quote and not the entry.
        assert_eq!(shared("> - a\n>   - b\n> - c"), [0, 2, 1]);
    }

    #[test]
    fn code_between_fences_is_kept_as_it_is() {
        assert_eq!(shown("```rust\nfn a() {\n    **b**\n}\n```\nafter"), ["code rust(fn a() {\n    **b**\n})", "after"]);
        assert_eq!(shown("~~~\n```\n~~~"), ["code (```)"]);
        assert_eq!(shown("````\n```\n````"), ["code (```)"]);
        // Not closed yet: everything after it is code.
        assert_eq!(shown("```\na\n\n# b"), ["code (a\n\n# b)"]);
        assert_eq!(shown("```"), ["code ()"]);
        assert_eq!(shown("text\n```\na\n```"), ["text", "code (a)"]);
        assert_eq!(shown("a\n\n    b\n\n      c\n\nd"), ["a", "code (b\n\n  c)", "d"]);
    }

    #[test]
    fn long_code_comes_in_parts_that_know_each_other() {
        let text = format!("```\n{}long line\n```", "x\n".repeat(CODE_LINES * 2));
        let parts: Vec<(usize, bool, usize)> = read(&text)
            .iter()
            .map(|block| match block.kind {
                Kind::Code { part, last, widest, .. } => (part, last, widest),
                _ => panic!(),
            })
            .collect();
        assert_eq!(parts, [(0, false, 9), (1, false, 9), (2, true, 9)]);
    }

    #[test]
    fn tables_have_a_heading_and_rows_of_the_same_columns() {
        assert_eq!(shown("| a | b |\n|---|--:|\n| 1 | 2 |\n| x \\| y |\nafter | all\n\nend"), ["head|a|b", "row|1|2", "row|x | y|", "row|after|all", "end"]);
        assert_eq!(shown("a | b\n--|--\n1 | 2 | 3"), ["head|a|b|", "row|1|2|3"]);
        let Kind::Row { columns, .. } = &read("a|b|c\n:-|:-:|-:\nlonger|x|y")[0].kind else { panic!() };
        assert_eq!(columns.iter().map(|column| (column.side, column.longest)).collect::<Vec<_>>(), [(Side::Left, 6), (Side::Middle, 1), (Side::Right, 1)]);
        assert_eq!(shown("text\n| a |\n|---|\n# h"), ["text", "head|a", "h1(h)"]);
    }

    #[test]
    fn a_table_that_is_being_typed_keeps_its_lines() {
        assert_eq!(shown("| a | b |"), ["| a | b |"]);
        assert_eq!(shown("| a | b |\n|--"), ["| a | b |\n|--"]);
        assert_eq!(shown("| a | b |\n|--|--|\n|"), ["head|a|b", "row||"]);
    }

    #[test]
    fn a_picture_beside_the_file_is_a_block_and_one_from_the_internet_is_its_words() {
        assert_eq!(shown("see ![a cat](cat.png) there"), ["see ", "picture(cat.png, a cat)", " there"]);
        assert_eq!(shown("![a cat](https://a.b/cat.png)"), ["a cat"]);
        assert_eq!(shown("- ![](x/y.png)"), ["- picture(x/y.png, x/y.png)"]);
    }

    #[test]
    fn facts_at_the_top_of_a_file_are_shown_as_code() {
        assert_eq!(shown("---\ntitle: A\ndate: today\n---\n# A"), ["code (title: A\ndate: today)", "h1(A)"]);
        assert_eq!(shown("---\n\ntext\n\n---"), ["rule", "text", "rule"]);
        assert_eq!(shown("---\ntitle: A"), ["rule", "title: A"]);
    }

    #[test]
    fn what_is_not_known_stays_as_plain_text() {
        assert_eq!(shown("<div align=\"center\">\n<!-- note -->\n</div>\n\nnote[^1]\n\n[a]: https://b.c"), ["<div align=\"center\"> <!-- note --> </div>", "note[^1]", "[a]: https://b.c"]);
    }

    const EVERYTHING: &str = "---\ntitle: x\n---\n# Head **bold**\n\ntext *it* `co\nde` [l](https://a.b)  \nbreak\n\n- one\n  1. two\n\n     para\n- [ ] task\n\n> quote\nlazy\n> - in\n\n```rust\nlet a = 1;\n```\n\n| a | b |\n|---|:-:|\n| c | d |\n\n![p](q.png)\n\nSet\n===\n\n***\n\n    code\n";

    #[test]
    fn no_word_is_lost_wherever_the_text_is_cut_off() {
        for (end, _) in EVERYTHING.char_indices() {
            let cut = &EVERYTHING[..end];
            let shown = shown(cut).join("\n");
            for word in cut.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty() && !["https", "a", "b"].contains(word)) {
                assert!(shown.contains(word), "{word} is missing from {shown:?}, read from {cut:?}");
            }
        }
    }

    #[test]
    fn a_text_made_to_be_nasty_does_not_stop_the_reader() {
        for piece in [">", "> ", "- ", "1. ", "  ", "|", "```", "#", "\t", "* > "] {
            read(&piece.repeat(5000));
            read(&format!("{piece}\n").repeat(5000));
        }
        // Lists each deeper than the one before.
        let deep: String = (0..300).map(|level| format!("{}- x\n", "  ".repeat(level))).collect();
        assert_eq!(shown(&deep).join(" ").matches('x').count(), 300);
    }

    #[test]
    fn a_large_file_is_read_quickly() {
        let began = std::time::Instant::now();
        let blocks = read(&EVERYTHING[20..].repeat(2000));
        assert!(blocks.len() > 20_000);
        assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    }
}
