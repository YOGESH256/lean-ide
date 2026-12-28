//! Colouring for any language, one line at a time. No screen code here.
//!
//! The scanner knows no language. A `Rules` value, filled from a pack file, tells it which
//! words are keywords, what starts a comment, which quotes make a string, and so on.
//!
//! The scanner walks the line byte by byte. Every token it recognises starts and ends on an
//! ASCII byte, on one of the marks from the rules, or at the end of the line, so every span is
//! on a char boundary even when the line holds non-ASCII text.

use std::collections::HashSet;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    String,
    Comment,
    Number,
    /// A name right after a defining word such as `def`, `class` or `function`.
    Definition,
    /// A name followed by `(`.
    Call,
    Builtin,
    Operator,
    Decorator,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// Byte range inside the line.
    pub range: Range<usize>,
    pub kind: TokenKind,
}

/// What one language looks like to the scanner. Everything is optional: empty rules colour
/// only numbers, operators and calls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub keywords: HashSet<String>,
    pub builtins: HashSet<String>,
    /// Words after which the next name is a definition: `def`, `class`, `function`.
    pub defines: HashSet<String>,
    /// Mark that starts a comment running to the end of the line: `#`, `//`.
    pub comment: Option<String>,
    /// Marks that open and close a comment that can run over several lines: `/*` and `*/`.
    pub block_comment: Option<(String, String)>,
    /// Quotes of strings that end with the line: `"`, `'`.
    pub strings: Vec<String>,
    /// Quotes of strings that may run over several lines: `"""`, `` ` ``.
    pub multiline_strings: Vec<String>,
    /// Letters allowed directly before a quote, as in `f"..."` or `rb'...'`.
    pub string_prefixes: String,
    /// Mark that starts a decorator at the beginning of a line: `@`.
    pub decorator: Option<String>,
}

/// What a line leaves open for the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineState {
    #[default]
    Normal,
    /// Inside a string that runs over lines; the number says which of `Rules::multiline_strings`.
    InString(usize),
    /// Inside a comment that runs over lines.
    InBlockComment,
}

/// The state every line starts in, worked out from the top of a file as far as it was needed
/// and kept while the text changes: a change on one line says nothing new about the lines
/// above it, so only what is below has to be worked out again, and that only when it is needed.
#[derive(Clone, Debug, Default)]
pub struct LineStates {
    /// One for each line from the first on. (The first line starts in the normal state, which
    /// is also what a line gets that is not in the list.)
    states: Vec<LineState>,
}

impl LineStates {
    /// The state line `line` starts in. Only right when `work_out` has got as far as that.
    pub fn at(&self, line: usize) -> LineState {
        self.states.get(line).copied().unwrap_or_default()
    }

    /// The text changed on line `line` and maybe below it: how that line starts still holds,
    /// how the ones after it start does not.
    pub fn forget_below(&mut self, line: usize) {
        self.states.truncate(line + 1);
    }

    /// Works out the states up to line `last`. `lines_from` gives the lines of the text from a
    /// line on. Returns how many lines were read.
    pub fn work_out<Line: AsRef<str>, Lines: Iterator<Item = Line>>(&mut self, last: usize, rules: &Rules, lines_from: impl FnOnce(usize) -> Lines) -> usize {
        if self.states.is_empty() {
            self.states.push(LineState::default());
        }
        let known = self.states.len() - 1;
        for line in lines_from(known).take(last.saturating_sub(known)) {
            self.states.push(highlight_line(line.as_ref(), self.states[self.states.len() - 1], rules).1);
        }
        self.states.len() - 1 - known
    }
}

const OPERATORS: &[u8] = b"+-*/%=<>!&|^~:";

/// A line longer than this (in bytes) gets no colours, and hands on the state it started with.
/// Nobody reads a file packed into one line for its colours, and working them out for 5 MB took
/// a tenth of a second for every letter typed.
pub const LONGEST_COLOURED: usize = 100_000;

