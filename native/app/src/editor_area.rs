//! The editor block: the open files as tabs, with opening, closing and saving.
//!
//! It hears "open this file" notes from other blocks (the file tree), and tells them which file
//! is being edited and when one was saved. It does not know who listens.

use crate::blocks::{Command, EDITOR, Heading, StatusItem, Tone};
use crate::editor::{DiskChange, EditorEvent, EditorView};
use crate::find::FindBar;
use crate::hub::{self, Note, RunRequest};
use crate::language::{Language, LanguageEvent, to_editor_diagnostics};
use crate::packs::PackStore;
use crate::quiet;
use crate::run::{self, Lookup};
use crate::paths::{canonical, display_name};
use crate::theme::Theme;
use gpui::{App, Context, Entity, EntityId, FocusHandle, Focusable, Subscription, Window, div, prelude::*, px};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// What other blocks may ask the editor block (see there).
mod for_blocks;
#[allow(unused_imports)]
pub use for_blocks::{FrontFile, OpenTab};
// Suggestions while typing, and jumping to where a name is defined (see there).
mod names;

/// One open file: its editor and the last text version the language server was told about.
pub struct Tab {
    pub editor: Entity<EditorView>,
    sent_version: u64,
    /// Save was asked for while commands that run on save were still at work on the file. The
    /// save happens as soon as they are done.
    save_waits: bool,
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
    /// A program that was asked for and waits until its file is saved and the commands that
    /// run on save are done with it.
    run_waits: Option<RunRequest>,
    /// How often a file that was still changing on disk has been looked at again.
    disk_looks: u8,
    /// The find bar: what is looked for in the file in front (see `find.rs`).
    pub(crate) find: FindBar,
    /// What is needed for jumping to a definition and back (see `names.rs`).
    names: names::Names,
    /// Holds the keyboard when no tab is open.
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// How long to wait before looking again at a file that was still changing, and how often.
const SETTLE: Duration = Duration::from_millis(250);
const MOST_DISK_LOOKS: u8 = 20;

const UNSAVED_HINT: &str = "Unsaved changes: save (Cmd+S) or press Cmd+W again to discard";
/// "Press again to discard" only counts for this long; later the question is asked afresh.
const ASK_AGAIN_WITHIN: Duration = Duration::from_secs(6);

impl EditorArea {
    pub fn new(root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // What other blocks ask of this one (a file to open, a program that has ended) does
        // not come here straight from the hub: the shell hands it on as a command, in the
        // window this block is in. Opening a file gives the keyboard to its tab, and that has
        // to happen in the window the tab is in, which may be a floating one.
        let mut subscriptions = vec![
            // Coming back to the main window. (For a floating window the shell says so.)
            cx.observe_window_activation(window, |area, window, cx| {
                if window.is_window_active() {
                    area.came_back(cx);
                }
            }),
        ];
        // A pack file was added, changed or taken away while the app runs: every open file
        // picks its pack again. (This one may come straight from the hub: it gives nobody the
        // keyboard.)
        subscriptions.push(cx.subscribe(&crate::hub::hub(cx), |area, _, note: &Note, cx| {
            if matches!(note, Note::PacksChanged) {
                area.packs_changed(cx);
            }
        }));
        let mut language = None;
        if let Some(root) = &root {
            let packs = cx.try_global::<PackStore>().map(|store| store.0.clone()).unwrap_or_default();
            let lang = cx.new(|cx| Language::new(root.clone(), packs, cx));
            subscriptions.push(cx.subscribe(&lang, |area, _, event: &LanguageEvent, cx| {
                let (path, items) = match event {
                    LanguageEvent::Diagnostics { path, items } => (path, items),
                    LanguageEvent::Suggestions { id, found } => return area.suggestions_came(*id, found.clone(), cx),
                    LanguageEvent::Definition { id, targets } => return area.definition_came(*id, targets.clone(), cx),
                    LanguageEvent::Stopped { files } => return area.helper_stopped(files, cx),
                    // The other answers are for the blocks that asked.
                    LanguageEvent::Outline { .. } | LanguageEvent::Help { .. } => return,
                };
                if let Some(tab) = area.tabs.iter().find(|t| t.editor.read(cx).path.as_deref() == Some(path)) {
                    tab.editor.update(cx, |e, cx| {
                        let diagnostics = to_editor_diagnostics(&e.buffer, items);
                        e.set_diagnostics(diagnostics, cx);
                    });
                }
                cx.notify();
            }));
            // A helper is there now, or gone: that decides whether names can be clicked.
            subscriptions.push(cx.observe(&lang, |_, _, cx| cx.notify()));
            language = Some(lang);
        }
        let find = FindBar::new(cx);
        Self { root, language, tabs: Vec::new(), active: 0, message: None, close_armed: None, run_waits: None, disk_looks: 0, find, names: Default::default(), focus: cx.focus_handle(), _subscriptions: subscriptions }
    }

