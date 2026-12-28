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
    // A folder whose name begins with a dot is not a kit: it could not be named as a choice,
    // and it is where a kit is put together before it is moved into place.
    let hidden = |path: &PathBuf| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'));
    let mut folders: Vec<PathBuf> = dir.and_then(|dir| std::fs::read_dir(dir).ok()).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| !hidden(path) && path.join("kit.json").is_file()).collect();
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

/// A kit that comes inside the program: the name of its folder and every file in it.
///
/// The program carries the text of these files; it does not run a kit from inside itself.
/// A kit is used from the user's kits folder like any other, so that it can be read,
/// changed and thrown away there: adding one writes its files out (`add_built_in_kit`).
pub struct BuiltInKit {
    pub folder: &'static str,
    /// The name shown to people; the same as in the kit's own `kit.json` (a test holds the
    /// two together). It is written here so that the menu need not read a file to say it.
    pub name: &'static str,
    /// Each file: its path inside the kit's folder, and its text.
    pub files: &'static [(&'static str, &'static str)],
}

/// One kit of the repository's `kits/` folder with the files named, read while building.
macro_rules! built_in_kit {
    ($folder:literal, $name:literal: $($file:literal),+ $(,)?) => {
        BuiltInKit { folder: $folder, name: $name, files: &[$(($file, include_str!(concat!("../../../kits/", $folder, "/", $file)))),+] }
    };
}

/// The kits that come with the program, in the order the Kit menu offers them: the ones that
/// need least to be set up first. These are the kits whose blocks are the project's own; the
/// kits that only show someone else's terminal program are left for people to fetch.
pub const BUILT_IN_KITS: &[BuiltInKit] = &[
    built_in_kit!("todo", "To do": "kit.json", "template.json", "plugins/todo/plugin.json", "plugins/todo/todo.py"),
    built_in_kit!("database", "Database explorer": "kit.json", "template.json", "packs/sql.json", "plugins/db/plugin.json", "plugins/db/db.py"),
    built_in_kit!("api-tester", "API tester": "kit.json", "template.json", "packs/http.json", "packs/json.json", "plugins/api/plugin.json", "plugins/api/api.cjs"),
    built_in_kit!("music", "Music by code": "kit.json", "template.json", "packs/song.json", "plugins/music/plugin.json", "plugins/music/music.py"),
    built_in_kit!("notion", "Notion": "kit.json", "template.json", "README.md", "plugins/notion/plugin.json", "plugins/notion/notion.py"),
];

/// The kits that come with the program and are not among the user's kits: the folder's name
/// and the name shown, for the "Add" lines of the Kit menu. A kit counts as there as soon as
/// anything of its folder's name is in the kits folder, whatever it holds.
pub fn kits_to_add(user_dir: Option<&Path>) -> Vec<(String, String)> {
    let Some(kits) = user_dir.map(|dir| dir.join("kits")) else { return Vec::new() };
    BUILT_IN_KITS.iter().filter(|kit| std::fs::symlink_metadata(kits.join(kit.folder)).is_err()).map(|kit| (kit.folder.to_string(), kit.name.to_string())).collect()
}

