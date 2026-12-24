//! The sample to-do plugin, run for real: the messages the shell would send go into the
//! program, and every line it writes back must be a message the shell understands.

use plugin::{FromPlugin, Id, Manifest, Shape, ToPlugin};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Runs the plugin as its `plugin.json` says, sends it the messages, and returns what it said.
fn talk(project: &std::path::Path, messages: &[ToPlugin]) -> Vec<FromPlugin> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kits/todo/plugins/todo");
    let manifest = Manifest::parse(&std::fs::read_to_string(folder.join("plugin.json")).unwrap()).unwrap();
    assert_eq!(manifest.blocks[0].id, "todo");
    let mut child = Command::new(&manifest.start[0]).args(&manifest.start[1..]).current_dir(&folder).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("python3 is needed for this test");
    let mut input = child.stdin.take().unwrap();
    let start = ToPlugin::Start { block: "todo".into(), project: Some(project.to_string_lossy().into_owned()), data: None };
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
            ToPlugin::Click { id: Id::text("add"), row: None, at: None, inputs: vec![(Id::text("new"), "Call Ravi".into())] },
            ToPlugin::Check { id: Id::number(0), done: true },
            // Something this plugin has no use for must not upset it.
            ToPlugin::Save { file: "/somewhere/calc.py".into() },
        ],
    );
    assert_eq!(checkboxes(&said), [("Buy milk".to_string(), true), ("Call Ravi".to_string(), false)]);
    assert_eq!(said.last(), Some(&FromPlugin::Status("1 task left".into())));
    assert_eq!(std::fs::read_to_string(dir.join("todo.txt")).unwrap(), "[x] Buy milk\n[ ] Call Ravi\n");

    // A second run finds the tasks again, and clearing takes the finished one away.
    let said = talk(&dir, &[ToPlugin::Click { id: Id::text("clear"), row: None, at: None, inputs: vec![] }]);
    assert_eq!(checkboxes(&said), [("Call Ravi".to_string(), false)]);
    assert_eq!(std::fs::read_to_string(dir.join("todo.txt")).unwrap(), "[ ] Call Ravi\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_list_edited_in_its_file_is_read_again() {
    use std::io::{BufRead, BufReader};
    let dir = project("edited");
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kits/todo/plugins/todo");
    let mut child = Command::new("python3").args(["-u", "todo.py"]).current_dir(&folder).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("python3 is needed for this test");
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    // Reads until the plugin has said its status, which is the last line of every answer.
    let mut answer = move || {
        let mut said = Vec::new();
        loop {
            let message = FromPlugin::parse(&output.next().expect("the plugin stopped talking").unwrap()).unwrap();
            let last = matches!(message, FromPlugin::Status(_));
            said.push(message);
            if last {
                return said;
            }
        }
    };
    let mut tell = |message: ToPlugin| writeln!(input, "{}", message.to_line()).unwrap();

    tell(ToPlugin::Start { block: "todo".into(), project: Some(dir.to_string_lossy().into_owned()), data: None });
    assert!(checkboxes(&answer()).is_empty());
    tell(ToPlugin::Input { id: Id::text("new"), text: "Buy milk".into() });
    assert_eq!(checkboxes(&answer()), [("Buy milk".to_string(), false)]);

    // The person opens todo.txt in the editor, adds a line and saves.
    let file = dir.join("todo.txt");
    std::fs::write(&file, "[ ] Buy milk\n[ ] Book flights\n").unwrap();
    tell(ToPlugin::Save { file: file.to_string_lossy().into_owned() });
    assert_eq!(checkboxes(&answer()), [("Buy milk".to_string(), false), ("Book flights".to_string(), false)]);

    // A tick afterwards must keep the line that was added outside.
    tell(ToPlugin::Check { id: Id::number(0), done: true });
    answer();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "[x] Buy milk\n[ ] Book flights\n");
    drop(tell);
    drop(input);
    child.wait().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn without_a_project_the_list_is_kept_in_the_plugins_own_folder() {
    use std::io::{BufRead, BufReader};
    let data = project("data");
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kits/todo/plugins/todo");
    // Started from a folder that cannot be written to, as an app started from the Dock is.
    let mut child = Command::new("python3").arg("-u").arg(folder.join("todo.py")).current_dir("/").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("python3 is needed for this test");
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut answer = move || loop {
        let message = FromPlugin::parse(&output.next().expect("the plugin stopped talking").unwrap()).unwrap();
        if let FromPlugin::Status(text) = message {
            return text;
        }
    };
    writeln!(input, "{}", ToPlugin::Start { block: "todo".into(), project: None, data: Some(data.to_string_lossy().into_owned()) }.to_line()).unwrap();
    answer();
    writeln!(input, "{}", ToPlugin::Input { id: Id::text("new"), text: "Buy milk".into() }.to_line()).unwrap();
    assert_eq!(answer(), "1 task left");
    assert_eq!(std::fs::read_to_string(data.join("todo.txt")).unwrap(), "[ ] Buy milk\n");

    // A list that cannot be written must not end the plugin: it says so and goes on.
    std::fs::remove_dir_all(&data).unwrap();
    std::fs::write(&data, "a file where the folder was").unwrap();
    writeln!(input, "{}", ToPlugin::Input { id: Id::text("new"), text: "Call Ravi".into() }.to_line()).unwrap();
    assert!(answer().starts_with("Could not save the list"), "the plugin must say that it could not save");
    writeln!(input, "{}", ToPlugin::Check { id: Id::number(0), done: true }.to_line()).unwrap();
    assert!(answer().starts_with("Could not save the list"));
    drop(input);
    assert!(child.wait().unwrap().success());
    std::fs::remove_file(&data).unwrap();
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
