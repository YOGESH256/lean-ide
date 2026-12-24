//! The editor block: the open files as tabs, with opening, closing and saving.
//!
//! It hears "open this file" notes from other blocks (the file tree), and tells them which file
//! is being edited and when one was saved. It does not know who listens.

use crate::blocks::{Command, EDITOR, Heading, StatusItem, Tone};
use crate::editor::{DiskChange, EditorEvent, EditorView};
use crate::hub::{self, Note};
use crate::language::{Language, LanguageEvent, to_editor_diagnostics};
use crate::packs::PackStore;
use crate::run::{self, Lookup};
use crate::paths::{canonical, display_name};
use crate::theme::Theme;
use gpui::{App, Context, Entity, EntityId, FocusHandle, Focusable, PathPromptOptions, Subscription, Window, div, prelude::*, px};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// One open file: its editor and the last text version the language server was told about.
pub struct Tab {
    pub editor: Entity<EditorView>,
    sent_version: u64,
    _subscription: Subscription,
}

/// A one-off line for the status bar (an error or a hint), cleared by the next edit or save.
struct Message {
    text: String,
    is_error: bool,
}

pub struct EditorArea {
    /// The project folder; None when the window has no folder.
    root: Option<PathBuf>,
    language: Option<Entity<Language>>,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    message: Option<Message>,
    /// The dirty tab whose close was refused once; closing it again discards its changes.
    close_armed: Option<(EntityId, Instant)>,
    /// Holds the keyboard when no tab is open.
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

const UNSAVED_HINT: &str = "Unsaved changes: save (Cmd+S) or press Cmd+W again to discard";
/// "Press again to discard" only counts for this long; later the question is asked afresh.
const ASK_AGAIN_WITHIN: Duration = Duration::from_secs(6);

impl EditorArea {
    pub fn new(root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = vec![
            // Another block asks for a file to be opened.
            cx.subscribe_in(&hub::hub(cx), window, |area, _, note: &Note, window, cx| match note {
                Note::OpenFile(path) => area.open_path(path.clone(), window, cx),
                // A program has ended: it may have changed files that are open here.
                Note::CommandDone => area.follow_disk(cx),
                _ => {}
            }),
            // Coming back to the window: another program may have changed the files meanwhile.
            cx.observe_window_activation(window, |area, window, cx| {
                if window.is_window_active() {
                    area.follow_disk(cx);
                }
            }),
        ];
        let mut language = None;
        if let Some(root) = &root {
            let packs = cx.try_global::<PackStore>().map(|store| store.0.clone()).unwrap_or_default();
            let lang = cx.new(|cx| Language::new(root.clone(), packs, cx));
            subscriptions.push(cx.subscribe(&lang, |area, _, event: &LanguageEvent, cx| {
                let LanguageEvent::Diagnostics { path, items } = event;
                if let Some(tab) = area.tabs.iter().find(|t| t.editor.read(cx).path.as_deref() == Some(path)) {
                    tab.editor.update(cx, |e, cx| {
                        let diagnostics = to_editor_diagnostics(&e.buffer, items);
                        e.set_diagnostics(diagnostics, cx);
                    });
                }
                cx.notify();
            }));
            language = Some(lang);
        }
        Self { root, language, tabs: Vec::new(), active: 0, message: None, close_armed: None, focus: cx.focus_handle(), _subscriptions: subscriptions }
    }

    // ---- what the shell asks ----

    /// For the title bar: the active file's name and folder. None when no tab is open.
    pub fn heading(&self, cx: &App) -> Option<Heading> {
        let editor = self.active_editor()?.read(cx);
        let (name, detail) = match &editor.path {
            Some(p) => (display_name(p), p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()),
            None => ("Untitled".to_string(), String::new()),
        };
        Some(Heading { name, detail, unsaved: editor.is_dirty() })
    }