/// Colours one line. `state` is what the line before left open; the returned state goes to the
/// next line. Spans are in order and do not overlap; text between spans is plain.
pub fn highlight_line(line: &str, state: LineState, rules: &Rules) -> (Vec<Span>, LineState) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    if len > LONGEST_COLOURED {
        return (spans, state);
    }
    let mut i = 0;

    // A line that starts inside a string or comment from the line before: it is that, up to
    // the closing mark.
    let open = match state {
        LineState::InString(which) => rules.multiline_strings.get(which).map(|quote| (quote.as_str(), TokenKind::String)),
        LineState::InBlockComment => rules.block_comment.as_ref().map(|(_, close)| (close.as_str(), TokenKind::Comment)),
        LineState::Normal => None,
    };
    if let Some((close, kind)) = open {
        let escapes = kind == TokenKind::String;
        match find_close(bytes, 0, close.as_bytes(), escapes) {
            Some(end) => {
                push(&mut spans, 0..end, kind);
                i = end;
            }
            None => {
                push(&mut spans, 0..len, kind);
                return (spans, state);
            }
        }
    }

    // A decorator: its mark and a dotted name as the first thing on the line.
    if i == 0 {
        if let Some(mark) = &rules.decorator {
            let indent = bytes.iter().take_while(|b| **b == b' ' || **b == b'\t').count();
            if starts_with(bytes, indent, mark) {
                let mut end = indent + mark.len();
                while end < len && (is_ident_byte(bytes[end]) || bytes[end] == b'.') {
                    end += 1;
                }
                push(&mut spans, indent..end, TokenKind::Decorator);
                i = end;
            }
        }
    }

    // True right after a defining word: the next name is a definition.
    let mut after_def = false;

    while i < len {
        let c = bytes[i];

        if c == b' ' || c == b'\t' {
            i += 1;
            continue;
        }

        // A comment that can run over lines.
        if let Some((open, close)) = &rules.block_comment {
            if starts_with(bytes, i, open) {
                match find_close(bytes, i + open.len(), close.as_bytes(), false) {
                    Some(end) => {
                        push(&mut spans, i..end, TokenKind::Comment);
                        i = end;
                        after_def = false;
                        continue;
                    }
                    None => {
                        push(&mut spans, i..len, TokenKind::Comment);
                        return (spans, LineState::InBlockComment);
                    }
                }
            }
        }

        // A comment to the end of the line.
        if let Some(mark) = &rules.comment {
            if starts_with(bytes, i, mark) {
                push(&mut spans, i..len, TokenKind::Comment);
                break;
            }
        }

        if let Some((quote_at, quote)) = string_start(bytes, i, rules) {
            let (end, next_state) = scan_string(bytes, quote_at, quote, rules);
            push(&mut spans, i..end, TokenKind::String);
            if next_state != LineState::Normal {
                return (spans, next_state);
            }
            i = end;
            after_def = false;
            continue;
        }

        let dot_number = c == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
        if c.is_ascii_digit() || dot_number {
            let end = scan_number(bytes, i);
            push(&mut spans, i..end, TokenKind::Number);
            i = end;
            after_def = false;
            continue;
        }

        if is_ident_start(c) {
            let mut end = i;
            while end < len && is_ident_byte(bytes[end]) {
                end += 1;
            }
            let word = &line[i..end];
            let called = bytes.get(end) == Some(&b'(');
            let kind = if after_def {
                Some(TokenKind::Definition)
            } else if rules.keywords.contains(word) {
                Some(TokenKind::Keyword)
            } else if rules.builtins.contains(word) {
                Some(TokenKind::Builtin)
            } else if called {
                Some(TokenKind::Call)
            } else {
                None
            };
            if let Some(kind) = kind {
                push(&mut spans, i..end, kind);
            }
            after_def = rules.defines.contains(word);
            i = end;
            continue;
        }

        if OPERATORS.contains(&c) {
            let mut end = i;
            while end < len && OPERATORS.contains(&bytes[end]) {
                end += 1;
            }
            push(&mut spans, i..end, TokenKind::Operator);
            i = end;
            after_def = false;
            continue;
        }

        // Anything else (brackets, commas, dots) is plain. Only ASCII reaches here, because
        // every byte >= 0x80 is treated as part of a name.
        i += 1;
        after_def = false;
    }

    (spans, LineState::Normal)
}

