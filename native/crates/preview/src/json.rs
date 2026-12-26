//! Reading JSON into a tree that can be folded.
//!
//! `serde_json` decides whether the text is valid and says what is wrong with it. The tree is
//! then read from the same text here, because `serde_json`'s own tree would change what the
//! file says: it sorts the names of an object, keeps only the last of two equal names, and
//! rounds long numbers. The preview has to show what is in the file.

use std::collections::HashSet;

/// A longer text or name is cut to this many characters: no window is that wide, and drawing a
/// text of a million characters in one line would be slow.
const KEEP_CHARS: usize = 1000;

/// What a row of the tree holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// With its quotes, as it is written in the file.
    Text(String),
    /// As it is written in the file.
    Number(String),
    /// true or false.
    Bool(bool),
    Null,
    /// `{ }` with this many entries.
    Object(usize),
    /// `[ ]` with this many entries.
    Array(usize),
}

/// What stands before a value: its name in an object, or its place in an array.
#[derive(Clone, Debug, PartialEq)]
pub enum Label {
    /// The outermost value has neither.
    None,
    Name(String),
    Place(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// How many objects and arrays it is inside of.
    pub depth: usize,
    pub label: Label,
    pub value: Value,
    /// Stands for the way to this value ("users", then 3, then "name"). It is the same after
    /// the file was changed somewhere else, so what was folded can stay folded.
    pub place: u64,
    /// The number of the first node after this one that is not inside of it.
    end: usize,
}

impl Node {
    /// Whether there is anything in it to fold.
    pub fn can_fold(&self) -> bool {
        matches!(self.value, Value::Object(count) | Value::Array(count) if count > 0)
    }
}

/// All values of a file from top to bottom: an object or array first, then what it holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    pub nodes: Vec<Node>,
}

/// Why a text is not JSON, and where that shows. Both numbers are counted from 1; the column
/// counts characters.
#[derive(Clone, Debug, PartialEq)]
pub struct Mistake {
    pub what: String,
    pub line: usize,
    pub column: usize,
}

impl std::fmt::Display for Mistake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Not valid JSON. Line {}, column {}: {}", self.line, self.column, self.what)
    }
}

pub fn read(text: &str) -> Result<Tree, Mistake> {
    let text = crate::without_mark(text);
    if text.trim().is_empty() {
        return Err(Mistake { what: "there is nothing here yet".into(), line: 1, column: 1 });
    }
    if let Err(error) = serde_json::from_str::<serde_json::Value>(text) {
        return Err(mistake(&error, text));
    }
    let mut reader = Reader { text, at: 0, nodes: Vec::new() };
    reader.value(0, Label::None, 0);
    Ok(Tree { nodes: reader.nodes })
}

fn mistake(error: &serde_json::Error, text: &str) -> Mistake {
    // The message ends with the place, which is said separately here.
    let message = error.to_string();
    let what = message.rsplit_once(" at line ").map_or(message.as_str(), |(what, _)| what);
    // The words of programmers for the end of the file are put plainly.
    let what = match what.strip_prefix("EOF while parsing ") {
        Some(inside) => format!("the text ends in the middle of {inside}"),
        None => what.to_string(),
    };
    // serde_json counts bytes, people count characters.
    let line = text.split('\n').nth(error.line().saturating_sub(1)).unwrap_or_default();
    let column = line.char_indices().take_while(|(at, _)| *at < error.column()).count().max(1);
    Mistake { what, line: error.line().max(1), column }
}

impl Tree {
    /// The numbers of the nodes that are to be seen when the objects and arrays at the places
    /// in `folded` are closed.
    pub fn rows(&self, folded: &HashSet<u64>) -> Vec<usize> {
        let mut rows = Vec::new();
        let mut at = 0;
        while let Some(node) = self.nodes.get(at) {
            rows.push(at);
            at = if node.can_fold() && folded.contains(&node.place) { node.end } else { at + 1 };
        }
        rows
    }
}

/// Reads a text that is known to be valid JSON, and not nested deeper than `serde_json` allows
/// (128 levels). So it never has to ask "what if something else stands here"; it steps over
/// whatever it does not expect rather than stop the program.
struct Reader<'a> {
    text: &'a str,
    at: usize,
    nodes: Vec<Node>,
}

