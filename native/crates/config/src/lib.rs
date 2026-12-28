//! Reads the files that shape the editor: packs (languages) here, templates in `template.rs`.
//! No screen code here.
//!
//! A pack is one JSON file that teaches the editor a language: which files it covers, how to
//! colour it, how to indent it, which program reports its errors, and its own commands.
//! Packs built into the program live in `native/packs/`; a file of the same name in
//! `~/.lean/packs/` replaces the built-in one.

mod colour;
mod consent;
mod kit;
mod shuffle;
mod template;
mod wiring;

pub use colour::{Hsl, Rgb, colour_code, contrast, least_contrast, typed_colour};
pub use consent::{allow, as_list, is_allowed, mark, mark_of_text, programs_lines, programs_mark, what_runs};
pub use kit::{BUILT_IN_KITS, BuiltInKit, KIT_TEMPLATE, Kit, add_built_in_kit, all_choices, is_choice, kit_folder, kit_of, kits, kits_to_add, template_place};
pub use wiring::{EVENTS, SHELL_COMMANDS};
pub use shuffle::shuffle;
pub use template::{Limits, LookChange, Setting, limits, part_at};
pub use template::{
    remember_project, remembered_project,
    Appearance, BUILT_IN_TEMPLATES, BlockLook, BuiltInTemplate, COLOR_NAMES, Choice, CursorShape, DEFAULT_FILE, Floating, Headers, Look, Motion, MotionKind, Pattern, PatternKind,
    Pet, PetKind, Program, TabStyle,
    Template, bring_files, built_in_template, choices, is_film, picture_limit, picture_path, remember, remembered,
};

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use syntax::Rules;

/// One language, as described by its pack file.
#[derive(Clone, Debug, PartialEq)]
pub struct Pack {
    /// Shown to people: "Python".
    pub name: String,
    /// What the language server calls the language: "python".
    pub id: String,
    /// File name endings this pack covers: ".py".
    pub files: Vec<String>,
    /// How to colour it.
    pub rules: Rules,
    /// Spaces for one level of indentation.
    pub indent: usize,
    /// A line ending in one of these makes the next line one level deeper: ":" or "{".
    pub indent_after: Vec<String>,
    /// The program that reports errors, with its arguments. None when the pack names none.
    pub server: Option<Vec<String>>,
    /// The language's own commands by name: "run" -> "python3 {file}".
    pub commands: BTreeMap<String, String>,
    /// The command that gets the server onto a computer that does not have it, as a person
    /// would type it: "npm install -g pyright". The app offers to run it; it never runs by
    /// itself.
    pub server_install: Option<String>,
}