fn push(spans: &mut Vec<Span>, range: Range<usize>, kind: TokenKind) {
    if !range.is_empty() {
        spans.push(Span { range, kind });
    }
}

/// Whether `mark` stands at byte `at`. An empty mark never matches.
fn starts_with(bytes: &[u8], at: usize, mark: &str) -> bool {
    !mark.is_empty() && bytes.get(at..).is_some_and(|rest| rest.starts_with(mark.as_bytes()))
}

/// Letters, digits, `_`, and any non-ASCII byte (so `héllo` is one name).
fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn is_ident_start(b: u8) -> bool {
    is_ident_byte(b) && !b.is_ascii_digit()
}

/// Which quote of the rules a string uses.
#[derive(Clone, Copy)]
enum Quote {
    /// Ends with the line; the number says which of `Rules::strings`.
    OneLine(usize),
    /// May run over lines; the number says which of `Rules::multiline_strings`.
    ManyLines(usize),
}

/// If a string starts at `i` (after up to two prefix letters such as `f` or `rb`), where its
/// opening quote is and which quote it is. Only called at the start of a token, so a prefix
/// letter is never the tail of a longer name (the main loop consumes names whole).
fn string_start(bytes: &[u8], i: usize, rules: &Rules) -> Option<(usize, Quote)> {
    for prefix in 0..=2 {
        let at = i + prefix;
        // Longer quotes first, so `"""` is not taken for `"`.
        if let Some(which) = rules.multiline_strings.iter().position(|q| starts_with(bytes, at, q)) {
            return Some((at, Quote::ManyLines(which)));
        }
        if let Some(which) = rules.strings.iter().position(|q| starts_with(bytes, at, q)) {
            return Some((at, Quote::OneLine(which)));
        }
        let is_prefix = bytes.get(at).is_some_and(|b| rules.string_prefixes.as_bytes().contains(b));
        if !is_prefix {
            return None;
        }
    }
    None
}

/// Scans a string whose opening quote is at `quote_at`. Returns where it ends and the state it
/// leaves: an unclosed many-line string carries over, an unclosed one-line string does not.
fn scan_string(bytes: &[u8], quote_at: usize, quote: Quote, rules: &Rules) -> (usize, LineState) {
    match quote {
        Quote::ManyLines(which) => {
            let mark = rules.multiline_strings[which].as_bytes();
            match find_close(bytes, quote_at + mark.len(), mark, true) {
                Some(end) => (end, LineState::Normal),
                None => (bytes.len(), LineState::InString(which)),
            }
        }
        Quote::OneLine(which) => {
            let mark = rules.strings[which].as_bytes();
            let end = find_close(bytes, quote_at + mark.len(), mark, true).unwrap_or(bytes.len());
            (end, LineState::Normal)
        }
    }
}

/// From `from`, finds the closing `mark`. Returns the byte just after it. With `escapes`, a
/// backslash hides the byte after it (so `\"` does not close a string).
fn find_close(bytes: &[u8], from: usize, mark: &[u8], escapes: bool) -> Option<usize> {
    let mut j = from;
    while j < bytes.len() {
        if escapes && bytes[j] == b'\\' {
            j += 2;
        } else if bytes[j..].starts_with(mark) {
            return Some(j + mark.len());
        } else {
            j += 1;
        }
    }
    None
}

/// Scans a number starting at `start`: `42`, `1_000`, `3.14`, `.5`, `1e-9`, `0xFF`, `0o7`,
/// `0b1010`, `2j`.
fn scan_number(bytes: &[u8], start: usize) -> usize {
    let len = bytes.len();
    let digits = |mut j: usize| {
        while j < len && (bytes[j].is_ascii_digit() || bytes[j] == b'_') {
            j += 1;
        }
        j
    };

    let radix = bytes.get(start + 1).map(|b| b.to_ascii_lowercase());
    if bytes[start] == b'0' && matches!(radix, Some(b'x' | b'o' | b'b')) {
        let mut j = start + 2;
        while j < len && (bytes[j].is_ascii_hexdigit() || bytes[j] == b'_') {
            j += 1;
        }
        return j;
    }

    let mut j = digits(start);
    if bytes.get(j) == Some(&b'.') {
        j = digits(j + 1);
    }
    if matches!(bytes.get(j), Some(b'e' | b'E')) {
        let mut k = j + 1;
        if matches!(bytes.get(k), Some(b'+' | b'-')) {
            k += 1;
        }
        if bytes.get(k).is_some_and(u8::is_ascii_digit) {
            j = digits(k);
        }
    }
    if matches!(bytes.get(j), Some(b'j' | b'J')) {
        j += 1;
    }
    j
}

