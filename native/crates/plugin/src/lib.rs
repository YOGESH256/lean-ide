//! Plugins: blocks that someone else's program provides.
//!
//! A plugin is a program in any language. It never draws. It writes small JSON messages, one
//! per line, that say what to show; the shell draws that natively, in the template's look, and
//! writes back what the person did (a click, some text). This crate is the words of that
//! conversation and nothing else: it reads a plugin's folder description and its messages, and
//! writes the shell's messages. It starts no programs and draws nothing.

mod lines;
mod manifest;
mod shapes;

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
        let value: Value = serde_json::from_str(line).map_err(|err| format!("not JSON: {err}"))?;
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
    /// A button, a list item or a table row was clicked. `row` is the row's number in its
    /// table, counted from 0. `inputs` is what every input of the block holds at that moment,
    /// by the input's id: a button can so act on a form.
    Click { id: Id, row: Option<usize>, inputs: Vec<(Id, String)> },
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
            ToPlugin::Click { id, row, inputs } => {
                // The inputs go by their ids as text: { "new": "Call Ravi", "7": "x" }.
                let inputs: serde_json::Map<String, Value> = inputs.iter().map(|(id, text)| (id.to_string(), Value::from(text.as_str()))).collect();
                let mut message = json!({ "event": "click", "id": id.as_value(), "inputs": inputs });
                if let Some(row) = row {
                    message["row"] = Value::from(*row);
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
        assert_eq!(why(r#"{ "show": [ { "sparkle": "x" } ] }"#), "unknown shape { \"sparkle\": ... }: use text, button, checkbox, input, item, list, table, row or column");
    }

    #[test]
    fn a_plugin_cannot_ask_for_more_shapes_than_the_window_can_take() {
        let many = format!(r#"{{ "show": [ {} ] }}"#, vec![r#"{ "text": "x" }"#; MOST_SHAPES + 1].join(","));
        assert_eq!(FromPlugin::parse(&many).unwrap_err(), format!("too many shapes in one message (more than {MOST_SHAPES})"));
        let just_enough = format!(r#"{{ "show": [ {} ] }}"#, vec![r#"{ "text": "x" }"#; MOST_SHAPES].join(","));
        assert!(FromPlugin::parse(&just_enough).is_ok());
    }

    #[test]
    fn the_shell_writes_one_line_per_message() {
        // Read back as JSON, because the order of the fields inside a message means nothing.
        let sent = |message: ToPlugin| serde_json::from_str::<Value>(&message.to_line()).unwrap();
        assert_eq!(sent(ToPlugin::Start { block: "todo".into(), project: Some("/p".into()), data: Some("/d".into()) }), json!({ "event": "start", "block": "todo", "project": "/p", "data": "/d" }));
        assert_eq!(sent(ToPlugin::Start { block: "todo".into(), project: None, data: None }), json!({ "event": "start", "block": "todo", "project": null, "data": null }));
        assert_eq!(sent(ToPlugin::Click { id: Id::number(1), row: None, inputs: vec![] }), json!({ "event": "click", "id": 1, "inputs": {} }));
        assert_eq!(
            sent(ToPlugin::Click { id: Id::text("add"), row: None, inputs: vec![(Id::text("new"), "Call Ravi".into()), (Id::number(7), "x".into())] }),
            json!({ "event": "click", "id": "add", "inputs": { "new": "Call Ravi", "7": "x" } })
        );
        assert_eq!(sent(ToPlugin::Click { id: Id::text("tables"), row: Some(2), inputs: vec![] }), json!({ "event": "click", "id": "tables", "row": 2, "inputs": {} }));
        assert_eq!(sent(ToPlugin::Check { id: Id::number(1), done: true }), json!({ "event": "check", "id": 1, "done": true }));
        assert_eq!(sent(ToPlugin::Input { id: Id::text("new"), text: "Call \"Ravi\"\nnow".into() }), json!({ "event": "input", "id": "new", "text": "Call \"Ravi\"\nnow" }));
        assert_eq!(sent(ToPlugin::Save { file: "/p/calc.py".into() }), json!({ "event": "save", "file": "/p/calc.py" }));
        // A message is always exactly one line, whatever text it carries.
        assert!(!ToPlugin::Input { id: Id::text("x"), text: "a\nb\r\nc".into() }.to_line().contains('\n'));
    }
}
