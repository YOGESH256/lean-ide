//! The find bar: a slim strip between the tabs and the text, for finding and replacing in the
//! file in front.
//!
//! It belongs to the editor block. The block keeps what the bar holds (`FindBar`); the editor
//! in front is told what is looked for and does the looking in its own text (`editor.rs`); the
//! search itself is in the `text` crate. Here are the strip, its keys and its buttons.

use crate::blocks::Command;
use crate::editor_area::EditorArea;
use crate::line_input::LineInput;
use crate::theme::Theme;
use gpui::{App, Context, Div, Entity, EntityId, KeyDownEvent, MouseButton, Stateful, Subscription, Window, actions, div, prelude::*, px};
use text::find::{Go, Query, grouped};

// The four commands, as the keys and the menus send them. Like Save and its friends they are
// for the window as a whole: the app passes them to the shell, and the shell to the editor
// block (see `menus.rs`).
actions!(lean, [Find, Replace, FindNext, FindPrevious]);

/// How wide the two inputs are, in pixels, and how narrow they may get when the block is.
const FIELD_WIDTH: f32 = 320.0;
const FIELD_LEAST: f32 = 96.0;
/// Room kept for the count, so that the arrows after it do not jump about while it changes
/// from "3 of 12" to "12 of 12".
const COUNT_WIDTH: f32 = 84.0;

/// What the editor block remembers for its find bar.
pub struct FindBar {
    /// What is looked for, and what to put in its place.
    find_input: Entity<LineInput>,
    replace_input: Entity<LineInput>,
    /// The bar is on screen. The inputs and the switches keep what they hold while it is
    /// not, which is how Cmd+G still knows what to look for after the bar was closed.
    open: bool,
    /// The second line, for replacing, is shown too.
    with_replace: bool,
    /// The two switches: capital letters must be the same ("Aa"), and whole words only.
    exact_case: bool,
    whole_word: bool,
    /// The find input's text as it was last searched for. The input says "something changed"
    /// for more than its text (a click, a selection): only a new text is a new search.
    searched: String,
    /// What Replace All had to say, shown in the place of the count.
    said: Option<Said>,
    _subscription: Subscription,
}

/// A line said in the place of the count ("Replaced 12"). It is about one text as it was at
/// one moment: as soon as that text changes, or another file comes to the front, the count is
/// shown again.
struct Said {
    text: String,
    editor: EntityId,
    version: u64,
}

/// The two switches of the bar.
#[derive(Clone, Copy)]
enum Switch {
    ExactCase,
    WholeWord,
}

impl FindBar {
    pub fn new(cx: &mut Context<EditorArea>) -> Self {
        let find_input = cx.new(|cx| LineInput::new("Find", cx));
        let replace_input = cx.new(|cx| LineInput::new("Replace", cx));
        // Places are found while the person types: every letter, not only on Enter.
        let subscription = cx.observe(&find_input, |area, _, cx| area.find_text_changed(cx));
        Self { find_input, replace_input, open: false, with_replace: false, exact_case: false, whole_word: false, searched: String::new(), said: None, _subscription: subscription }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// What is looked for right now. None while the find input is empty: an empty text is
    /// found nowhere, and nothing is marked.
    fn query(&self, cx: &App) -> Option<Query> {
        let text = self.find_input.read(cx).text();
        (!text.is_empty()).then(|| Query { text: text.to_string(), exact_case: self.exact_case, whole_word: self.whole_word })
    }
}

impl EditorArea {
    /// One of the four find commands, from a key or a menu. They act on the file in front.
    /// Returns false when there is none: then nothing happens, and the block does not claim
    /// the command.
    pub(crate) fn find_command(&mut self, command: &Command, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.active_editor().is_none() {
            return false;
        }
        match command {
            Command::Find => self.open_find(false, window, cx),
            Command::Replace => self.open_find(true, window, cx),
            Command::FindNext => self.find_go(Go::Next, cx),
            Command::FindPrevious => self.find_go(Go::Previous, cx),
            _ => return false,
        }
        true
    }

