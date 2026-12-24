//! A plugin's description of itself: the `plugin.json` in its folder.
//!
//! ```json
//! { "name": "todo", "blocks": [{ "id": "todo", "title": "To do" }], "start": ["python3", "todo.py"] }
//! ```

use serde_json::Value;

/// One block a plugin brings: the name templates use for it, and the name people see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockInfo {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub blocks: Vec<BlockInfo>,
    /// The program to start and its arguments. It is started in the plugin's own folder.
    pub start: Vec<String>,
}

impl Manifest {
    /// Reads a `plugin.json`. Every mistake is named in words its author can act on.
    pub fn parse(json: &str) -> Result<Manifest, String> {
        let value: Value = serde_json::from_str(json).map_err(|err| format!("not valid JSON: {err}"))?;
        let Some(fields) = value.as_object() else {
            return Err("a plugin.json must be a JSON object: { ... }".into());
        };
        if let Some(unknown) = fields.keys().find(|key| !["name", "blocks", "start"].contains(&key.as_str())) {
            return Err(format!("unknown field \"{unknown}\""));
        }
        let name = match fields.get("name") {
            Some(Value::String(name)) if !name.trim().is_empty() => name.trim().to_string(),
            Some(_) => return Err("\"name\" must be text in quotes".into()),
            None => return Err("\"name\" is missing".into()),
        };

        const BLOCKS: &str = "\"blocks\" must list at least one block: [{ \"id\": \"todo\", \"title\": \"To do\" }]";
        let listed = fields.get("blocks").and_then(Value::as_array).filter(|blocks| !blocks.is_empty()).ok_or(BLOCKS)?;
        let mut blocks: Vec<BlockInfo> = Vec::new();
        for block in listed {
            let id = block.get("id").and_then(Value::as_str).ok_or(BLOCKS)?.to_string();
            // The id is what a template writes, so it is kept plain.
            let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
            if !plain {
                return Err(format!("block id \"{id}\" may only have small letters, digits, - and _"));
            }
            if blocks.iter().any(|other| other.id == id) {
                return Err(format!("block id \"{id}\" is used twice"));
            }
            let title = match block.get("title") {
                Some(Value::String(title)) if !title.trim().is_empty() => title.trim().to_string(),
                _ => return Err(format!("block \"{id}\" needs a \"title\": the name people see on its tab")),
            };
            blocks.push(BlockInfo { id, title });
        }

        const START: &str = "\"start\" must be the program and its arguments: [\"python3\", \"todo.py\"]";
        let start: Vec<String> = fields.get("start").and_then(Value::as_array).ok_or(START)?.iter().map(|word| word.as_str().map(String::from)).collect::<Option<_>>().ok_or(START)?;
        if start.first().is_none_or(|program| program.trim().is_empty()) {
            return Err(START.into());
        }
        Ok(Manifest { name, blocks, start })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_describes_itself() {
        let manifest = Manifest::parse(r#"{ "name": "todo", "blocks": [{ "id": "todo", "title": "To do" }], "start": ["python3", "todo.py"] }"#).unwrap();
        assert_eq!(manifest.name, "todo");
        assert_eq!(manifest.blocks, [BlockInfo { id: "todo".into(), title: "To do".into() }]);
        assert_eq!(manifest.start, ["python3", "todo.py"]);
    }

    #[test]
    fn mistakes_in_the_description_are_named() {
        let why = |json: &str| Manifest::parse(json).unwrap_err();
        assert!(why("{").starts_with("not valid JSON"));
        assert_eq!(why("[]"), "a plugin.json must be a JSON object: { ... }");
        assert_eq!(why(r#"{ "blocks": [], "start": [] }"#), "\"name\" is missing");
        assert_eq!(why(r#"{ "name": "x", "colour": 1 }"#), "unknown field \"colour\"");
        assert!(why(r#"{ "name": "x", "blocks": [], "start": ["a"] }"#).starts_with("\"blocks\" must list at least one block"));
        assert_eq!(why(r#"{ "name": "x", "blocks": [{ "id": "To Do", "title": "x" }], "start": ["a"] }"#), "block id \"To Do\" may only have small letters, digits, - and _");
        assert_eq!(why(r#"{ "name": "x", "blocks": [{ "id": "a", "title": "A" }, { "id": "a", "title": "B" }], "start": ["a"] }"#), "block id \"a\" is used twice");
        assert_eq!(why(r#"{ "name": "x", "blocks": [{ "id": "a" }], "start": ["a"] }"#), "block \"a\" needs a \"title\": the name people see on its tab");
        assert!(why(r#"{ "name": "x", "blocks": [{ "id": "a", "title": "A" }], "start": [] }"#).starts_with("\"start\" must be the program"));
        assert!(why(r#"{ "name": "x", "blocks": [{ "id": "a", "title": "A" }], "start": "python3 a.py" }"#).starts_with("\"start\" must be the program"));
    }
}
