//! The `keys` and `on` parts of a template: which key runs which command, and which commands
//! run when something happens.
//!
//! A command is named by a word. A few names belong to the shell itself (`save`, `stop`, ...).
//! Every other name is looked up in the pack of the file in front (`run`, `format`, `test`),
//! so the same key does the right thing in every language.
//!
//! As in `look`, an entry that cannot be used is skipped and named, and the others apply.

use serde_json::Value;
use std::collections::BTreeMap;

/// The commands the shell itself knows, by the names a template uses for them.
pub const SHELL_COMMANDS: &[&str] = &["save", "close_tab", "next_tab", "prev_tab", "new_file", "new_window", "open_file", "open_folder", "find", "replace", "find_next", "find_previous", "find_in_files", "go_to_definition", "go_back", "stop", "quit"];

/// The things that can happen, by the names a template uses under `on`.
pub const EVENTS: &[&str] = &["save"];

/// What may stand in front of a key.
const MODIFIERS: &[&str] = &["cmd", "ctrl", "alt", "shift", "fn"];
/// Keys that go by a name. They all type or move in text, so they need cmd, ctrl or alt.
const TEXT_KEYS: &[&str] = &["enter", "tab", "space", "backspace", "delete", "up", "down", "left", "right", "home", "end", "pageup", "pagedown"];

/// Why the text is not a key a template can use, or None when it is one. A key is one key
/// with what is held down in front of it: `cmd-shift-f`, `ctrl-enter`, `f5`, `cmd--` (the minus
/// key). The window toolkit takes almost any text for a key, and a wrong one is worse than
/// none: "a b" would make the letter a wait for a b before it types.
fn key_problem(key: &str) -> Option<&'static str> {
    const SHAPE: &str = "is not a key: write it like cmd-shift-f";
    if key.is_empty() || key.chars().any(char::is_whitespace) || (key.starts_with('-') && key != "-") {
        return Some(SHAPE);
    }
    // The minus sign both joins the parts and is a key itself, written last.
    let (held, name) = if key == "-" {
        ("", "-")
    } else if let Some(held) = key.strip_suffix("--") {
        (held, "-")
    } else {
        key.rsplit_once('-').unwrap_or(("", key))
    };
    let held: Vec<&str> = if held.is_empty() { Vec::new() } else { held.split('-').collect() };
    let repeated = held.iter().enumerate().any(|(i, part)| held[..i].contains(part));
    if repeated || held.iter().any(|part| !MODIFIERS.contains(part)) {
        return Some(SHAPE);
    }
    let function_key = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n));
    let one_letter = name.chars().count() == 1;
    if !(function_key || one_letter || TEXT_KEYS.contains(&name) || name == "escape") {
        return Some(SHAPE);
    }
    // Typing must go on working: such a key needs more than shift in front of it.
    let types_text = one_letter || TEXT_KEYS.contains(&name);
    if types_text && !held.iter().any(|part| ["cmd", "ctrl", "alt"].contains(part)) {
        return Some("would take a key that types or moves in text: put cmd, ctrl or alt in front");
    }
    None
}

/// The `keys` part: each key as written, in small letters ("cmd-shift-f"), with the command it
/// runs.
pub fn keys_from(value: &Value, notes: &mut Vec<String>) -> Vec<(String, String)> {
    let Some(fields) = value.as_object() else {
        notes.push("\"keys\" must be an object: { \"cmd-r\": \"run\" } (ignored)".to_string());
        return Vec::new();
    };
    let mut keys = Vec::new();
    for (key, value) in fields {
        if value.is_null() {
            continue;
        }
        let key = key.trim().to_lowercase();
        if let Some(problem) = key_problem(&key) {
            notes.push(format!("\"{key}\" in \"keys\" {problem} (ignored)"));
            continue;
        }
        match command_name(value) {
            Some(command) => keys.push((key, command)),
            None => notes.push(format!("key \"{key}\" in \"keys\" must name a command in quotes (ignored)")),
        }
    }
    keys
}

/// The `on` part: for each event, the commands to run, in the order written. One command may
/// be written without the list around it: `"save": "format"`.
pub fn events_from(value: &Value, notes: &mut Vec<String>) -> BTreeMap<String, Vec<String>> {
    let Some(fields) = value.as_object() else {
        notes.push("\"on\" must be an object: { \"save\": [\"format\"] } (ignored)".to_string());
        return BTreeMap::new();
    };
    let mut events = BTreeMap::new();
    for (event, value) in fields {
        if value.is_null() {
            continue;
        }
        if !EVENTS.contains(&event.as_str()) {
            notes.push(format!("unknown event \"{event}\" in \"on\" (ignored); this version knows: {}", EVENTS.join(", ")));
            continue;
        }
        let commands: Option<Vec<String>> = match value {
            Value::Array(items) => items.iter().map(command_name).collect(),
            one => command_name(one).map(|command| vec![command]),
        };
        match commands {
            Some(commands) => {
                events.insert(event.clone(), commands);
            }
            None => notes.push(format!("\"{event}\" in \"on\" must list commands in quotes: [\"format\"] (ignored)")),
        }
    }
    events
}