    /// For the status bar: cursor position, a message or the problem under the cursor, the
    /// language server's state, the language, saved or not.
    pub fn status(&self, cx: &App) -> Vec<StatusItem> {
        let editor = self.active_editor().map(|e| e.read(cx));
        let mut items = Vec::new();
        if let Some(editor) = editor {
            let pos = editor.buffer.clamp(editor.cursor());
            // Column counted in characters, not bytes; both one-based for people.
            let line_text = editor.buffer.line(pos.line);
            let col = line_text.get(..pos.col.min(line_text.len())).map_or(pos.col, |s| s.chars().count());
            items.push(StatusItem::quiet(format!("Ln {}, Col {}", pos.line + 1, col + 1)));
        }
        // The middle: a message wins over the problem under the cursor.
        let (text, tone) = match (&self.message, editor.and_then(|e| e.diagnostic_at_cursor())) {
            (Some(m), _) => (m.text.clone(), if m.is_error { Tone::Error } else { Tone::Normal }),
            (None, Some(d)) => (d.message.lines().next().unwrap_or_default().to_string(), if d.is_error { Tone::Error } else { Tone::Warn }),
            (None, None) => (String::new(), Tone::Quiet),
        };
        items.push(StatusItem { text, tone, grow: true });
        if let Some(server) = self.language.as_ref().map(|l| l.read(cx).status().to_string()).filter(|s| !s.is_empty()) {
            items.push(StatusItem::quiet(server));
        }
        if let Some(editor) = editor {
            items.push(StatusItem::quiet(editor.language_name()));
            items.push(StatusItem::quiet(if editor.is_dirty() { "Unsaved" } else { "Saved" }));
        }
        items
    }

    pub fn has_unsaved(&self, cx: &App) -> bool {
        self.tabs.iter().any(|t| t.editor.read(cx).is_dirty())
    }

    /// A command from a key or a menu. The editor block takes all of them.
    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match command {
            Command::Save => self.save(window, cx),
            Command::CloseTab => {
                if let Some(id) = self.active_editor().map(|e| e.entity_id()) {
                    self.close_by_id(id, window, cx);
                }
            }
            Command::NextTab if !self.tabs.is_empty() => self.activate((self.active + 1) % self.tabs.len(), window, cx),
            Command::PrevTab if !self.tabs.is_empty() => self.activate((self.active + self.tabs.len() - 1) % self.tabs.len(), window, cx),
            Command::NextTab | Command::PrevTab => {}
            Command::NewFile => self.add_tab("", None, window, cx),
            Command::OpenFile => self.open_file(window, cx),
            Command::Pack(name) => self.run_pack_command(&name, window, cx),
            // Not for this block: whoever runs programs stops them.
            Command::Stop => return false,
        }
        true
    }

