//! The outline of a file: its functions, classes and other named things, as a list with a depth
//! for each, which is a tree that can be drawn row by row.
//!
//! It comes from the language server (`read_symbols`) or, when there is none, from a simple
//! reading of the text (`outline_from_text`).

use serde_json::Value;

/// A place in a file: the line, then the column in UTF-16 units, both counted from 0. Places
/// compare in the order of the text.
pub type Place = (usize, usize);

/// What kind of thing a name stands for, as far as the outline tells them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Module,
    Class,
    Struct,
    Enum,
    Interface,
    Function,
    Method,
    Property,
    Variable,
    Type,
    Other,
}

impl Kind {
    /// The protocol's number for a kind (5 class, 12 function, and so on).
    fn from_lsp(number: u64) -> Self {
        match number {
            2..=4 => Kind::Module,
            5 => Kind::Class,
            6 | 9 => Kind::Method,
            7 | 8 | 22 => Kind::Property,
            10 => Kind::Enum,
            11 => Kind::Interface,
            12 => Kind::Function,
            13 | 14 => Kind::Variable,
            23 => Kind::Struct,
            26 => Kind::Type,
            _ => Kind::Other,
        }
    }

    /// One letter for the narrow slot in front of a name.
    pub fn letter(self) -> &'static str {
        match self {
            Kind::Module => "N",
            Kind::Class => "C",
            Kind::Struct => "S",
            Kind::Enum => "E",
            Kind::Interface => "I",
            Kind::Function => "F",
            Kind::Method => "M",
            Kind::Property => "P",
            Kind::Variable => "V",
            Kind::Type => "T",
            Kind::Other => "·",
        }
    }
}

/// One named thing in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub kind: Kind,
    /// How deep it sits in the tree: 0 at the top, 1 inside one of those.
    pub depth: usize,
    /// The line its name is on, counted from 0. Not always the first line of the whole thing:
    /// a decorator or a comment may stand above.
    pub line: usize,
    /// Where the whole thing begins and ends.
    pub start: Place,
    pub end: Place,
}

/// Reads a server's answer to `textDocument/documentSymbol`. Servers answer in one of two
/// shapes: a tree (`DocumentSymbol`) or a flat list (`SymbolInformation`). Anything else, such
/// as `null`, is an empty outline.
pub fn read_symbols(answer: &Value) -> Vec<Symbol> {
    let Some(items) = answer.as_array() else { return Vec::new() };
    let mut symbols = Vec::new();
    // Only the flat shape has a `location`.
    if items.iter().any(|item| item.get("location").is_some()) {
        symbols.extend(items.iter().filter_map(|item| symbol(item, &item["location"]["range"], 0)));
        nest(&mut symbols);
    } else {
        read_tree(items, 0, false, &mut symbols);
    }
    symbols
}

fn place(value: &Value) -> Place {
    let number = |name: &str| value[name].as_u64().unwrap_or(0) as usize;
    (number("line"), number("character"))
}

fn symbol(item: &Value, range: &Value, depth: usize) -> Option<Symbol> {
    // A name is one row of the list, whatever the server puts into it.
    let name = item["name"].as_str()?.lines().next()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let (start, end) = (place(&range["start"]), place(&range["end"]));
    let line = item.get("selectionRange").map_or(start.0, |name| place(&name["start"]).0);
    Some(Symbol { name, kind: Kind::from_lsp(item["kind"].as_u64().unwrap_or(0)), depth, line, start, end: end.max(start) })
}

/// Goes through the tree from top to bottom. `in_function`: the items are inside a function.
fn read_tree(items: &[Value], depth: usize, in_function: bool, symbols: &mut Vec<Symbol>) {
    let mut items: Vec<&Value> = items.iter().collect();
    // Some servers list the names in another order than the file has them.
    items.sort_by_key(|item| place(&item["range"]["start"]));
    for item in items {
        let inside = item["children"].as_array().map(Vec::as_slice).unwrap_or_default();
        let Some(symbol) = symbol(item, &item["range"], depth) else { continue };
        // What a function takes and the names it uses inside are left out. pyright lists every
        // one of them, and the functions and classes would drown among them.
        if in_function && symbol.kind == Kind::Variable && inside.is_empty() {
            continue;
        }
        let is_function = matches!(symbol.kind, Kind::Function | Kind::Method);
        symbols.push(symbol);
        read_tree(inside, depth + 1, is_function, symbols);
    }
}

