//! One line to type in, for the inputs of a plugin's block.
//!
//! Simple on purpose: the cursor is always at the end. Typing adds to the text, Backspace takes
//! the last letter away (with Cmd, everything), Cmd+V pastes, and Enter hands the text over.
//!
//! Typed text comes from the system's text input, not from single key presses. That is what
//! makes accents, emoji and languages that are typed in several steps work, and it is the
//! same way the code editor takes its text.

use crate::theme::Theme;
use gpui::{Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, Pixels, Point, SharedString, TextRun, UTF16Selection, Window, canvas, div, font, prelude::*, px};
use std::ops::Range;

/// Enter was pressed; this is the text the line held.
pub struct Entered(pub String);

pub struct LineInput {
    text: String,
    /// Shown, faintly, while the line is empty.
    hint: String,
    /// Where text that is still being composed starts (an accent waiting for its letter, a
    /// word being picked in an input method). It is the end of the line, from this byte on.
    composing_from: Option<usize>,
    /// How wide the line was when it was last drawn.
    width: Option<Pixels>,
    pub focus: FocusHandle,
}

impl EventEmitter<Entered> for LineInput {}

impl LineInput {
    pub fn new(hint: &str, cx: &mut Context<Self>) -> Self {
        Self { text: String::new(), hint: hint.to_string(), composing_from: None, width: None, focus: cx.focus_handle() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = one_line(text);
        self.composing_from = None;
        cx.notify();
    }

    pub fn set_hint(&mut self, hint: &str) {
        self.hint = hint.to_string();
    }

    /// The keys that do something other than type. Everything else is left alone, so that it
    /// reaches the system's text input (letters) or the app's own keys (Cmd+S).
    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let with_command = key.modifiers.platform || key.modifiers.control;
        match key.key.as_str() {
            "enter" if self.composing_from.is_none() => cx.emit(Entered(self.text.clone())),
            "backspace" if with_command => self.text.clear(),
            "backspace" if self.composing_from.is_none() => {
                self.text.pop();
            }
            "v" if with_command => {
                if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.text.push_str(&one_line(&pasted));
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// The part of the text that a request from the system's text input is about: the range
    /// it names, else what is being composed, else the very end.
    fn part(&self, named: Option<Range<usize>>) -> Range<usize> {
        match (named, self.composing_from) {
            (Some(range), _) => byte_at(&self.text, range.start)..byte_at(&self.text, range.end),
            (None, Some(from)) => from.min(self.text.len())..self.text.len(),
            (None, None) => self.text.len()..self.text.len(),
        }
    }
}

/// Text for a single line: line ends and tabs become spaces.
fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// The system's text input counts in UTF-16 units; Rust text counts in bytes.
fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The byte at which the UTF-16 unit number `units` starts; past the end gives the length.
fn byte_at(text: &str, units: usize) -> usize {
    let mut seen = 0;
    for (byte, c) in text.char_indices() {
        if seen >= units {
            return byte;
        }
        seen += c.len_utf16();
    }
    text.len()
}

impl EntityInputHandler for LineInput {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let bytes = self.part(Some(range));
        actual.replace(utf16_len(&self.text[..bytes.start])..utf16_len(&self.text[..bytes.end]));
        Some(self.text[bytes].to_string())
    }

    /// The cursor is always at the end.
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let end = utf16_len(&self.text);
        Some(UTF16Selection { range: end..end, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composing_from.map(|from| utf16_len(&self.text[..from.min(self.text.len())])..utf16_len(&self.text))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing_from = None;
        cx.notify();
    }

    /// Text was typed (or a composed text is final).
    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let part = self.part(range);
        self.text.replace_range(part, &one_line(text));
        self.composing_from = None;
        cx.notify();
    }

    /// Text is being composed: it is shown, and replaced until it is final.
    fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        let part = self.part(range);
        let from = part.start;
        self.text.replace_range(part, &one_line(text));
        self.composing_from = if text.is_empty() { None } else { Some(from) };
        cx.notify();
    }

    /// Where the system may put its own little windows (the choices of an input method).
    fn bounds_for_range(&mut self, _: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(utf16_len(&self.text))
    }
}

impl Render for LineInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let focused = self.focus.is_focused(window);
        let empty = self.text.is_empty();
        // The caret: a thin bar after the text, only while the line has the keyboard.
        let caret = div().w(px(1.5)).h(px(theme.ui_size + 3.)).flex_none().bg(theme.caret);
        // The cursor is always at the end, so the end is what has to stay in view. When the
        // text is wider than the line, it is pushed to the right edge and its start is cut off.
        let pad = theme.space(2.);
        let run = TextRun { len: self.text.len(), font: font(theme.ui_font.clone()), color: theme.ink, background_color: None, underline: None, strikethrough: None };
        let text_width = window.text_system().shape_line(SharedString::from(self.text.clone()), px(theme.ui_size), &[run], None).width();
        let too_wide = self.width.is_some_and(|width| text_width + px(2. * pad + 4.) > width);
        // Nothing is drawn here: it is the place where this line tells the window that it
        // takes typed text while it has the keyboard, and where it learns how wide it is.
        let (line, focus) = (cx.entity(), self.focus.clone());
        let takes_text = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, line.clone()), cx);
                line.update(cx, |line, _| line.width = Some(bounds.size.width));
            },
        )
        .absolute()
        .inset_0();
        div()
            .id("line-input")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(|line, _, window, cx| window.focus(&line.focus, cx)))
            .relative()
            .h(px(theme.row_height + 2.))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .px(px(pad))
            .rounded(px(theme.space(1.)))
            .border_1()
            .border_color(if focused { theme.accent } else { theme.line })
            .bg(theme.hover)
            .overflow_hidden()
            .whitespace_nowrap()
            .when(too_wide, |line| line.justify_end())
            .child(takes_text)
            .when(!empty, |line| line.child(div().flex_none().text_color(theme.ink).child(self.text.clone())))
            .when(focused, |line| line.child(caret))
            .when(empty, |line| line.child(div().text_color(theme.ink_3).child(self.hint.clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::{byte_at, one_line, utf16_len};

    #[test]
    fn pasted_text_becomes_one_line() {
        assert_eq!(one_line("Buy milk\nCall\tRavi\r\n"), "Buy milk Call Ravi  ");
        assert_eq!(one_line("plain"), "plain");
    }

    #[test]
    fn places_counted_by_the_system_are_found_in_the_text() {
        // "é" is one unit and two bytes; "😀" is two units and four bytes.
        let text = "aé😀b";
        assert_eq!(utf16_len(text), 5);
        assert_eq!([0, 1, 2, 4, 5, 9].map(|units| byte_at(text, units)), [0, 1, 3, 7, 8, 8]);
    }
}
