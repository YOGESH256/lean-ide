//! Notes between blocks.
//!
//! Blocks never call each other. A block posts a note here ("please open this file", "this file
//! is now the one being edited") and every block that cares listens. So the file tree does not
//! know there is an editor, and a block added later can join in without the others changing.

use gpui::{App, AppContext, Entity, EventEmitter, Global};
use std::path::PathBuf;

pub enum Note {
    /// Someone asks for this file to be opened, and maybe for the cursor to go to a line
    /// (counted from 1).
    OpenFile(PathBuf, Option<usize>),
    /// The same, for an exact place, counted the way language helpers count: where a name is
    /// defined.
    OpenPlace(PathBuf, lsp::Place),
    /// The file being edited changed; None when no file is open.
    ActiveFile(Option<PathBuf>),
    /// This file was written to disk.
    FileSaved(PathBuf),
    /// The block with this name has something new to show and asks to be in front, in case it
    /// sits behind another block as a tab.
    ShowBlock(&'static str),
    /// Someone asks for a program to be run and its output shown.
    RunCommand(RunRequest),
    /// A program that was run has ended. It may have changed, made or removed files: whoever
    /// shows files should look again.
    CommandDone,
    /// The packs were read again, because a pack file was added, changed or taken away while
    /// the app runs. Whoever holds on to a file's pack should pick it again.
    PacksChanged,
}

/// A program to run: what a command such as a pack's `"run": "python3 {file}"` comes to once
/// its places are filled in.
pub struct RunRequest {
    /// The command as people should see it above its output: "python3 shapes.py".
    pub title: String,
    /// The program and its arguments.
    pub words: Vec<String>,
    /// The folder the program runs in.
    pub dir: PathBuf,
    /// The project folder, where project-local tools are looked for.
    pub project: Option<PathBuf>,
    /// The file the command is about, when it is about one.
    pub file: Option<PathBuf>,
}

/// The board the notes are pinned on. There is one for the whole program.
pub struct Hub;

impl EventEmitter<Note> for Hub {}

/// Someone asks for a change to the look of the template in use: a setting put in or taken
/// out, or a whole new look. It is a note of a kind of its own, because only the shell answers
/// it: the blocks that listen for a `Note` never have to hear of it.
pub struct ChangeLook(pub config::LookChange);

impl EventEmitter<ChangeLook> for Hub {}

struct HubHandle(Entity<Hub>);

impl Global for HubHandle {}

/// Creates the hub. Called once at start, before any block exists.
pub fn init(cx: &mut App) {
    let hub = cx.new(|_| Hub);
    cx.set_global(HubHandle(hub));
}

/// The hub, for subscribing: `cx.subscribe(&hub::hub(cx), |this, _, note, cx| ...)`.
pub fn hub(cx: &App) -> Entity<Hub> {
    cx.global::<HubHandle>().0.clone()
}

/// Posts a note to every listener.
pub fn post(note: Note, cx: &mut App) {
    hub(cx).update(cx, |_, cx| cx.emit(note));
}

/// Asks for a change to the look of the template in use. The shell makes it.
pub fn change_look(change: config::LookChange, cx: &mut App) {
    hub(cx).update(cx, |_, cx| cx.emit(ChangeLook(change)));
}
