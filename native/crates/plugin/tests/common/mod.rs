//! A conversation with a real plugin, for the tests that run one: the messages the shell would
//! send go into the program, and every line it writes back must be a message the shell
//! understands.
#![allow(dead_code)]

use plugin::{FromPlugin, Id, Manifest, Shape, ToPlugin};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// A plugin that is running, as its `plugin.json` says, with all of its blocks on screen.
pub struct Session {
    child: Child,
    input: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
    pub said: Vec<FromPlugin>,
}

impl Session {
    /// Starts the plugin in `folder` and tells it that each of its blocks is on screen.
    pub fn start(folder: &Path, project: &Path, data: &Path) -> Session {
        Session::start_with(folder, Some(project), Some(data))
    }

    /// The same, for a window that is about no folder, or a plugin that could be given no
    /// folder of its own.
    pub fn start_with(folder: &Path, project: Option<&Path>, data: Option<&Path>) -> Session {
        let manifest = Manifest::parse(&std::fs::read_to_string(folder.join("plugin.json")).unwrap()).unwrap();
        // A plugin that would make itself heard or seen outside the conversation (play a sound)
        // is told that this is a test.
        let mut child = Command::new(&manifest.start[0]).args(&manifest.start[1..]).current_dir(folder).env("LEAN_PLUGIN_TEST", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let output = child.stdout.take().unwrap();
        let (found, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if found.send(line).is_err() {
                    break;
                }
            }
        });
        let mut session = Session { input: child.stdin.take(), child, lines, said: Vec::new() };
        for block in &manifest.blocks {
            session.tell(&ToPlugin::Start { block: block.id.clone(), project: project.map(|project| project.to_string_lossy().into_owned()), data: data.map(|data| data.to_string_lossy().into_owned()) });
        }
        session
    }

    pub fn tell(&mut self, message: &ToPlugin) {
        writeln!(self.input.as_mut().unwrap(), "{}", message.to_line()).unwrap();
    }

    pub fn click(&mut self, id: &str) {
        self.tell(&ToPlugin::Click { id: Id::text(id), row: None, at: None, inputs: vec![] });
    }

    pub fn save(&mut self, file: &Path) {
        self.tell(&ToPlugin::Save { file: file.to_string_lossy().into_owned() });
    }

    fn hear(&mut self, line: &str) {
        self.said.push(FromPlugin::parse(line).unwrap_or_else(|why| panic!("the plugin wrote {line:?}, which is no message: {why}")));
    }

    /// Listens until what the plugin has said so far is `enough`.
    pub fn until(&mut self, what: &str, enough: impl Fn(&[FromPlugin]) -> bool) {
        while !enough(&self.said) {
            let line = self.lines.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("waited in vain for {what}; the blocks show {:?}", self.said.iter().rev().take(3).collect::<Vec<_>>()));
            self.hear(&line);
        }
    }

    /// Listens until a block shows a line with `text` in it.
    pub fn until_shown(&mut self, block: &str, text: &str) {
        self.until(&format!("{text:?} in the {block} block"), |said| is_shown(said, block) && shown(said, block).iter().any(|line| line.contains(text)));
    }

    /// Closes the conversation, which is how the plugin learns that it is over, and returns
    /// everything it said.
    pub fn finish(mut self) -> Vec<FromPlugin> {
        drop(self.input.take());
        assert!(self.child.wait().unwrap().success());
        while let Ok(line) = self.lines.recv_timeout(Duration::from_secs(5)) {
            self.hear(&line);
        }
        self.said
    }
}

fn is_shown(said: &[FromPlugin], block: &str) -> bool {
    said.iter().any(|message| match message {
        FromPlugin::Show { block: Some(named), .. } => named == block,
        FromPlugin::Show { block: None, .. } => true,
        _ => false,
    })
}

/// What one block was last asked to show, line by line: texts and items as they are, a button
/// in square brackets, a table as its heading and rows with " | " between the cells, a
/// drawing as the number of its marks. A plugin with one block need not name it: `block` is
/// then that block's name all the same.
pub fn shown(said: &[FromPlugin], block: &str) -> Vec<String> {
    fn collect(shapes: &[Shape], found: &mut Vec<String>) {
        for shape in shapes {
            match shape {
                Shape::Text { text, .. } | Shape::Item { text, .. } => found.push(text.clone()),
                Shape::Button { label, .. } => found.push(format!("[{label}]")),
                Shape::List { items } | Shape::Group { items, .. } => collect(items, found),
                Shape::Draw { drawing, .. } => found.push(format!("a drawing of {} marks", drawing.marks.len())),
                Shape::Table { columns, rows, .. } => {
                    found.push(columns.join(" | "));
                    found.extend(rows.iter().map(|row| row.join(" | ")));
                }
                _ => {}
            }
        }
    }
    let last = said.iter().rev().find_map(|message| match message {
        FromPlugin::Show { block: Some(named), shapes } if named == block => Some(shapes),
        FromPlugin::Show { block: None, shapes } => Some(shapes),
        _ => None,
    });
    let mut found = Vec::new();
    collect(last.unwrap_or_else(|| panic!("the plugin never said what the {block} block shows")), &mut found);
    found
}

/// The files the plugin asked to have opened, with the line.
pub fn opened(said: &[FromPlugin]) -> Vec<(String, Option<usize>)> {
    said.iter().filter_map(|message| if let FromPlugin::Open { file, line } = message { Some((file.clone(), *line)) } else { None }).collect()
}

/// The last line the plugin put in the status bar.
pub fn status(said: &[FromPlugin]) -> String {
    said.iter().rev().find_map(|message| if let FromPlugin::Status(text) = message { Some(text.clone()) } else { None }).unwrap_or_default()
}

/// A fresh, empty folder for one test, named by its real place.
pub fn folder(kit: &str, test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lean-{kit}-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// Whether a program is there to be run. Says so when it is not: its tests then pass unrun.
pub fn has(program: &str) -> bool {
    let found = Command::new(program).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success());
    if !found {
        eprintln!("{program} was not found: the plugin that needs it is not tested here");
    }
    found
}
