//! The window around the editors: title bar, file tree, tabs, status bar; opening, closing, saving.

use std::time::{Duration, Instant};
use crate::editor::{EditorEvent, EditorView};
use crate::language::{Language, LanguageEvent, to_editor_diagnostics};
use crate::packs::PackStore;
use crate::sidebar::{Sidebar, SidebarEvent};
use crate::theme::Theme;
use crate::{CloseTab, NewFile, NextTab, OpenFile, PrevTab, Quit, Save};
use gpui::{
    Context, Entity, EntityId, FocusHandle, Focusable, FontWeight, PathPromptOptions, Subscription, Window, div,
    prelude::*, px,
};
use std::path::{Path, PathBuf};

/// One open file: its editor and the last text version the language server was told about.
pub struct Tab {
    pub editor: Entity<EditorView>,
    sent_version: u64,
    _subscription: Subscription,
}

/// A one-off line in the status bar (an error or a hint), cleared by the next edit or save.
struct Message {
    text: String,
    is_error: bool,
}

pub struct Shell {
    /// The project folder shown on the left; None when the window has no folder.
    root: Option<PathBuf>,
    sidebar: Option<Entity<Sidebar>>,
    language: Option<Entity<Language>>,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    message: Option<Message>,
    /// The dirty tab whose close was refused once; closing it again discards its changes.
    close_armed: Option<(EntityId, Instant)>,
    /// Quit was refused once because of unsaved tabs; the next Quit goes through.
    quit_armed: Option<Instant>,
    /// Holds focus (and so receives the actions) when no tab is open.
    focus: FocusHandle,
    window_title: String,
    _subscriptions: Vec<Subscription>,
}

const UNSAVED_HINT: &str = "Unsaved changes: save (Cmd+S) or press Cmd+W again to discard";
/// "Press again to discard" only counts for this long; later the question is asked afresh.
const ASK_AGAIN_WITHIN: Duration = Duration::from_secs(6);
const QUIT_HINT: &str = "Unsaved changes: save (Cmd+S), or quit or close again to discard them";

