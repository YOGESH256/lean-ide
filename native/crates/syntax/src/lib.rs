//! Colouring for Python, one line at a time. No screen code here.
//!
//! The scanner walks the line byte by byte. Every token it recognises starts and ends on an
//! ASCII byte (or the end of the line), so every span is on a char boundary even when the line
//! holds non-ASCII text.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    String,
    Comment,
    Number,
    /// A name right after `def` or `class`.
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

/// What a line leaves open for the next one: a triple-quoted string.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineState {
    #[default]
    Normal,
    /// Inside `"""` (true) or `'''` (false).
    InTripleString { double: bool },
}

const KEYWORDS: &[&str] = &[
    "def", "class", "return", "if", "elif", "else", "for", "while", "in", "not", "and", "or",
    "is", "None", "True", "False", "import", "from", "as", "with", "try", "except", "finally",
    "raise", "pass", "break", "continue", "lambda", "yield", "global", "nonlocal", "assert",
    "del", "async", "await", "match", "case",
];

const BUILTINS: &[&str] = &[
    "print", "len", "range", "int", "str", "float", "list", "dict", "set", "tuple", "bool",
    "open", "input", "type", "isinstance", "issubclass", "enumerate", "zip", "map", "filter",
    "sum", "min", "max", "abs", "sorted", "reversed", "any", "all", "super", "self", "cls",
    "round", "repr", "hash", "id", "iter", "next", "getattr", "setattr", "hasattr", "delattr",
    "callable", "chr", "ord", "hex", "oct", "bin", "divmod", "pow", "format", "frozenset",
    "bytes", "bytearray", "object", "property", "staticmethod", "classmethod", "vars", "dir",
    "globals", "locals", "exec", "eval", "compile", "slice", "complex", "memoryview",
    "Exception", "ValueError", "TypeError", "KeyError", "IndexError", "RuntimeError",
    "NotImplementedError", "AttributeError", "StopIteration",
];

const OPERATORS: &[u8] = b"+-*/%=<>!&|^~:";

/// Colours one line. `state` is what the line before left open; the returned state goes to the
/// next line. Spans are in order and do not overlap; text between spans is plain.
pub fn highlight_line(line: &str, state: LineState) -> (Vec<Span>, LineState) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut i = 0;

    // A line that starts inside a triple-quoted string is string up to the closing quotes.
    if let LineState::InTripleString { double } = state {
        let quote = if double { b'"' } else { b'\'' };
        match find_triple_end(bytes, 0, quote) {
            Some(end) => {
                push(&mut spans, 0..end, TokenKind::String);
                i = end;
            }
            None => {
                push(&mut spans, 0..len, TokenKind::String);
                return (spans, state);
            }
        }
    }

    // A decorator: `@name.path` as the first thing on the line.
    if i == 0 {
        let indent = bytes.iter().take_while(|b| **b == b' ' || **b == b'\t').count();
        if bytes.get(indent) == Some(&b'@') {
            let mut end = indent + 1;
            while end < len && (is_ident_byte(bytes[end]) || bytes[end] == b'.') {
                end += 1;
            }
            push(&mut spans, indent..end, TokenKind::Decorator);
            i = end;
        }
    }

    // True right after the words `def` or `class`: the next name is a definition.
    let mut after_def = false;

    while i < len {
        let c = bytes[i];

        if c == b' ' || c == b'\t' {
            i += 1;
            continue;
        }

        if c == b'#' {
            push(&mut spans, i..len, TokenKind::Comment);
            break;
        }

        if let Some(prefix) = string_prefix_len(bytes, i) {
            let (end, next_state) = scan_string(bytes, i + prefix);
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
            } else if KEYWORDS.contains(&word) {
                Some(TokenKind::Keyword)
            } else if BUILTINS.contains(&word) {
                Some(TokenKind::Builtin)
            } else if called {
                Some(TokenKind::Call)
            } else {
                None
            };
            if let Some(kind) = kind {
                push(&mut spans, i..end, kind);
            }
            after_def = word == "def" || word == "class";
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

/// Letters, digits, `_`, and any non-ASCII byte (so `héllo` is one name).
fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn is_ident_start(b: u8) -> bool {
    is_ident_byte(b) && !b.is_ascii_digit()
}

/// If a string starts at `i` (with an optional `f`, `r`, `b`, `u`, `rb`, `fr`... prefix), the
/// length of that prefix. Only called at the start of a token, so a prefix letter is never the
/// tail of a longer name (the main loop consumes names whole).
fn string_prefix_len(bytes: &[u8], i: usize) -> Option<usize> {
    let is_prefix = |b: u8| matches!(b.to_ascii_lowercase(), b'f' | b'r' | b'b' | b'u');
    let is_quote = |b: Option<&u8>| matches!(b, Some(b'"') | Some(b'\''));
    for prefix in 0..=2 {
        if is_quote(bytes.get(i + prefix)) {
            return Some(prefix);
        }
        if !bytes.get(i + prefix).is_some_and(|b| is_prefix(*b)) {
            return None;
        }
    }
    None
}

/// Scans a string whose opening quote is at `start`. Returns where it ends and the state it
/// leaves: an unclosed triple-quoted string carries over, an unclosed plain one does not.
fn scan_string(bytes: &[u8], start: usize) -> (usize, LineState) {
    let quote = bytes[start];
    let triple = bytes.get(start..start + 3) == Some(&[quote, quote, quote][..]);
    if triple {
        return match find_triple_end(bytes, start + 3, quote) {
            Some(end) => (end, LineState::Normal),
            None => (bytes.len(), LineState::InTripleString { double: quote == b'"' }),
        };
    }
    let mut j = start + 1;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b if b == quote => return (j + 1, LineState::Normal),
            _ => j += 1,
        }
    }
    (bytes.len(), LineState::Normal)
}

/// From `from`, finds three closing quotes (skipping backslash escapes). Returns the byte just
/// after them.
fn find_triple_end(bytes: &[u8], from: usize, quote: u8) -> Option<usize> {
    let mut j = from;
    while j < bytes.len() {
        if bytes[j] == b'\\' {
            j += 2;
        } else if bytes[j..].starts_with(&[quote, quote, quote]) {
            return Some(j + 3);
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

    /// Colours `line` from `state`, checks the spans are well formed, and returns each span's
    /// text with its kind, plus the state for the next line.
    fn run<'a>(line: &'a str, state: LineState) -> (Vec<(&'a str, TokenKind)>, LineState) {
        let (spans, next) = highlight_line(line, state);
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
        assert_eq!(s1, LineState::InTripleString { double: true });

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
        assert_eq!(s1, LineState::InTripleString { double: false });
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
}
