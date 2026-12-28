//! Suggestions for the word being typed: a server's answer to `textDocument/completion`, read
//! into plain suggestions. Which of them are shown, and what taking one does to the text, is
//! worked out in the `suggest` crate.

use crate::Place;
use serde_json::Value;

/// How long the detail of a suggestion may be, in letters: it stands at the end of one row.
const LONGEST_DETAIL: usize = 60;

/// Why suggestions are asked for. Servers want to know: after a "." they answer with other
/// names than in the middle of a word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// A word is being typed, or the person asked with a key.
    Asked,
    /// This sign was typed, and the server had said that it wants to be asked after it.
    Sign(String),
    /// The list that came before was not complete, and the word has grown since.
    MoreLetters,
}

impl Why {
    /// The reason in the protocol's words.
    pub(crate) fn context(&self) -> Value {
        match self {
            Why::Asked => serde_json::json!({ "triggerKind": 1 }),
            Why::Sign(sign) => serde_json::json!({ "triggerKind": 2, "triggerCharacter": sign }),
            Why::MoreLetters => serde_json::json!({ "triggerKind": 3 }),
        }
    }
}

/// One suggestion.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Suggestion {
    /// The name, as it is shown in the list.
    pub label: String,
    /// What it is, in one word for people: "function", "class". Empty when not said.
    pub kind: &'static str,
    /// A few words more about it, such as its type or the module it comes from.
    pub detail: Option<String>,
    /// What the typed letters are compared with. Mostly the label.
    pub filter: String,
    /// Orders the suggestions that fit equally well, the way the server wants them.
    pub sort: String,
    /// The server thinks that this is the one.
    pub preselect: bool,
    /// What is put into the text.
    pub text: String,
    /// Where the cursor goes inside that text (a byte offset). None: behind it.
    pub cursor: Option<usize>,
    /// The part of the text it takes the place of, when the server names one. It is about the
    /// text as it was when the question was asked.
    pub replaces: Option<(Place, Place)>,
    /// Changes elsewhere that belong to it, such as the import line a name needs.
    pub also: Vec<TextChange>,
}

/// A change to the text: what stands between two places is replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub start: Place,
    pub end: Place,
    pub text: String,
}

/// A server's whole answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Suggestions {
    pub items: Vec<Suggestion>,
    /// There is more than this: with another letter typed, the server wants to be asked again.
    pub incomplete: bool,
}

/// Reads the answer. It is a list, or an object with the list in `items`; nothing to suggest
/// is an empty list. A suggestion without a name is left out.
pub fn read_suggestions(answer: &Value) -> Suggestions {
    let items = answer.as_array().or_else(|| answer["items"].as_array());
    Suggestions {
        items: items.map(|items| items.iter().filter_map(read_one).collect()).unwrap_or_default(),
        incomplete: answer["isIncomplete"].as_bool().unwrap_or(false),
    }
}

fn read_one(item: &Value) -> Option<Suggestion> {
    let label = item["label"].as_str().map(str::trim).filter(|label| !label.is_empty())?.to_string();
    let words = |name: &str| item[name].as_str().filter(|text| !text.is_empty()).map(str::to_string);
    let edit = &item["textEdit"];
    // What goes into the text: the edit's own text, else `insertText`, else the label.
    let raw = edit["newText"].as_str().map(str::to_string).or_else(|| words("insertText")).unwrap_or_else(|| label.clone());
    let raw = raw.replace("\r\n", "\n");
    // Only plain text is asked for, but a server may send a snippet all the same (format 2).
    let (text, cursor) = if item["insertTextFormat"] == 2 { strip_snippet(&raw) } else { (raw, None) };
    // The plain form has a `range`. The other one has two: `insert` ends at the cursor, and
    // `replace` also covers the rest of the word behind it. What stands behind the cursor is
    // left alone here, so it is `insert` that counts.
    let replaces = read_range(&edit["range"]).or_else(|| read_range(&edit["insert"]));
    let also = item["additionalTextEdits"].as_array().map(|edits| edits.iter().filter_map(read_change).collect()).unwrap_or_default();
    Some(Suggestion {
        kind: kind_word(item["kind"].as_u64().unwrap_or(0)),
        detail: read_detail(item),
        filter: words("filterText").unwrap_or_else(|| label.clone()),
        sort: words("sortText").unwrap_or_else(|| label.clone()),
        preselect: item["preselect"].as_bool().unwrap_or(false),
        label,
        text,
        cursor,
        replaces,
        also,
    })
}

