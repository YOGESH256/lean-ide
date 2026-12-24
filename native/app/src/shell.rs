//! The shell: the window frame around the blocks.
//!
//! It draws the title bar and the status bar, lays the blocks out between them, passes commands
//! on, and asks before work is lost. It does not know what the blocks do: everything it shows
//! or decides comes from asking each block the questions in `blocks.rs`.

use crate::blocks::{Block, Command, EditorBlock, FilesBlock, StatusItem, Tone};
use crate::editor_area::EditorArea;
use crate::paths::display_name;
use crate::sidebar::Sidebar;
use crate::theme::Theme;
use crate::{CloseTab, NewFile, NextTab, OpenFile, PrevTab, Quit, Save};
use gpui::{Context, FocusHandle, Focusable, FontWeight, Subscription, Window, div, prelude::*, px};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A one-off line in the status bar from the shell itself, cleared when a block changes.
struct Message {
    text: String,
    is_error: bool,
}

pub struct Shell {
    /// The project folder; None when the window has no folder.
    root: Option<PathBuf>,
    /// The parts of the window, in the order they are laid out from left to right.
    blocks: Vec<Rc<dyn Block>>,
    message: Option<Message>,
    /// Quit was refused once because of unsaved work; asking again soon goes through.
    quit_armed: Option<Instant>,
    /// Holds the keyboard when no block wants it.
    focus: FocusHandle,
    window_title: String,
    _subscriptions: Vec<Subscription>,
}

/// "Ask again to discard" only counts for this long; later the question is asked afresh.
const ASK_AGAIN_WITHIN: Duration = Duration::from_secs(6);
const QUIT_HINT: &str = "Unsaved changes: save (Cmd+S), or quit or close again to discard them";

