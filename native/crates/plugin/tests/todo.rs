//! The sample to-do plugin, run for real: the messages the shell would send go into the
//! program, and every line it writes back must be a message the shell understands.

use plugin::{FromPlugin, Id, Manifest, Shape, ToPlugin};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Runs the plugin as its `plugin.json` says, sends it the messages, and returns what it said.
fn talk(project: &std::path::Path, messages: &[ToPlugin]) -> Vec<FromPlugin> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins/todo");
    let manifest = Manifest::parse(&std::fs::read_to_string(folder.join("plugin.json")).unwrap()).unwrap();
    assert_eq!(manifest.blocks[0].id, "todo");
    let mut child = Command::new(&manifest.start[0]).args(&manifest.start[1..]).current_dir(&folder).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("python3 is needed for this test");
    let mut input = child.stdin.take().unwrap();
    let start = ToPlugin::Start { block: "todo".into(), project: Some(project.to_string_lossy().into_owned()) };
    for message in std::iter::once(&start).chain(messages) {
        writeln!(input, "{}", message.to_line()).unwrap();
    }
    // Closing the input is how the plugin learns that it is over.
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().lines().map(|line| FromPlugin::parse(line).unwrap_or_else(|why| panic!("the plugin wrote {line:?}, which is no message: {why}"))).collect()
}

/// The checkboxes in what the plugin last asked to show: (label, done).
fn checkboxes(said: &[FromPlugin]) -> Vec<(String, bool)> {
    fn collect(shapes: &[Shape], found: &mut Vec<(String, bool)>) {
        for shape in shapes {
            match shape {
                Shape::Checkbox { label, done, .. } => found.push((label.clone(), *done)),
                Shape::List { items } | Shape::Group { items, .. } => collect(items, found),
                _ => {}
            }
        }
    }
    let last = said.iter().rev().find_map(|message| if let FromPlugin::Show { shapes, .. } = message { Some(shapes) } else { None }).expect("the plugin never said what to show");
    let mut found = Vec::new();
    collect(last, &mut found);
    found
}

fn project(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lean-todo-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn tasks_are_added_ticked_cleared_and_kept_in_a_file() {
    let dir = project("tasks");
    let said = talk(
        &dir,
        &[
            // Enter in the input, then the Add button with what the input holds.
            ToPlugin::Input { id: Id::text("new"), text: "Buy milk".into() },
            ToPlugin::Click { id: Id::text("add"), row: None, inputs: vec![(Id::text("new"), "Call Ravi".into())] },
            ToPlugin::Check { id: Id::number(0), done: true },
            // Something this plugin has no use for must not upset it.
            ToPlugin::Save { file: "/somewhere/calc.py".into() },
        ],
    );
    assert_eq!(checkboxes(&said), [("Buy milk".to_string(), true), ("Call Ravi".to_string(), false)]);
    assert_eq!(said.last(), Some(&FromPlugin::Status("1 task left".into())));
    assert_eq!(std::fs::read_to_string(dir.join("todo.txt")).unwrap(), "[x] Buy milk\n[ ] Call Ravi\n");

    // A second run finds the tasks again, and clearing takes the finished one away.
    let said = talk(&dir, &[ToPlugin::Click { id: Id::text("clear"), row: None, inputs: vec![] }]);
    assert_eq!(checkboxes(&said), [("Call Ravi".to_string(), false)]);
    assert_eq!(std::fs::read_to_string(dir.join("todo.txt")).unwrap(), "[ ] Call Ravi\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_empty_list_says_so() {
    let dir = project("empty");
    let said = talk(&dir, &[]);
    assert!(checkboxes(&said).is_empty());
    let FromPlugin::Show { shapes, .. } = &said[0] else { panic!("the first message must say what to show") };
    assert!(shapes.contains(&Shape::Text { text: "Nothing to do. Type a task above and press Enter.".into(), quiet: true }));
    assert_eq!(said.last(), Some(&FromPlugin::Status(String::new())));
    std::fs::remove_dir_all(&dir).unwrap();
}