/// The words at the end of the row, on one line: what the server says about the name, and
/// where it comes from ("Auto-import: typing").
fn read_detail(item: &Value) -> Option<String> {
    let parts = [&item["detail"], &item["labelDetails"]["description"]];
    let parts: Vec<&str> = parts.into_iter().filter_map(Value::as_str).filter(|part| !part.trim().is_empty()).collect();
    let line = parts.join(": ").split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > LONGEST_DETAIL {
        let start: String = line.chars().take(LONGEST_DETAIL - 1).collect();
        return Some(format!("{start}…"));
    }
    (!line.is_empty()).then_some(line)
}

fn read_change(edit: &Value) -> Option<TextChange> {
    let (start, end) = read_range(&edit["range"])?;
    Some(TextChange { start, end, text: edit["newText"].as_str()?.replace("\r\n", "\n") })
}

/// A range of the protocol as its two places. None when it is not there.
fn read_range(range: &Value) -> Option<(Place, Place)> {
    Some((read_place(&range["start"])?, read_place(&range["end"])?))
}

/// A position of the protocol. None when it is not one.
pub(crate) fn read_place(place: &Value) -> Option<Place> {
    Some((place["line"].as_u64()? as usize, place["character"].as_u64()? as usize))
}

/// The protocol's number for what a suggestion is, as a word.
fn kind_word(kind: u64) -> &'static str {
    match kind {
        1 => "text",
        2 => "method",
        3 => "function",
        4 => "constructor",
        5 => "field",
        6 => "variable",
        7 => "class",
        8 => "interface",
        9 => "module",
        10 => "property",
        11 => "unit",
        12 => "value",
        13 => "enum",
        14 => "keyword",
        15 => "snippet",
        16 => "color",
        17 => "file",
        18 => "reference",
        19 => "folder",
        20 => "enum member",
        21 => "constant",
        22 => "struct",
        23 => "event",
        24 => "operator",
        25 => "type parameter",
        _ => "",
    }
}

/// One piece of a snippet.
enum Piece {
    Text(String),
    /// A place the cursor would stop at (`$1`, `${1:name}`), with the text that stands there.
    Stop { number: usize, text: String },
}

/// Turns a snippet into plain text, and says where in it the cursor goes (None: behind it).
///
/// With a single place to fill in, that place is left empty and gets the cursor:
/// `foo(${1:x})` becomes `foo()` with the cursor between the brackets. With several, the names
/// in them stay, because `foo(, )` would help nobody: `foo(a, b)`.
pub fn strip_snippet(snippet: &str) -> (String, Option<usize>) {
    let pieces = snippet_pieces(snippet);
    let to_fill = pieces.iter().filter(|piece| matches!(piece, Piece::Stop { number: 1.., .. })).count();
    let mut out = String::new();
    // The first empty place to fill in, and the place the snippet itself calls the last (`$0`).
    let (mut first_empty, mut last) = (None, None);
    for piece in pieces {
        match piece {
            Piece::Text(text) => out.push_str(&text),
            Piece::Stop { number: 0, text } => {
                last = last.or(Some(out.len()));
                out.push_str(&text);
            }
            Piece::Stop { text, .. } => {
                let text = if to_fill == 1 { String::new() } else { text };
                if text.is_empty() {
                    first_empty = first_empty.or(Some(out.len()));
                }
                out.push_str(&text);
            }
        }
    }
    let cursor = first_empty.or(last).filter(|at| *at < out.len());
    (out, cursor)
}