impl Shell {
    /// `first_tab` is the text and path of a file to show at once, if any.
    pub fn new(root: Option<PathBuf>, first_tab: Option<(String, Option<PathBuf>)>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = vec![
            // Follow the system when it flips between light and dark.
            cx.observe_window_appearance(window, |_, window, cx| {
                cx.set_global(Theme::for_appearance(window.appearance()));
                cx.refresh_windows();
            }),
        ];

        // The built-in blocks. (Which blocks, and where, will come from the template.)
        let mut blocks: Vec<Rc<dyn Block>> = Vec::new();
        if let Some(root) = &root {
            let tree = cx.new(|cx| Sidebar::new(root.clone(), window, cx));
            blocks.push(Rc::new(FilesBlock(tree)));
        }
        let area = cx.new(|cx| EditorArea::new(root.clone(), window, cx));
        if let Some((text, path)) = first_tab {
            area.update(cx, |area, cx| area.add_tab(&text, path, window, cx));
        }
        blocks.push(Rc::new(EditorBlock(area)));

        for block in &blocks {
            subscriptions.push(block.watch(cx));
        }
        // Any change in a block also ends a pending "quit again to discard".
        let focus = cx.focus_handle();
        match blocks.iter().find(|b| b.fills()) {
            Some(block) => block.focus(window, cx),
            None => window.focus(&focus, cx),
        }

        // The red close button asks first, like Cmd+Q. One window is the whole app, so a close
        // that goes through also quits (which stops the language servers).
        let shell = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            let leave = shell.update(cx, |shell, cx| shell.may_leave(cx)).unwrap_or(true);
            if leave {
                cx.defer(|cx| cx.quit());
            }
            leave
        });
        Self { root, blocks, message: None, quit_armed: None, focus, window_title: String::new(), _subscriptions: subscriptions }
    }

    /// Shows a line in the status bar until the next command.
    pub fn show(&mut self, text: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        self.message = Some(Message { text: text.into(), is_error });
        cx.notify();
    }

    /// Offers a command to the blocks in turn; the first that takes it ends the round.
    fn send(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        self.message = None;
        self.quit_armed = None;
        for block in self.blocks.clone() {
            if block.command(command, window, cx) {
                break;
            }
        }
        cx.notify();
    }

    /// Cmd+Q: refuses once while any block has unsaved work.
    fn quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
        if self.may_leave(cx) {
            cx.quit();
        }
    }

    /// Whether the app may go away now. With unsaved work the first ask is refused and says
    /// why; asking again right after goes through. Used by Cmd+Q, the Quit menu item and the
    /// window's close button.
    pub fn may_leave(&mut self, cx: &mut Context<Self>) -> bool {
        let unsaved = self.blocks.iter().any(|b| b.has_unsaved(cx));
        let asked = self.quit_armed.is_some_and(|at| at.elapsed() < ASK_AGAIN_WITHIN);
        if unsaved && !asked {
            self.quit_armed = Some(Instant::now());
            self.show(QUIT_HINT, false, cx);
            return false;
        }
        true
    }

    // ---- bars ----

    /// What the title bar says: the first block with a heading, else the project folder.
    fn heading(&self, cx: &Context<Self>) -> (String, String, bool) {
        if let Some(h) = self.blocks.iter().find_map(|b| b.heading(cx)) {
            return (h.name, h.detail, h.unsaved);
        }
        let name = self.root.as_deref().map(display_name).unwrap_or_default();
        let detail = self.root.as_ref().and_then(|r| r.parent()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        (name, detail, false)
    }

    /// Title bar: a name in ink, a detail in ink_3, an accent dot when work is unsaved.
    fn title_bar(&self, theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let (name, detail, unsaved) = self.heading(cx);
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
            .child(div().text_color(theme.ink_3).text_size(px(theme.ui_size)).truncate().child(detail))
            .when(unsaved, |bar| bar.child(div().size(px(theme.space(1.5))).rounded_full().bg(theme.accent)))
    }

    /// Status bar: every block's entries in order. The shell's own message, when there is one,
    /// takes the place of the entry that fills the middle.
    fn status_bar(&self, theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let mut items: Vec<StatusItem> = self.blocks.iter().flat_map(|b| b.status(cx)).collect();
        if !items.iter().any(|item| item.grow) {
            items.push(StatusItem { text: String::new(), tone: Tone::Quiet, grow: true });
        }
        if let Some(message) = &self.message {
            if let Some(middle) = items.iter_mut().find(|item| item.grow) {
                middle.text = message.text.clone();
                middle.tone = if message.is_error { Tone::Error } else { Tone::Normal };
            }
        }
        let entries = items.into_iter().map(|item| {
            let color = match item.tone {
                Tone::Quiet => theme.ink_3,
                Tone::Normal => theme.ink_2,
                Tone::Warn => theme.warn,
                Tone::Error => theme.err,
            };
            let entry = div().text_color(color).child(item.text);
            if item.grow { entry.flex_1().min_w_0().truncate() } else { entry.flex_none() }
        });
        div()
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
            .children(entries.collect::<Vec<_>>())
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keep the native window title (Mission Control, Window menu) on what the title bar says.
        let title = self.heading(cx).0;
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }

        let theme = cx.global::<Theme>();
        // The blocks side by side: one takes the space the others leave.
        let blocks = self.blocks.iter().map(|block| {
            let slot = div().h_full().child(block.view());
            if block.fills() { slot.flex_1().min_w_0() } else { slot.flex_none() }
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg)
            .track_focus(&self.focus)
            .on_action(cx.listener(|shell, _: &Save, window, cx| shell.send(Command::Save, window, cx)))
            .on_action(cx.listener(|shell, _: &CloseTab, window, cx| shell.send(Command::CloseTab, window, cx)))
            .on_action(cx.listener(|shell, _: &NextTab, window, cx| shell.send(Command::NextTab, window, cx)))
            .on_action(cx.listener(|shell, _: &PrevTab, window, cx| shell.send(Command::PrevTab, window, cx)))
            .on_action(cx.listener(|shell, _: &NewFile, window, cx| shell.send(Command::NewFile, window, cx)))
            .on_action(cx.listener(|shell, _: &OpenFile, window, cx| shell.send(Command::OpenFile, window, cx)))
            .on_action(cx.listener(Self::quit))
            .child(self.title_bar(theme, cx))
            .child(div().flex_1().min_h_0().flex().flex_row().children(blocks.collect::<Vec<_>>()))
            .child(self.status_bar(theme, cx))
    }
}