/// Makes a tree of a flat list: a thing that lies inside another one is a child of it.
fn nest(symbols: &mut [Symbol]) {
    // Of two that begin together, the longer one is the one around the other.
    symbols.sort_by_key(|symbol| (symbol.start, std::cmp::Reverse(symbol.end)));
    let mut around: Vec<Place> = Vec::new();
    for symbol in symbols {
        while around.last().is_some_and(|end| *end < symbol.end || *end <= symbol.start) {
            around.pop();
        }
        symbol.depth = around.len();
        around.push(symbol.end);
    }
}

/// The entry that a place in the text is inside of: the innermost one, or None between two.
pub fn entry_at(symbols: &[Symbol], place: Place) -> Option<usize> {
    let mut found: Option<usize> = None;
    let mut line_before = None;
    for (ix, symbol) in symbols.iter().enumerate() {
        // The spaces before the first thing on a line count as part of it: a cursor at the
        // very start of the line `    def area(self):` is on `area`.
        let first_on_line = line_before != Some(symbol.start.0);
        line_before = Some(symbol.start.0);
        let start = if first_on_line { (symbol.start.0, 0) } else { symbol.start };
        if start <= place && place <= symbol.end && found.is_none_or(|before| symbols[before].depth <= symbol.depth) {
            found = Some(ix);
        }
    }
    found
}

/// The words that begin a named thing, and what they begin.
const STARTS: [(&str, Kind); 9] = [
    ("def ", Kind::Function),
    ("class ", Kind::Class),
    ("function ", Kind::Function),
    ("fn ", Kind::Function),
    ("interface ", Kind::Interface),
    ("struct ", Kind::Struct),
    ("enum ", Kind::Enum),
    ("impl ", Kind::Other),
    ("type ", Kind::Type),
];
/// Words that may stand before those.
const BEFORE: [&str; 6] = ["export ", "default ", "async ", "pub ", "pub(crate) ", "abstract "];
/// How many columns a tab counts for when lines are compared by how far they are indented.
const TAB: usize = 4;

/// An outline without any server: the lines that begin like a function or a class do in the
/// common languages. How far a line is indented says what is inside what. It knows no
/// language, so a line of prose or of a long string that begins with `class ` counts too.
pub fn outline_from_text(text: &str) -> Vec<Symbol> {
    let mut symbols: Vec<Symbol> = Vec::new();
    // The things that are still going on at the current line: their place in `symbols` and how
    // far they are indented.
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut last_line = 0;
    for (number, line) in text.lines().enumerate() {
        let rest = line.trim_start();
        if rest.is_empty() {
            continue;
        }
        let indent: usize = line[..line.len() - rest.len()].chars().map(|c| if c == '\t' { TAB } else { 1 }).sum();
        // A line that begins with a bracket, such as the `}` at the end, still belongs to the
        // thing that began at the same indentation.
        let goes_on = rest.starts_with(['}', ')', ']', '{']);
        while let Some((ix, its_indent)) = open.last() {
            if *its_indent < indent || (goes_on && *its_indent == indent) {
                break;
            }
            symbols[*ix].end = (last_line, usize::MAX);
            open.pop();
        }
        if let Some((name, kind)) = named(rest) {
            let in_class = open.last().is_some_and(|(ix, _)| matches!(symbols[*ix].kind, Kind::Class | Kind::Other));
            let kind = if kind == Kind::Function && in_class { Kind::Method } else { kind };
            let indented = line.len() - rest.len();
            symbols.push(Symbol { name, kind, depth: open.len(), line: number, start: (number, indented), end: (number, usize::MAX) });
            open.push((symbols.len() - 1, indent));
        }
        last_line = number;
    }
    for (ix, _) in open {
        symbols[ix].end = (last_line, usize::MAX);
    }
    symbols
}

