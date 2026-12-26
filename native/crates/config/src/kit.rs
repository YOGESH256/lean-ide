//! Kits: what a person installs to make the window another app.
//!
//! A kit is a folder in `~/.lean/kits`:
//!
//! ```text
//! todo/
//!   kit.json         { "name": "To do", "about": "A list of things to do" }
//!   template.json    which blocks the window shows, where, and how it looks
//!   packs/           languages it brings (optional)
//!   plugins/         blocks it brings, one plugin folder each (optional)
//! ```
//!
//! The window shows one thing at a time: the code editor with one of the user's own templates,
//! or a kit. Both are a "choice", named by a short text: a template by its file name
//! (`night.json`), a kit by `kits/` and its folder (`kits/todo`).

use crate::template::{Choice, choices};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The template file inside a kit's folder.
pub const KIT_TEMPLATE: &str = "template.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kit {
    /// Where the kit lives.
    pub folder: PathBuf,
    /// Shown to people: "To do".
    pub name: String,
    /// One line that says what it is for; may be empty.
    pub about: String,
}

impl Kit {
    /// The choice that stands for this kit: `kits/<folder name>`.
    pub fn choice(&self) -> String {
        format!("kits/{}", self.folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default())
    }
}

/// The kit's folder name, when the choice names a kit; None when it names a template.
pub fn kit_of(choice: &str) -> Option<&str> {
    choice.strip_prefix("kits/").filter(|folder| is_plain_name(folder))
}

/// A folder or file name without anything that leads elsewhere.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && Path::new(name).file_name().and_then(|n| n.to_str()) == Some(name)
}

/// Whether a text can name a choice at all: a template's file name or a kit.
pub fn is_choice(choice: &str) -> bool {
    kit_of(choice).is_some() || (is_plain_name(choice) && choice.ends_with(".json") && choice.len() > ".json".len())
}

/// Where the template of a choice is: the folder, and the file's name in it.
pub fn template_place(user_dir: &Path, choice: &str) -> (PathBuf, String) {
    match kit_of(choice) {
        Some(folder) => (user_dir.join("kits").join(folder), KIT_TEMPLATE.to_string()),
        None => (user_dir.join("templates"), choice.to_string()),
    }
}

/// The folder of the kit a choice names; None for a template.
pub fn kit_folder(user_dir: &Path, choice: &str) -> Option<PathBuf> {
    kit_of(choice).map(|folder| user_dir.join("kits").join(folder))
}

/// The kits in `dir`: every folder in it that has a `kit.json` and a `template.json`, by name.
/// A kit that cannot be used is left out; the second value says why, one line each.
pub fn kits(dir: Option<&Path>) -> (Vec<Kit>, Vec<String>) {
    let mut folders: Vec<PathBuf> = dir.and_then(|dir| std::fs::read_dir(dir).ok()).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.join("kit.json").is_file()).collect();
    folders.sort();
    let (mut found, mut problems) = (Vec::new(), Vec::new());
    for folder in folders {
        let file = folder.join("kit.json");
        let read = std::fs::read_to_string(&file).map_err(|err| err.to_string()).and_then(|json| serde_json::from_str::<Value>(&json).map_err(|err| format!("not valid JSON: {err}")));
        let name = read.as_ref().ok().and_then(|value| value.get("name")).and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty());
        match (&read, name) {
            (Err(why), _) => problems.push(format!("kit {}: {why}", file.display())),
            (Ok(_), None) => problems.push(format!("kit {}: \"name\" is missing", file.display())),
            (Ok(_), Some(_)) if !folder.join(KIT_TEMPLATE).is_file() => problems.push(format!("kit {}: it has no {KIT_TEMPLATE}, so there is nothing to show", folder.display())),
            (Ok(value), Some(name)) => {
                let about = value.get("about").and_then(Value::as_str).unwrap_or_default().trim().to_string();
                found.push(Kit { name: name.to_string(), about, folder });
            }
        }
    }
    found.sort_by_key(|kit: &Kit| (kit.name.to_lowercase(), kit.folder.clone()));
    (found, problems)
}