    /// The language servers of the open files, for the blocks that ask them something. None
    /// when the window has no folder.
    pub fn language(&self) -> Option<&Entity<Language>> {
        self.language.as_ref()
    }

    // ---- what the shell asks ----

    /// For the title bar: the active file's name and folder. None when no tab is open.
    pub fn heading(&self, cx: &App) -> Option<Heading> {
        let editor = self.active_editor()?.read(cx);
        let (name, detail) = match &editor.path {
            Some(p) => (display_name(p), p.parent().map(crate::paths::folder_words).unwrap_or_default()),
            None => ("Untitled".to_string(), String::new()),
        };
        Some(Heading { name, detail, unsaved: editor.is_dirty() })
    }

    /// The packs were read again: every open file picks its pack again, and the language
    /// helper learns of the new packs.
    fn packs_changed(&mut self, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            tab.editor.update(cx, |editor, cx| editor.packs_changed(cx));
        }
        let packs = cx.try_global::<PackStore>().map(|store| store.0.clone()).unwrap_or_default();
        let Some(language) = self.language.clone() else { return cx.notify() };
        // Files whose pack now names another helper have left the old one. What that one
        // found in them is taken off the screen, since nobody will ever take it back. It is
        // said the way a server says it, with an empty list for each such file, so that
        // everyone who shows findings (this block's tabs, the Problems block) clears them.
        language.update(cx, |language, cx| {
            for path in language.set_packs(packs) {
                cx.emit(LanguageEvent::Diagnostics { path, items: Vec::new() });
            }
        });
        // Then every open file that should be on a helper and is on none is opened on it: the
        // files that moved, and files whose language only now has a helper.
        self.open_on_helpers(cx);
        cx.notify();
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

    /// A command from a key or a menu. The editor block takes all of them, except the find
    /// commands while no file is open.
    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match command {
            Command::Find | Command::Replace | Command::FindNext | Command::FindPrevious => return self.find_command(&command, window, cx),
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
            Command::Language(name) => self.use_language(&name, cx),
            Command::Pack(name) => self.run_pack_command(&name, window, cx),
            Command::OpenPath(path, line) => {
                // The file is in front now, if it could be opened: go to the line asked for.
                if let (Some(editor), Some(line)) = (self.open_in_front(&path, window, cx), line) {
                    editor.update(cx, |editor, cx| editor.go_to_line(line, cx));
                }
            }
            Command::OpenPlace(path, place) => self.open_place(&path, place, window, cx),
            Command::GoToDefinition => self.go_to_definition(cx),
            Command::GoBack => self.go_back(window, cx),
            Command::ProgramEnded => {
                self.after_command(window, cx);
                self.look_for_helpers_again(cx);
                // Not taken: every block is to hear of it.
                return false;
            }
            // Not for this block: whoever runs programs stops them, and the Search block looks
            // through all files.
            Command::Stop | Command::FindInFiles => return false,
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
        // The pack is the tab's own: a language chosen by hand decides the commands too.
        let request = match run::lookup_in(editor.read(cx).pack(), name, &path, self.root.as_deref()) {
            Lookup::Found(request) => request,
            Lookup::Missing(why) | Lookup::Broken(why) => {
                self.show(why, true, cx);
                return;
            }
        };
        // The program reads the file from disk, so what is on screen is written there first.
        if editor.read(cx).is_dirty() {
            self.save_editor(editor.clone(), window, cx);
            let save_waits = self.tabs.iter().any(|tab| tab.editor == editor && tab.save_waits);
            if editor.read(cx).is_dirty() && !save_waits {
                return; // the save failed and has said so
            }
        }
        // The save may have set commands going on this file ("on save: format"). The program
        // must not read the file while they are writing it, so it starts when they are done.
        // Whether there are any is only known once the note about the save has gone round;
        // that is why the look happens a moment later and not here.
        self.run_waits = Some(request);
        cx.spawn(async move |area, cx| {
            let _ = area.update(cx, |area, cx| area.run_what_waits(cx));
        })
        .detach();
    }