/// A command's name, when the value is text that is not empty.
fn command_name(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|name| !name.is_empty()).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_are_read_with_the_command_each_runs() {
        let mut notes = Vec::new();
        let keys = keys_from(&json!({ "cmd-r": "run", "Cmd-Shift-F": " format ", "f5": "test" }), &mut notes);
        assert!(notes.is_empty(), "{notes:?}");
        let pair = |key: &str, command: &str| (key.to_string(), command.to_string());
        let mut keys = keys;
        keys.sort();
        assert_eq!(keys, [pair("cmd-r", "run"), pair("cmd-shift-f", "format"), pair("f5", "test")]);
    }

    #[test]
    fn a_key_that_cannot_be_used_is_skipped_and_the_others_stay() {
        let mut notes = Vec::new();
        let keys = keys_from(&json!({ "cmd-r": "run", "cmd-b": 7, "cmd-e": "", "cmd-k": null, " ": "run" }), &mut notes);
        assert_eq!(keys, [("cmd-r".to_string(), "run".to_string())]);
        notes.sort();
        assert_eq!(
            notes,
            [
                "\"\" in \"keys\" is not a key: write it like cmd-shift-f (ignored)",
                "key \"cmd-b\" in \"keys\" must name a command in quotes (ignored)",
                "key \"cmd-e\" in \"keys\" must name a command in quotes (ignored)",
            ]
        );
        let mut notes = Vec::new();
        assert!(keys_from(&json!(["cmd-r"]), &mut notes).is_empty());
        assert!(notes[0].starts_with("\"keys\" must be an object"));
    }

    #[test]
    fn only_a_real_key_is_taken() {
        for key in ["cmd-r", "cmd-shift-f", "ctrl-alt-enter", "f5", "shift-f12", "escape", "cmd--", "ctrl-shift--", "alt-space", "cmd-.", "cmd-é", "fn-f1", "alt-pagedown"] {
            assert_eq!(key_problem(key), None, "{key}");
        }
        for key in ["not a key!!", "cmd-shfit-f", "cmd-cmd-r", "cmd-", "-r", "cmd-rr", "f13", "f0", "", "cmd-r cmd-s", "super-r"] {
            assert_eq!(key_problem(key), Some("is not a key: write it like cmd-shift-f"), "{key}");
        }
        // A key that types or moves in text cannot be taken away by a template.
        for key in ["a", "shift-a", "enter", "shift-tab", "space", "-", "up", "fn-backspace", "."] {
            assert_eq!(key_problem(key), Some("would take a key that types or moves in text: put cmd, ctrl or alt in front"), "{key}");
        }
        let mut notes = Vec::new();
        let keys = keys_from(&json!({ "cmd-r": "run", "not a key!!": "run", "a": "run" }), &mut notes);
        assert_eq!(keys, [("cmd-r".to_string(), "run".to_string())]);
        notes.sort();
        assert_eq!(
            notes,
            [
                "\"a\" in \"keys\" would take a key that types or moves in text: put cmd, ctrl or alt in front (ignored)",
                "\"not a key!!\" in \"keys\" is not a key: write it like cmd-shift-f (ignored)",
            ]
        );
    }

    #[test]
    fn events_list_the_commands_to_run_in_order() {
        let mut notes = Vec::new();
        let events = events_from(&json!({ "save": ["format", "lint"] }), &mut notes);
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(events.get("save"), Some(&vec!["format".to_string(), "lint".to_string()]));
        // One command may stand alone.
        let events = events_from(&json!({ "save": "format" }), &mut notes);
        assert_eq!(events.get("save"), Some(&vec!["format".to_string()]));
    }

    #[test]
    fn an_event_that_cannot_be_used_is_skipped_and_named() {
        let mut notes = Vec::new();
        let events = events_from(&json!({ "save": ["format", 3], "close": ["tidy"] }), &mut notes);
        assert!(events.is_empty());
        notes.sort();
        assert_eq!(
            notes,
            ["\"save\" in \"on\" must list commands in quotes: [\"format\"] (ignored)", "unknown event \"close\" in \"on\" (ignored); this version knows: save"]
        );
        let mut notes = Vec::new();
        assert!(events_from(&json!("format"), &mut notes).is_empty());
        assert!(notes[0].starts_with("\"on\" must be an object"));
    }
}