#[cfg(test)]
mod tests {
    use super::TokenKind::*;
    use super::*;

    // `String` here is the token kind (imported above), so the text type is spelled out.
    fn words(list: &[&str]) -> HashSet<std::string::String> {
        list.iter().map(|w| w.to_string()).collect()
    }

    /// Rules like the Python pack's.
    fn python() -> Rules {
        Rules {
            keywords: words(&[
                "def", "class", "return", "if", "elif", "else", "for", "while", "in", "not", "and", "or", "is", "None",
                "True", "False", "import", "from", "as", "with", "try", "except", "pass", "lambda", "async", "await",
            ]),
            builtins: words(&["print", "len", "range", "int", "str", "self", "cls"]),
            defines: words(&["def", "class"]),
            comment: Some("#".into()),
            block_comment: None,
            strings: vec!["\"".into(), "'".into()],
            multiline_strings: vec!["\"\"\"".into(), "'''".into()],
            string_prefixes: "rbfuRBFU".into(),
            decorator: Some("@".into()),
        }
    }

    /// Rules like a JavaScript pack's: other comment marks, a comment that runs over lines,
    /// a one-character many-line string, no string prefixes.
    fn javascript() -> Rules {
        Rules {
            keywords: words(&["const", "let", "function", "return", "if", "else", "class", "new", "import", "from", "export"]),
            builtins: words(&["console", "Math"]),
            defines: words(&["function", "class"]),
            comment: Some("//".into()),
            block_comment: Some(("/*".into(), "*/".into())),
            strings: vec!["\"".into(), "'".into()],
            multiline_strings: vec!["`".into()],
            string_prefixes: "".into(),
            decorator: None,
        }
    }

    fn js(line: &str) -> Vec<(&str, TokenKind)> {
        run_with(line, LineState::Normal, &javascript()).0
    }

