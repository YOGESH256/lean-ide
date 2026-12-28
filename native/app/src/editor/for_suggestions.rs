//! The list of suggestions under the cursor, as the text view has it: its keys, taking one,
//! and drawing it.
//!
//! What is suggested and when is worked out in the `suggest` crate; the language helper is
//! asked by the editor block (`editor_area/names.rs`), which hears from the text view that
//! letters were typed and brings the answers here.

use super::*;
use suggest::{Answered, Change, Placed, Room, Row, Spot};

/// How wide the list may be, in pixels, and how narrow.
const WIDEST: f32 = 520.0;
const NARROWEST: f32 = 200.0;
/// About how wide a letter of the code font is, as a part of the font size. The width of the
/// list is only guessed with it: what is longer is cut off with "…".
const LETTER: f32 = 0.62;

impl EditorView {
    // ---- what the editor block asks and tells ----

    /// Letters were typed. Says why the helper should be asked now, if it should.
    /// `wanted_sign`: the helper wants to be asked after what was typed.
    pub fn why_ask(&self, letters: &str, wanted_sign: bool) -> Option<lsp::Why> {
        // While a letter is still being put together (an accent, an input method) no word is
        // there yet; and a selection is no word that is being typed.
        if self.marked.is_some() || !self.selection.is_empty() {
            return None;
        }
        self.suggesting.typed(letters, wanted_sign, &self.buffer, self.buffer.clamp(self.cursor()))
    }

    /// The place to ask about: the cursor, with the word that is being typed there.
    pub fn suggestion_spot(&self) -> Spot {
        Spot::at(&self.buffer, self.cursor())
    }

    /// The helper was asked about `spot` for the reason `why`; its answer will have the number `id`.
    pub fn suggestions_asked(&mut self, id: u64, spot: Spot, why: &lsp::Why, by_hand: bool) {
        if by_hand {
            self.suggesting.asked_by_hand();
        }
        self.suggesting.asked(id, spot, why, by_hand);
    }

    /// Whether the answer with this number is for this text.
    pub fn waits_for_suggestions(&self, id: u64) -> bool {
        self.suggesting.waits_for(id)
    }

    /// The helper answered.
    pub fn take_suggestions(&mut self, id: u64, found: lsp::Suggestions, cx: &mut Context<Self>) -> Answered {
        let cursor = self.buffer.clamp(self.cursor());
        cx.notify();
        self.suggesting.answer(id, found, &self.buffer, cursor)
    }

    /// Why the helper should be asked again after its last answer, if it should: that was about
    /// fewer or more letters than there are now.
    pub fn more_suggestions_to_ask(&self) -> Option<lsp::Why> {
        self.suggesting.more_to_ask(&self.buffer, self.buffer.clamp(self.cursor()))
    }

    /// Puts the list away, and forgets a question that is still open. The text or the cursor
    /// changed in a way that has nothing to do with typing a word, or the keyboard is gone.
    pub fn close_suggestions(&mut self, cx: &mut Context<Self>) {
        if self.suggesting.shown().is_some() {
            cx.notify();
        }
        self.suggesting.close();
    }

    // ---- keys ----

