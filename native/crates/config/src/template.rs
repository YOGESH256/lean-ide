//! Reads and writes template files.
//!
//! A template is one JSON file that shapes the whole window. For now the shell understands its
//! `name` and its `layout`: which blocks, and where. Other fields (look, keys, events) are kept
//! as they are, so a template written for a later version is not damaged by saving a layout.

use dock::{Axis, Kind, Layout, Node};
use serde_json::{Map, Value, json};
use std::path::Path;

/// The template that comes inside the program.
const DEFAULT: &str = include_str!("../../../templates/default.json");

/// The file the shell uses when no other template was chosen. When the user's folder has no
/// such file, the built-in template stands in for it.
pub const DEFAULT_FILE: &str = "default.json";

/// Where the shell notes which template was chosen, inside the user's folder. The shell writes
/// this file itself; it is not a settings file.
const STATE_FILE: &str = "state.json";

/// One template to choose from: the file it lives in and the name to show for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub file: String,
    pub name: String,
}

/// The templates to choose from: every `*.json` file in `dir`. The default one comes first and
/// is always listed (without a file, the built-in template stands in for it); the rest follow
/// by name. A file that cannot be read as a template is listed under its file name, so that
/// choosing it says what is wrong with it.
pub fn choices(dir: Option<&Path>) -> Vec<Choice> {
    let mut found: Vec<Choice> = Vec::new();
    let entries = dir.and_then(|dir| std::fs::read_dir(dir).ok());
    for entry in entries.into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(file) = path.file_name().and_then(|name| name.to_str()) else { continue };
        if !path.is_file() || !is_template_file_name(file) {
            continue;
        }
        let name = std::fs::read_to_string(&path).ok().and_then(|json| Template::parse(&json).ok()).map(|template| template.name);
        found.push(Choice { name: name.unwrap_or_else(|| file.trim_end_matches(".json").to_string()), file: file.to_string() });
    }
    if !found.iter().any(|choice| choice.file == DEFAULT_FILE) {
        found.push(Choice { file: DEFAULT_FILE.to_string(), name: Template::built_in().name });
    }
    // Two templates with one name could not be told apart in a menu: say which file each is.
    let names: Vec<String> = found.iter().map(|choice| choice.name.clone()).collect();
    for choice in &mut found {
        if names.iter().filter(|name| **name == choice.name).count() > 1 {
            choice.name = format!("{} ({})", choice.name, choice.file);
        }
    }
    found.sort_by_key(|choice| (choice.file != DEFAULT_FILE, choice.name.to_lowercase(), choice.file.clone()));
    found
}

/// The template chosen in an earlier run, as a file name; None when nothing was noted down.
pub fn remembered(user_dir: Option<&Path>) -> Option<String> {
    let text = std::fs::read_to_string(user_dir?.join(STATE_FILE)).ok()?;
    let note: Value = serde_json::from_str(&text).ok()?;
    let file = note.get("template")?.as_str()?;
    is_template_file_name(file).then(|| file.to_string())
}

/// Notes down which template was chosen, for the next run.
pub fn remember(user_dir: &Path, file: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(user_dir)?;
    std::fs::write(user_dir.join(STATE_FILE), format!("{}\n", json!({ "template": file })))
}

/// A template is named by a plain file name ending in `.json`: no folders in front (a name
/// like `../x.json` must never lead out of the templates folder), and no hidden files.
fn is_template_file_name(file: &str) -> bool {
    let plain = Path::new(file).file_name().and_then(|name| name.to_str()) == Some(file);
    plain && file.ends_with(".json") && file.len() > ".json".len() && !file.starts_with('.')
}

/// Light, dark, or whatever the system is set to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Dark,
    Light,
}

/// How the window looks. Everything left out keeps the built-in look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub theme: Appearance,
    /// Frosted glass: the window lets what is behind it shine through, blurred.
    pub glass: bool,
    /// The one strong colour (cursor, selection, marks), as red, green, blue.
    pub accent: Option<(u8, u8, u8)>,
    /// The font for code.
    pub font: Option<String>,
    /// The size of code text, in pixels.
    pub size: Option<f32>,
    /// The font for everything that is not code: bars, tabs, the file tree.
    pub ui_font: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub name: String,
    pub layout: Layout,
    pub look: Look,
    /// Settings in the file that were skipped, each with the reason. Everything else in the
    /// template is in use.
    pub notes: Vec<String>,
    /// The whole file as read, so fields this version does not use survive a save.
    rest: Map<String, Value>,
}

