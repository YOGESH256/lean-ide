//! The window around the editor: title bar above, status bar below.

use crate::editor::{EditorEvent, EditorView};
use crate::theme::Theme;
use crate::Save;
use gpui::{Context, Entity, FontWeight, Subscription, Window, div, prelude::*, px};

pub struct Shell {
    pub editor: Entity<EditorView>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(editor: Entity<EditorView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![
            // Redraw both bars whenever the text or cursor changes.
            cx.subscribe(&editor, |_, _, _: &EditorEvent, cx| cx.notify()),
            // Follow the system when it flips between light and dark.
            cx.observe_window_appearance(window, |_, window, cx| {
                cx.set_global(Theme::for_appearance(window.appearance()));
                cx.refresh_windows();
            }),
        ];
        Self { editor, _subscriptions: subscriptions }
    }

    fn save(&mut self, _: &Save, _window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = self.editor.update(cx, |e, cx| e.save(cx)) {
            eprintln!("save failed: {err}");
        }
        cx.notify();
    }

    /// Title bar: file name in ink, its folder in ink_3, an accent dot when unsaved.
    fn title_bar(&self, theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let (name, folder) = match &editor.path {
            Some(p) => (
                p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
            ),
            None => ("Untitled".to_string(), String::new()),
        };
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
            .when(editor.is_dirty(), |bar| {
                bar.child(div().size(px(theme.space(1.5))).rounded_full().bg(theme.accent))
            })
    }

    /// Status bar: cursor position, language, saved state.
    fn status_bar(&self, theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let pos = editor.buffer.clamp(editor.cursor());
        // Column counted in characters, not bytes; both one-based for people.
        let line_text = editor.buffer.line(pos.line);
        let col = line_text.get(..pos.col.min(line_text.len())).map_or(pos.col, |s| s.chars().count());
        let saved = if editor.is_dirty() { "Unsaved" } else { "Saved" };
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
            .text_color(theme.ink_3)
            .child(format!("Ln {}, Col {}", pos.line + 1, col + 1))
            .child(div().flex_1())
            .child("Python")
            .child(saved)
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg)
            .on_action(cx.listener(Self::save))
            .child(self.title_bar(theme, cx))
            .child(div().flex_1().min_h_0().overflow_hidden().child(self.editor.clone()))
            .child(self.status_bar(theme, cx))
    }
}