/// The name and kind of the thing that a line (without the spaces before it) begins, if any.
fn named(line: &str) -> Option<(String, Kind)> {
    let mut rest = line;
    while let Some(after) = BEFORE.iter().find_map(|word| rest.strip_prefix(word)) {
        rest = after.trim_start();
    }
    let (after, kind) = STARTS.iter().find_map(|(word, kind)| Some((rest.strip_prefix(word)?.trim_start(), *kind)))?;
    let is_name = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    if !after.starts_with(|c: char| is_name(c) && !c.is_numeric()) {
        return None;
    }
    // `impl Draw for Circle {` has no name of its own: all of it says what it is.
    let end = if rest.starts_with("impl ") { after.find('{') } else { after.find(|c| !is_name(c)) };
    Some((after[..end.unwrap_or(after.len())].trim_end().to_string(), kind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn range(from: (usize, usize), to: (usize, usize)) -> Value {
        json!({ "start": { "line": from.0, "character": from.1 }, "end": { "line": to.0, "character": to.1 } })
    }

    /// The outline as it is drawn: two spaces for each step in, the letter, the name.
    fn drawn(symbols: &[Symbol]) -> Vec<String> {
        symbols.iter().map(|s| format!("{}{} {}", "  ".repeat(s.depth), s.kind.letter(), s.name)).collect()
    }

    #[test]
    fn an_answer_that_is_a_tree_is_read_from_top_to_bottom() {
        // As pyright answers, but with the classes in the wrong order.
        let answer = json!([
            { "name": "Late", "kind": 5, "range": range((20, 0), (22, 0)), "selectionRange": range((20, 6), (20, 10)) },
            { "name": "Shape", "kind": 5, "range": range((4, 0), (15, 18)), "selectionRange": range((4, 6), (4, 11)), "children": [
                { "name": "area", "kind": 6, "range": range((8, 4), (15, 18)), "selectionRange": range((9, 8), (9, 12)) },
            ]},
        ]);
        let symbols = read_symbols(&answer);
        assert_eq!(drawn(&symbols), ["C Shape", "  M area", "C Late"]);
        // A decorator stands above `area`: a click goes to the line with the name.
        assert_eq!((symbols[1].start.0, symbols[1].line), (8, 9));
    }

    #[test]
    fn what_a_function_takes_and_uses_inside_is_left_out() {
        let at = |line| (range((line, 4), (line, 9)), range((line, 4), (line, 9)));
        let item = |name: &str, kind: u64, line: usize| json!({ "name": name, "kind": kind, "range": at(line).0, "selectionRange": at(line).1 });
        let answer = json!([
            item("LIMIT", 14, 0),
            { "name": "f", "kind": 12, "range": range((1, 0), (9, 0)), "selectionRange": range((1, 4), (1, 5)),
              "children": [item("argument", 13, 1), item("helper", 12, 2), item("local", 13, 3)] },
            { "name": "C", "kind": 5, "range": range((10, 0), (19, 0)), "selectionRange": range((10, 6), (10, 7)),
              "children": [item("size", 13, 11)] },
        ]);
        assert_eq!(drawn(&read_symbols(&answer)), ["V LIMIT", "F f", "  F helper", "C C", "  V size"]);
    }

    #[test]
    fn an_answer_that_is_a_flat_list_becomes_a_tree_by_what_lies_inside_what() {
        let item = |name: &str, kind: u64, from, to| json!({ "name": name, "kind": kind, "location": { "uri": "file:///a.py", "range": range(from, to) } });
        let answer = json!([item("area", 6, (2, 4), (3, 9)), item("Shape", 5, (0, 0), (5, 0)), item("name", 7, (4, 4), (4, 9)), item("main", 12, (5, 0), (7, 0))]);
        let symbols = read_symbols(&answer);
        assert_eq!(drawn(&symbols), ["C Shape", "  M area", "  P name", "F main"]);
        assert_eq!(symbols[1].line, 2);
    }

    #[test]
    fn an_answer_without_names_is_an_empty_outline() {
        assert_eq!(read_symbols(&Value::Null), []);
        assert_eq!(read_symbols(&json!([])), []);
        assert_eq!(read_symbols(&json!({ "a": 1 })), []);
        assert_eq!(read_symbols(&json!([1, {}, { "name": "" }, { "name": 7 }])), []);
    }

    #[test]
    fn the_innermost_entry_around_the_cursor_is_marked() {
        let text = "class A:\n    def one(self):\n        pass\n\n    def two(self):\n        pass\n\nx = 1\n";
        let symbols = outline_from_text(text);
        let marked = |line, column| entry_at(&symbols, (line, column)).map(|ix| symbols[ix].name.as_str());
        assert_eq!(marked(0, 0), Some("A"));
        assert_eq!(marked(1, 0), Some("one"), "the spaces before it count as part of it");
        assert_eq!(marked(2, 12), Some("one"));
        assert_eq!(marked(3, 0), Some("A"), "between two methods the cursor is in the class");
        assert_eq!(marked(5, 3), Some("two"));
        assert_eq!(marked(7, 0), None);
        assert_eq!(entry_at(&[], (0, 0)), None);
    }

    #[test]
    fn of_two_entries_on_one_line_the_one_at_the_cursor_is_marked() {
        let item = |name: &str, from: usize, to: usize| json!({ "name": name, "kind": 13, "range": range((0, from), (0, to)), "selectionRange": range((0, from), (0, from)) });
        let symbols = read_symbols(&json!([item("a", 6, 11), item("b", 13, 18)]));
        assert_eq!(entry_at(&symbols, (0, 0)), Some(0));
        assert_eq!(entry_at(&symbols, (0, 8)), Some(0));
        assert_eq!(entry_at(&symbols, (0, 15)), Some(1));
    }

    #[test]
    fn a_text_without_a_server_still_has_an_outline() {
        let python = "import os\n\nclass Shape(Base):\n    def __init__(self):\n        pass\n\n    async def load(self):\n        pass\n\ndef main():\n    pass\n";
        assert_eq!(drawn(&outline_from_text(python)), ["C Shape", "  M __init__", "  M load", "F main"]);

        let script = "export function start(a) {\n\tfunction inner() {\n\t}\n}\nexport class $Box extends Base {\n}\ninterface Props {\n}\nasync function go() {}\ntype Id = string;\nexport default function App() {}\n";
        assert_eq!(drawn(&outline_from_text(script)), ["F start", "  F inner", "C $Box", "I Props", "F go", "T Id", "F App"]);

        let rust = "struct P<T> {\n}\n\nimpl Draw for P {\n    pub fn new() -> Self {\n    }\n    fn draw(&self) {}\n}\n\nenum E { A }\n";
        assert_eq!(drawn(&outline_from_text(rust)), ["S P", "· Draw for P", "  M new", "  M draw", "E E"]);
    }

    #[test]
    fn a_closing_bracket_belongs_to_the_thing_it_closes() {
        let symbols = outline_from_text("function a() {\n  x()\n}\n\nlet y = 1\nfunction b() {}\n");
        assert_eq!((symbols[0].start.0, symbols[0].end.0), (0, 2));
        assert_eq!(entry_at(&symbols, (2, 1)), Some(0));
        assert_eq!(entry_at(&symbols, (4, 0)), None);
    }

    #[test]
    fn words_that_only_look_like_a_beginning_are_no_entries() {
        for line in ["", "define x", "classes = 1", "class", "class ", "def (", "x = class A", "// fn a()", "type 1", "export const a = 1"] {
            assert_eq!(outline_from_text(line), [], "{line:?}");
        }
        assert_eq!(outline_from_text("fn größe() {}")[0].name, "größe");
    }
}