    /// Opens the bar (or goes back into it when it is open), with its second line when that
    /// was asked for.
    fn open_find(&mut self, asked_to_replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else { return };
        let in_find_input = self.find.find_input.read(cx).focus.is_focused(window);
        let in_bar = in_find_input || self.find.replace_input.read(cx).focus.is_focused(window);
        // One line of selected text becomes what is looked for. Not when the keyboard is in
        // the bar already: the selection is then the place just found, and taking it would
        // swap the typed "name" for the "Name" it was found as.
        let seed = if in_bar { None } else { editor.read(cx).selected_line() };
        let seeded = seed.is_some();
        // The second line is there when it was asked for. Cmd+F does not take it away from a
        // bar that shows it; a bar that is opened anew with Cmd+F has one line.
        let with_replace = asked_to_replace || (self.find.open && self.find.with_replace);
        if !self.find.open || with_replace != self.find.with_replace {
            // The bar takes its room from the text below it. What the person was looking at
            // (the line with the cursor, often the very text now looked for) must not slip
            // out at the bottom.
            editor.update(cx, |editor, cx| editor.keep_cursor_in_view(cx));
        }
        self.find.with_replace = with_replace;
        self.find.open = true;
        self.find.said = None;
        if let Some(text) = seed {
            // The input says that its text changed, and that starts the search.
            self.find.find_input.update(cx, |input, cx| input.set_text(&text, cx));
        }
        self.sync_find(cx);
        // The keyboard goes to the find input. Asked for replacing, it goes on to the second
        // input when what to look for is settled already: it came from the selection, or the
        // person was just typing it.
        let input = if asked_to_replace && (seeded || in_find_input) { self.find.replace_input.clone() } else { self.find.find_input.clone() };
        // Its text is selected, so that typing puts a new one in its place.
        input.update(cx, |input, cx| input.select_all(cx));
        let keyboard = input.read(cx).focus.clone();
        window.focus(&keyboard, cx);
        // The command may have come while another window of the app had the keyboard (a block
        // in a window of its own). What is typed next is meant for the bar, so its window
        // comes to the front. The rule in `floating.rs` that lets a window take the keyboard
        // does not cover this: it acts only when the keyboard moved inside the window (here
        // the input may have had it all along), and it holds back when the window would lie
        // over the one being worked in (here the person asked for the bar).
        if !window.is_window_active() {
            window.activate_window();
        }
        cx.notify();
    }

    /// Closes the bar and gives the keyboard back to the text. The place that was gone to
    /// stays selected there.
    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_find(cx);
        self.focus_now(window, cx);
    }

    /// Takes the bar off the screen, and the marks out of the text, without touching the
    /// keyboard.
    pub(crate) fn hide_find(&mut self, cx: &mut Context<Self>) {
        self.find.open = false;
        self.find.said = None;
        self.sync_find(cx);
        cx.notify();
    }

    /// Tells the editors what is looked for: the one in front gets the bar's text and
    /// switches (and marks the places while the bar is open), the others nothing. Telling an
    /// editor what it already knows costs nothing, so this is simply called whenever the bar
    /// or the tab in front may have changed.
    pub(crate) fn sync_find(&mut self, cx: &mut Context<Self>) {
        let query = self.find.query(cx);
        let open = self.find.open;
        for (ix, tab) in self.tabs.iter().enumerate() {
            let in_front = ix == self.active;
            let query = if in_front { query.clone() } else { None };
            tab.editor.update(cx, |editor, cx| editor.set_search(query, in_front && open, cx));
        }
    }

    /// The find input said that something about it changed. When that is its text, the new
    /// text is searched for, and the first place at the cursor or after it is gone to.
    fn find_text_changed(&mut self, cx: &mut Context<Self>) {
        let text = self.find.find_input.read(cx).text().to_string();
        if text == self.find.searched {
            return;
        }
        self.find.searched = text;
        self.find_anew(cx);
    }

    /// What is looked for has changed (the text or a switch): search, and go to the first
    /// place at the cursor or after it, so that it is seen while the person still types.
    fn find_anew(&mut self, cx: &mut Context<Self>) {
        self.find.said = None;
        self.sync_find(cx);
        if self.find.open
            && let Some(editor) = self.active_editor().cloned()
        {
            editor.update(cx, |editor, cx| editor.find_go(Go::FromCursor, cx));
        }
        cx.notify();
    }

    /// Goes to the next or the previous place in the file in front. Also with the bar
    /// closed: what was last looked for is still in its input.
    fn find_go(&mut self, go: Go, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else { return };
        self.find.said = None;
        self.sync_find(cx);
        editor.update(cx, |editor, cx| editor.find_go(go, cx));
        cx.notify();
    }

