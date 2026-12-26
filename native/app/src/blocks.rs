//! What a block is, as far as the shell is concerned.
//!
//! The shell knows nothing about editors or file trees. It holds a list of blocks and asks each
//! the same few questions: what do you draw, what should the bars say, do you have unsaved work,
//! do you want this command? A new kind of block answers the same questions and fits in.

use crate::changes::ChangesArea;
use crate::editor_area::EditorArea;
use crate::output::OutputArea;
use crate::plugin_block::PluginArea;
use crate::plugins::PluginHost;
use crate::shell::Shell;
use crate::sidebar::Sidebar;
use crate::terminal::TerminalArea;
use dock::Side;
use gpui::{AnyView, App, Context, Entity, Render, Subscription, Window};
use std::path::PathBuf;

/// A command from a key or a menu, offered to the blocks in turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Save,
    CloseTab,
    NextTab,
    PrevTab,
    NewFile,
    OpenFile,
    /// Open the find bar of the file in front; `Replace` opens it with its second line.
    Find,
    Replace,
    /// Go to the next or the previous place where the text of the find bar is found.
    FindNext,
    FindPrevious,
    /// Look for a text in every file of the project.
    FindInFiles,
    /// Stop the program that is running.
    Stop,
    /// A command of the language in front, by its name in the pack: "run", "format".
    Pack(String),
    /// Another block asks for this file to be opened, at this line when one is named.
    OpenPath(PathBuf, Option<usize>),
    /// A program that was run has ended: it may have changed files, and what waited for it
    /// can go on.
    ProgramEnded,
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
    fn id(&self) -> &str;
    /// The name people see on its tab: "Editor", "Files".
    fn title(&self) -> &str;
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
    /// Where the block goes when it is put into an arrangement that does not have it: next to
    /// which block, on which side, and how large (None: it shares the space). The first place
    /// whose neighbour is on screen is taken; with none, the block becomes a tab in the first
    /// group.
    fn homes(&self) -> Vec<(&'static str, Side, Option<f32>)> {
        Vec::new()
    }
    /// Whether the block has a program running that would be stopped if the block went away.
    fn is_running(&self, _cx: &App) -> bool {
        false
    }
    /// The block is on screen now (maybe for the first time): whatever it needs running to
    /// have something to show may start.
    fn wake(&self, _cx: &mut App) {}
    /// The user has come back to the floating window the block is in: whatever the block
    /// shows of the world outside (files on disk) may have changed meanwhile. (In the main
    /// window a block that cares listens for this itself.)
    fn came_back(&self, _cx: &mut App) {}
    /// The files this block has open, the one in front last. The window is built anew when the
    /// kit changes; with this, what was open can be opened again afterwards.
    fn open_files(&self, _cx: &App) -> Vec<PathBuf> {
        Vec::new()
    }
    /// Opens files again that `open_files` named before the window was built anew.
    fn reopen(&self, _files: &[PathBuf], _window: &mut Window, _cx: &mut App) {}
    /// Makes the shell redraw its bars whenever this block changes.
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription;
}

/// The names templates use for the built-in blocks.
pub const FILES: &str = "files";
pub const EDITOR: &str = "editor";
pub const OUTPUT: &str = "output";
pub const CHANGES: &str = "changes";
pub const TERMINAL: &str = "terminal";
// More blocks of the shell's own. None is on screen unless a template names it or the Blocks
// menu puts it there.
pub const SEARCH: &str = "search";
pub const OUTLINE: &str = "outline";
pub const PROBLEMS: &str = "problems";
pub const MINIMAP: &str = "minimap";
pub const PREVIEW: &str = "preview";
pub const DOCS: &str = "docs";
pub const HISTORY: &str = "history";
pub const NOTES: &str = "notes";
pub const OPEN_FILES: &str = "open";
pub const LOOK: &str = "look";

/// What a view can add to being a block, beyond drawing itself. Every answer has a default, so
/// a view says only what it needs to. `ViewBlock` turns any such view into a block.
pub trait BlockView: Render + Sized + 'static {
    /// Its entries for the status bar, left to right.
    fn status(&self, _cx: &App) -> Vec<StatusItem> {
        Vec::new()
    }
    /// Offers a command. Returns true when the view took it.
    fn command(&mut self, _command: &Command, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        false
    }
    /// Takes the keyboard.
    fn focus_now(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}
    /// The block is on screen now (maybe for the first time): what it needs to have something
    /// to show may start.
    fn woke(&mut self, _cx: &mut Context<Self>) {}
    /// The user has come back to the floating window the block is in: what it shows of the
    /// world outside may have changed meanwhile.
    fn came_back(&mut self, _cx: &mut Context<Self>) {}
}

