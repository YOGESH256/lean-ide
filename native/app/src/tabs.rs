//! The tab bar above the editor: one tab per open file. Tabs keep their natural width; the bar
//! scrolls sideways when they do not fit.

use crate::editor_area::EditorArea;
use crate::paths::display_name;
use crate::theme::Theme;
use config::TabStyle;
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
                .rounded(px(theme.control_radius))
                // On a tab that is filled with the accent colour the mark takes the colour of
                // the background, like the name beside it.
                .text_color(if is_active && theme.tabs == TabStyle::Block { theme.sheet } else { theme.ink_3 })
                .hover(|s| s.bg(theme.active).text_color(theme.ink))
                .when(!is_active, |c| c.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |area, _, window, cx| {
                    cx.stop_propagation();
                    area.close_by_id(id, window, cx);
                }))
                .child("×");

            // The tab in front is told from the others in the way the template chose, the
            // same way as the names of blocks are.
            let on_accent = is_active && theme.tabs == TabStyle::Block;
            let tab = div()
                .id(("tab", id.as_u64()))
                .group(group.clone())
                .flex_none()
                .h_full()
                .flex()
                .items_center()
                .gap(px(theme.space(1.5)))
                .pl(px(theme.space(3.)))
                .pr(px(theme.space(1.5)))
                .text_color(if on_accent { theme.sheet } else if is_active { theme.ink } else { theme.ink_3 });
            let tab = match theme.tabs {
                // The built-in way: tabs side by side with a line between them, and the one in
                // front looks like the editor below it. Where the editor has no coat of its
                // own (on glass, over a picture, on a piece) the tab is marked with the thin
                // "chosen" tint instead.
                TabStyle::Underline => tab
                    .border_r_1()
                    .border_color(theme.line)
                    .when(is_active, |t| t.bg(if theme.bg.a < 1.0 { theme.active } else { theme.bg }))
                    .when(!is_active, |t| t.hover(|s| s.bg(theme.hover))),
                // A rounded patch behind the name, a little smaller than the bar.
                TabStyle::Pill => {
                    let height = theme.tab_height - 10.;
                    let round = if theme.radius >= 8.0 { height / 2. } else { theme.control_radius };
                    tab.h(px(height)).rounded(px(round)).when(is_active, |t| t.bg(theme.active)).when(!is_active, |t| t.hover(|s| s.bg(theme.hover)))
                }
                // Filled with the accent colour, the name in the colour of the background.
                TabStyle::Block => tab.when(is_active, |t| t.bg(theme.accent)).when(!is_active, |t| t.hover(|s| s.bg(theme.hover))),
                TabStyle::Plain => tab.when(!is_active, |t| t.hover(|s| s.text_color(theme.ink_2))),
            };
            tab.on_click(cx.listener(move |area, _, window, cx| area.activate_by_id(id, window, cx)))
                .child(name)
                // Unsaved changes: a small dot in the accent colour (in the colour of the
                // background where the tab itself is filled with the accent).
                .when(editor.is_dirty(), |t| t.child(div().size(px(theme.space(1.5))).rounded_full().bg(if on_accent { theme.sheet } else { theme.accent })))
                .child(close)
        });

        div()
            .id("tab-bar")
            .h(px(theme.tab_height))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .when(theme.tabs == TabStyle::Pill, |bar| bar.px(px(theme.space(1.))).gap(px(theme.space(0.5))))
            .overflow_x_scroll()
            .bg(theme.panel)
            .border_b_1()
            .border_color(theme.line)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            .children(tabs.collect::<Vec<_>>())
    }
}