impl Pack {
    /// Reads a pack from the text of its file. The error says which field is wrong and how.
    pub fn parse(json: &str) -> Result<Pack, String> {
        let value: Value = serde_json::from_str(json).map_err(|e| format!("not valid JSON: {e}"))?;
        let Some(fields) = value.as_object() else {
            return Err("a pack must be a JSON object: { ... }".into());
        };

        // Catch misspelled field names instead of silently ignoring them.
        const KNOWN: &[&str] = &[
            "name", "id", "files", "comment", "block_comment", "strings", "multiline_strings", "string_prefixes",
            "decorator", "defines", "keywords", "builtins", "indent", "indent_after", "server", "commands", "server_install",
        ];
        if let Some(unknown) = fields.keys().find(|k| !KNOWN.contains(&k.as_str())) {
            return Err(format!("unknown field \"{unknown}\""));
        }

        let name = text(&value, "name")?.ok_or("\"name\" is missing")?;
        if name.trim().is_empty() {
            return Err("\"name\" is empty".into());
        }
        let files = list(&value, "files")?;
        if files.is_empty() {
            return Err("\"files\" must list at least one file ending, like [\".py\"]".into());
        }
        if let Some(bad) = files.iter().find(|f| f.is_empty()) {
            return Err(format!("\"files\" has an empty entry ({bad:?})"));
        }

        let block_comment = match list(&value, "block_comment")?.as_slice() {
            [] => None,
            [open, close] if !open.is_empty() && !close.is_empty() => Some((open.clone(), close.clone())),
            _ => return Err("\"block_comment\" must be two marks: [\"/*\", \"*/\"]".into()),
        };

        let indent = match value.get("indent") {
            None => 4,
            Some(n) => match n.as_u64() {
                Some(n) if (1..=16).contains(&n) => n as usize,
                _ => return Err("\"indent\" must be a number from 1 to 16".into()),
            },
        };

        let server = match text(&value, "server")? {
            None => None,
            Some(line) => {
                let words: Vec<String> = line.split_whitespace().map(String::from).collect();
                if words.is_empty() {
                    return Err("\"server\" is empty".into());
                }
                Some(words)
            }
        };

        let server_install = text(&value, "server_install")?.map(|line| line.trim().to_string()).filter(|line| !line.is_empty());

        let mut commands = BTreeMap::new();
        match value.get("commands") {
            None => {}
            Some(Value::Object(map)) => {
                for (key, command) in map {
                    let Some(command) = command.as_str() else {
                        return Err(format!("command \"{key}\" must be text"));
                    };
                    commands.insert(key.clone(), command.to_string());
                }
            }
            Some(_) => return Err("\"commands\" must be an object: { \"run\": \"...\" }".into()),
        }

        let rules = Rules {
            keywords: list(&value, "keywords")?.into_iter().collect(),
            builtins: list(&value, "builtins")?.into_iter().collect(),
            defines: list(&value, "defines")?.into_iter().collect(),
            comment: non_empty(text(&value, "comment")?),
            block_comment,
            strings: marks(&value, "strings")?,
            multiline_strings: marks(&value, "multiline_strings")?,
            string_prefixes: text(&value, "string_prefixes")?.unwrap_or_default(),
            decorator: non_empty(text(&value, "decorator")?),
        };

        Ok(Pack {
            id: text(&value, "id")?.unwrap_or_else(|| name.to_lowercase()),
            name,
            files,
            rules,
            indent,
            indent_after: marks(&value, "indent_after")?,
            server,
            commands,
            server_install,
        })
    }

    /// Whether this pack covers the file at `path` (by the ending of its name, any letter case).
    pub fn covers(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
            return false;
        };
        self.files.iter().any(|ending| name.ends_with(&ending.to_lowercase()))
    }
}

/// A text field, or None when it is absent.
fn text(value: &Value, field: &str) -> Result<Option<String>, String> {
    match value.get(field) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("\"{field}\" must be text in quotes")),
    }
}

/// A list of texts; an absent field is an empty list.
fn list(value: &Value, field: &str) -> Result<Vec<String>, String> {
    match value.get(field) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(String::from).ok_or_else(|| format!("every entry of \"{field}\" must be text in quotes")))
            .collect(),
        Some(_) => Err(format!("\"{field}\" must be a list: [\"...\", \"...\"]")),
    }
}

/// A list of marks (quotes, line endings): like `list`, but an empty mark is a mistake.
fn marks(value: &Value, field: &str) -> Result<Vec<String>, String> {
    let marks = list(value, field)?;
    if marks.iter().any(String::is_empty) {
        return Err(format!("\"{field}\" has an empty entry"));
    }
    Ok(marks)
}

fn non_empty(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.is_empty())
}

/// The packs that come inside the program: file name and contents.
const BUILT_IN: &[(&str, &str)] = &[
    ("python.json", include_str!("../../../packs/python.json")),
    ("javascript.json", include_str!("../../../packs/javascript.json")),
    ("javascript-jsx.json", include_str!("../../../packs/javascript-jsx.json")),
    ("typescript.json", include_str!("../../../packs/typescript.json")),
    ("typescript-tsx.json", include_str!("../../../packs/typescript-tsx.json")),
    ("rust.json", include_str!("../../../packs/rust.json")),
    ("go.json", include_str!("../../../packs/go.json")),
    ("c.json", include_str!("../../../packs/c.json")),
    ("cpp.json", include_str!("../../../packs/cpp.json")),
    ("json.json", include_str!("../../../packs/json.json")),
    ("html.json", include_str!("../../../packs/html.json")),
    ("css.json", include_str!("../../../packs/css.json")),
    ("markdown.json", include_str!("../../../packs/markdown.json")),
    ("shell.json", include_str!("../../../packs/shell.json")),
];

