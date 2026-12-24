//! Plugins: blocks that someone else's program provides.
//!
//! A plugin is a program in any language. It never draws. It writes small JSON messages, one
//! per line, that say what to show; the shell draws that natively, in the template's look, and
//! writes back what the person did (a click, some text). This crate is the words of that
//! conversation and nothing else: it reads a plugin's folder description and its messages, and
//! writes the shell's messages. It starts no programs and draws nothing.

mod drawing;
mod lines;
mod manifest;
mod shapes;

pub use drawing::{Align, Colour, Drawing, Mark, Stroke, Tone};
pub use lines::Lines;
pub use manifest::{BlockInfo, Found, Manifest, find};
pub use shapes::{Id, Shape};

use serde_json::{Value, json};

/// The most shapes one message may ask for. A plugin that sends more is refused rather than
/// allowed to freeze the window.
pub const MOST_SHAPES: usize = 5000;

/// What a plugin can say to the shell. One JSON object per line.
#[derive(Clone, Debug, PartialEq)]
pub enum FromPlugin {
    /// `{ "show": [ ... ] }`: this is what my block shows now. It replaces what was shown
    /// before. `block` names which of the plugin's blocks; left out, it is the first one.
    Show { block: Option<String>, shapes: Vec<Shape> },
    /// `{ "open": "calc.py", "line": 12 }`: please open this file (at this line, counted
    /// from 1).
    Open { file: String, line: Option<usize> },
    /// `{ "status": "3 tasks left" }`: a short line for the status bar; empty text takes it away.
    Status(String),
}

impl FromPlugin {
    /// Reads one line a plugin wrote. A line that is not a message is an error with a reason
    /// the plugin's author can act on; it is no reason to stop listening.
    pub fn parse(line: &str) -> Result<FromPlugin, String> {
        let value: Value = serde_json::from_str(line).map_err(|err| match no_number(line) {
            // The usual way to this mistake is a sum for a drawing that went wrong, and "expected
            // value at column 61" would send nobody to look for it there.
            Some(word) => format!("not JSON: it holds {word}, which is no number in JSON. A sum gave no number (something divided by zero?): check it before writing the result"),
            None => format!("not JSON: {err}"),
        })?;
        let Some(fields) = value.as_object() else {
            return Err("a message must be a JSON object: { \"show\": [...] }".into());
        };
        if let Some(show) = fields.get("show") {
            let block = match fields.get("block") {
                None | Some(Value::Null) => None,
                Some(Value::String(block)) => Some(block.clone()),
                Some(_) => return Err("\"block\" must be the block's name in quotes".into()),
            };
            let Some(items) = show.as_array() else {
                return Err("\"show\" must be a list of shapes: [ { \"text\": \"hello\" } ]".into());
            };
            let mut budget = MOST_SHAPES;
            let shapes = items.iter().map(|item| Shape::parse(item, &mut budget, 0)).collect::<Result<Vec<_>, _>>()?;
            // Two inputs with one id could not be told apart: what was typed where?
            let mut ids = Vec::new();
            input_ids(&shapes, &mut ids);
            if let Some(twice) = ids.iter().enumerate().find(|(i, id)| ids[..*i].contains(id)).map(|(_, id)| id) {
                return Err(format!("two inputs have the id {}: every input needs an id of its own", twice.as_value()));
            }
            return Ok(FromPlugin::Show { block, shapes });
        }
        if let Some(open) = fields.get("open") {
            let Some(file) = open.as_str().filter(|file| !file.trim().is_empty()) else {
                return Err("\"open\" must be a file name in quotes".into());
            };
            let line = match fields.get("line") {
                None | Some(Value::Null) => None,
                Some(line) => Some(line.as_u64().filter(|n| *n >= 1).ok_or("\"line\" must be a line number, counted from 1")? as usize),
            };
            return Ok(FromPlugin::Open { file: file.to_string(), line });
        }
        if let Some(status) = fields.get("status") {
            return match status.as_str() {
                Some(text) => Ok(FromPlugin::Status(text.to_string())),
                None => Err("\"status\" must be text in quotes".into()),
            };
        }
        Err("a message must have one of \"show\", \"open\" or \"status\"".into())
    }
}