    /// The Replace button: the place the cursor is on gets the new text and the next place
    /// is gone to. A place the cursor is not on is only gone to, and replaced on the next
    /// press.
    fn replace_one(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else { return };
        let with = self.find.replace_input.read(cx).text().to_string();
        self.find.said = None;
        self.sync_find(cx);
        editor.update(cx, |editor, cx| editor.replace_found(&with, cx));
        cx.notify();
    }

    /// The Replace All button: every place gets the new text in one step, and the place of
    /// the count says how many that was.
    fn replace_all(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else { return };
        let with = self.find.replace_input.read(cx).text().to_string();
        self.sync_find(cx);
        let count = editor.update(cx, |editor, cx| editor.replace_all_found(&with, cx));
        // With nothing replaced the count already says it: "No results".
        self.find.said = (count > 0).then(|| Said { text: format!("Replaced {}", grouped(count)), editor: editor.entity_id(), version: editor.read(cx).buffer.version() });
        cx.notify();
    }

    fn flip_find_switch(&mut self, switch: Switch, cx: &mut Context<Self>) {
        match switch {
            Switch::ExactCase => self.find.exact_case = !self.find.exact_case,
            Switch::WholeWord => self.find.whole_word = !self.find.whole_word,
        }
        self.find_anew(cx);
    }