    /// Ctrl+Space: asks for the list also where it does not come by itself.
    pub(super) fn ask_for_suggestions(&mut self, _: &ShowSuggestions, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::WantsSuggestions);
    }

    /// Escape closes the list. Without a list it is not for the text: whoever else wants the
    /// key (the find bar) gets it.
    pub(super) fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        if self.suggesting.shown().is_none() {
            return cx.propagate();
        }
        let cursor = self.buffer.clamp(self.cursor());
        self.suggesting.close_for_word(&self.buffer, cursor);
        cx.notify();
    }

    /// Up and Down move the mark while the list is shown. Returns whether it is.
    pub(super) fn step_suggestion(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let Some(list) = self.suggesting.shown_mut() else { return false };
        list.step(by);
        cx.notify();
        true
    }

    /// Enter and Tab take the marked suggestion while the list is shown. Returns whether the
    /// key was used up by that.
    ///
    /// When the word is there in full already, taking it would change nothing. Then Enter is
    /// an Enter: whoever typed `return total` to the end wants the next line, not to press
    /// the key twice.
    pub(super) fn take_marked(&mut self, is_enter: bool, cx: &mut Context<Self>) -> bool {
        let cursor = self.buffer.clamp(self.cursor());
        let Some(list) = self.suggesting.shown() else { return false };
        let Some(change) = list.taken(&self.buffer, cursor) else { return false };
        let name = list.rows(1).first().map(|row| row.suggestion.label.clone()).unwrap_or_default();
        self.close_suggestions(cx);
        let left_out = change.left_out;
        if !change.changes_nothing(&self.buffer) {
            self.make_change(change, cx);
        } else if !left_out {
            return !is_enter;
        }
        // Said after the change: an edit clears what the status bar said before it.
        if left_out {
            cx.emit(EditorEvent::LeftOut(name));
        }
        true
    }

    /// Puts a suggestion into the text, as an undo step of its own.
    fn make_change(&mut self, change: Change, cx: &mut Context<Self>) {
        change.make(&mut self.buffer);
        self.selection = Selection::at(self.buffer.clamp(change.cursor));
        self.goal_col = None;
        self.changed(cx);
    }

    // ---- drawing ----

    /// The list, placed at the word that is being typed. None while there is nothing to show,
    /// and before the text was drawn for the first time.
    pub(super) fn suggestion_list(&self, theme: &Theme, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let list = self.suggesting.shown()?;
        let bounds = self.last_bounds?;
        let editor = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let word = list.word();
        let across = self.layouts.iter().find(|(line, _)| *line == word.line).map_or(px(0.), |(_, shaped)| shaped.x_for_index(word.col));
        // The room between the edge of the list and its rows, on every side.
        let edge = theme.space(1.);
        let row_height = theme.line_height.max(theme.row_height);
        let room = Room {
            editor,
            word: (f32::from(self.text_x + across) - self.scroll_x, word.line as f32 * theme.line_height - self.scroll_y),
            line_height: theme.line_height,
            width: list_width(&list.rows(suggest::MOST_ROWS), theme).min(editor.0),
            row_height,
            frame: 2.0 * edge + 2.0,
        };
        let Placed { left, top, rows } = suggest::place(room, list.len());
        let rows = list.rows(rows).into_iter().map(|row| {
            let index = row.index;
            suggestion_row(&row, row_height, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, window, cx| {
                    // The keyboard stays in the text.
                    window.prevent_default();
                    cx.stop_propagation();
                    if let Some(list) = view.suggesting.shown_mut() {
                        list.mark(index);
                    }
                    view.take_marked(false, cx);
                }),
            )
        });
        let list = div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(room.width))
            .p(px(edge))
            .flex()
            .flex_col()
            // What lies under the list does not feel the pointer.
            .occlude()
            .cursor(CursorStyle::Arrow)
            // Solid, whatever the template lets shine through elsewhere: code would show
            // between the names.
            .bg(Hsla { a: 1.0, ..theme.raised })
            .border_1()
            .border_color(theme.line)
            .rounded(px(theme.control_radius))
            .shadow_md()
            .overflow_hidden()
            .children(rows);
        Some(list)
    }
}

/// One row: the name, what it is, and at the right a few words more.
fn suggestion_row(row: &Row, height: f32, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    let suggestion = row.suggestion;
    div()
        .id(("suggestion", row.index))
        .h(px(height))
        .flex_none()
        .px(px(theme.space(1.5)))
        .flex()
        .items_center()
        .gap(px(theme.space(2.)))
        .rounded(px(theme.control_radius.min(4.)))
        .whitespace_nowrap()
        .map(|shape| if row.marked { shape.bg(theme.selection) } else { shape.hover(|style| style.bg(theme.hover)) })
        .child(div().min_w_0().flex_shrink_1().truncate().font_family(theme.mono_font.clone()).text_size(px(theme.font_size)).text_color(theme.ink).child(suggestion.label.clone()))
        .child(div().flex_none().font_family(theme.ui_font.clone()).text_size(px(theme.ui_size - 1.)).text_color(theme.ink_3).child(suggestion.kind))
        .child(div().flex_1())
        .children(suggestion.detail.clone().map(|detail| {
            div().min_w_0().flex_shrink_1().truncate().font_family(theme.ui_font.clone()).text_size(px(theme.ui_size - 1.)).text_color(theme.ink_2).child(detail)
        }))
}

/// How wide the list should be for these rows, guessed from the number of letters in them.
fn list_width(rows: &[Row], theme: &Theme) -> f32 {
    let letters = |text: &str| text.chars().count() as f32;
    let width = |row: &Row| {
        let small = letters(row.suggestion.kind) + row.suggestion.detail.as_deref().map_or(0.0, letters);
        letters(&row.suggestion.label) * theme.font_size * LETTER + small * theme.ui_size * LETTER
    };
    let widest = rows.iter().map(width).fold(0.0, f32::max);
    (widest + theme.space(12.)).clamp(NARROWEST, WIDEST)
}
