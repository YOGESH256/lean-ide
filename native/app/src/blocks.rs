//! What a block is, as far as the shell is concerned.
//!
//! The shell knows nothing about editors or file trees. It holds a list of blocks and asks each
//! the same few questions: what do you draw, what should the bars say, do you have unsaved work,
//! do you want this command? A new kind of block answers the same questions and fits in.

use crate::editor_area::EditorArea;
use crate::shell::Shell;
use crate::sidebar::Sidebar;
use gpui::{AnyView, App, Context, Entity, Subscription, Window};

/// A command from a key or a menu, offered to the blocks in turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Save,
    CloseTab,
    NextTab,
    PrevTab,
    NewFile,
    OpenFile,
}

/// How strongly a status bar entry should stand out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Quiet,
    Normal,
    Warn,
    Error,
}

/// One entry in the status bar.
pub struct StatusItem {
    pub text: String,
    pub tone: Tone,
    /// The entry that takes the free space in the middle of the bar (a message, say).
    pub grow: bool,
}

impl StatusItem {
    pub fn quiet(text: impl Into<String>) -> Self {
        Self { text: text.into(), tone: Tone::Quiet, grow: false }
    }
}

/// What the title bar shows for a block: a name, a quieter detail, and whether work is unsaved.
pub struct Heading {
    pub name: String,
    pub detail: String,
    pub unsaved: bool,
}

pub trait Block {
    /// The name templates use for this block: "editor", "files".
    fn id(&self) -> &'static str;
    /// The name people see on its tab: "Editor", "Files".
    fn title(&self) -> &'static str;
    /// What it draws.
    fn view(&self) -> AnyView;
    /// What the title bar should say, if this block has something to say.
    fn heading(&self, _cx: &App) -> Option<Heading> {
        None
    }
    /// Its entries for the status bar, left to right.
    fn status(&self, _cx: &App) -> Vec<StatusItem> {
        Vec::new()
    }
    /// Whether leaving now would lose work.
    fn has_unsaved(&self, _cx: &App) -> bool {
        false
    }
    /// Offers a command. Returns true when the block took it.
    fn command(&self, _command: Command, _window: &mut Window, _cx: &mut App) -> bool {
        false
    }
    /// Gives the block the keyboard.
    fn focus(&self, _window: &mut Window, _cx: &mut App) {}
    /// Makes the shell redraw its bars whenever this block changes.
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription;
}

/// The names templates use for the built-in blocks.
pub const FILES: &str = "files";
pub const EDITOR: &str = "editor";

/// The file tree.
pub struct FilesBlock(pub Entity<Sidebar>);

impl Block for FilesBlock {
    fn id(&self) -> &'static str {
        FILES
    }
    fn title(&self) -> &'static str {
        "Files"
    }
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(&self.0, |_, _, cx| cx.notify())
    }
}

/// The open files, as tabs.
pub struct EditorBlock(pub Entity<EditorArea>);

impl Block for EditorBlock {
    fn id(&self) -> &'static str {
        EDITOR
    }
    fn title(&self) -> &'static str {
        "Editor"
    }
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }
    fn heading(&self, cx: &App) -> Option<Heading> {
        self.0.read(cx).heading(cx)
    }
    fn status(&self, cx: &App) -> Vec<StatusItem> {
        self.0.read(cx).status(cx)
    }
    fn has_unsaved(&self, cx: &App) -> bool {
        self.0.read(cx).has_unsaved(cx)
    }
    fn command(&self, command: Command, window: &mut Window, cx: &mut App) -> bool {
        self.0.update(cx, |area, cx| area.command(command, window, cx))
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |area, cx| area.focus_now(window, cx));
    }
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(&self.0, |_, _, cx| cx.notify())
    }
}