    /// Runs a command of the language in front, by its name in the pack ("run", "format").
    /// This block only works out which program that is; the block that listens for
    /// `Note::RunCommand` starts it and shows what it prints.
    fn run_pack_command(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            self.show(format!("Nothing to {name}: no file is open"), true, cx);
            return;
        };
        let Some(path) = editor.read(cx).path.clone() else {
            self.show(format!("Save the file first: \"{name}\" needs a file on disk"), true, cx);
            return;
        };
        let request = match run::lookup(name, &path, self.root.as_deref(), cx) {
            Lookup::Found(request) => request,
            Lookup::Missing(why) | Lookup::Broken(why) => {
                self.show(why, true, cx);
                return;
            }
        };
        // The program reads the file from disk, so what is on screen is written there first.
        if editor.read(cx).is_dirty() {
            self.save(window, cx);
            if editor.read(cx).is_dirty() {
                return; // the save failed and has said so
            }
        }
        hub::post(Note::RunCommand(request), cx);
    }

    /// Looks whether another program changed the open files on disk, and shows the new text
    /// of those that have no unsaved text here.
    fn follow_disk(&mut self, cx: &mut Context<Self>) {
        let mut kept = Vec::new();
        for tab in &self.tabs {
            if tab.editor.update(cx, |editor, cx| editor.follow_disk(cx)) == DiskChange::Conflict {
                kept.extend(tab.editor.read(cx).path.as_deref().map(display_name));
            }
        }
        if !kept.is_empty() {
            self.show(format!("{} changed on disk; the unsaved text here is kept", kept.join(", ")), true, cx);
        }
        cx.notify();
    }

    /// Gives the keyboard to the active editor, or to the empty area when no tab is open.
    pub fn focus_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_editor() {
            Some(editor) => window.focus(&editor.focus_handle(cx), cx),
            None => window.focus(&self.focus, cx),
        }
    }

    // ---- tabs ----

    pub fn active_editor(&self) -> Option<&Entity<EditorView>> {
        self.tabs.get(self.active).map(|t| &t.editor)
    }

    /// Adds a tab for `text` (file-backed when `path` is given) and makes it active.
    pub fn add_tab(&mut self, text: &str, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let path = path.map(|p| canonical(&p));
        let editor = cx.new(|cx| EditorView::new(text, path.clone(), window, cx));
        let subscription = cx.subscribe(&editor, Self::on_editor_event);
        let version = editor.read(cx).buffer.version();
        if let (Some(lang), Some(path)) = (&self.language, &path) {
            lang.update(cx, |l, _| l.opened(path, text));
        }
        self.tabs.push(Tab { editor, sent_version: version, _subscription: subscription });
        self.activate(self.tabs.len() - 1, window, cx);
    }

    /// Text or cursor changed in one editor: pass real text changes on to the language server.
    fn on_editor_event(&mut self, editor: Entity<EditorView>, _: &EditorEvent, cx: &mut Context<Self>) {
        let id = editor.entity_id();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.editor.entity_id() == id) else { return };
        let e = editor.read(cx);
        let version = e.buffer.version();
        if version != tab.sent_version {
            tab.sent_version = version;
            if let (Some(lang), Some(path)) = (&self.language, e.path.clone()) {
                let text = e.buffer.text();
                lang.update(cx, |l, _| l.changed(&path, &text));
            }
            // An edit ends any pending "press again to discard" and clears old messages.
            self.message = None;
            self.close_armed = None;
        }
        cx.notify();
    }

    /// Shows tab `ix`, gives its editor the keyboard and tells the other blocks which file it is.
    pub fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix) else { return };
        self.active = ix;
        let editor = tab.editor.clone();
        window.focus(&editor.focus_handle(cx), cx);
        let path = editor.read(cx).path.clone();
        hub::post(Note::ActiveFile(path), cx);
        // If this block sits behind another one as a tab, the file just shown would be unseen.
        hub::post(Note::ShowBlock(EDITOR), cx);
        cx.notify();
    }

    pub fn activate_by_id(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.tabs.iter().position(|t| t.editor.entity_id() == id) {
            self.activate(ix, window, cx);
        }
    }

    /// Closes the tab, unless it has unsaved changes and this is the first try.
    pub fn close_by_id(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.tabs.iter().position(|t| t.editor.entity_id() == id) else { return };
        let asked = matches!(self.close_armed, Some((armed, at)) if armed == id && at.elapsed() < ASK_AGAIN_WITHIN);
        if self.tabs[ix].editor.read(cx).is_dirty() && !asked {
            self.close_armed = Some((id, Instant::now()));
            self.show(UNSAVED_HINT, false, cx);
            return;
        }
        self.close_armed = None;
        self.message = None;
        let tab = self.tabs.remove(ix);
        if let (Some(lang), Some(path)) = (&self.language, tab.editor.read(cx).path.clone()) {
            lang.update(cx, |l, _| l.closed(&path));
        }
        if self.tabs.is_empty() {
            self.active = 0;
            window.focus(&self.focus, cx);
            hub::post(Note::ActiveFile(None), cx);
            cx.notify();
        } else {
            let next = if ix < self.active || self.active >= self.tabs.len() { self.active.saturating_sub(1) } else { self.active };
            self.activate(next.min(self.tabs.len() - 1), window, cx);
        }
    }

    /// Activates the tab already showing `path`, or reads the file into a new tab.
    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = canonical(&path);
        if let Some(ix) = self.tabs.iter().position(|t| t.editor.read(cx).path.as_deref() == Some(path.as_path())) {
            self.activate(ix, window, cx);
            return;
        }
        // A file that cannot be read must not open as an empty buffer: saving would wipe it.
        match std::fs::read_to_string(&path) {
            Ok(text) => self.add_tab(&text, Some(path), window, cx),
            Err(e) => self.show(format!("Cannot open {}: {e}", display_name(&path)), true, cx),
        }
    }

    fn show(&mut self, text: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        self.message = Some(Message { text: text.into(), is_error });
        cx.notify();
    }

    // ---- opening and saving ----

    /// The native open panel; the chosen file opens in a tab.
    fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update_in(cx, |area, window, cx| area.open_path(path, window, cx)).ok();
        })
        .detach();
    }

    /// Writes the active tab; an untitled one asks where with the native save panel.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else { return };
        let Some(path) = editor.read(cx).path.clone() else {
            self.save_as(editor, window, cx);
            return;
        };
        match editor.update(cx, |e, cx| e.save(cx)) {
            Ok(()) => {
                self.message = None;
                hub::post(Note::FileSaved(path), cx);
            }
            Err(err) => self.show(format!("Save failed: {err}"), true, cx),
        }
        cx.notify();
    }

    fn save_as(&mut self, editor: Entity<EditorView>, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.root.clone().unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let rx = cx.prompt_for_new_path(&dir, Some("untitled.py"));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            this.update_in(cx, |area, _window, cx| {
                // The panel was open for a while. If the tab was closed meanwhile, there is
                // nothing to save any more: writing now would bring back what was thrown away.
                if !area.tabs.iter().any(|t| t.editor == editor) {
                    return;
                }
                // The panel creates nothing; canonicalise through the (existing) parent folder.
                let path = canonical(&path);
                // Two tabs on one file would overwrite each other's saves.
                let taken = area.tabs.iter().any(|t| t.editor != editor && t.editor.read(cx).path.as_deref() == Some(path.as_path()));
                if taken {
                    area.show("That file is open in another tab; choose a different name", true, cx);
                    return;
                }
                match editor.update(cx, |e, cx| e.save_as(path.clone(), cx)) {
                    Ok(()) => {
                        area.message = None;
                        // save_as wrote the file, so it now canonicalises fully; keep the tab on that form.
                        let path = canonical(&path);
                        editor.update(cx, |e, _| e.path = Some(path.clone()));
                        let text = editor.read(cx).buffer.text();
                        if let Some(lang) = &area.language {
                            lang.update(cx, |l, _| l.opened(&path, &text));
                        }
                        hub::post(Note::FileSaved(path.clone()), cx);
                        // Only the tab in front decides which file the other blocks highlight.
                        if area.active_editor() == Some(&editor) {
                            hub::post(Note::ActiveFile(Some(path)), cx);
                        }
                    }
                    Err(err) => area.show(format!("Save failed: {err}"), true, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Shown where the editor would be when no tab is open.
    fn empty_hint(&self, theme: &Theme) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            .text_color(theme.ink_3)
            .child(if self.root.is_some() { "Open a file from the left" } else { "Open a file (Cmd+O)" })
    }
}

impl Focusable for EditorArea {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for EditorArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let editor = div().flex_1().min_h_0().overflow_hidden().map(|area| match self.active_editor() {
            Some(editor) => area.child(editor.clone()),
            None => area.child(self.empty_hint(theme)),
        });
        div().size_full().flex().flex_col().track_focus(&self.focus).child(self.tab_bar(theme, cx)).child(editor)
    }
}