/// All packs the editor knows, built-in ones and the user's.
#[derive(Clone, Debug, Default)]
pub struct Packs {
    packs: Vec<Arc<Pack>>,
}

impl Packs {
    /// Loads the built-in packs, then every `*.json` in `user_dir` (when given and present).
    /// A user pack with the name of a loaded pack replaces it. Returns the packs and one line
    /// per file that could not be used; a bad file never stops the others.
    pub fn load(user_dir: Option<&Path>) -> (Packs, Vec<String>) {
        Self::load_from(&user_dir.map(Path::to_path_buf).into_iter().collect::<Vec<_>>())
    }

    /// Loads the built-in packs, then every `*.json` in each of the folders, in that order.
    /// A pack with the name of one loaded before replaces it: the user's packs come after the
    /// built-in ones, and a kit's packs after the user's.
    pub fn load_from(dirs: &[PathBuf]) -> (Packs, Vec<String>) {
        let mut packs = Packs::default();
        let mut problems = Vec::new();
        for (file, json) in BUILT_IN {
            match Pack::parse(json) {
                Ok(pack) => packs.add(pack),
                Err(why) => problems.push(format!("built-in pack {file}: {why}")),
            }
        }
        for dir in dirs {
            for path in pack_files(dir) {
                let read = std::fs::read_to_string(&path).map_err(|e| e.to_string());
                match read.and_then(|json| Pack::parse(&json)) {
                    Ok(pack) => packs.add(pack),
                    Err(why) => problems.push(format!("pack {}: {why}", path.display())),
                }
            }
        }
        (packs, problems)
    }

    /// Every pack file in the folders with when it was last written and how long it is. Two
    /// readings that are equal mean that no pack was added, changed or taken away in between:
    /// that is how the app notices, while it runs, that the packs have to be read again.
    pub fn files_in(dirs: &[PathBuf]) -> Vec<(PathBuf, Option<std::time::SystemTime>, u64)> {
        let stamped = |path: PathBuf| {
            let written = std::fs::metadata(&path).ok();
            let (when, length) = (written.as_ref().and_then(|w| w.modified().ok()), written.map_or(0, |w| w.len()));
            (path, when, length)
        };
        dirs.iter().flat_map(|dir| pack_files(dir)).map(stamped).collect()
    }

    /// The file in the folders that holds the pack of this name (any letter case), when it
    /// is one of the user's or a kit's and not built in. The later folders win, as in loading.
    pub fn file_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
        let holds = |path: &PathBuf| std::fs::read_to_string(path).ok().and_then(|json| Pack::parse(&json).ok()).is_some_and(|pack| pack.name.eq_ignore_ascii_case(name));
        dirs.iter().flat_map(|dir| pack_files(dir)).filter(holds).next_back()
    }

    /// The file name and the text of the built-in pack of this name (any letter case), for
    /// someone who wants a copy of it to change.
    pub fn built_in(name: &str) -> Option<(&'static str, &'static str)> {
        BUILT_IN.iter().copied().find(|(_, json)| Pack::parse(json).is_ok_and(|pack| pack.name.eq_ignore_ascii_case(name)))
    }

    /// Adds a pack; one with the same name (any letter case) is replaced.
    pub fn add(&mut self, pack: Pack) {
        self.packs.retain(|p| !p.name.eq_ignore_ascii_case(&pack.name));
        self.packs.push(Arc::new(pack));
    }

    /// The pack for the file at `path`. When several cover it, the one added last wins, so a
    /// user pack beats a built-in one. None means: plain text.
    pub fn for_path(&self, path: &Path) -> Option<Arc<Pack>> {
        self.packs.iter().rev().find(|p| p.covers(path)).cloned()
    }

    pub fn all(&self) -> &[Arc<Pack>] {
        &self.packs
    }
}