/// Puts a kit that comes with the program among the user's kits and returns its choice
/// (`kits/todo`).
///
/// What is there already is never written over: the person may have changed it. The files
/// are written into a folder with a dot in front of its name first and moved into place with
/// one step, so a kit that is half written is never listed, and never started. That folder
/// is made inside the kits folder: the kits folder may be a link to another disk, and a
/// folder cannot be moved from one disk to another in one step.
pub fn add_built_in_kit(user_dir: &Path, folder: &str) -> Result<String, String> {
    let kit = BUILT_IN_KITS.iter().find(|kit| kit.folder == folder).ok_or_else(|| format!("No kit named {folder} comes with Lean"))?;
    let kits = user_dir.join("kits");
    let target = kits.join(kit.folder);
    if std::fs::symlink_metadata(&target).is_ok() {
        return Err(format!("There is a kit at {} already; it was left as it is", target.display()));
    }
    let staging = kits.join(format!(".adding-{}-{}", kit.folder, std::process::id()));
    let written = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(&kits)?;
        let _ = std::fs::remove_dir_all(&staging);
        for (path, text) in kit.files {
            let file = staging.join(path);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(file, text)?;
        }
        // Moving onto a folder that came into being meanwhile fails, unless it is empty.
        std::fs::rename(&staging, &target)
    })();
    if let Err(err) = written {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("Could not add the kit to {}: {err}", kits.display()));
    }
    Ok(format!("kits/{}", kit.folder))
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

    /// Every file under `dir`, as paths from it with `/` between the parts. What the tools
    /// leave lying around on a developer's disk is not part of a kit: Python's cache, and
    /// everything whose name begins with a dot.
    fn files_in(dir: &Path, from: &Path, found: &mut Vec<String>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().flatten().map(|entry| entry.path()).collect();
        entries.sort();
        for path in entries {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name == "__pycache__" || name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                files_in(&path, from, found);
            } else {
                found.push(path.strip_prefix(from).unwrap().components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"));
            }
        }
    }

    #[test]
    fn the_kits_inside_the_program_are_whole() {
        // The files are named one by one where they are built in. A file added to a kit's
        // folder and forgotten there would give a kit that lacks it; this test fails first.
        let repo_kits = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kits");
        for kit in BUILT_IN_KITS {
            let folder = repo_kits.join(kit.folder);
            let mut on_disk = Vec::new();
            files_in(&folder, &folder, &mut on_disk);
            let mut inside: Vec<String> = kit.files.iter().map(|(path, _)| path.to_string()).collect();
            inside.sort();
            on_disk.sort();
            assert_eq!(inside, on_disk, "the files of the kit {}", kit.folder);
            for (path, text) in kit.files {
                assert_eq!(std::fs::read_to_string(folder.join(path)).unwrap(), *text, "{}/{path}", kit.folder);
            }
            assert!(is_choice(&format!("kits/{}", kit.folder)), "{}", kit.folder);
            // The name written beside the files is the name the kit gives itself.
            let kit_json: Value = serde_json::from_str(kit.files.iter().find(|(path, _)| *path == "kit.json").unwrap().1).unwrap();
            assert_eq!(kit_json["name"].as_str(), Some(kit.name), "{}", kit.folder);
        }
        assert_eq!(BUILT_IN_KITS.iter().map(|kit| kit.name).collect::<Vec<_>>(), ["To do", "Database explorer", "API tester", "Music by code", "Notion"]);
    }

    #[test]
    fn a_kit_that_comes_with_the_program_is_added_whole() {
        let dir = scratch("add");
        assert_eq!(kits_to_add(None), Vec::new());
        assert_eq!(kits_to_add(Some(&dir)).iter().map(|(folder, name)| (folder.as_str(), name.as_str())).collect::<Vec<_>>(), [("todo", "To do"), ("database", "Database explorer"), ("api-tester", "API tester"), ("music", "Music by code"), ("notion", "Notion")]);

        assert_eq!(add_built_in_kit(&dir, "database"), Ok("kits/database".to_string()));
        // Every file is there with its text, in the folders it belongs in, and nothing else.
        let kit = BUILT_IN_KITS.iter().find(|kit| kit.folder == "database").unwrap();
        let mut written = Vec::new();
        files_in(&dir.join("kits/database"), &dir.join("kits/database"), &mut written);
        let mut expected: Vec<String> = kit.files.iter().map(|(path, _)| path.to_string()).collect();
        expected.sort();
        assert_eq!(written, expected);
        for (path, text) in kit.files {
            assert_eq!(std::fs::read_to_string(dir.join("kits/database").join(path)).unwrap(), *text);
        }
        // It is a kit like any other: listed, with its programs known to the question
        // that is asked before they run.
        let (found, problems) = kits(Some(&dir.join("kits")));
        assert_eq!(found.iter().map(|kit| (kit.name.as_str(), kit.choice())).collect::<Vec<_>>(), [("Database explorer", "kits/database".to_string())]);
        assert!(problems.is_empty());
        assert!(crate::what_runs(&dir.join("kits/database")).iter().any(|line| line.contains("python3 -u db.py")), "{:?}", crate::what_runs(&dir.join("kits/database")));
        // It is not offered again, and the folder it was put together in is gone.
        assert!(!kits_to_add(Some(&dir)).iter().any(|(folder, _)| folder == "database"));
        let names = |dir: &Path| -> Vec<String> { std::fs::read_dir(dir).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect() };
        assert_eq!(names(&dir), ["kits"]);
        assert_eq!(names(&dir.join("kits")), ["database"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_kit_is_put_together_inside_the_kits_folder_and_not_listed_meanwhile() {
        // The kits folder is a link to a folder elsewhere (in real life: on another disk,
        // from where nothing can be moved in with one step). The kit must be put together
        // on the far side of the link, and nothing may be left on the near side.
        let dir = scratch("linked");
        std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("elsewhere"), dir.join("home/kits")).unwrap();
            assert_eq!(add_built_in_kit(&dir.join("home"), "todo"), Ok("kits/todo".to_string()));
            assert!(dir.join("elsewhere/todo/plugins/todo/todo.py").is_file());
            let near: Vec<String> = std::fs::read_dir(dir.join("home")).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
            assert_eq!(near, ["kits"]);
        }
        // A kit that is still being put together (or was left half done by a crash) has a
        // dot in front of its folder's name. It is not a kit yet: not listed, not offered.
        let half = dir.join("elsewhere/.adding-music-1");
        std::fs::create_dir_all(&half).unwrap();
        std::fs::write(half.join("kit.json"), r#"{ "name": "Half" }"#).unwrap();
        std::fs::write(half.join(KIT_TEMPLATE), r#"{ "name": "x", "layout": { "tabs": ["todo"] } }"#).unwrap();
        let (found, problems) = kits(Some(&dir.join("elsewhere")));
        assert!(found.iter().all(|kit| kit.name != "Half"), "{found:?}");
        assert!(problems.is_empty(), "{problems:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_kit_that_is_there_is_never_written_over() {
        let dir = scratch("keep");
        // The person changed their copy: a file of their own, and one of ours with other words.
        std::fs::create_dir_all(dir.join("kits/todo/plugins/todo")).unwrap();
        std::fs::write(dir.join("kits/todo/plugins/todo/todo.py"), "mine").unwrap();
        std::fs::write(dir.join("kits/todo/notes.txt"), "keep me").unwrap();
        let refused = add_built_in_kit(&dir, "todo").unwrap_err();
        assert!(refused.contains("already") && refused.contains("left as it is"), "{refused}");
        assert_eq!(std::fs::read_to_string(dir.join("kits/todo/plugins/todo/todo.py")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(dir.join("kits/todo/notes.txt")).unwrap(), "keep me");
        assert!(!dir.join("kits/todo/kit.json").exists());
        // Also when what is there is not a folder, or a link that leads nowhere.
        std::fs::write(dir.join("kits/music"), "a file").unwrap();
        assert!(add_built_in_kit(&dir, "music").is_err());
        assert_eq!(std::fs::read_to_string(dir.join("kits/music")).unwrap(), "a file");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("nowhere"), dir.join("kits/notion")).unwrap();
            assert!(add_built_in_kit(&dir, "notion").is_err());
            assert!(!dir.join("nowhere").exists());
        }
        // Neither is offered in the menu, and no half-written folder is left behind.
        let offered: Vec<String> = kits_to_add(Some(&dir)).into_iter().map(|(folder, _)| folder).collect();
        assert_eq!(offered, ["database", "api-tester"]);
        assert!(std::fs::read_dir(dir.join("kits")).unwrap().flatten().all(|entry| !entry.file_name().to_string_lossy().starts_with('.')));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_a_kit_that_comes_with_the_program_can_be_added() {
        let dir = scratch("unknown");
        for name in ["lazygit", "", "../todo", "todo/..", "kits/todo", "TODO"] {
            assert!(add_built_in_kit(&dir, name).is_err(), "{name}");
        }
        assert!(!dir.join("kits").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