    /// Starts the program that was asked for, unless its file is still being saved or worked
    /// on by the commands that run on save.
    fn run_what_waits(&mut self, cx: &mut Context<Self>) {
        let Some(request) = &self.run_waits else { return };
        if let Some(file) = &request.file {
            let save_waits = self.tabs.iter().any(|tab| tab.save_waits && tab.editor.read(cx).path.as_deref() == Some(file.as_path()));
            if save_waits || quiet::is_busy(file, cx) {
                return;
            }
        }
        if let Some(request) = self.run_waits.take() {
            hub::post(Note::RunCommand(request), cx);
        }
    }

    /// A program has ended. It may have changed files that are open here; and a save or a run
    /// that waited for it can go ahead.
    fn after_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The program is gone, so what it wrote is whole.
        self.follow_disk(true, cx);
        let ready: Vec<Entity<EditorView>> = self
            .tabs
            .iter()
            .filter(|tab| tab.save_waits && !tab.editor.read(cx).path.as_deref().is_some_and(|path| quiet::is_busy(path, cx)))
            .map(|tab| tab.editor.clone())
            .collect();
        for editor in ready {
            self.save_editor(editor, window, cx);
        }
        // A save just made may set commands going again; that is known only once its note has
        // gone round. So the run that waits is looked at a moment later, not here.
        cx.spawn(async move |area, cx| {
            let _ = area.update(cx, |area, cx| area.run_what_waits(cx));
        })
        .detach();
    }

    /// Looks whether another program changed the open files on disk, and shows the new text
    /// of those that have no unsaved text here. `settled` says the writing is known to be over.
    fn follow_disk(&mut self, settled: bool, cx: &mut Context<Self>) {
        let (mut kept, mut unsettled) = (Vec::new(), false);
        for tab in &self.tabs {
            if tab.save_waits {
                // Its text is about to be written over whatever is on disk now.
                tab.editor.update(cx, |editor, _| editor.accept_disk());
                continue;
            }
            match tab.editor.update(cx, |editor, cx| editor.follow_disk(settled, cx)) {
                DiskChange::Conflict => kept.extend(tab.editor.read(cx).path.as_deref().map(display_name)),
                DiskChange::Unsettled => unsettled = true,
                DiskChange::None | DiskChange::Reloaded => {}
            }
        }
        if !kept.is_empty() {
            self.show(format!("{} changed on disk; the unsaved text here is kept", kept.join(", ")), true, cx);
        }
        // A file that is still changing is looked at again in a moment, a few times at most.
        if unsettled && self.disk_looks < MOST_DISK_LOOKS {
            self.disk_looks += 1;
            cx.spawn(async move |area, cx| {
                cx.background_executor().timer(SETTLE).await;
                let _ = area.update(cx, |area, cx| area.follow_disk(false, cx));
            })
            .detach();
        } else {
            self.disk_looks = 0;
        }
        cx.notify();
    }

    /// The user has come back to the window this block is in: another program may have changed
    /// the open files meanwhile. It may also still be writing, so this look does not count as
    /// settled.
    pub fn came_back(&mut self, cx: &mut Context<Self>) {
        self.follow_disk(false, cx);
    }