impl Shell {
    pub fn new(root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = vec![
            // Follow the system when it flips between light and dark.
            cx.observe_window_appearance(window, |_, window, cx| {
                cx.set_global(Theme::for_appearance(window.appearance()));
                cx.refresh_windows();
            }),
        ];
        let mut sidebar = None;
        let mut language = None;
        if let Some(root) = &root {
            let tree = cx.new(|cx| Sidebar::new(root.clone(), window, cx));
            subscriptions.push(cx.subscribe_in(&tree, window, |shell, _, event: &SidebarEvent, window, cx| {
                let SidebarEvent::Open(path) = event;
                shell.open_path(path.clone(), window, cx);
            }));
            sidebar = Some(tree);

            let packs = cx.try_global::<PackStore>().map(|store| store.0.clone()).unwrap_or_default();
            let lang = cx.new(|cx| Language::new(root.clone(), packs, cx));
            subscriptions.push(cx.subscribe(&lang, |shell, _, event: &LanguageEvent, cx| {
                let LanguageEvent::Diagnostics { path, items } = event;
                if let Some(tab) = shell.tabs.iter().find(|t| t.editor.read(cx).path.as_deref() == Some(path)) {
                    tab.editor.update(cx, |e, cx| {
                        let diagnostics = to_editor_diagnostics(&e.buffer, items);
                        e.set_diagnostics(diagnostics, cx);
                    });
                }
                cx.notify();
            }));
            language = Some(lang);
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The red close button asks first, like Cmd+Q. One window is the whole app, so a close
        // that goes through also quits (which stops the language server).
        let shell = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            let leave = shell.update(cx, |shell, cx| shell.may_leave(cx)).unwrap_or(true);
            if leave {
                cx.defer(|cx| cx.quit());
            }
            leave
        });
        Self {
            root,
            sidebar,
            language,
            tabs: Vec::new(),
            active: 0,
            message: None,
            close_armed: None,
            quit_armed: None,
            focus,
            window_title: String::new(),
            _subscriptions: subscriptions,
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
            self.quit_armed = None;
        }
        cx.notify();
    }

    /// Shows tab `ix`, focuses its editor and highlights its file in the tree.
    pub fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix) else { return };
        self.active = ix;
        let editor = tab.editor.clone();
        window.focus(&editor.focus_handle(cx), cx);
        let path = editor.read(cx).path.clone();
        if let Some(sidebar) = &self.sidebar {
            sidebar.update(cx, |s, cx| s.set_active(path, cx));
        }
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
            if let Some(sidebar) = &self.sidebar {
                sidebar.update(cx, |s, cx| s.set_active(None, cx));
            }
            cx.notify();
        } else {
            let next = if ix < self.active || self.active >= self.tabs.len() {
                self.active.saturating_sub(1)
            } else {
                self.active
            };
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

    pub fn show(&mut self, text: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        self.message = Some(Message { text: text.into(), is_error });
        cx.notify();
    }

    // ---- actions ----

    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active_editor().map(|e| e.entity_id()) {
            self.close_by_id(id, window, cx);
        }
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.is_empty() {
            self.activate((self.active + 1) % self.tabs.len(), window, cx);
        }
    }

    fn prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.is_empty() {
            self.activate((self.active + self.tabs.len() - 1) % self.tabs.len(), window, cx);
        }
    }

    fn new_file(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        self.add_tab("", None, window, cx);
    }

    /// Cmd+O: the native open panel; the chosen file opens in a tab.
    fn open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update_in(cx, |shell, window, cx| shell.open_path(path, window, cx)).ok();
        })
        .detach();
    }

    /// Cmd+S: writes the active tab; an untitled one asks where with the native save panel.
    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else { return };
        if editor.read(cx).path.is_none() {
            self.save_as(editor, window, cx);
            return;
        }
        match editor.update(cx, |e, cx| e.save(cx)) {
            Ok(()) => self.message = None,
            Err(err) => self.show(format!("Save failed: {err}"), true, cx),
        }
        cx.notify();
    }

    fn save_as(&mut self, editor: Entity<EditorView>, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.root.clone().unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let rx = cx.prompt_for_new_path(&dir, Some("untitled.py"));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            this.update_in(cx, |shell, _window, cx| {
                // The panel creates nothing; canonicalise through the (existing) parent folder.
                let path = canonical(&path);
                // Two tabs on one file would overwrite each other's saves.
                let taken = shell.tabs.iter().any(|t| t.editor != editor && t.editor.read(cx).path.as_deref() == Some(path.as_path()));
                if taken {
                    shell.show("That file is open in another tab; choose a different name", true, cx);
                    return;
                }
                match editor.update(cx, |e, cx| e.save_as(path.clone(), cx)) {
                    Ok(()) => {
                        shell.message = None;
                        // save_as wrote the file, so it now canonicalises fully; keep the tab on that form.
                        let path = canonical(&path);
                        editor.update(cx, |e, _| e.path = Some(path.clone()));
                        let text = editor.read(cx).buffer.text();
                        if let Some(lang) = &shell.language {
                            lang.update(cx, |l, _| l.opened(&path, &text));
                        }
                        if let Some(sidebar) = &shell.sidebar {
                            sidebar.update(cx, |s, cx| {
                                s.refresh(cx);
                                s.set_active(Some(path.clone()), cx);
                            });
                        }
                    }
                    Err(err) => shell.show(format!("Save failed: {err}"), true, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Cmd+Q: refuses once while any tab has unsaved changes.
    fn quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
        if self.may_leave(cx) {
            cx.quit();
        }
    }

    /// Whether the app may go away now. With unsaved tabs the first ask is refused and says why;
    /// asking again right after goes through. Used by Cmd+Q and by the window's close button.
    pub fn may_leave(&mut self, cx: &mut Context<Self>) -> bool {
        let dirty = self.tabs.iter().any(|t| t.editor.read(cx).is_dirty());
        let asked = self.quit_armed.is_some_and(|at| at.elapsed() < ASK_AGAIN_WITHIN);
        if dirty && !asked {
            self.quit_armed = Some(Instant::now());
            self.show(QUIT_HINT, false, cx);
            return false;
        }
        true
    }

    // ---- bars ----

    /// Title bar: file name in ink, its folder in ink_3, an accent dot when unsaved.
    fn title_bar(&self, theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let editor = self.active_editor().map(|e| e.read(cx));
        let (name, folder) = match editor.and_then(|e| e.path.as_ref()) {
            Some(p) => (
                display_name(p),
                p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
            ),
            None if editor.is_some() => ("Untitled".to_string(), String::new()),
            None => (
                self.root.as_deref().map(display_name).unwrap_or_default(),
                self.root.as_ref().and_then(|r| r.parent()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
            ),
        };
        let dirty = editor.is_some_and(|e| e.is_dirty());
        div()
            .h(px(theme.bar_height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(theme.space(2.)))
            .pl(px(theme.traffic_width))
            .pr(px(theme.space(3.)))
            .bg(theme.panel)
            .border_b_1()
            .border_color(theme.line)
            .font_family(theme.ui_font)
            .text_size(px(theme.ui_size + 1.))
            .child(div().text_color(theme.ink).font_weight(FontWeight::MEDIUM).child(name))
            .child(div().text_color(theme.ink_3).text_size(px(theme.ui_size)).truncate().child(folder))
            .when(dirty, |bar| bar.child(div().size(px(theme.space(1.5))).rounded_full().bg(theme.accent)))
    }

    /// Status bar: cursor position, the problem under the cursor or a message, saved state.
    fn status_bar(&self, theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let bar = div()
            .h(px(theme.status_height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(theme.space(4.)))
            .px(px(theme.space(3.)))
            .bg(theme.panel)
            .border_t_1()
            .border_color(theme.line)
            .font_family(theme.ui_font)
            .text_size(px(theme.ui_size - 1.))
            .text_color(theme.ink_3);

        let editor = self.active_editor().map(|e| e.read(cx));
        // The middle slot: a message wins over the problem under the cursor.
        let middle = match (&self.message, editor.and_then(|e| e.diagnostic_at_cursor())) {
            (Some(m), _) => Some((m.text.clone(), if m.is_error { theme.err } else { theme.ink_2 })),
            (None, Some(d)) => Some((
                d.message.lines().next().unwrap_or_default().to_string(),
                if d.is_error { theme.err } else { theme.warn },
            )),
            (None, None) => None,
        };
        let middle = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .when_some(middle, |slot, (text, color)| slot.text_color(color).child(text));

        // Language server state, small on the right.
        let server = self.language.as_ref().map(|l| l.read(cx).status().to_string()).filter(|s| !s.is_empty());
        let server = div().flex_none().when_some(server, |d, s| d.child(s));

        let Some(editor) = editor else { return bar.child(middle).child(server) };
        let pos = editor.buffer.clamp(editor.cursor());
        // Column counted in characters, not bytes; both one-based for people.
        let line_text = editor.buffer.line(pos.line);
        let col = line_text.get(..pos.col.min(line_text.len())).map_or(pos.col, |s| s.chars().count());
        let saved = if editor.is_dirty() { "Unsaved" } else { "Saved" };
        bar.child(div().flex_none().child(format!("Ln {}, Col {}", pos.line + 1, col + 1)))
            .child(middle)
            .child(server)
            .child(div().flex_none().child(editor.language_name().to_string()))
            .child(div().flex_none().child(saved))
    }

    /// Shown in the editor area when no tab is open.
    fn empty_hint(&self, theme: &Theme) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family(theme.ui_font)
            .text_size(px(theme.ui_size))
            .text_color(theme.ink_3)
            .child(if self.sidebar.is_some() { "Open a file from the left" } else { "Open a file (Cmd+O)" })
    }
}

/// The one spelling of a path that the tree and the language server also use (macOS /tmp is
/// really /private/tmp). A file that does not exist yet is resolved through its parent folder.
pub fn canonical(path: &Path) -> PathBuf {
    if let Ok(p) = std::fs::canonicalize(path) {
        return p;
    }
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => std::fs::canonicalize(dir).map(|d| d.join(name)).unwrap_or_else(|_| path.to_path_buf()),
        _ => path.to_path_buf(),
    }
}

/// The file name of a path, for tabs and messages.
pub fn display_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned())
}

impl Focusable for Shell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keep the native window title (Mission Control, Window menu) on the active file.
        let title = match self.active_editor() {
            Some(e) => e.read(cx).path.as_deref().map(display_name).unwrap_or_else(|| "Untitled".into()),
            None => self.root.as_deref().map(display_name).unwrap_or_default(),
        };
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }

        let theme = cx.global::<Theme>();
        let editor_area = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .map(|area| match self.active_editor() {
                Some(editor) => area.child(editor.clone()),
                None => area.child(self.empty_hint(theme)),
            });
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(self.tab_bar(theme, cx))
            .child(editor_area);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::prev_tab))
            .on_action(cx.listener(Self::new_file))
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::quit))
            .child(self.title_bar(theme, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .when_some(self.sidebar.clone(), |row, sidebar| row.child(sidebar))
                    .child(main),
            )
            .child(self.status_bar(theme, cx))
    }
}