/// A block that is one view: its name for templates, its title, where it goes when it is put
/// into an arrangement that does not have it (see `Block::homes`), and the view.
pub struct ViewBlock<V> {
    pub id: &'static str,
    pub title: &'static str,
    pub homes: &'static [(&'static str, Side, Option<f32>)],
    pub view: Entity<V>,
}

impl<V: BlockView> Block for ViewBlock<V> {
    fn id(&self) -> &str {
        self.id
    }
    fn title(&self) -> &str {
        self.title
    }
    fn view(&self) -> AnyView {
        self.view.clone().into()
    }
    fn homes(&self) -> Vec<(&'static str, Side, Option<f32>)> {
        self.homes.to_vec()
    }
    fn status(&self, cx: &App) -> Vec<StatusItem> {
        self.view.read(cx).status(cx)
    }
    fn command(&self, command: Command, window: &mut Window, cx: &mut App) -> bool {
        self.view.update(cx, |view, cx| view.command(&command, window, cx))
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.view.update(cx, |view, cx| view.focus_now(window, cx));
    }
    fn wake(&self, cx: &mut App) {
        self.view.update(cx, |view, cx| view.woke(cx));
    }
    fn came_back(&self, cx: &mut App) {
        self.view.update(cx, |view, cx| view.came_back(cx));
    }
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(&self.view, |_, _, cx| cx.notify())
    }
}

/// What a block shows while it is not built yet: its name and that, quietly, in the middle.
pub fn not_built(theme: &crate::theme::Theme, title: &str) -> gpui::Div {
    use gpui::{div, prelude::*, px};
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .font_family(theme.ui_font.clone())
        .text_size(px(theme.ui_size))
        .text_color(theme.ink_3)
        .child(format!("{title} is not built yet"))
}

/// The file tree.
pub struct FilesBlock(pub Entity<Sidebar>);

impl Block for FilesBlock {
    fn id(&self) -> &str {
        FILES
    }
    fn title(&self) -> &str {
        "Files"
    }
    fn homes(&self) -> Vec<(&'static str, Side, Option<f32>)> {
        vec![(EDITOR, Side::Left, Some(240.0)), (OUTPUT, Side::Left, Some(240.0))]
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
    fn id(&self) -> &str {
        EDITOR
    }
    fn title(&self) -> &str {
        "Editor"
    }
    fn homes(&self) -> Vec<(&'static str, Side, Option<f32>)> {
        vec![(OUTPUT, Side::Top, None), (FILES, Side::Right, None)]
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
    fn open_files(&self, cx: &App) -> Vec<PathBuf> {
        self.0.read(cx).open_files(cx)
    }
    fn reopen(&self, files: &[PathBuf], window: &mut Window, cx: &mut App) {
        self.0.update(cx, |area, cx| {
            for file in files {
                area.open_path(file.clone(), window, cx);
            }
        });
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |area, cx| area.focus_now(window, cx));
    }
    fn came_back(&self, cx: &mut App) {
        self.0.update(cx, |area, cx| area.came_back(cx));
    }
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(&self.0, |_, _, cx| cx.notify())
    }
}

/// What the last command printed.
pub struct OutputBlock(pub Entity<OutputArea>);

impl Block for OutputBlock {
    fn id(&self) -> &str {
        OUTPUT
    }
    fn title(&self) -> &str {
        "Output"
    }
    fn homes(&self) -> Vec<(&'static str, Side, Option<f32>)> {
        // Under the editor, as in the built-in template; never in the file tree's narrow column.
        vec![(EDITOR, Side::Bottom, Some(200.0))]
    }
    fn is_running(&self, cx: &App) -> bool {
        self.0.read(cx).is_running()
    }
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }
    fn status(&self, cx: &App) -> Vec<StatusItem> {
        let area = self.0.read(cx);
        if area.is_running() { vec![StatusItem { text: format!("Running {}", area.title()), tone: Tone::Normal, grow: false }] } else { Vec::new() }
    }
    fn command(&self, command: Command, _window: &mut Window, cx: &mut App) -> bool {
        match command {
            Command::Stop => self.0.update(cx, |area, cx| area.stop(cx)),
            _ => false,
        }
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        let focus = self.0.read(cx).focus.clone();
        window.focus(&focus, cx);
    }
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(&self.0, |_, _, cx| cx.notify())
    }
}

/// The user's shell.
pub struct TerminalBlock(pub Entity<TerminalArea>);