    /// The keys of the bar. They are looked at on their way down to whatever has the
    /// keyboard, before it sees them: an input would take Enter for itself.
    pub(crate) fn find_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find.open {
            return;
        }
        let (find_input, replace_input) = (self.find.find_input.clone(), self.find.replace_input.clone());
        let in_find_input = find_input.read(cx).focus.is_focused(window);
        let in_replace_input = replace_input.read(cx).focus.is_focused(window);
        let in_bar = in_find_input || in_replace_input;
        // While a letter is still being put together (an accent, an input method), Enter and
        // Escape belong to that.
        let composing = find_input.read(cx).is_composing() || replace_input.read(cx).is_composing();
        let held = event.keystroke.modifiers;
        let nothing_held_but_shift = !held.platform && !held.control && !held.alt;
        match event.keystroke.key.as_str() {
            // Escape closes the bar, also from the text.
            "escape" if nothing_held_but_shift && !held.shift && !composing => self.close_find(window, cx),
            "enter" if in_bar && nothing_held_but_shift && !composing => {
                if held.shift {
                    self.find_go(Go::Previous, cx);
                } else if in_replace_input {
                    self.replace_one(cx);
                } else {
                    self.find_go(Go::Next, cx);
                }
            }
            // Tab goes from one input to the other. With one input it does nothing, which is
            // still better than the gap it would type.
            "tab" if in_bar && nothing_held_but_shift => {
                if self.find.with_replace {
                    let other = if in_find_input { &replace_input } else { &find_input };
                    let keyboard = other.read(cx).focus.clone();
                    window.focus(&keyboard, cx);
                }
            }
            // The inputs have no undo of their own. Cmd+Z in the bar takes back the last
            // change of the text, so that a Replace All can be undone right where it was asked
            // for; with Shift it makes the change again.
            "z" if in_bar && held.platform && !held.control && !held.alt => {
                if let Some(editor) = self.active_editor().cloned() {
                    editor.update(cx, |editor, cx| if held.shift { editor.redo_step(cx) } else { editor.undo_step(cx) });
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// What stands in the place of the count, and whether it is bad news (nothing found).
    /// Asking may search the text, when it has changed since the last time; that is why this
    /// is worked out before the bar is drawn and handed to `find_bar`.
    pub(crate) fn find_label(&mut self, cx: &mut Context<Self>) -> (String, bool) {
        let Some(editor) = self.active_editor().cloned() else { return (String::new(), false) };
        if let Some(said) = &self.find.said
            && said.editor == editor.entity_id()
            && said.version == editor.read(cx).buffer.version()
        {
            return (said.text.clone(), false);
        }
        // With an empty find input nothing is looked for, and there is nothing to say.
        editor.update(cx, |editor, _| editor.found_label()).unwrap_or_default()
    }

    /// The strip itself. On the left the inputs, one under the other; beside each its
    /// buttons. The inputs are one column, so they are always as wide as each other, however
    /// narrow the block is.
    pub(crate) fn find_bar(&self, (label, nothing_found): (String, bool), theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let find = &self.find;
        // A line of the bar is as high as the inputs in it (see `LineInput`). With the room
        // above and below, the bar with one line is as high as the tab bar over it.
        let line_h = theme.row_height + 2.;
        let room = ((theme.tab_height - line_h) / 2.).max(theme.space(0.5));
        let between_lines = theme.space(1.);
        let line = || div().h(px(line_h)).flex_none().flex().items_center().gap(px(theme.space(1.5)));

        // The inputs give way first when the block is narrow; the buttons keep their size.
        let inputs = div()
            .w(px(FIELD_WIDTH))
            .min_w(px(FIELD_LEAST))
            .flex_shrink_1()
            .flex()
            .flex_col()
            .gap(px(between_lines))
            .child(find.find_input.clone())
            .children(find.with_replace.then(|| find.replace_input.clone()));

        let count = div()
            .flex_none()
            .min_w(px(COUNT_WIDTH))
            .px(px(theme.space(1.)))
            .whitespace_nowrap()
            .text_color(if nothing_found { theme.err } else { theme.ink_2 })
            .child(label);
        let find_line = line()
            .child(switch("find-exact-case", "Aa", find.exact_case, theme).on_click(cx.listener(|area, _, _, cx| area.flip_find_switch(Switch::ExactCase, cx))))
            .child(switch("find-whole-word", "Word", find.whole_word, theme).on_click(cx.listener(|area, _, _, cx| area.flip_find_switch(Switch::WholeWord, cx))))
            .child(count)
            .child(tool("find-previous", "↑", theme).on_click(cx.listener(|area, _, _, cx| area.find_go(Go::Previous, cx))))
            .child(tool("find-next", "↓", theme).on_click(cx.listener(|area, _, _, cx| area.find_go(Go::Next, cx))))
            // The cross sits at the far right, like the one on a tab.
            .child(div().flex_1())
            .child(tool("find-close", "×", theme).on_click(cx.listener(|area, _, window, cx| area.close_find(window, cx))));
        let replace_line = find.with_replace.then(|| {
            line()
                .child(button("find-replace", "Replace", theme).on_click(cx.listener(|area, _, _, cx| area.replace_one(cx))))
                .child(button("find-replace-all", "Replace All", theme).on_click(cx.listener(|area, _, _, cx| area.replace_all(cx))))
        });
        // The buttons take the rest of the strip (which puts the cross at its far end) and
        // are never squeezed.
        let buttons = div().flex_grow_1().flex_shrink_0().flex().flex_col().gap(px(between_lines)).child(find_line).children(replace_line);

        div()
            .id("find-bar")
            .flex_none()
            .flex()
            .flex_row()
            .gap(px(theme.space(1.5)))
            .px(px(theme.space(2.)))
            .py(px(room))
            .overflow_hidden()
            .bg(theme.panel)
            .border_b_1()
            .border_color(theme.line)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            // A press on a button or on the strip must leave the keyboard where it is. Without
            // this the block behind the strip would take it, and the next letter typed would
            // go nowhere.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(inputs)
            .child(buttons)
    }
}

/// One of the two switches. It is lit while it is on.
fn switch(id: &'static str, label: &'static str, on: bool, theme: &Theme) -> Stateful<Div> {
    let shape = div().id(id).flex_none().h(px(theme.row_height - 2.)).px(px(theme.space(1.5))).flex().items_center().rounded(px(theme.space(1.))).border_1();
    if on {
        shape.border_color(theme.accent).bg(theme.active).text_color(theme.ink).child(label)
    } else {
        shape.border_color(gpui::transparent_black()).text_color(theme.ink_3).hover(|style| style.bg(theme.hover).text_color(theme.ink)).child(label)
    }
}

/// A small sign to click: an arrow, the cross.
fn tool(id: &'static str, sign: &'static str, theme: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(theme.row_height - 2.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(theme.space(1.)))
        .text_color(theme.ink_2)
        .hover(|style| style.bg(theme.active).text_color(theme.ink))
        .child(sign)
}

/// A button with words on it, as high as the inputs beside it.
fn button(id: &'static str, label: &'static str, theme: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(theme.row_height + 2.))
        .px(px(theme.space(3.)))
        .flex()
        .items_center()
        .rounded(px(theme.space(1.)))
        .border_1()
        .border_color(theme.line)
        .text_color(theme.ink_2)
        .hover(|style| style.bg(theme.hover).text_color(theme.ink))
        .active(|style| style.bg(theme.active))
        .child(label)
}
