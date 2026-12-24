//! The tab bar above the editor: one tab per open file. Tabs keep their natural width; the bar
//! scrolls sideways when they do not fit.

use crate::editor_area::EditorArea;
use crate::paths::display_name;
use crate::theme::Theme;
use gpui::{Context, MouseButton, div, prelude::*, px};

impl EditorArea {
    pub(crate) fn tab_bar(&self, theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let tabs = self.tabs.iter().enumerate().map(|(ix, tab)| {
            let editor = tab.editor.read(cx);
            let id = tab.editor.entity_id();
            let is_active = ix == self.active;
            let name = editor.path.as_deref().map(display_name).unwrap_or_else(|| "Untitled".into());
            let group = format!("tab-{}", id.as_u64());

            // Close button: always on the active tab, on hover elsewhere.
            let close = div()
                .id(("tab-close", id.as_u64()))
                .size(px(theme.space(4.)))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(theme.space(1.)))
                .text_color(theme.ink_3)
                .hover(|s| s.bg(theme.active).text_color(theme.ink))
                .when(!is_active, |c| c.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |area, _, window, cx| {
                    cx.stop_propagation();
                    area.close_by_id(id, window, cx);
                }))
                .child("×");

            div()
                .id(("tab", id.as_u64()))
                .group(group.clone())
                .flex_none()
                .h_full()
                .flex()
                .items_center()
                .gap(px(theme.space(1.5)))
                .pl(px(theme.space(3.)))
                .pr(px(theme.space(1.5)))
                .border_r_1()
                .border_color(theme.line)
                // The tab in front looks like the editor below it. On glass or over a picture
                // the editor has no coat of its own, so the tab is marked with the thin "chosen"
                // tint instead.
                .when(is_active, |t| t.bg(if theme.see_through() { theme.active } else { theme.bg }).text_color(theme.ink))
                .when(!is_active, |t| t.text_color(theme.ink_3).hover(|s| s.bg(theme.hover)))
                .on_click(cx.listener(move |area, _, window, cx| area.activate_by_id(id, window, cx)))
                .child(name)
                // Unsaved changes: a small accent dot.
                .when(editor.is_dirty(), |t| t.child(div().size(px(theme.space(1.5))).rounded_full().bg(theme.accent)))
                .child(close)
        });

        div()
            .id("tab-bar")
            .h(px(theme.tab_height))
            .flex_none()
            .flex()
            .flex_row()
            .overflow_x_scroll()
            .bg(theme.panel)
            .border_b_1()
            .border_color(theme.line)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            .children(tabs.collect::<Vec<_>>())
    }
}