/// The files in a folder that are packs: every `*.json`, in the order of their names. A folder
/// that is not there has none.
fn pack_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    files
}

/// The user's own folder for packs, templates and plugins: `~/.lean`. Setting the `LEAN_DIR`
/// variable points it somewhere else, which keeps trials away from the real folder.
pub fn user_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LEAN_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    Some(home_dir()?.join(".lean"))
}

/// The user's home folder; None when the system does not say where it is.
pub fn home_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of a line with the kind each was coloured as, for the packs' own tests.
    fn coloured(pack: &Pack, line: &str) -> Vec<(String, syntax::TokenKind)> {
        let (spans, _) = syntax::highlight_line(line, syntax::LineState::Normal, &pack.rules);
        spans.iter().map(|span| (line[span.range.clone()].to_string(), span.kind)).collect()
    }

    #[test]
    fn javascript_and_typescript_come_built_in_each_with_the_name_its_server_knows() {
        let (packs, problems) = Packs::load(None);
        assert_eq!(problems, Vec::<String>::new());
        let named = |file: &str| packs.for_path(Path::new(file)).map(|pack| (pack.name.clone(), pack.id.clone()));
        let pair = |name: &str, id: &str| Some((name.to_string(), id.to_string()));
        assert_eq!(named("/x/app.js"), pair("JavaScript", "javascript"));
        assert_eq!(named("/x/lib.mjs"), pair("JavaScript", "javascript"));
        assert_eq!(named("/x/View.jsx"), pair("JavaScript JSX", "javascriptreact"));
        assert_eq!(named("/x/app.ts"), pair("TypeScript", "typescript"));
        assert_eq!(named("/x/View.tsx"), pair("TypeScript TSX", "typescriptreact"));
        // A declaration file is TypeScript; a file that only ends in "ts" is not.
        assert_eq!(named("/x/types.d.ts"), pair("TypeScript", "typescript"));
        assert_eq!(named("/x/notes.txt"), None);
        // All four are checked by one and the same program, so one is enough for a project.
        let servers: std::collections::HashSet<_> = ["/x/a.js", "/x/a.jsx", "/x/a.ts", "/x/a.tsx"].iter().map(|file| packs.for_path(Path::new(file)).unwrap().server.clone()).collect();
        assert_eq!(servers.len(), 1);
        let ts = packs.for_path(Path::new("/x/app.ts")).unwrap();
        assert_eq!(ts.indent, 2);
        assert_eq!(ts.commands.get("run").map(String::as_str), Some("tsx {file}"));
        assert_eq!(packs.for_path(Path::new("/x/app.js")).unwrap().commands.get("run").map(String::as_str), Some("node {file}"));
        // Node cannot run a file with tags in it; the same tool that runs TypeScript can.
        assert_eq!(packs.for_path(Path::new("/x/View.jsx")).unwrap().commands.get("run").map(String::as_str), Some("tsx {file}"));
    }

    #[test]
    fn typescript_is_coloured_from_its_pack() {
        use syntax::TokenKind::*;
        let (packs, _) = Packs::load(None);
        let ts = packs.for_path(Path::new("/x/app.ts")).unwrap();
        let found = coloured(&ts, "interface User { name: string } // who");
        assert!(found.contains(&("interface".to_string(), Keyword)));
        assert!(found.contains(&("User".to_string(), Definition)));
        assert!(found.contains(&("string".to_string(), Builtin)));
        assert!(found.contains(&("// who".to_string(), Comment)));
        let found = coloured(&ts, "export const greet = (n: number) => console.log(`hi ${n}`, 'x', 42)");
        assert!(found.contains(&("export".to_string(), Keyword)) && found.contains(&("const".to_string(), Keyword)));
        assert!(found.contains(&("`hi ${n}`".to_string(), String)));
        assert!(found.contains(&("'x'".to_string(), String)));
        assert!(found.contains(&("42".to_string(), Number)));
        // A template text can run over several lines; a block comment too.
        let (_, state) = syntax::highlight_line("const text = `first line", syntax::LineState::Normal, &ts.rules);
        assert_ne!(state, syntax::LineState::Normal);
        let (_, state) = syntax::highlight_line("/* a note", syntax::LineState::Normal, &ts.rules);
        assert_eq!(state, syntax::LineState::InBlockComment);
        // JavaScript does not know TypeScript's own words.
        let js = packs.for_path(Path::new("/x/app.js")).unwrap();
        assert!(!coloured(&js, "interface User {}").contains(&("interface".to_string(), Keyword)));
        assert!(coloured(&js, "function greet() {}").contains(&("greet".to_string(), Definition)));
    }

    #[test]
    fn the_built_in_python_pack_loads_and_covers_python_files() {
        let (packs, problems) = Packs::load(None);
        assert_eq!(problems, Vec::<String>::new());
        let python = packs.for_path(Path::new("/x/Hello.PY")).expect("python pack");
        assert_eq!((python.name.as_str(), python.id.as_str(), python.indent), ("Python", "python", 4));
        assert!(python.rules.keywords.contains("def") && python.rules.builtins.contains("print"));
        assert_eq!(python.rules.comment.as_deref(), Some("#"));
        assert_eq!(python.rules.multiline_strings, vec!["\"\"\"", "'''"]);
        assert_eq!(python.server.as_deref(), Some(&["pyright-langserver".to_string(), "--stdio".to_string()][..]));
        assert_eq!(python.commands.get("run").map(String::as_str), Some("python3 -u {file}"));
        assert_eq!(python.indent_after, vec![":"]);
        // Files no pack covers are plain text.
        assert!(packs.for_path(Path::new("/x/README.unknown")).is_none());
        assert!(packs.for_path(Path::new("/x/py")).is_none());
    }

    #[test]
    fn a_small_pack_gets_sensible_defaults() {
        let pack = Pack::parse(r#"{ "name": "Notes", "files": [".txt"] }"#).unwrap();
        assert_eq!((pack.id.as_str(), pack.indent), ("notes", 4));
        assert!(pack.server.is_none() && pack.commands.is_empty() && pack.indent_after.is_empty());
        assert_eq!(pack.rules, Rules::default());
    }

    #[test]
    fn mistakes_are_named() {
        let err = |json: &str| Pack::parse(json).unwrap_err();
        assert!(err("{ nope").starts_with("not valid JSON"));
        assert_eq!(err("[1]"), "a pack must be a JSON object: { ... }");
        assert_eq!(err(r#"{ "files": [".x"] }"#), "\"name\" is missing");
        assert!(err(r#"{ "name": "X" }"#).starts_with("\"files\" must list at least one"));
        assert_eq!(err(r#"{ "name": "X", "files": ".x" }"#), "\"files\" must be a list: [\"...\", \"...\"]");
        assert_eq!(err(r#"{ "name": "X", "files": [".x"], "keywords": ["a", 1] }"#), "every entry of \"keywords\" must be text in quotes");
        assert_eq!(err(r#"{ "name": "X", "files": [".x"], "keyword": ["a"] }"#), "unknown field \"keyword\"");
        assert_eq!(err(r#"{ "name": "X", "files": [".x"], "indent": 0 }"#), "\"indent\" must be a number from 1 to 16");
        assert_eq!(err(r#"{ "name": "X", "files": [".x"], "block_comment": ["/*"] }"#), "\"block_comment\" must be two marks: [\"/*\", \"*/\"]");
        assert_eq!(err(r#"{ "name": "X", "files": [".x"], "strings": [""] }"#), "\"strings\" has an empty entry");
        assert_eq!(err(r#"{ "name": "X", "files": [".x"], "commands": { "run": 1 } }"#), "command \"run\" must be text");
    }

    #[test]
    fn a_pack_says_how_to_get_its_helper_and_can_be_found_as_a_file() {
        // The packs that come with the app say how their helper is got.
        let (packs, problems) = Packs::load_from(&[]);
        assert!(problems.is_empty(), "{problems:?}");
        for pack in packs.all().iter().filter(|pack| pack.server.is_some()) {
            assert!(pack.server_install.is_some(), "{} has no way to get its helper", pack.name);
        }
        // Each file ending belongs to one built-in language only.
        let mut endings: Vec<&String> = packs.all().iter().flat_map(|pack| pack.files.iter()).collect();
        let count = endings.len();
        endings.sort();
        endings.dedup();
        assert_eq!(endings.len(), count, "two built-in packs cover the same file ending");
        for (file, name) in [("main.rs", "Rust"), ("main.go", "Go"), ("a.c", "C"), ("a.hpp", "C++"), ("x.json", "JSON"), ("index.html", "HTML"), ("site.css", "CSS"), ("README.md", "Markdown"), ("run.sh", "Shell")] {
            assert_eq!(packs.for_path(Path::new(file)).map(|pack| pack.name.clone()).as_deref(), Some(name), "{file}");
        }
        let python = Packs::built_in("python").expect("the Python pack is built in");
        assert_eq!(python.0, "python.json");
        assert!(Packs::built_in("Klingon").is_none());

        // A pack of the user's own is found by its name, whatever its file is called.
        let dir = std::env::temp_dir().join(format!("lean-pack-file-in-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("queries.json"), r#"{ "name": "SQL", "files": [".sql"], "server_install": "  " }"#).unwrap();
        assert_eq!(Packs::file_in(&[dir.clone()], "sql"), Some(dir.join("queries.json")));
        assert_eq!(Packs::file_in(&[dir.clone()], "Python"), None);
        // Blank words are no command.
        assert_eq!(Pack::parse(&std::fs::read_to_string(dir.join("queries.json")).unwrap()).unwrap().server_install, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pack_that_is_added_changed_or_taken_away_is_noticed() {
        let dir = std::env::temp_dir().join(format!("lean-pack-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dirs = [dir.clone(), dir.join("not-there")];
        let nothing = Packs::files_in(&dirs);
        assert!(nothing.is_empty());

        // Added.
        std::fs::write(dir.join("sql.json"), r#"{ "name": "SQL", "files": [".sql"] }"#).unwrap();
        // What is no pack is not looked at.
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let one = Packs::files_in(&dirs);
        assert_eq!(one.iter().map(|(path, _, _)| path.clone()).collect::<Vec<_>>(), [dir.join("sql.json")]);
        assert_eq!(Packs::files_in(&dirs), one, "the same again while nothing changes");

        // Changed (a different length is enough, whatever the disk's clock does).
        std::fs::write(dir.join("sql.json"), r#"{ "name": "SQL", "files": [".sql"], "comment": "--" }"#).unwrap();
        let changed = Packs::files_in(&dirs);
        assert_ne!(changed, one);

        // Taken away.
        std::fs::remove_file(dir.join("sql.json")).unwrap();
        assert_eq!(Packs::files_in(&dirs), nothing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_user_pack_replaces_a_built_in_one_and_a_bad_file_stops_nothing() {
        let dir = std::env::temp_dir().join(format!("lean-packs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("python.json"), r#"{ "name": "python", "files": [".py"], "indent": 2 }"#).unwrap();
        std::fs::write(dir.join("js.json"), r#"{ "name": "JavaScript", "files": [".js", ".mjs"], "comment": "//" }"#).unwrap();
        std::fs::write(dir.join("broken.json"), "{ oops").unwrap();
        std::fs::write(dir.join("notes.txt"), "not a pack").unwrap();

        let (packs, problems) = Packs::load(Some(&dir));
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("broken.json") && problems[0].contains("not valid JSON"));
        // Both of the user's packs take the place of a built-in one of the same name: there
        // are no more packs than came built in.
        assert_eq!(packs.all().len(), Packs::load(None).0.all().len());
        assert_eq!(packs.for_path(Path::new("a.py")).unwrap().indent, 2);
        let js = packs.for_path(Path::new("a.mjs")).unwrap();
        assert_eq!((js.name.as_str(), js.server.is_none()), ("JavaScript", true));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