impl Template {
    /// The built-in default: the file tree on the left, the editor beside it.
    pub fn built_in() -> Template {
        Template::parse(DEFAULT).expect("the built-in template is valid")
    }

    /// Reads a template from the text of its file. The error says what is wrong and where.
    pub fn parse(json: &str) -> Result<Template, String> {
        let value: Value = serde_json::from_str(json).map_err(|e| format!("not valid JSON: {e}"))?;
        let Value::Object(rest) = value else {
            return Err("a template must be a JSON object: { ... }".into());
        };
        let name = match rest.get("name") {
            Some(Value::String(name)) if !name.trim().is_empty() => name.clone(),
            Some(_) => return Err("\"name\" must be text in quotes".into()),
            None => return Err("\"name\" is missing".into()),
        };
        let root = match rest.get("layout") {
            None | Some(Value::Null) => None,
            Some(layout) => Some(node_from(layout)?),
        };
        let (look, notes) = match rest.get("look") {
            None | Some(Value::Null) => (Look::default(), Vec::new()),
            Some(look) => look_from(look),
        };
        let layout = root.map(Layout::new).unwrap_or_default();
        let blocks = layout.blocks();
        if let Some(twice) = blocks.iter().enumerate().find(|(i, b)| blocks[..*i].contains(b)).map(|(_, b)| *b) {
            return Err(format!("block \"{twice}\" appears twice in \"layout\""));
        }
        Ok(Template { name, layout, look, notes, rest })
    }

    /// The template as the text of its file, with the current layout.
    pub fn to_json(&self) -> String {
        let mut out = self.rest.clone();
        out.insert("name".into(), Value::String(self.name.clone()));
        out.insert("layout".into(), self.layout.root.as_ref().map(node_to).unwrap_or(Value::Null));
        let mut text = serde_json::to_string_pretty(&Value::Object(out)).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Loads `<dir>/<file name>` when it exists and is valid; otherwise the built-in default.
    /// The second value is the problem with the user's file, if there was one.
    pub fn load(dir: Option<&Path>, file: &str) -> (Template, Option<String>) {
        let Some(path) = dir.map(|d| d.join(file)).filter(|p| p.is_file()) else {
            return (Template::built_in(), None);
        };
        let read = std::fs::read_to_string(&path).map_err(|e| e.to_string());
        match read.and_then(|json| Template::parse(&json)) {
            Ok(template) => (template, None),
            Err(why) => (Template::built_in(), Some(format!("template {}: {why}", path.display()))),
        }
    }

    /// Writes the template to `<dir>/<file name>`, creating the folder when needed.
    pub fn save(&self, dir: &Path, file: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(file), self.to_json())
    }
}

/// The `look` part of a template. Nothing in here can make the template unusable: a setting
/// this version does not know, or cannot read, keeps its built-in value and is named in the
/// notes. That way a template written for a later version still opens, layout and all.
fn look_from(value: &Value) -> (Look, Vec<String>) {
    let mut look = Look::default();
    let mut notes = Vec::new();
    let Some(fields) = value.as_object() else {
        notes.push("\"look\" must be an object: { \"accent\": \"#3b6bff\" } (ignored)".to_string());
        return (look, notes);
    };
    for (field, value) in fields {
        if value.is_null() {
            continue;
        }
        // The value as text, when it is text and not empty.
        let text = value.as_str().map(str::trim).filter(|text| !text.is_empty());
        let problem: Option<String> = match (field.as_str(), text) {
            ("theme", Some("system")) => {
                look.theme = Appearance::System;
                None
            }
            ("theme", Some("dark")) => {
                look.theme = Appearance::Dark;
                None
            }
            ("theme", Some("light")) => {
                look.theme = Appearance::Light;
                None
            }
            ("theme", _) => Some("\"theme\" must be \"system\", \"dark\" or \"light\"".into()),
            ("background", Some("solid")) => {
                look.glass = false;
                None
            }
            ("background", Some("glass")) => {
                look.glass = true;
                None
            }
            ("background", _) => Some("\"background\" must be \"solid\" or \"glass\"".into()),
            ("accent", text) => match text.and_then(colour) {
                Some(rgb) => {
                    look.accent = Some(rgb);
                    None
                }
                None => Some("\"accent\" must be a colour like \"#3b6bff\"".into()),
            },
            ("font", Some(name)) => {
                look.font = Some(name.to_string());
                None
            }
            ("ui_font", Some(name)) => {
                look.ui_font = Some(name.to_string());
                None
            }
            ("font" | "ui_font", None) => Some(format!("\"{field}\" in \"look\" must be text in quotes")),
            ("size", _) => match value.as_f64() {
                Some(n) if (8.0..=40.0).contains(&n) => {
                    look.size = Some(n as f32);
                    None
                }
                _ => Some("\"size\" in \"look\" must be a number from 8 to 40".into()),
            },
            _ => Some(format!("unknown field \"{field}\" in \"look\"")),
        };
        if let Some(problem) = problem {
            notes.push(format!("{problem} (ignored)"));
        }
    }
    (look, notes)
}