impl<'a> Reader<'a> {
    /// The next sign that is no blank, without taking it.
    fn peek(&mut self) -> u8 {
        let bytes = self.text.as_bytes();
        while bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
        bytes.get(self.at).copied().unwrap_or(b' ')
    }

    /// Takes a text in quotes, with the quotes.
    fn quoted(&mut self) -> &'a str {
        let bytes = self.text.as_bytes();
        let start = self.at;
        self.at += 1;
        while let Some(byte) = bytes.get(self.at) {
            match byte {
                b'"' => {
                    self.at += 1;
                    break;
                }
                // The sign after a backslash belongs to it, also when it is a quote.
                b'\\' => self.at += 2,
                _ => self.at += 1,
            }
        }
        self.text.get(start..self.at).unwrap_or_default()
    }

    fn value(&mut self, depth: usize, label: Label, place: u64) {
        let number = self.nodes.len();
        let first = self.peek();
        self.nodes.push(Node { depth, label, value: Value::Null, place, end: 0 });
        let value = match first {
            b'{' | b'[' => {
                let is_object = first == b'{';
                self.at += 1;
                let mut count = 0;
                loop {
                    match self.peek() {
                        b'}' | b']' => {
                            self.at += 1;
                            break;
                        }
                        b',' => {
                            self.at += 1;
                            continue;
                        }
                        _ if self.at >= self.text.len() => break,
                        _ => {}
                    }
                    let (label, step) = if is_object {
                        let quoted = self.quoted();
                        // The colon after the name.
                        self.peek();
                        self.at += 1;
                        let name = quoted.get(1..quoted.len().saturating_sub(1)).unwrap_or_default();
                        (Label::Name(cut(name)), hash(place, name.as_bytes()))
                    } else {
                        (Label::Place(count), hash(place, &count.to_le_bytes()))
                    };
                    self.value(depth + 1, label, step);
                    count += 1;
                }
                if is_object { Value::Object(count) } else { Value::Array(count) }
            }
            b'"' => Value::Text(cut(self.quoted())),
            _ => {
                let rest = &self.text[self.at..];
                let length = rest.find(|c: char| c.is_ascii_whitespace() || ",]}".contains(c)).unwrap_or(rest.len()).max(1);
                let word = rest.get(..length).unwrap_or_default();
                self.at += length;
                match word {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    "null" => Value::Null,
                    number => Value::Number(cut(number)),
                }
            }
        };
        let end = self.nodes.len();
        self.nodes[number].value = value;
        self.nodes[number].end = end;
    }
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(KEEP_CHARS) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// Mixes the next step of a way into the number that stands for the way so far (the
/// well-known "FNV" recipe). Two ways that come to the same number would only fold together.
fn hash(so_far: u64, step: &[u8]) -> u64 {
    let mix = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    // A sign no step contains keeps "ab" + "c" apart from "a" + "bc".
    step.iter().chain(&[0xff]).fold(so_far ^ 0xcbf2_9ce4_8422_2325, mix)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tree as text, a line for each row: easy to read and to compare.
    fn drawn(tree: &Tree, folded: &HashSet<u64>) -> Vec<String> {
        tree.rows(folded)
            .into_iter()
            .map(|row| {
                let node = &tree.nodes[row];
                let label = match &node.label {
                    Label::None => String::new(),
                    Label::Name(name) => format!("{name}: "),
                    Label::Place(place) => format!("{place}: "),
                };
                let value = match &node.value {
                    Value::Text(text) | Value::Number(text) => text.clone(),
                    Value::Bool(yes) => yes.to_string(),
                    Value::Null => "null".into(),
                    Value::Object(count) => format!("{{{count}}}"),
                    Value::Array(count) => format!("[{count}]"),
                };
                format!("{}{label}{value}", "  ".repeat(node.depth))
            })
            .collect()
    }

    const PEOPLE: &str = r#"{ "people": [ {"name": "Ada", "born": 1815}, {"name": "Alan"} ], "done": true, "next": null }"#;

    #[test]
    fn a_tree_has_a_row_for_every_value_in_the_order_of_the_file() {
        let tree = read(PEOPLE).unwrap();
        assert_eq!(
            drawn(&tree, &HashSet::new()),
            ["{3}", "  people: [2]", "    0: {2}", "      name: \"Ada\"", "      born: 1815", "    1: {1}", "      name: \"Alan\"", "  done: true", "  next: null"]
        );
    }

    #[test]
    fn folding_hides_what_is_inside_and_nothing_else() {
        let tree = read(PEOPLE).unwrap();
        let first = HashSet::from([tree.nodes[2].place]);
        assert_eq!(drawn(&tree, &first), ["{3}", "  people: [2]", "    0: {2}", "    1: {1}", "      name: \"Alan\"", "  done: true", "  next: null"]);
        let everything = HashSet::from([tree.nodes[0].place]);
        assert_eq!(drawn(&tree, &everything), ["{3}"]);
    }

    #[test]
    fn what_was_folded_stays_folded_when_something_else_changes() {
        let before = read(PEOPLE).unwrap();
        let folded = HashSet::from([before.nodes[1].place]);
        let after = read(&PEOPLE.replace("{ \"people\"", "{ \"new\": 1, \"people\"")).unwrap();
        assert_eq!(drawn(&after, &folded), ["{4}", "  new: 1", "  people: [2]", "  done: true", "  next: null"]);
    }

    #[test]
    fn names_keep_their_order_and_numbers_their_digits() {
        let tree = read(r#"{"b": 1.10, "a": 12345678901234567890123, "b": -2E+3}"#).unwrap();
        assert_eq!(drawn(&tree, &HashSet::new()), ["{3}", "  b: 1.10", "  a: 12345678901234567890123", "  b: -2E+3"]);
    }

    #[test]
    fn texts_with_quotes_backslashes_and_brackets_are_read_whole() {
        let tree = read(r#"["a \" b", "\\", "]}{[,", "é\n", {"k\"ey": ""}]"#).unwrap();
        assert_eq!(drawn(&tree, &HashSet::new()), ["[5]", r#"  0: "a \" b""#, r#"  1: "\\""#, r#"  2: "]}{[,""#, r#"  3: "é\n""#, "  4: {1}", r#"    k\"ey: """#]);
    }

    #[test]
    fn a_single_value_is_a_tree_too_and_empty_ones_cannot_be_folded() {
        assert_eq!(drawn(&read(" 12 ").unwrap(), &HashSet::new()), ["12"]);
        let empty = read("[{}, []]").unwrap();
        assert_eq!(drawn(&empty, &HashSet::new()), ["[2]", "  0: {0}", "  1: [0]"]);
        assert_eq!(empty.nodes.iter().map(Node::can_fold).collect::<Vec<_>>(), [true, false, false]);
    }

    #[test]
    fn a_mistake_says_what_is_wrong_and_where() {
        let mistake = read("{\n  \"é\": 1\n  \"b\": 2\n}").unwrap_err();
        assert_eq!((mistake.line, mistake.column), (3, 3));
        assert_eq!(mistake.to_string(), "Not valid JSON. Line 3, column 3: expected `,` or `}`");
        // The column counts characters: "é" is one, though it is stored as two bytes.
        let mistake = read("[\"éé\" x]").unwrap_err();
        assert_eq!((mistake.line, mistake.column), (1, 7));
    }

    #[test]
    fn half_typed_text_is_a_mistake_and_never_stops_the_reader() {
        for end in 0..PEOPLE.len() {
            let mistake = read(&PEOPLE[..end]).unwrap_err();
            assert!(!mistake.what.contains("EOF"), "{mistake}");
        }
        assert_eq!(read("").unwrap_err().what, "there is nothing here yet");
        // Far too many levels are refused, not followed.
        assert!(read(&"[".repeat(100_000)).is_err());
        assert!(read(&format!("{}{}", "[".repeat(5000), "]".repeat(5000))).is_err());
    }

    #[test]
    fn a_very_long_text_is_cut() {
        let tree = read(&format!("\"{}\"", "é".repeat(5000))).unwrap();
        let Value::Text(text) = &tree.nodes[0].value else { panic!() };
        assert_eq!(text.chars().count(), KEEP_CHARS + 1);
        assert!(text.ends_with('…'));
    }

    #[test]
    fn a_large_file_is_read_without_trouble() {
        let text = format!("[{}{{}}]", "{\"id\": 1, \"tags\": [\"a\", \"b\"]},".repeat(20_000));
        assert_eq!(read(&text).unwrap().nodes.len(), 1 + 20_000 * 5 + 1);
    }
}
