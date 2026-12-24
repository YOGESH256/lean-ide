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
        let look = match rest.get("look") {
            None | Some(Value::Null) => Look::default(),
            Some(look) => look_from(look)?,
        };
        let layout = root.map(Layout::new).unwrap_or_default();
        let blocks = layout.blocks();
        if let Some(twice) = blocks.iter().enumerate().find(|(i, b)| blocks[..*i].contains(b)).map(|(_, b)| *b) {
            return Err(format!("block \"{twice}\" appears twice in \"layout\""));
        }
        Ok(Template { name, layout, look, rest })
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

/// The `look` part of a template.
fn look_from(value: &Value) -> Result<Look, String> {
    let Some(fields) = value.as_object() else {
        return Err("\"look\" must be an object: { \"accent\": \"#3b6bff\" }".into());
    };
    const KNOWN: &[&str] = &["theme", "background", "accent", "font", "size", "ui_font"];
    if let Some(unknown) = fields.keys().find(|k| !KNOWN.contains(&k.as_str())) {
        return Err(format!("unknown field \"{unknown}\" in \"look\""));
    }
    let word = |field: &str| -> Result<Option<&str>, String> {
        match fields.get(field) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.as_str())),
            Some(_) => Err(format!("\"{field}\" in \"look\" must be text in quotes")),
        }
    };
    let theme = match word("theme")? {
        None | Some("system") => Appearance::System,
        Some("dark") => Appearance::Dark,
        Some("light") => Appearance::Light,
        Some(_) => return Err("\"theme\" must be \"system\", \"dark\" or \"light\"".into()),
    };
    let glass = match word("background")? {
        None | Some("solid") => false,
        Some("glass") => true,
        Some(_) => return Err("\"background\" must be \"solid\" or \"glass\"".into()),
    };
    let accent = match word("accent")? {
        None => None,
        Some(text) => Some(colour(text).ok_or("\"accent\" must be a colour like \"#3b6bff\"")?),
    };
    let size = match fields.get("size") {
        None | Some(Value::Null) => None,
        Some(n) => match n.as_f64() {
            Some(n) if (8.0..=40.0).contains(&n) => Some(n as f32),
            _ => return Err("\"size\" in \"look\" must be a number from 8 to 40".into()),
        },
    };
    Ok(Look { theme, glass, accent, font: word("font")?.map(String::from), size, ui_font: word("ui_font")?.map(String::from) })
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
        assert_eq!(Template::parse(r##"{ "name": "X", "look": { "accent": "#f80" } }"##).unwrap().look.accent, Some((255, 136, 0)));
    }

    #[test]
    fn mistakes_in_the_look_are_named() {
        let err = |look: &str| Template::parse(&format!(r#"{{ "name": "X", "look": {look} }}"#)).unwrap_err();
        assert_eq!(err(r#"{ "colour": "red" }"#), "unknown field \"colour\" in \"look\"");
        assert_eq!(err(r#"{ "accent": "red" }"#), "\"accent\" must be a colour like \"#3b6bff\"");
        assert_eq!(err(r##"{ "accent": "#12345" }"##), "\"accent\" must be a colour like \"#3b6bff\"");
        assert_eq!(err(r#"{ "theme": "pink" }"#), "\"theme\" must be \"system\", \"dark\" or \"light\"");
        assert_eq!(err(r#"{ "background": "wood" }"#), "\"background\" must be \"solid\" or \"glass\"");
        assert_eq!(err(r#"{ "size": 200 }"#), "\"size\" in \"look\" must be a number from 8 to 40");
        assert_eq!(err(r#"{ "font": 3 }"#), "\"font\" in \"look\" must be text in quotes");
        assert!(err("[]").starts_with("\"look\" must be an object"));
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