/// Reads `#rrggbb` (or the short `#rgb`).
fn colour(text: &str) -> Option<(u8, u8, u8)> {
    let hex = text.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let part = |i: usize, len: usize| u8::from_str_radix(&hex[i..i + len], 16).ok();
    match hex.len() {
        6 => Some((part(0, 2)?, part(2, 2)?, part(4, 2)?)),
        // #abc means #aabbcc.
        3 => Some((part(0, 1)? * 17, part(1, 1)? * 17, part(2, 1)? * 17)),
        _ => None,
    }
}

/// One part of a layout: `{ "tabs": [...] }` or `{ "split": "row", "parts": [...] }`.
fn node_from(value: &Value) -> Result<Node, String> {
    let Some(fields) = value.as_object() else {
        return Err("each part of \"layout\" must be an object: { \"tabs\": [...] } or { \"split\": ..., \"parts\": [...] }".into());
    };
    let size = match fields.get("size") {
        None | Some(Value::Null) => None,
        Some(n) => match n.as_f64() {
            Some(n) if n > 0.0 => Some(n as f32),
            _ => return Err("\"size\" must be a number above 0".into()),
        },
    };
    if let Some(tabs) = fields.get("tabs") {
        let Some(items) = tabs.as_array() else {
            return Err("\"tabs\" must be a list of block names: [\"files\"]".into());
        };
        let mut blocks = Vec::new();
        for item in items {
            match item.as_str() {
                Some(name) if !name.is_empty() => blocks.push(name.to_string()),
                _ => return Err("every entry of \"tabs\" must be a block name in quotes".into()),
            }
        }
        // "show" names the tab that is in front; the first one when it is left out.
        let active = match fields.get("show") {
            None | Some(Value::Null) => 0,
            Some(Value::String(name)) => blocks.iter().position(|b| b == name).ok_or_else(|| format!("\"show\" names \"{name}\", which is not in \"tabs\""))?,
            Some(_) => return Err("\"show\" must be a block name in quotes".into()),
        };
        return Ok(Node { size, kind: Kind::Tabs { blocks, active } });
    }
    if let Some(split) = fields.get("split") {
        let axis = match split.as_str() {
            Some("row") => Axis::Row,
            Some("column") => Axis::Column,
            _ => return Err("\"split\" must be \"row\" (side by side) or \"column\" (one above the other)".into()),
        };
        let Some(items) = fields.get("parts").and_then(Value::as_array) else {
            return Err("a split needs \"parts\": a list of the things it holds".into());
        };
        let parts = items.iter().map(node_from).collect::<Result<Vec<_>, _>>()?;
        return Ok(Node { size, kind: Kind::Split { axis, parts } });
    }
    Err("each part of \"layout\" needs either \"tabs\" or \"split\"".into())
}