    /// The saved files that are open in tabs, the one in front last (so that opening them
    /// again in this order leaves the same one in front).
    pub fn open_files(&self, cx: &App) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = self.tabs.iter().enumerate().filter(|(index, _)| *index != self.active).filter_map(|(_, tab)| tab.editor.read(cx).path.clone()).collect();
        files.extend(self.active_editor().and_then(|editor| editor.read(cx).path.clone()));
        files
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
        let (version, now) = (editor.read(cx).buffer.version(), editor.read(cx).buffer.snapshot());
        if let (Some(lang), Some(path)) = (&self.language, &path) {
            lang.update(cx, |l, _| l.opened(path, now));
            self.open_on_helpers(cx);
        }
        self.tabs.push(Tab { editor, sent_version: version, save_waits: false, _subscription: subscription });
        self.activate(self.tabs.len() - 1, window, cx);
    }

    /// Text or cursor changed in one editor: pass real text changes on to the language server.
    fn on_editor_event(&mut self, editor: Entity<EditorView>, event: &EditorEvent, cx: &mut Context<Self>) {
        match event {
            EditorEvent::Typed(letters) => return self.letters_typed(&editor, letters, cx),
            EditorEvent::TakenAway => return self.letters_taken_away(&editor, cx),
            EditorEvent::WantsSuggestions => return self.ask_for_suggestions(&editor, &lsp::Why::Asked, true, cx),
            EditorEvent::WantsDefinition => return self.go_to_definition(cx),
            EditorEvent::LeftOut(name) => return self.show(format!("{name} was put in, but a change that belongs to it (an import, say) could not be made: please add it by hand"), true, cx),
            EditorEvent::Changed | EditorEvent::Reloaded => {}
        }
        let id = editor.entity_id();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.editor.entity_id() == id) else { return };
        let e = editor.read(cx);
        let version = e.buffer.version();
        if version != tab.sent_version {
            tab.sent_version = version;
            if let (Some(lang), Some(path)) = (&self.language, e.path.clone()) {
                let text = e.buffer.snapshot();
                lang.update(cx, |l, _| l.changed(&path, text));
            }
            // An edit ends any pending "press again to discard" and clears old messages. Text
            // that came from disk is not an edit: what was just said about it must stay.
            if matches!(event, EditorEvent::Changed) {
                self.message = None;
                self.close_armed = None;
            }
        }
        cx.notify();
    }

    /// Shows tab `ix`, gives its editor the keyboard and tells the other blocks which file it is.
    pub fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix) else { return };
        self.active = ix;
        let editor = tab.editor.clone();
        self.close_all_suggestions(cx);
        // The find bar looks into the file in front, and only into that one.
        self.sync_find(cx);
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
            // With no file left there is nothing to find in. The bar is not kept waiting, to
            // pop up again with the next file that is opened.
            self.hide_find(cx);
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
    /// Uses the language of this name for the file in front (Language menu).
    fn use_language(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            self.show("No file is open to give a language to", true, cx);
            return;
        };
        match crate::packs::pack_named(name, cx) {
            Some(pack) => {
                editor.update(cx, |editor, cx| editor.use_language(pack, cx));
                self.message = None;
                cx.notify();
            }
            None => self.show(format!("There is no language called {name} any more"), true, cx),
        }
    }

    /// The pack in use for the file at `path`: that of its tab when it is open (which may be
    /// a language chosen by hand), else what its ending gives.
    pub fn pack_of(&self, path: &Path, cx: &App) -> Option<std::sync::Arc<config::Pack>> {
        let open = self.tabs.iter().find(|tab| tab.editor.read(cx).path.as_deref() == Some(path));
        match open {
            Some(tab) => tab.editor.read(cx).pack(),
            None => crate::packs::pack_for(Some(path), cx),
        }
    }

    /// The path of the file in front, when it has one.
    pub fn front_path(&self, cx: &App) -> Option<PathBuf> {
        self.active_editor().and_then(|editor| editor.read(cx).path.clone())
    }

    /// The name of the language of the file in front; None when no pack covers it.
    pub fn front_language(&self, cx: &App) -> Option<String> {
        self.active_editor().and_then(|editor| editor.read(cx).pack_name())
    }

    /// The command that gets the language helper for the file in front, with the helper's
    /// name; or why there is nothing to get.
    pub fn helper_to_get(&self, cx: &App) -> Result<(String, String), String> {
        let path = self.front_path(cx).ok_or("Open a file of the language first")?;
        let Some(language) = &self.language else { return Err("Open a folder first: a language helper works on a project".into()) };
        let language = language.read(cx);
        if language.has_helper(&path) {
            return Err(format!("The helper for this file is running already ({})", language.status()));
        }
        language.how_to_get_helper(&path).ok_or_else(|| "This file's language names no helper, or its pack does not say how to get it (\"server_install\")".to_string())
    }

    /// The command that gets the helper for the file in front is about to run: a helper that
    /// had stopped is to be started again when it has ended.
    pub fn helper_is_being_got(&mut self, cx: &mut Context<Self>) {
        if let (Some(path), Some(language)) = (self.front_path(cx), self.language.clone()) {
            language.update(cx, |language, _| language.helper_is_being_got(&path));
        }
    }

    /// A program has ended that may have installed a language helper: helpers that were not
    /// there are looked for again, for every open file that wants one.
    fn look_for_helpers_again(&mut self, cx: &mut Context<Self>) {
        let Some(language) = self.language.clone() else { return };
        language.update(cx, |language, _| language.forget_missing());
        self.open_on_helpers(cx);
        cx.notify();
    }

    /// Hands every open file that wants a helper, and is on none, to its helper. After the
    /// packs changed, after a helper may have been installed, and after one that had stopped
    /// was started again for a file just opened.
    fn open_on_helpers(&self, cx: &mut Context<Self>) {
        let Some(language) = self.language.clone() else { return };
        for tab in &self.tabs {
            let Some(path) = tab.editor.read(cx).path.clone() else { continue };
            if language.read(cx).wants_opening(&path) {
                let text = tab.editor.read(cx).buffer.snapshot();
                language.update(cx, |language, _| language.open_again(&path, text));
            }
        }
    }

    /// Writes the active tab; an untitled one asks where with the native save panel.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else { return };
        self.save_editor(editor, window, cx);
    }

    /// Writes one tab's text to its file, asking for a name when it has none.
    fn save_editor(&mut self, editor: Entity<EditorView>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = editor.read(cx).path.clone() else {
            self.save_as(editor, window, cx);
            return;
        };
        // Commands that run after a save (a formatter, say) are still at work on this file.
        // They read its older text: a save now would be overwritten with their result. So the
        // save waits until they are done, and then writes the text as it is at that moment.
        let busy = quiet::is_busy(&path, cx);
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.editor == editor) {
            tab.save_waits = busy;
        }
        if busy {
            self.show("Saving as soon as the commands that run on save have finished", false, cx);
            return;
        }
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
                let old_path = editor.read(cx).path.clone();
                match editor.update(cx, |e, cx| e.save_as(path.clone(), cx)) {
                    Ok(()) => {
                        area.message = None;
                        // save_as wrote the file, so it now canonicalises fully; keep the tab on that form.
                        let path = canonical(&path);
                        editor.update(cx, |e, _| e.path = Some(path.clone()));
                        let text = editor.read(cx).buffer.snapshot();
                        if let Some(lang) = &area.language {
                            lang.update(cx, |l, _| {
                                // The file under its old name is no longer open here. Left open
                                // at the server, its names would count as declared twice.
                                if let Some(old) = old_path.as_ref().filter(|old| **old != path) {
                                    l.closed(old);
                                }
                                l.opened(&path, text)
                            });
                            area.open_on_helpers(cx);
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
        self.tell_can_jump(cx);
        // The find bar is shown over a file only. What it says about the places found is
        // worked out first, because asking may search the text.
        let find_label = (self.find.is_open() && self.active_editor().is_some()).then(|| self.find_label(cx));
        let theme = cx.global::<Theme>();
        let editor = div().flex_1().min_h_0().overflow_hidden().map(|area| match self.active_editor() {
            Some(editor) => area.child(editor.clone()),
            None => area.child(self.empty_hint(theme)),
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            // The find bar's keys (Enter, Escape) are taken here, before the text or an input
            // of the bar sees them.
            .capture_key_down(cx.listener(Self::find_keys))
            .child(self.tab_bar(theme, cx))
            .children(find_label.map(|label| self.find_bar(label, theme, cx)))
            .child(editor)
    }
}