impl Block for TerminalBlock {
    fn id(&self) -> &str {
        TERMINAL
    }
    fn title(&self) -> &str {
        "Terminal"
    }
    fn homes(&self) -> Vec<(&'static str, Side, Option<f32>)> {
        // As a tab next to the output; without it, under the editor.
        vec![(OUTPUT, Side::Center, None), (EDITOR, Side::Bottom, Some(220.0))]
    }
    /// A shell at its prompt is not "running": only a program it started and waits for.
    fn is_running(&self, cx: &App) -> bool {
        self.0.read(cx).is_busy()
    }
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }
    fn command(&self, command: Command, _window: &mut Window, cx: &mut App) -> bool {
        match command {
            Command::Stop => self.0.update(cx, |area, cx| area.stop(cx)),
            _ => false,
        }
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        let focus = self.0.read(cx).focus.clone();
        window.focus(&focus, cx);
    }
    /// The shell starts when the block is first on screen, not with the window.
    fn wake(&self, cx: &mut App) {
        self.0.update(cx, |area, cx| area.wake(cx));
    }
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(&self.0, |_, _, cx| cx.notify())
    }
}

/// A block that runs one program in a terminal of its own: a tool that lives in a terminal,
/// named by the template (`programs`). It is a block like any other.
pub struct ProgramBlock {
    pub id: String,
    pub title: String,
    pub area: Entity<TerminalArea>,
}

impl Block for ProgramBlock {
    fn id(&self) -> &str {
        &self.id
    }
    fn title(&self) -> &str {
        &self.title
    }
    fn homes(&self) -> Vec<(&'static str, Side, Option<f32>)> {
        // Beside the editor, where a tool has room; without an editor, wherever there is room.
        vec![(EDITOR, Side::Right, Some(520.0)), (OUTPUT, Side::Center, None)]
    }
    /// The tool itself is not "a program still running" that would keep the block on screen:
    /// only something it started and waits for is.
    fn is_running(&self, cx: &App) -> bool {
        self.area.read(cx).is_busy()
    }
    fn view(&self) -> AnyView {
        self.area.clone().into()
    }
    fn command(&self, command: Command, _window: &mut Window, cx: &mut App) -> bool {
        match command {
            Command::Stop => self.area.update(cx, |area, cx| area.stop(cx)),
            _ => false,
        }
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        let focus = self.area.read(cx).focus.clone();
        window.focus(&focus, cx);
    }
    /// The program starts when the block is first on screen, not with the window.
    fn wake(&self, cx: &mut App) {
        self.area.update(cx, |area, cx| area.wake(cx));
    }
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(&self.area, |_, _, cx| cx.notify())
    }
}

/// A block that a plugin fills. The plugin's program says what to show; the shell draws it.
pub struct PluginBlock {
    pub area: Entity<PluginArea>,
    /// The plugin's program, shared by all blocks of that plugin.
    pub host: Entity<PluginHost>,
    /// The name templates use for the block, from the plugin's description.
    pub id: String,
    /// The name people see on its tab.
    pub title: String,
}

impl Block for PluginBlock {
    fn id(&self) -> &str {
        &self.id
    }
    fn title(&self) -> &str {
        &self.title
    }
    fn view(&self) -> AnyView {
        self.area.clone().into()
    }
    fn status(&self, cx: &App) -> Vec<StatusItem> {
        let status = self.area.read(cx).status();
        if status.is_empty() { Vec::new() } else { vec![StatusItem::quiet(status)] }
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        let focus = self.area.read(cx).focus.clone();
        window.focus(&focus, cx);
    }
    fn wake(&self, cx: &mut App) {
        self.host.update(cx, |host, cx| host.wake(cx));
    }
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(&self.area, |_, _, cx| cx.notify())
    }
}

/// What has changed in the project's git repository.
pub struct ChangesBlock(pub Entity<ChangesArea>);

impl Block for ChangesBlock {
    fn id(&self) -> &str {
        CHANGES
    }
    fn title(&self) -> &str {
        "Changes"
    }
    fn homes(&self) -> Vec<(&'static str, Side, Option<f32>)> {
        // A tab beside the file tree: both are lists of files, at home in the narrow column.
        vec![(FILES, Side::Center, None)]
    }
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }
    fn status(&self, cx: &App) -> Vec<StatusItem> {
        self.0.read(cx).branch().map(StatusItem::quiet).into_iter().collect()
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        let focus = self.0.read(cx).focus.clone();
        window.focus(&focus, cx);
    }
    fn wake(&self, cx: &mut App) {
        // git is asked only while the block is on screen: this is where that begins.
        self.0.update(cx, |area, cx| area.wake(cx));
    }
    fn came_back(&self, cx: &mut App) {
        // In a window of its own the block does not hear the main window come to the front:
        // a commit may have been made elsewhere meanwhile all the same.
        self.0.update(cx, |area, cx| area.came_back(cx));
    }
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(&self.0, |_, _, cx| cx.notify())
    }
}