fn node_to(node: &Node) -> Value {
    let mut out = match &node.kind {
        Kind::Tabs { blocks, active } => {
            let mut out = json!({ "tabs": blocks });
            if *active > 0 {
                out["show"] = json!(blocks[*active]);
            }
            out
        }
        Kind::Split { axis, parts } => json!({
            "split": if *axis == Axis::Row { "row" } else { "column" },
            "parts": parts.iter().map(node_to).collect::<Vec<_>>(),
        }),
    };
    if let Some(size) = node.size {
        out["size"] = json!(size.round());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use dock::Side;

    #[test]
    fn the_built_in_template_is_files_beside_the_editor() {
        let t = Template::built_in();
        assert_eq!(t.name, "Default");
        assert_eq!(t.layout.blocks(), vec!["files", "editor"]);
    }

    #[test]
    fn a_layout_survives_writing_and_reading() {
        let json = r#"{ "name": "IDE", "layout": { "split": "row", "parts": [
            { "tabs": ["files"], "size": 240 },
            { "split": "column", "parts": [ { "tabs": ["editor"] }, { "tabs": ["terminal", "output"], "show": "output", "size": 200 } ] }
        ] } }"#;
        let t = Template::parse(json).unwrap();
        assert_eq!(t.layout.blocks(), vec!["files", "editor", "terminal", "output"]);
        let again = Template::parse(&t.to_json()).unwrap();
        assert_eq!(again.layout, t.layout);
        assert!(t.to_json().contains("\"show\": \"output\""));
    }

    #[test]
    fn fields_this_version_does_not_use_are_kept_on_save() {
        let json = r##"{ "name": "Mine", "look": { "accent": "#ff0000" }, "keys": { "cmd-r": "run" },
            "layout": { "split": "row", "parts": [ { "tabs": ["files"] }, { "tabs": ["editor"] } ] } }"##;
        let mut t = Template::parse(json).unwrap();
        assert!(t.layout.move_block("files", "editor", Side::Right));
        let saved: Value = serde_json::from_str(&t.to_json()).unwrap();
        assert_eq!(saved["look"]["accent"], "#ff0000");
        assert_eq!(saved["keys"]["cmd-r"], "run");
        assert_eq!(saved["layout"]["parts"][0]["tabs"][0], "editor");
    }

    #[test]
    fn the_look_is_read_and_everything_left_out_stays_built_in() {
        assert_eq!(Template::built_in().look, Look::default());
        let t = Template::parse(r##"{ "name": "X", "look": { "theme": "dark", "background": "glass", "accent": "#FF8800", "font": "JetBrains Mono", "size": 15, "ui_font": "Inter" } }"##).unwrap();
        assert_eq!(
            t.look,
            Look { theme: Appearance::Dark, glass: true, accent: Some((255, 136, 0)), font: Some("JetBrains Mono".into()), size: Some(15.0), ui_font: Some("Inter".into()) }
        );
        assert!(t.notes.is_empty());
        assert_eq!(Template::parse(r##"{ "name": "X", "look": { "accent": "#f80" } }"##).unwrap().look.accent, Some((255, 136, 0)));
    }

    #[test]
    fn a_mistake_in_the_look_is_skipped_and_named_and_the_rest_applies() {
        // "radius" is a setting this version does not know; "theme" and "size" have bad values.
        let json = r##"{ "name": "X", "look": { "accent": "#f80", "radius": 6, "theme": "pink", "size": 200 }, "layout": { "tabs": ["editor"] } }"##;
        let t = Template::parse(json).unwrap();
        assert_eq!(t.look, Look { accent: Some((255, 136, 0)), ..Look::default() });
        assert_eq!(t.layout.blocks(), ["editor"]);
        let mut notes = t.notes.clone();
        notes.sort();
        assert_eq!(
            notes,
            [
                "\"size\" in \"look\" must be a number from 8 to 40 (ignored)",
                "\"theme\" must be \"system\", \"dark\" or \"light\" (ignored)",
                "unknown field \"radius\" in \"look\" (ignored)",
            ]
        );
        // The setting that was not understood is still in the file after a save.
        assert!(t.to_json().contains("\"radius\""));
    }

    #[test]
    fn every_kind_of_mistake_in_the_look_has_its_own_note() {
        let note = |look: &str| {
            let t = Template::parse(&format!(r#"{{ "name": "X", "look": {look} }}"#)).unwrap();
            assert_eq!(t.look, Look::default());
            t.notes.join("; ")
        };
        assert_eq!(note(r#"{ "accent": "red" }"#), "\"accent\" must be a colour like \"#3b6bff\" (ignored)");
        assert_eq!(note(r##"{ "accent": "#12345" }"##), "\"accent\" must be a colour like \"#3b6bff\" (ignored)");
        assert_eq!(note(r#"{ "background": "wood" }"#), "\"background\" must be \"solid\" or \"glass\" (ignored)");
        assert_eq!(note(r#"{ "font": 3 }"#), "\"font\" in \"look\" must be text in quotes (ignored)");
        assert!(note("[]").starts_with("\"look\" must be an object"));
    }

    /// A new, empty folder for one test.
    fn scratch(test: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lean-template-test-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_choices_are_the_template_files_with_the_default_first() {
        // Without a folder there is still one choice: the built-in template.
        assert_eq!(choices(None), [Choice { file: "default.json".into(), name: "Default".into() }]);

        let dir = scratch("choices");
        std::fs::write(dir.join("night.json"), r#"{ "name": "Night" }"#).unwrap();
        std::fs::write(dir.join("day.json"), r#"{ "name": "day shift" }"#).unwrap();
        std::fs::write(dir.join("oops.json"), "{ not a template").unwrap();
        std::fs::write(dir.join("notes.txt"), "not a template at all").unwrap();
        std::fs::write(dir.join(".hidden.json"), r#"{ "name": "Hidden" }"#).unwrap();
        std::fs::create_dir(dir.join("folder.json")).unwrap();
        let shown: Vec<(String, String)> = choices(Some(&dir)).into_iter().map(|c| (c.file, c.name)).collect();
        let expect = |file: &str, name: &str| (file.to_string(), name.to_string());
        assert_eq!(
            shown,
            [
                expect("default.json", "Default"),
                expect("day.json", "day shift"),
                expect("night.json", "Night"),
                // Not readable as a template: listed under its file name.
                expect("oops.json", "oops"),
            ]
        );

        // The user's own default.json replaces the built-in one, under the name it gives itself.
        std::fs::write(dir.join("default.json"), r#"{ "name": "Mine" }"#).unwrap();
        assert_eq!(choices(Some(&dir))[0], Choice { file: "default.json".into(), name: "Mine".into() });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_templates_with_one_name_show_their_files() {
        let dir = scratch("same-name");
        std::fs::write(dir.join("a.json"), r#"{ "name": "Night" }"#).unwrap();
        std::fs::write(dir.join("b.json"), r#"{ "name": "Night" }"#).unwrap();
        let names: Vec<String> = choices(Some(&dir)).into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Default", "Night (a.json)", "Night (b.json)"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_chosen_template_is_remembered() {
        let dir = scratch("remember");
        assert_eq!(remembered(Some(&dir)), None);
        assert_eq!(remembered(None), None);
        remember(&dir, "night.json").unwrap();
        assert_eq!(remembered(Some(&dir)), Some("night.json".to_string()));
        // A note that points outside the templates folder, or is not a note, counts as none.
        for bad in [r#"{ "template": "../../secret.json" }"#, r#"{ "template": "a/b.json" }"#, r#"{ "template": "night" }"#, r#"{ "template": 3 }"#, "junk"] {
            std::fs::write(dir.join("state.json"), bad).unwrap();
            assert_eq!(remembered(Some(&dir)), None, "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn mistakes_are_named() {
        let err = |json: &str| Template::parse(json).unwrap_err();
        assert!(err("{ nope").starts_with("not valid JSON"));
        assert_eq!(err(r#"{ "layout": null }"#), "\"name\" is missing");
        assert_eq!(err(r#"{ "name": "X", "layout": { "tabs": "files" } }"#), "\"tabs\" must be a list of block names: [\"files\"]");
        assert!(err(r#"{ "name": "X", "layout": { "split": "diagonal", "parts": [] } }"#).starts_with("\"split\" must be \"row\""));
        assert!(err(r#"{ "name": "X", "layout": { "split": "row" } }"#).starts_with("a split needs \"parts\""));
        assert!(err(r#"{ "name": "X", "layout": { "size": 3 } }"#).contains("needs either \"tabs\" or \"split\""));
        assert_eq!(err(r#"{ "name": "X", "layout": { "tabs": ["a"], "size": -1 } }"#), "\"size\" must be a number above 0");
        assert_eq!(err(r#"{ "name": "X", "layout": { "tabs": ["a"], "show": "b" } }"#), "\"show\" names \"b\", which is not in \"tabs\"");
        assert_eq!(
            err(r#"{ "name": "X", "layout": { "split": "row", "parts": [ { "tabs": ["a"] }, { "tabs": ["a"] } ] } }"#),
            "block \"a\" appears twice in \"layout\""
        );
    }

    #[test]
    fn a_missing_or_broken_user_file_falls_back_to_the_default_and_a_good_one_is_used() {
        let dir = std::env::temp_dir().join(format!("lean-templates-{}", std::process::id()));
        let (t, problem) = Template::load(Some(&dir), "default.json");
        assert_eq!((t.name.as_str(), problem), ("Default", None));

        let mut mine = Template::built_in();
        assert!(mine.layout.move_block("files", "editor", Side::Bottom));
        mine.save(&dir, "default.json").unwrap();
        let (t, problem) = Template::load(Some(&dir), "default.json");
        assert_eq!(problem, None);
        assert_eq!(t.layout, mine.layout);

        std::fs::write(dir.join("default.json"), "{ oops").unwrap();
        let (t, problem) = Template::load(Some(&dir), "default.json");
        assert_eq!(t.layout, Template::built_in().layout);
        assert!(problem.unwrap().contains("not valid JSON"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
