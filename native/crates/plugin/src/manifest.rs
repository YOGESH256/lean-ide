//! A plugin's description of itself: the `plugin.json` in its folder.
//!
//! ```json
//! { "name": "todo", "blocks": [{ "id": "todo", "title": "To do" }], "start": ["python3", "todo.py"] }
//! ```

use serde_json::Value;
use std::path::{Path, PathBuf};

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

/// A plugin that was found on disk: the folder it lives in, and its description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub folder: PathBuf,
    pub manifest: Manifest,
}

/// The plugins in `dir`: every folder in it that has a `plugin.json`, by name. A description
/// that cannot be used, and a block id that an earlier plugin or the shell itself (`taken`)
/// already uses, leave that plugin out; the second value says so, one line each.
pub fn find(dir: Option<&Path>, taken: &[&str]) -> (Vec<Found>, Vec<String>) {
    let mut folders: Vec<PathBuf> = dir.and_then(|dir| std::fs::read_dir(dir).ok()).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.join("plugin.json").is_file()).collect();
    folders.sort();
    let (mut found, mut problems): (Vec<Found>, Vec<String>) = (Vec::new(), Vec::new());
    for folder in folders {
        let file = folder.join("plugin.json");
        let manifest = match std::fs::read_to_string(&file).map_err(|err| err.to_string()).and_then(|json| Manifest::parse(&json)) {
            Ok(manifest) => manifest,
            Err(why) => {
                problems.push(format!("plugin {}: {why}", file.display()));
                continue;
            }
        };
        let clash = manifest.blocks.iter().find(|block| taken.contains(&block.id.as_str()) || found.iter().any(|other| other.manifest.blocks.iter().any(|b| b.id == block.id)));
        if let Some(block) = clash {
            problems.push(format!("plugin {}: the block id \"{}\" is already in use", file.display(), block.id));
            continue;
        }
        found.push(Found { folder, manifest });
    }
    (found, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugins_are_found_by_their_folders() {
        let dir = std::env::temp_dir().join(format!("lean-plugin-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let plugin = |name: &str, json: &str| {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            std::fs::write(dir.join(name).join("plugin.json"), json).unwrap();
        };
        plugin("todo", r#"{ "name": "todo", "blocks": [{ "id": "todo", "title": "To do" }], "start": ["python3", "todo.py"] }"#);
        plugin("broken", "{ not json");
        // Folders are taken in the order of their names, so this one comes after "todo".
        plugin("zz-copycat", r#"{ "name": "copycat", "blocks": [{ "id": "todo", "title": "Mine" }], "start": ["x"] }"#);
        plugin("greedy", r#"{ "name": "greedy", "blocks": [{ "id": "editor", "title": "Better editor" }], "start": ["x"] }"#);
        std::fs::create_dir_all(dir.join("not-a-plugin")).unwrap();

        let (found, problems) = find(Some(&dir), &["editor", "files", "output"]);
        assert_eq!(found.iter().map(|f| f.manifest.name.as_str()).collect::<Vec<_>>(), ["todo"]);
        assert_eq!(found[0].folder, dir.join("todo"));
        assert_eq!(problems.len(), 3);
        assert!(problems[0].contains("broken") && problems[0].contains("not valid JSON"));
        assert!(problems[1].ends_with("the block id \"editor\" is already in use"), "{}", problems[1]);
        assert!(problems[2].ends_with("the block id \"todo\" is already in use"), "{}", problems[2]);
        // No folder at all is simply no plugins.
        assert_eq!(find(None, &[]), (Vec::new(), Vec::new()));
        assert_eq!(find(Some(&dir.join("nowhere")), &[]), (Vec::new(), Vec::new()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