/// The word a line holds where JSON wants a number: `NaN` or `Infinity`. JSON has no way to
/// write a number that is not finite, but some languages write these words all the same
/// (Python does, for one). Only looked for in a line that was already refused.
fn no_number(line: &str) -> Option<&'static str> {
    let (mut in_text, mut escaped) = (false, false);
    for (at, c) in line.char_indices() {
        if in_text {
            // Inside quotes the words are ordinary text; a quote after a backslash ends nothing.
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_text = false,
                _ => {}
            }
        } else if c == '"' {
            in_text = true;
        } else if let Some(word) = ["NaN", "Infinity"].into_iter().find(|word| line[at..].starts_with(word)) {
            return Some(word);
        }
    }
    None
}

/// The ids of the inputs among these shapes, however deep.
fn input_ids<'a>(shapes: &'a [Shape], found: &mut Vec<&'a Id>) {
    for shape in shapes {
        match shape {
            Shape::Input { id, .. } => found.push(id),
            Shape::List { items } | Shape::Group { items, .. } => input_ids(items, found),
            _ => {}
        }
    }
}

/// What the shell says to a plugin. One JSON object per line.
#[derive(Clone, Debug, PartialEq)]
pub enum ToPlugin {
    /// The plugin's block is on screen for the first time: say what to show. `project` is the
    /// folder the window has open, when the window is about a folder at all (it shows files or
    /// an editor). `data` is a folder that belongs to this plugin, for what it wants to keep.
    Start { block: String, project: Option<String>, data: Option<String> },
    /// A button, a list item, a table row or a drawing was clicked. `row` is the row's number
    /// in its table, counted from 0. `at` is the place on a drawing, in the drawing's own
    /// coordinates. `inputs` is what every input of the block holds at that moment, by the
    /// input's id: a button can so act on a form.
    Click { id: Id, row: Option<usize>, at: Option<[f64; 2]>, inputs: Vec<(Id, String)> },
    /// A checkbox was switched; `done` is its new state.
    Check { id: Id, done: bool },
    /// Enter was pressed in an input; `text` is what it holds.
    Input { id: Id, text: String },
    /// A file was saved.
    Save { file: String },
}