/// Everything the window can be: the user's templates for the code editor (the default one
/// first), then the installed kits. The second value names kits that cannot be used.
pub fn all_choices(user_dir: Option<&Path>) -> (Vec<Choice>, Vec<String>) {
    let mut all = choices(user_dir.map(|dir| dir.join("templates")).as_deref());
    let (kits, problems) = kits(user_dir.map(|dir| dir.join("kits")).as_deref());
    all.extend(kits.iter().map(|kit| Choice { file: kit.choice(), name: kit.name.clone() }));
    (all, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lean-kit-test-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn kit(dir: &Path, folder: &str, kit_json: &str, with_template: bool) {
        std::fs::create_dir_all(dir.join("kits").join(folder)).unwrap();
        std::fs::write(dir.join("kits").join(folder).join("kit.json"), kit_json).unwrap();
        if with_template {
            std::fs::write(dir.join("kits").join(folder).join(KIT_TEMPLATE), r#"{ "name": "x", "layout": { "tabs": ["todo"] } }"#).unwrap();
        }
    }

    #[test]
    fn a_choice_names_a_template_or_a_kit() {
        assert_eq!(kit_of("kits/todo"), Some("todo"));
        assert_eq!(kit_of("night.json"), None);
        assert!(is_choice("default.json") && is_choice("kits/todo"));
        // Nothing that leads out of the folders it belongs in.
        for bad in ["kits/", "kits/../x", "kits/a/b", "../night.json", "a/b.json", "night", ".json", "kits/.hidden", ""] {
            assert!(!is_choice(bad), "{bad}");
        }
        let home = Path::new("/home/me/.lean");
        assert_eq!(template_place(home, "night.json"), (home.join("templates"), "night.json".to_string()));
        assert_eq!(template_place(home, "kits/todo"), (home.join("kits/todo"), "template.json".to_string()));
        assert_eq!(kit_folder(home, "kits/todo"), Some(home.join("kits/todo")));
        assert_eq!(kit_folder(home, "night.json"), None);
    }

    #[test]
    fn kits_are_found_by_their_folders() {
        let dir = scratch("found");
        kit(&dir, "todo", r#"{ "name": "To do", "about": " A list of things to do " }"#, true);
        kit(&dir, "db", r#"{ "name": "Database" }"#, true);
        kit(&dir, "nameless", r#"{ "about": "?" }"#, true);
        kit(&dir, "broken", "{ not json", true);
        kit(&dir, "empty", r#"{ "name": "Empty" }"#, false);
        std::fs::create_dir_all(dir.join("kits/not-a-kit")).unwrap();

        let (found, problems) = kits(Some(&dir.join("kits")));
        assert_eq!(found.iter().map(|kit| (kit.name.as_str(), kit.about.as_str(), kit.choice())).collect::<Vec<_>>(), [("Database", "", "kits/db".to_string()), ("To do", "A list of things to do", "kits/todo".to_string())]);
        assert_eq!(problems.len(), 3);
        assert!(problems.iter().any(|p| p.contains("broken") && p.contains("not valid JSON")));
        assert!(problems.iter().any(|p| p.contains("nameless") && p.ends_with("\"name\" is missing")));
        assert!(problems.iter().any(|p| p.contains("empty") && p.contains("it has no template.json")));
        assert_eq!(kits(None), (Vec::new(), Vec::new()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_choices_are_the_templates_and_then_the_kits() {
        let dir = scratch("choices");
        std::fs::create_dir_all(dir.join("templates")).unwrap();
        std::fs::write(dir.join("templates/night.json"), r#"{ "name": "Night" }"#).unwrap();
        kit(&dir, "todo", r#"{ "name": "To do" }"#, true);
        let (all, problems) = all_choices(Some(&dir));
        assert!(problems.is_empty());
        // The looks that come inside the program are listed among the templates; this test is
        // about what the person put there, so they are left out of what it compares.
        let own = |all: &[Choice]| -> Vec<(String, String)> {
            all.iter().filter(|c| c.file == "default.json" || crate::template::built_in_template(&c.file).is_none()).map(|c| (c.file.clone(), c.name.clone())).collect()
        };
        let expect = |file: &str, name: &str| (file.to_string(), name.to_string());
        assert_eq!(own(&all), [expect("default.json", "Code editor"), expect("night.json", "Night"), expect("kits/todo", "To do")]);
        // Every kit comes after every template.
        let first_kit = all.iter().position(|c| kit_of(&c.file).is_some()).unwrap();
        assert!(all[first_kit..].iter().all(|c| kit_of(&c.file).is_some()));
        // With nothing installed there is still the code editor, first.
        assert_eq!(own(&all_choices(None).0), [expect("default.json", "Code editor")]);
        assert_eq!(all_choices(None).0[0].name, "Code editor");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