/// Takes a snippet apart. A `$` that begins nothing known is an ordinary `$`.
fn snippet_pieces(snippet: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut plain = String::new();
    let mut rest = snippet;
    while let Some(sign) = rest.chars().next() {
        let after = &rest[sign.len_utf8()..];
        if sign == '\\' && after.starts_with(['$', '}', '\\']) {
            plain.push_str(&after[..1]);
            rest = &after[1..];
        } else if let Some((piece, behind)) = (sign == '$').then(|| read_stop(after)).flatten() {
            pieces.push(Piece::Text(std::mem::take(&mut plain)));
            pieces.push(piece);
            rest = behind;
        } else {
            plain.push(sign);
            rest = after;
        }
    }
    pieces.push(Piece::Text(plain));
    pieces
}

/// Reads what follows a `$`: `1`, `{1}`, `{1:name}`, `{1|one,two|}`, or a variable such as
/// `{TM_FILENAME:name}`. Returns the piece and what stands behind it.
fn read_stop(after: &str) -> Option<(Piece, &str)> {
    let digits = |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if !after.starts_with('{') {
        let count = digits(after);
        let number = after[..count].parse().ok()?;
        return Some((Piece::Stop { number, text: String::new() }, &after[count..]));
    }
    let end = closing_brace(after)?;
    let (inside, behind) = (&after[1..end], &after[end + 1..]);
    let count = digits(inside);
    if count == 0 {
        // A variable. This editor fills in none, so what it would be without a value counts.
        let text = inside.split_once(':').map(|(_, text)| strip_snippet(text).0).unwrap_or_default();
        return Some((Piece::Text(text), behind));
    }
    let number = inside[..count].parse().ok()?;
    let rest = &inside[count..];
    let text = if let Some(name) = rest.strip_prefix(':') {
        // The name can hold places to fill in of its own.
        strip_snippet_keeping_names(name)
    } else if let Some(choices) = rest.strip_prefix('|') {
        choices.split([',', '|']).next().unwrap_or_default().to_string()
    } else {
        String::new()
    };
    Some((Piece::Stop { number, text }, behind))
}

/// The text of a snippet with every name left in it, for a place inside another place.
fn strip_snippet_keeping_names(snippet: &str) -> String {
    let words = snippet_pieces(snippet).into_iter().map(|piece| match piece {
        Piece::Text(text) | Piece::Stop { text, .. } => text,
    });
    words.collect()
}