impl ToPlugin {
    /// The message as one line of JSON, without the line end.
    pub fn to_line(&self) -> String {
        let value = match self {
            ToPlugin::Start { block, project, data } => json!({ "event": "start", "block": block, "project": project, "data": data }),
            ToPlugin::Click { id, row, at, inputs } => {
                // The inputs go by their ids as text: { "new": "Call Ravi", "7": "x" }.
                let inputs: serde_json::Map<String, Value> = inputs.iter().map(|(id, text)| (id.to_string(), Value::from(text.as_str()))).collect();
                let mut message = json!({ "event": "click", "id": id.as_value(), "inputs": inputs });
                if let Some(row) = row {
                    message["row"] = Value::from(*row);
                }
                if let Some([x, y]) = at {
                    // To a thousandth: finer than a pixel of any screen, and free of the
                    // endless digits a number gets on its way from the screen.
                    let tidy = |n: &f64| (n * 1000.0).round() / 1000.0;
                    message["at"] = json!([tidy(x), tidy(y)]);
                }
                message
            }
            ToPlugin::Check { id, done } => json!({ "event": "check", "id": id.as_value(), "done": done }),
            ToPlugin::Input { id, text } => json!({ "event": "input", "id": id.as_value(), "text": text }),
            ToPlugin::Save { file } => json!({ "event": "save", "file": file }),
        };
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_says_what_to_show() {
        let message = FromPlugin::parse(r#"{ "show": [ { "checkbox": "Buy milk", "id": 1, "done": false }, { "input": "Add a task...", "id": "new" } ] }"#).unwrap();
        assert_eq!(
            message,
            FromPlugin::Show {
                block: None,
                shapes: vec![
                    Shape::Checkbox { label: "Buy milk".into(), id: Id::number(1), done: false },
                    Shape::Input { hint: "Add a task...".into(), id: Id::text("new"), value: None },
                ]
            }
        );
        let message = FromPlugin::parse(r#"{ "show": [], "block": "details" }"#).unwrap();
        assert_eq!(message, FromPlugin::Show { block: Some("details".into()), shapes: vec![] });
    }

    #[test]
    fn a_plugin_asks_for_a_file_and_sets_the_status() {
        assert_eq!(FromPlugin::parse(r#"{ "open": "calc.py", "line": 12 }"#).unwrap(), FromPlugin::Open { file: "calc.py".into(), line: Some(12) });
        assert_eq!(FromPlugin::parse(r#"{ "open": "calc.py" }"#).unwrap(), FromPlugin::Open { file: "calc.py".into(), line: None });
        assert_eq!(FromPlugin::parse(r#"{ "status": "3 tasks left" }"#).unwrap(), FromPlugin::Status("3 tasks left".into()));
    }

    #[test]
    fn a_line_that_is_no_message_says_why() {
        let why = |line: &str| FromPlugin::parse(line).unwrap_err();
        assert!(why("hello").starts_with("not JSON"));
        assert_eq!(why("[1]"), "a message must be a JSON object: { \"show\": [...] }");
        assert_eq!(why("{}"), "a message must have one of \"show\", \"open\" or \"status\"");
        assert_eq!(why(r#"{ "show": "hi" }"#), "\"show\" must be a list of shapes: [ { \"text\": \"hello\" } ]");
        assert_eq!(why(r#"{ "open": "a.py", "line": 0 }"#), "\"line\" must be a line number, counted from 1");
        assert_eq!(why(r#"{ "status": 3 }"#), "\"status\" must be text in quotes");
        assert_eq!(
            why(r#"{ "show": [ { "input": "Name", "id": "f" }, { "row": [ { "input": "Email", "id": "f" } ] } ] }"#),
            "two inputs have the id \"f\": every input needs an id of its own"
        );
        assert_eq!(why(r#"{ "show": [ { "sparkle": "x" } ] }"#), "unknown shape { \"sparkle\": ... }: use text, button, checkbox, input, item, list, table, row, column or draw");
    }

    #[test]
    fn a_plugin_shows_a_drawing() {
        let message = FromPlugin::parse(r##"{ "show": [ { "draw": [ { "rect": [20, 40, 60, 120], "fill": "accent", "radius": 4 }, { "text": "Sales", "at": [20, 20], "color": "#f60" } ], "width": 400, "height": 200, "id": "chart" } ] }"##).unwrap();
        let FromPlugin::Show { shapes, .. } = message else { panic!() };
        let [Shape::Draw { drawing, id }] = &shapes[..] else { panic!("not one drawing: {shapes:?}") };
        assert_eq!(id, &Some(Id::text("chart")));
        assert_eq!(drawing.marks.len(), 2);
        assert!(matches!(drawing.marks[1], Mark::Text { colour: Colour { tone: Tone::Rgb(255, 102, 0), .. }, align: Align::Left, .. }));
        // A mistake inside a drawing refuses the message, as one in any other shape does.
        assert_eq!(
            FromPlugin::parse(r#"{ "show": [ { "draw": [ { "rect": [20, 40, 60] } ], "width": 400, "height": 200 } ] }"#).unwrap_err(),
            "mark 1 of the drawing: \"rect\" must be 4 numbers, [x, y, width, height], but has 3"
        );
    }

    #[test]
    fn a_number_that_is_not_finite_is_named_and_not_just_called_bad_json() {
        let why = |line: &str| FromPlugin::parse(line).unwrap_err();
        // What Python writes for a sum that went wrong.
        let nan = why(r#"{ "show": [ { "draw": [ { "circle": [NaN, 80, 6] } ], "width": 400, "height": 200 } ] }"#);
        assert_eq!(nan, "not JSON: it holds NaN, which is no number in JSON. A sum gave no number (something divided by zero?): check it before writing the result");
        assert!(why(r#"{ "show": [ { "draw": [ { "line": [0, 0, -Infinity, 6] } ], "width": 400, "height": 200 } ] }"#).starts_with("not JSON: it holds Infinity, which is no number"));
        // A number too large for JSON's readers is refused by them, and one they can read
        // but the painter cannot work with is refused by the drawing.
        assert!(why(r#"{ "show": [ { "draw": [ { "circle": [1e999, 80, 6] } ], "width": 400, "height": 200 } ] }"#).starts_with("not JSON: number out of range"));
        assert!(why(r#"{ "show": [ { "draw": [ { "circle": [1e300, 80, 6] } ], "width": 400, "height": 200 } ] }"#).starts_with("mark 1 of the drawing: number 1 of \"circle\" is 1e+300, which is too far out"));
        // The words inside a text are text, and a line that is good JSON is never looked at.
        assert!(why(r#"{ "status": "NaN" "#).starts_with("not JSON: EOF"));
        assert!(why(r#"{ "status": "say \"NaN\"" "#).starts_with("not JSON: EOF"));
        assert_eq!(FromPlugin::parse(r#"{ "status": "NaN and Infinity" }"#).unwrap(), FromPlugin::Status("NaN and Infinity".into()));
    }

    #[test]
    fn a_plugin_cannot_ask_for_more_shapes_than_the_window_can_take() {
        let many = format!(r#"{{ "show": [ {} ] }}"#, vec![r#"{ "text": "x" }"#; MOST_SHAPES + 1].join(","));
        assert_eq!(FromPlugin::parse(&many).unwrap_err(), format!("too many shapes in one message (more than {MOST_SHAPES})"));
        let just_enough = format!(r#"{{ "show": [ {} ] }}"#, vec![r#"{ "text": "x" }"#; MOST_SHAPES].join(","));
        assert!(FromPlugin::parse(&just_enough).is_ok());
    }

    #[test]
    fn a_click_on_a_drawing_says_where_it_was_in_the_drawings_own_coordinates() {
        let sent = |message: ToPlugin| serde_json::from_str::<Value>(&message.to_line()).unwrap();
        assert_eq!(
            sent(ToPlugin::Click { id: Id::text("chart"), row: None, at: Some([120.0, 80.5]), inputs: vec![(Id::text("from"), "May".into())] }),
            json!({ "event": "click", "id": "chart", "at": [120.0, 80.5], "inputs": { "from": "May" } })
        );
        // A place found on the screen has digits without end; a thousandth is kept.
        let line = ToPlugin::Click { id: Id::number(3), row: None, at: Some([f64::from(123.4_f32), 2.0 / 3.0]), inputs: vec![] }.to_line();
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["at"], json!([123.4, 0.667]));
        assert!(line.contains("[123.4,0.667]"), "{line}");
    }

    #[test]
    fn the_shell_writes_one_line_per_message() {
        // Read back as JSON, because the order of the fields inside a message means nothing.
        let sent = |message: ToPlugin| serde_json::from_str::<Value>(&message.to_line()).unwrap();
        assert_eq!(sent(ToPlugin::Start { block: "todo".into(), project: Some("/p".into()), data: Some("/d".into()) }), json!({ "event": "start", "block": "todo", "project": "/p", "data": "/d" }));
        assert_eq!(sent(ToPlugin::Start { block: "todo".into(), project: None, data: None }), json!({ "event": "start", "block": "todo", "project": null, "data": null }));
        assert_eq!(sent(ToPlugin::Click { id: Id::number(1), row: None, at: None, inputs: vec![] }), json!({ "event": "click", "id": 1, "inputs": {} }));
        assert_eq!(
            sent(ToPlugin::Click { id: Id::text("add"), row: None, at: None, inputs: vec![(Id::text("new"), "Call Ravi".into()), (Id::number(7), "x".into())] }),
            json!({ "event": "click", "id": "add", "inputs": { "new": "Call Ravi", "7": "x" } })
        );
        assert_eq!(sent(ToPlugin::Click { id: Id::text("tables"), row: Some(2), at: None, inputs: vec![] }), json!({ "event": "click", "id": "tables", "row": 2, "inputs": {} }));
        assert_eq!(sent(ToPlugin::Check { id: Id::number(1), done: true }), json!({ "event": "check", "id": 1, "done": true }));
        assert_eq!(sent(ToPlugin::Input { id: Id::text("new"), text: "Call \"Ravi\"\nnow".into() }), json!({ "event": "input", "id": "new", "text": "Call \"Ravi\"\nnow" }));
        assert_eq!(sent(ToPlugin::Save { file: "/p/calc.py".into() }), json!({ "event": "save", "file": "/p/calc.py" }));
        // A message is always exactly one line, whatever text it carries.
        assert!(!ToPlugin::Input { id: Id::text("x"), text: "a\nb\r\nc".into() }.to_line().contains('\n'));
    }
}
