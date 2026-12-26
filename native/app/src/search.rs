//! The Search block: find a text in every file of the project.
//!
//! Above, what to look for and two switches, as in the find bar; below, the places, grouped by
//! file. The looking itself is in the `search` crate and runs in the background: a large project
//! makes the list late, and nothing else. As soon as something else is looked for, the search
//! under way is told to stop and whatever it still finds is thrown away.

use crate::blocks::{BlockView, Command};
use crate::editor_area::EditorArea;
use crate::hub::{self, Note};
use crate::line_input::{Entered, LineInput};
use crate::theme::Theme;
// The crate that searches, not this module of the same name.
use ::search::{Results, Row, Stop};
use gpui::{AnyElement, Context, Div, Entity, MouseButton, ScrollStrategy, Stateful, Subscription, Task, UniformListScrollHandle, Window, actions, div, prelude::*, px, relative, uniform_list};
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;
use text::find::Query;

// As the keys and the menu send it; `menus.rs` passes it to the shell.
actions!(lean, [FindInFiles]);

/// How long after the last letter the search starts. Without the pause every letter of a word
/// would set off a search of the whole project.
const PAUSE: Duration = Duration::from_millis(250);
/// How strongly the found part of a line is tinted; the same as in the editor.
const FOUND_TINT: f32 = 0.22;

/// A search that is under way. Letting go of it stops it.
struct Going {
    stop: Stop,
    _task: Task<()>,
}

impl Drop for Going {
    fn drop(&mut self) {
        // The search runs on a thread of its own and would otherwise go on to its end.
        self.stop.ask();
    }
}

/// The two switches: capital letters must be the same ("Aa"), and whole words only.
#[derive(Clone, Copy)]
enum Switch {
    ExactCase,
    WholeWord,
}

pub struct SearchArea {
    /// The folder that is open in the window, if one is.
    root: Option<PathBuf>,
    /// The editor block: what is selected there can be what to look for.
    editor: Entity<EditorArea>,
    input: Entity<LineInput>,
    exact_case: bool,
    whole_word: bool,
    /// The input's text as it was last dealt with. The input says "something changed" for more
    /// than its text (a click, a selection).
    seen_text: String,
    /// Waits for the typing to stop, then starts the search.
    waiting: Option<Task<()>>,
    going: Option<Going>,
    /// What the last search found. It stays on screen while the next one is under way, so that
    /// the list does not flicker with every letter.
    results: Option<Results>,
    /// `results` as rows, and what to say about them. Worked out once, not for every drawing.
    rows: Vec<Row>,
    count: String,
    left_out: String,
    /// The row that was clicked last: where the person is in the list.
    chosen: Option<usize>,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl SearchArea {
    pub fn new(root: Option<PathBuf>, editor: Entity<EditorArea>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| LineInput::new("Find in all files", cx));
        let subscriptions = [
            cx.observe(&input, |area, _, cx| area.text_changed(cx)),
            // Enter: at once, and also for the same text again, since files may have changed.
            cx.subscribe(&input, |area, _, _: &Entered, cx| area.start(cx)),
        ];
        Self {
            root,
            editor,
            input,
            exact_case: false,
            whole_word: false,
            seen_text: String::new(),
            waiting: None,
            going: None,
            results: None,
            rows: Vec::new(),
            count: String::new(),
            left_out: String::new(),
            chosen: None,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    // ---- searching ----

    fn text_changed(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text();
        if text == self.seen_text {
            return;
        }
        self.seen_text = text.to_string();
        // Nobody wants the answer to the old question any more.
        self.going = None;
        if self.seen_text.is_empty() {
            self.start(cx);
            return;
        }
        self.waiting = Some(cx.spawn(async move |area, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = area.update(cx, |area, cx| area.start(cx));
        }));
        cx.notify();
    }

    /// Searches for what the input holds now, in place of any search under way.
    fn start(&mut self, cx: &mut Context<Self>) {
        self.waiting = None;
        self.going = None;
        self.seen_text = self.input.read(cx).text().to_string();
        cx.notify();
        let Some(root) = self.root.clone().filter(|_| !self.seen_text.is_empty()) else {
            self.take(None);
            return;
        };
        let query = Query { text: self.seen_text.clone(), exact_case: self.exact_case, whole_word: self.whole_word };
        let stop = Stop::default();
        let search = cx.background_executor().spawn({
            let stop = stop.clone();
            async move { ::search::search(&root, &query, &stop) }
        });
        let task = cx.spawn(async move |area, cx| {
            // Nothing comes back from a search that was stopped.
            let Some(results) = search.await else { return };
            let _ = area.update(cx, |area, cx| {
                area.going = None;
                area.take(Some(results));
                cx.notify();
            });
        });
        self.going = Some(Going { stop, _task: task });
    }

    /// Puts what was found (or nothing at all) in the place of the list.
    fn take(&mut self, results: Option<Results>) {
        self.rows = results.as_ref().map(Results::rows).unwrap_or_default();
        self.count = results.as_ref().map(Results::count_label).unwrap_or_default();
        self.left_out = results.as_ref().map(Results::left_out).unwrap_or_default();
        self.results = results;
        self.chosen = None;
        self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
    }

    fn flip(&mut self, switch: Switch, cx: &mut Context<Self>) {
        match switch {
            Switch::ExactCase => self.exact_case = !self.exact_case,
            Switch::WholeWord => self.whole_word = !self.whole_word,
        }
        self.start(cx);
    }

    /// Cmd+Shift+F: the keyboard goes to the input, and one line of selected text becomes what
    /// is looked for. As in the find bar, not when the keyboard is in the input already: then
    /// the person is typing what to look for.
    fn find_in_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typing_here = window.is_window_active() && self.input.read(cx).focus.is_focused(window);
        let selected = if typing_here { None } else { self.editor.read(cx).front_selected_line(cx) };
        if let Some(text) = selected.filter(|text| *text != self.seen_text) {
            self.input.update(cx, |input, cx| input.set_text(&text, cx));
            self.start(cx);
        }
        // Selected, so that typing puts a new text in its place.
        self.input.update(cx, |input, cx| input.select_all(cx));
        self.focus_now(window, cx);
        // The command may have come while another window of the app had the keyboard.
        if !window.is_window_active() {
            window.activate_window();
        }
    }

