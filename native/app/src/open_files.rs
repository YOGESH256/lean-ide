//! The Open files block: the open files as a list, one row each. It is the editor block's row of
//! tabs standing upright, which is easier to read when many files are open.
//!
//! It keeps nothing of its own but the rows as they were last drawn: the editor block knows which
//! files are open, and this one looks again whenever something changed there.

use crate::blocks::BlockView;
use crate::editor_area::{EditorArea, OpenTab};
use crate::theme::Theme;
use files::names::folders_to_tell_apart;
use gpui::{AnyElement, Context, Entity, EntityId, MouseButton, ScrollStrategy, Subscription, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list};
use std::ops::Range;

/// The name under which the × of a row knows that the pointer is over its row.
const ROW: &str = "open-file-row";

/// One open file as it is drawn.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    tab: OpenTab,
    /// Where the file is, when another open file has the same name.
    folder: Option<String>,
}

pub struct OpenFilesArea {
    /// The editor block: where the open files are.
    editor: Entity<EditorArea>,
    rows: Vec<Row>,
    scroll: UniformListScrollHandle,
    _subscription: Subscription,
}

impl OpenFilesArea {
    pub fn new(editor: Entity<EditorArea>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&editor, |area, _, cx| area.look(cx));
        let rows = rows_of(editor.read(cx).open_tabs(cx));
        Self { editor, rows, scroll: UniformListScrollHandle::new(), _subscription: subscription }
    }

    /// Something changed in the editor block. That is every letter typed there, and most of them
    /// change nothing here: then nothing is drawn again.
    fn look(&mut self, cx: &mut Context<Self>) {
        let rows = rows_of(self.editor.read(cx).open_tabs(cx));
        if rows == self.rows {
            return;
        }
        let front = |rows: &[Row]| rows.iter().find(|row| row.tab.in_front).map(|row| row.tab.id);
        if front(&rows) != front(&self.rows)
            && let Some(ix) = rows.iter().position(|row| row.tab.in_front)
        {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
        self.rows = rows;
        cx.notify();
    }

    /// Has the editor block do something with one of its files. Showing or closing a file moves
    /// the keyboard, and that has to happen in the window the editor block is in. This block may
    /// be in another one (each can float in a window of its own), so the editor's window is
    /// looked up; and only once this click is dealt with, because a window that is in the middle
    /// of a click cannot be worked on a second time.
    fn ask_editor(&self, cx: &mut Context<Self>, ask: impl FnOnce(&mut EditorArea, &mut Window, &mut Context<EditorArea>) + 'static) {
        let editor = self.editor.clone();
        cx.defer(move |cx| {
            cx.with_window(editor.entity_id(), |window, cx| editor.update(cx, |editor, cx| ask(editor, window, cx)));
        });
    }

    fn show(&mut self, id: EntityId, cx: &mut Context<Self>) {
        self.ask_editor(cx, move |editor, window, cx| editor.show_tab(id, window, cx));
    }

    fn close(&mut self, id: EntityId, cx: &mut Context<Self>) {
        self.ask_editor(cx, move |editor, window, cx| editor.close_tab(id, window, cx));
    }

    fn draw_row(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Row { tab, folder } = self.rows.get(ix)?;
        let id = tab.id;
        let close = div()
            .id(("open-file-close", id.as_u64()))
            .flex_none()
            .size(px(theme.space(4.)))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(theme.control_radius))
            .text_color(theme.ink_3)
            .hover(|style| style.bg(theme.active).text_color(theme.ink))
            // Its room is kept while it is not seen, so that nothing moves under the pointer.
            .opacity(0.)
            .group_hover(ROW, |style| style.opacity(1.))
            .on_click(cx.listener(move |area, _, _, cx| {
                // The click is for the ×, not also for the row under it.
                cx.stop_propagation();
                area.close(id, cx);
            }))
            .child("×");
        Some(
            div()
                .id(("open-file", id.as_u64()))
                .group(ROW)
                .w_full()
                .h(px(theme.row_height))
                .flex()
                .items_center()
                .gap(px(theme.space(2.)))
                .pl(px(theme.space(3.)))
                .pr(px(theme.space(1.5)))
                .text_color(if tab.in_front { theme.ink } else { theme.ink_2 })
                .when(tab.in_front, |row| row.bg(theme.active))
                .when(!tab.in_front, |row| row.hover(|style| style.bg(theme.hover)))
                .on_click(cx.listener(move |area, _, _, cx| area.show(id, cx)))
                .child(div().min_w_0().truncate().child(tab.name.clone()))
                .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_3).children(folder.clone()))
                .when(tab.unsaved, |row| row.child(div().flex_none().size(px(theme.space(1.5))).rounded_full().bg(theme.accent)))
                .child(close)
                .into_any_element(),
        )
    }
}

/// The rows for the open files, in the order of their tabs.
fn rows_of(tabs: Vec<OpenTab>) -> Vec<Row> {
    let folders = folders_to_tell_apart(&tabs.iter().map(|tab| (tab.name.as_str(), tab.path.as_deref())).collect::<Vec<_>>());
    tabs.into_iter().zip(folders).map(|(tab, folder)| Row { tab, folder }).collect()
}

impl BlockView for OpenFilesArea {}

impl Render for OpenFilesArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let list = if self.rows.is_empty() {
            div().flex_1().flex().items_center().justify_center().text_color(theme.ink_3).child("No file is open").into_any_element()
        } else {
            let rows = cx.processor(|area: &mut Self, range: Range<usize>, _window, cx| {
                let theme = cx.global::<Theme>().clone();
                range.filter_map(|ix| area.draw_row(ix, &theme, cx)).collect::<Vec<_>>()
            });
            uniform_list("open-files", self.rows.len(), rows).track_scroll(&self.scroll).flex_1().min_h_0().into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.panel)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            // The list has no use for the keyboard: a press on it leaves the keyboard where it is.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tab(id: u64, path: &str, unsaved: bool, in_front: bool) -> OpenTab {
        OpenTab { id: EntityId::from(id), name: path.rsplit('/').next().unwrap().to_string(), path: Some(PathBuf::from(path)), unsaved, in_front }
    }

    #[test]
    fn the_rows_are_the_tabs_in_their_order_with_a_folder_only_where_names_are_the_same() {
        let tabs = vec![tab(1, "/p/lib/mod.rs", false, false), tab(2, "/p/main.rs", true, true), tab(3, "/p/app/mod.rs", false, false)];
        let rows = rows_of(tabs.clone());
        assert_eq!(rows.iter().map(|row| row.tab.clone()).collect::<Vec<_>>(), tabs);
        assert_eq!(rows.iter().map(|row| row.folder.as_deref()).collect::<Vec<_>>(), [Some("lib"), None, Some("app")]);
    }
}