    /// Colours `line` from `state`, checks the spans are well formed, and returns each span's
    /// text with its kind, plus the state for the next line.
    fn run<'a>(line: &'a str, state: LineState) -> (Vec<(&'a str, TokenKind)>, LineState) {
        run_with(line, state, &python())
    }

    /// The same for any rules.
    fn run_with<'a>(line: &'a str, state: LineState, rules: &Rules) -> (Vec<(&'a str, TokenKind)>, LineState) {
        let (spans, next) = highlight_line(line, state, rules);
        assert_well_formed(line, &spans);
        let pieces = spans.iter().map(|s| (&line[s.range.clone()], s.kind)).collect();
        (pieces, next)
    }

    /// Same as `run` from a normal state, ignoring the next state.
    fn hl(line: &str) -> Vec<(&str, TokenKind)> {
        run(line, LineState::Normal).0
    }

    /// Every span is non-empty, inside the line, on char boundaries, in order, not overlapping.
    fn assert_well_formed(line: &str, spans: &[Span]) {
        let mut last_end = 0;
        for span in spans {
            let r = &span.range;
            assert!(r.start < r.end, "empty span {r:?} in {line:?}");
            assert!(r.end <= line.len(), "span {r:?} past end of {line:?}");
            assert!(r.start >= last_end, "span {r:?} overlaps or is out of order in {line:?}");
            assert!(line.is_char_boundary(r.start), "start {r:?} not on char boundary");
            assert!(line.is_char_boundary(r.end), "end {r:?} not on char boundary");
            last_end = r.end;
        }
    }

    #[test]
    fn empty_line() {
        assert_eq!(run("", LineState::Normal), (vec![], LineState::Normal));
    }

    #[test]
    fn comment() {
        assert_eq!(hl("x = 1  # note"), vec![("=", Operator), ("1", Number), ("# note", Comment)]);
        assert_eq!(hl("# only"), vec![("# only", Comment)]);
    }

    #[test]
    fn hash_inside_string_is_not_a_comment() {
        assert_eq!(hl("'a # b'"), vec![("'a # b'", String)]);
    }

    #[test]
    fn strings_with_escapes() {
        assert_eq!(hl(r#""a\"b" 'c\'d'"#), vec![(r#""a\"b""#, String), (r"'c\'d'", String)]);
    }

    #[test]
    fn string_prefixes() {
        for s in [r#"f"x""#, r#"r"x""#, r#"b"x""#, r#"u"x""#, r#"rb"x""#, r#"Fr"x""#, r#"BR'x'"#] {
            assert_eq!(hl(s), vec![(s, String)], "prefix in {s}");
        }
        // A name ending in a prefix letter is not a prefix.
        assert_eq!(hl("elif'x'"), vec![("elif", Keyword), ("'x'", String)]);
    }

    #[test]
    fn unterminated_string_runs_to_end_and_does_not_carry() {
        assert_eq!(run("s = 'oops", LineState::Normal), (vec![("=", Operator), ("'oops", String)], LineState::Normal));
    }

    #[test]
    fn triple_string_on_one_line() {
        assert_eq!(hl(r#"x = """doc""" + 1"#), vec![("=", Operator), (r#""""doc""""#, String), ("+", Operator), ("1", Number)]);
    }

    #[test]
    fn triple_string_over_three_lines() {
        let (a, s1) = run(r#"doc = """first"#, LineState::Normal);
        assert_eq!(a, vec![("=", Operator), (r#""""first"#, String)]);
        assert_eq!(s1, LineState::InString(0));

        let (b, s2) = run("middle # not a comment", s1);
        assert_eq!(b, vec![("middle # not a comment", String)]);
        assert_eq!(s2, s1);

        let (c, s3) = run(r#"end""" if x else 2"#, s2);
        assert_eq!(c, vec![(r#"end""""#, String), ("if", Keyword), ("else", Keyword), ("2", Number)]);
        assert_eq!(s3, LineState::Normal);
    }

    #[test]
    fn single_quote_triple_string_ignores_double_quotes() {
        let (_, s1) = run("'''start", LineState::Normal);
        assert_eq!(s1, LineState::InString(1));
        let (b, s2) = run(r#"still """ here'''"#, s1);
        assert_eq!(b, vec![(r#"still """ here'''"#, String)]);
        assert_eq!(s2, LineState::Normal);
    }

    #[test]
    fn numbers() {
        for n in ["42", "1_000", "3.14", ".5", "1.", "1e10", "2.5E-3", "0xFF", "0o17", "0b1010", "0x_ff", "3j", "1.5e+2J"] {
            assert_eq!(hl(n), vec![(n, Number)], "number {n}");
        }
    }

    #[test]
    fn keywords() {
        assert_eq!(
            hl("if x is not None and y: return True"),
            vec![("if", Keyword), ("is", Keyword), ("not", Keyword), ("None", Keyword), ("and", Keyword), (":", Operator), ("return", Keyword), ("True", Keyword)]
        );
        // Names that merely contain a keyword stay plain.
        assert_eq!(hl("iffy = format_"), vec![("=", Operator)]);
    }

    #[test]
    fn definitions() {
        assert_eq!(hl("def main():"), vec![("def", Keyword), ("main", Definition), (":", Operator)]);
        assert_eq!(hl("class Point(Base):"), vec![("class", Keyword), ("Point", Definition), (":", Operator)]);
        assert_eq!(hl("async def run(self):"), vec![("async", Keyword), ("def", Keyword), ("run", Definition), ("self", Builtin), (":", Operator)]);
    }

    #[test]
    fn calls() {
        assert_eq!(hl("foo(bar)"), vec![("foo", Call)]);
        assert_eq!(hl("obj.method(1)"), vec![("method", Call), ("1", Number)]);
        // A space before `(` means it is not a call.
        assert_eq!(hl("foo (1)"), vec![("1", Number)]);
        // Keywords followed by `(` stay keywords.
        assert_eq!(hl("if(x)"), vec![("if", Keyword)]);
    }

    #[test]
    fn builtins_win_over_calls() {
        assert_eq!(hl("print(len(xs))"), vec![("print", Builtin), ("len", Builtin)]);
        assert_eq!(hl("self.x = int"), vec![("self", Builtin), ("=", Operator), ("int", Builtin)]);
    }

    #[test]
    fn decorators() {
        assert_eq!(hl("@property"), vec![("@property", Decorator)]);
        assert_eq!(hl("    @app.route('/')"), vec![("@app.route", Decorator), ("'/'", String)]);
        // `@` in the middle of a line is not a decorator.
        assert_eq!(hl("a @ b"), vec![]);
    }

    #[test]
    fn operators() {
        assert_eq!(hl("a += b ** 2 != c"), vec![("+=", Operator), ("**", Operator), ("2", Number), ("!=", Operator)]);
        assert_eq!(hl("x[1:2], y.z"), vec![("1", Number), (":", Operator), ("2", Number)]);
        assert_eq!(hl("f() -> int:"), vec![("f", Call), ("->", Operator), ("int", Builtin), (":", Operator)]);
    }

    #[test]
    fn everything_mixed() {
        let line = r#"    @cache def go(n=0x1F): return print(f"{n}", n * 2.5j)  # done"#;
        assert_eq!(
            hl(line),
            vec![
                ("@cache", Decorator),
                ("def", Keyword),
                ("go", Definition),
                ("=", Operator),
                ("0x1F", Number),
                (":", Operator),
                ("return", Keyword),
                ("print", Builtin),
                (r#"f"{n}""#, String),
                ("*", Operator),
                ("2.5j", Number),
                ("# done", Comment),
            ]
        );
    }

    #[test]
    fn non_ascii() {
        assert_eq!(hl("# नमस्ते"), vec![("# नमस्ते", Comment)]);
        assert_eq!(hl(r#"s = "héllo""#), vec![("=", Operator), (r#""héllo""#, String)]);
        assert_eq!(hl("naïve(ü) + 1  # ok"), vec![("naïve", Call), ("+", Operator), ("1", Number), ("# ok", Comment)]);
        assert_eq!(hl("def größe(): pass"), vec![("def", Keyword), ("größe", Definition), (":", Operator), ("pass", Keyword)]);
        // Unterminated string with multibyte text runs to end of line.
        assert_eq!(hl("'日本語"), vec![("'日本語", String)]);
        // Escape before a multibyte char still lands on char boundaries.
        assert_eq!(hl(r#""\é" x"#), vec![(r#""\é""#, String)]);
    }

    #[test]
    fn non_ascii_inside_triple_string_over_lines() {
        let (_, s) = run(r#"x = """ünï"#, LineState::Normal);
        let (b, s2) = run("नमस्ते \"\"\" + 1", s);
        assert_eq!(b, vec![("नमस्ते \"\"\"", String), ("+", Operator), ("1", Number)]);
        assert_eq!(s2, LineState::Normal);
    }

    #[test]
    fn other_language_line_comment_and_division() {
        assert_eq!(js("let x = 1 // note"), vec![("let", Keyword), ("=", Operator), ("1", Number), ("// note", Comment)]);
        // One slash is division, not a comment.
        assert_eq!(js("a / b"), vec![("/", Operator)]);
        // `#` means nothing in this language.
        assert_eq!(js("# x"), vec![]);
    }

    #[test]
    fn block_comment_on_one_line_and_over_lines() {
        assert_eq!(js("x = 1 /* why */ + 2"), vec![("=", Operator), ("1", Number), ("/* why */", Comment), ("+", Operator), ("2", Number)]);

        let rules = javascript();
        let (a, s1) = run_with("let a = 1 /* start", LineState::Normal, &rules);
        assert_eq!(a, vec![("let", Keyword), ("=", Operator), ("1", Number), ("/* start", Comment)]);
        assert_eq!(s1, LineState::InBlockComment);
        let (b, s2) = run_with("still \"not a string\" // nor this", s1, &rules);
        assert_eq!(b, vec![("still \"not a string\" // nor this", Comment)]);
        assert_eq!(s2, LineState::InBlockComment);
        let (c, s3) = run_with("end */ return 2", s2, &rules);
        assert_eq!(c, vec![("end */", Comment), ("return", Keyword), ("2", Number)]);
        assert_eq!(s3, LineState::Normal);
    }

    #[test]
    fn one_character_many_line_string() {
        let rules = javascript();
        let (a, s1) = run_with("const t = `hello", LineState::Normal, &rules);
        assert_eq!(a, vec![("const", Keyword), ("=", Operator), ("`hello", String)]);
        assert_eq!(s1, LineState::InString(0));
        let (b, s2) = run_with("नमस्ते ` + 1", s1, &rules);
        assert_eq!(b, vec![("नमस्ते `", String), ("+", Operator), ("1", Number)]);
        assert_eq!(s2, LineState::Normal);
    }

    #[test]
    fn rules_decide_definitions_prefixes_and_decorators() {
        assert_eq!(js("function go(a) {"), vec![("function", Keyword), ("go", Definition)]);
        // `def` is just a name here, and `f` before a quote is not part of the string.
        assert_eq!(js("def f\"x\""), vec![("\"x\"", String)]);
        // No decorator mark in these rules.
        assert_eq!(js("@thing"), vec![]);
        assert_eq!(js("console.log(Math.max(1, 2))"), vec![("console", Builtin), ("log", Call), ("Math", Builtin), ("max", Call), ("1", Number), ("2", Number)]);
    }

    #[test]
    fn empty_rules_and_a_state_the_rules_do_not_know_never_panic() {
        let none = Rules::default();
        assert_eq!(run_with("def x(1): # \"a", LineState::Normal, &none).0, vec![("x", Call), ("1", Number), (":", Operator)]);
        // A state left over from other rules is treated as a normal line.
        assert_eq!(run_with("x = 1", LineState::InString(7), &none), (vec![("=", Operator), ("1", Number)], LineState::Normal));
        assert_eq!(run_with("x = 1", LineState::InBlockComment, &none).1, LineState::Normal);
    }

    #[test]
    fn a_change_leaves_what_is_known_of_the_lines_above_it() {
        let rules = javascript();
        let mut text: Vec<&str> = vec!["let a = 1"; 100];
        let mut kept = LineStates::default();
        let states = |kept: &LineStates| (0..=100).map(|line| kept.at(line)).collect::<Vec<_>>();
        assert_eq!(kept.work_out(100, &rules, |from| text[from..].iter()), 100);
        // Nothing changed: nothing is read again.
        assert_eq!(kept.work_out(100, &rules, |from| text[from..].iter()), 0);
        // A comment is opened far down, closed further down, and opened again; each time only
        // the lines from the change on are read, and the states are those of a new start.
        for (line, now) in [(90, "/* b"), (95, "c */"), (90, "d"), (0, "/* e"), (99, "f")] {
            text[line] = now;
            kept.forget_below(line);
            assert_eq!(kept.work_out(100, &rules, |from| text[from..].iter()), 100 - line);
            let mut anew = LineStates::default();
            anew.work_out(100, &rules, |from| text[from..].iter());
            assert_eq!(states(&kept), states(&anew));
        }
        // Asked only for the lines in view, it stops there.
        kept.forget_below(10);
        assert_eq!(kept.work_out(30, &rules, |from| text[from..].iter()), 20);
        // More than there is.
        assert_eq!(kept.work_out(500, &rules, |from| text[from..].iter()), 70);
    }

    #[test]
    fn a_line_of_a_packed_file_has_no_colours() {
        let coloured = "a=1;".repeat(LONGEST_COLOURED / 4);
        assert!(!highlight_line(&coloured, LineState::Normal, &javascript()).0.is_empty());
        let packed = coloured + "/*";
        assert_eq!(highlight_line(&packed, LineState::Normal, &javascript()), (vec![], LineState::Normal));
        assert_eq!(highlight_line(&packed, LineState::InBlockComment, &javascript()), (vec![], LineState::InBlockComment));
    }
}