    /// A click on a place opens its file at that line; a click on a file, at its first place.
    fn click(&mut self, ix: usize, cx: &mut Context<Self>) {
        let (Some(root), Some(results), Some(row)) = (&self.root, &self.results, self.rows.get(ix)) else { return };
        let (file, place) = match *row {
            Row::File(file) => (file, 0),
            Row::Place(file, place) => (file, place),
        };
        let Some(hits) = results.files.get(file) else { return };
        let note = Note::OpenFile(root.join(&hits.path), hits.places.get(place).map(|place| place.line));
        self.chosen = Some(ix);
        cx.notify();
        // Which block opens it, this one does not know.
        hub::post(note, cx);
    }

    // ---- drawing ----

    fn draw_row(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let results = self.results.as_ref()?;
        let chosen = self.chosen == Some(ix);
        let line = div()
            .id(("search-row", ix))
            .w_full()
            .h(px(theme.row_height))
            .flex()
            .items_center()
            .px(px(theme.space(3.)))
            .when(chosen, |row| row.bg(theme.active))
            .when(!chosen, |row| row.hover(|style| style.bg(theme.hover)))
            .on_click(cx.listener(move |area, _, _, cx| area.click(ix, cx)));
        Some(match *self.rows.get(ix)? {
            Row::File(file) => {
                let hits = results.files.get(file)?;
                let name = hits.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let folder = hits.path.parent().map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default();
                // The name first and the folder after it, as in the Changes block: in a narrow
                // column the end of a path is what gets cut off, and that would be the name.
                line.gap(px(theme.space(2.)))
                    .child(div().min_w_0().truncate().text_color(theme.ink).child(name))
                    .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_3).child(folder))
                    .child(div().flex_none().text_color(theme.ink_3).child(hits.places.len().to_string()))
                    .into_any_element()
            }
            Row::Place(file, place) => {
                let place = results.files.get(file)?.places.get(place)?;
                // The found part is always in view, however narrow the block: what stands before
                // it gives way first, and from its left end; what comes after gets the rest.
                line.gap(px(theme.space(2.)))
                    .child(div().flex_none().min_w(px(theme.space(8.))).flex().justify_end().text_color(theme.ink_3).child(place.line.to_string()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_family(theme.mono_font.clone())
                            .text_color(theme.ink_2)
                            .child(div().min_w_0().flex().justify_end().overflow_hidden().child(div().flex_none().child(place.before.clone())))
                            .child(div().flex_none().max_w_full().overflow_hidden().rounded(px(2.)).bg(theme.warn.opacity(FOUND_TINT)).text_color(theme.ink).child(place.found.clone()))
                            .child(div().flex_1().min_w_0().overflow_hidden().child(place.after.clone())),
                    )
                    .into_any_element()
            }
        })
    }

    /// The input, and under it the switches with the count.
    fn draw_top(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let searching = self.waiting.is_some() || self.going.is_some();
        let count = if searching { "Searching…".to_string() } else { self.count.clone() };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(theme.space(1.)))
            .p(px(theme.space(2.)))
            .border_b_1()
            .border_color(theme.line)
            .child(self.input.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(theme.space(1.)))
                    .child(switch("search-exact-case", "Aa", self.exact_case, theme).on_click(cx.listener(|area, _, _, cx| area.flip(Switch::ExactCase, cx))))
                    .child(switch("search-whole-word", "Word", self.whole_word, theme).on_click(cx.listener(|area, _, _, cx| area.flip(Switch::WholeWord, cx))))
                    .child(div().flex_1().min_w_0().truncate().px(px(theme.space(1.))).text_color(theme.ink_2).child(count)),
            )
    }
}