/// Where the brace that `text` starts with is closed again, as a byte offset.
fn closing_brace(text: &str) -> Option<usize> {
    let (mut depth, mut escaped) = (0, false);
    for (at, sign) in text.char_indices() {
        match sign {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_answer_is_a_list_or_an_object_with_one() {
        let read = read_suggestions(&json!([{ "label": "print", "kind": 3 }]));
        assert_eq!((read.items.len(), read.incomplete), (1, false));
        let read = read_suggestions(&json!({ "isIncomplete": true, "items": [{ "label": "print" }, { "kind": 3 }, { "label": "" }] }));
        // The two without a name are left out.
        assert_eq!((read.items.len(), read.incomplete), (1, true));
        assert_eq!(read_suggestions(&Value::Null), Suggestions::default());
    }

    #[test]
    fn a_plain_suggestion_puts_its_own_name_into_the_text() {
        let read = read_suggestions(&json!([{ "label": "subtotal", "kind": 2, "sortText": "09.subtotal" }]));
        let one = &read.items[0];
        assert_eq!((one.text.as_str(), one.filter.as_str(), one.sort.as_str(), one.kind), ("subtotal", "subtotal", "09.subtotal", "method"));
        assert_eq!((&one.detail, one.cursor, &one.replaces), (&None, None, &None));
    }

    #[test]
    fn what_is_put_in_comes_from_the_edit_then_the_insert_text_then_the_label() {
        let range = json!({ "start": { "line": 3, "character": 1 }, "end": { "line": 3, "character": 4 } });
        let longer = json!({ "start": { "line": 3, "character": 1 }, "end": { "line": 3, "character": 9 } });
        let read = read_suggestions(&json!([
            { "label": "a()", "insertText": "a" },
            { "label": "b", "insertText": "no", "textEdit": { "range": range, "newText": "bb" } },
            { "label": "c", "textEdit": { "insert": range, "replace": longer, "newText": "cc\r\n" } },
        ]));
        let texts: Vec<&str> = read.items.iter().map(|item| item.text.as_str()).collect();
        assert_eq!(texts, ["a", "bb", "cc\n"]);
        assert_eq!(read.items[0].replaces, None);
        // Of the two forms of an edit the plain one has one range; of the other, `insert` counts.
        assert_eq!(read.items[1].replaces, Some(((3, 1), (3, 4))));
        assert_eq!(read.items[2].replaces, Some(((3, 1), (3, 4))));
    }

    #[test]
    fn a_name_that_needs_an_import_brings_the_line_along() {
        // As pyright 1.1.401 answers.
        let read = read_suggestions(&json!({ "isIncomplete": true, "items": [{
            "label": "OrderedDict", "kind": 6, "detail": "Auto-import", "labelDetails": { "description": "typing" },
            "textEdit": { "range": { "start": { "line": 4, "character": 0 }, "end": { "line": 4, "character": 8 } }, "newText": "OrderedDict" },
            "additionalTextEdits": [{ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } }, "newText": "from typing import OrderedDict\n" }],
        }] }));
        let one = &read.items[0];
        assert_eq!(one.detail.as_deref(), Some("Auto-import: typing"));
        assert_eq!(one.also, [TextChange { start: (0, 0), end: (0, 0), text: "from typing import OrderedDict\n".into() }]);
    }

    #[test]
    fn a_detail_is_one_short_line() {
        let read = read_suggestions(&json!([{ "label": "a", "detail": "(x: int,\n   y: int)" }, { "label": "b", "detail": "é".repeat(100) }, { "label": "c", "detail": " " }]));
        assert_eq!(read.items[0].detail.as_deref(), Some("(x: int, y: int)"));
        assert_eq!(read.items[1].detail.as_ref().unwrap().chars().count(), LONGEST_DETAIL);
        assert_eq!(read.items[2].detail, None);
    }

    #[test]
    fn a_snippet_becomes_plain_text() {
        for (snippet, text, cursor) in [
            ("foo", "foo", None),
            // One place to fill in: empty, with the cursor in it.
            ("foo(${1:x})", "foo()", Some(4)),
            ("foo($1)$0", "foo()", Some(4)),
            ("foo(${1})", "foo()", Some(4)),
            // Several: the names stay.
            ("foo(${1:a}, ${2:b})", "foo(a, b)", None),
            ("foo(${1:a}, ${2:b})$0;", "foo(a, b);", Some(9)),
            ("for ${1:i} in ${2|one,two|}:", "for i in one:", None),
            ("foo($1, $2)", "foo(, )", Some(4)),
            // Only the end is named.
            ("foo($0)", "foo()", Some(4)),
            ("foo()$0", "foo()", None),
            // A place inside a place, a variable, and signs that are only signs.
            ("${1:a${2:b}c}-${3:d}", "abc-d", None),
            ("${TM_FILENAME:name} é", "name é", None),
            ("\\$5 costs $ and \\}", "$5 costs $ and }", None),
            ("open ${1", "open ${1", None),
        ] {
            assert_eq!(strip_snippet(snippet), (text.to_string(), cursor), "{snippet}");
        }
    }

    #[test]
    fn a_snippet_that_comes_unasked_is_stripped() {
        let read = read_suggestions(&json!([{ "label": "foo", "insertText": "foo(${1:x})", "insertTextFormat": 2 }, { "label": "$x", "insertText": "$1", "insertTextFormat": 1 }]));
        assert_eq!((read.items[0].text.as_str(), read.items[0].cursor), ("foo()", Some(4)));
        assert_eq!(read.items[1].text, "$1");
    }
}