/// One of the two switches, lit while it is on. It looks like those of the find bar.
fn switch(id: &'static str, label: &'static str, on: bool, theme: &Theme) -> Stateful<Div> {
    let shape = div().id(id).flex_none().h(px(theme.row_height - 2.)).px(px(theme.space(1.5))).flex().items_center().rounded(px(theme.control_radius)).border_1();
    if on {
        shape.border_color(theme.accent).bg(theme.active).text_color(theme.ink).child(label)
    } else {
        shape.border_color(gpui::transparent_black()).text_color(theme.ink_3).hover(|style| style.bg(theme.hover).text_color(theme.ink)).child(label)
    }
}

impl BlockView for SearchArea {
    fn command(&mut self, command: &Command, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if *command != Command::FindInFiles {
            return false;
        }
        self.find_in_files(window, cx);
        true
    }

    fn focus_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keyboard = self.input.read(cx).focus.clone();
        window.focus(&keyboard, cx);
    }
}

impl Render for SearchArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let top = self.draw_top(&theme, cx);
        // A few quiet words where the list would be, when there is no list.
        let hint = match (&self.root, &self.results) {
            (None, _) => Some("This window has no folder open, so there is nothing to search"),
            (_, None) => Some("Type what to find in the files of the project"),
            _ => None,
        };
        let list = match hint {
            Some(hint) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .justify_center()
                .p(px(theme.space(4.)))
                .child(div().w_full().text_center().text_color(theme.ink_3).child(hint))
                .into_any_element(),
            None => {
                // Only the rows in view are built: two thousand places cost no more than twenty.
                let rows = cx.processor(|area: &mut Self, range: Range<usize>, _window, cx| {
                    let theme = cx.global::<Theme>().clone();
                    range.filter_map(|ix| area.draw_row(ix, &theme, cx)).collect::<Vec<_>>()
                });
                uniform_list("search-rows", self.rows.len(), rows).track_scroll(&self.scroll).flex_1().min_h_0().into_any_element()
            }
        };
        // What the limits left out. It wraps, so that a narrow block still shows all of it, and
        // scrolls before it takes the list's room.
        let left_out = (!self.left_out.is_empty()).then(|| {
            div()
                .id("search-left-out")
                .flex_none()
                .max_h(relative(0.4))
                .overflow_y_scroll()
                .px(px(theme.space(3.)))
                .py(px(theme.space(1.5)))
                .border_t_1()
                .border_color(theme.line)
                .text_size(px(theme.ui_size - 1.))
                .text_color(theme.ink_3)
                .child(self.left_out.clone())
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.panel)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            // A press on a switch or a row must leave the keyboard where it is, as in the find
            // bar. The input takes it by itself.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(top)
            .child(list)
            .children(left_out)
    }
}
