//! The file tree on the left: a header with the folder's name, then one row per visible entry.
//! Clicking a folder opens or closes it; clicking a file posts a note asking for it to be opened.
//! Which block opens it, this one does not know.

use crate::hub::{self, Note};
use crate::theme::Theme;
use files::Tree;
use gpui::{ClickEvent, Context, Subscription, Window, div, prelude::*, px};
use std::path::PathBuf;

pub struct Sidebar {
    tree: Tree,
    /// The file being edited, highlighted in the tree.
    active: Option<PathBuf>,
    _notes: Subscription,
}

impl Sidebar {
    pub fn new(root: PathBuf, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Follow what other blocks report: which file is being edited, and saves (a save can
        // have made a new file).
        let notes = cx.subscribe(&hub::hub(cx), |tree, _, note: &Note, cx| match note {
            Note::ActiveFile(path) => tree.set_active(path.clone(), cx),
            // A save can have made a new file; so can a program that was run.
            Note::FileSaved(_) | Note::CommandDone => tree.refresh(cx),
            Note::OpenFile(..) | Note::OpenPlace(..) | Note::ShowBlock(_) | Note::RunCommand(_) | Note::PacksChanged => {}
        });
        Self { tree: Tree::new(root), active: None, _notes: notes }
    }

    /// Marks which file is open in the editor and opens the folders above it so its row shows.
    pub fn set_active(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some(path) = &path {
            self.tree.reveal(path);
        }
        self.active = path;
        cx.notify();
    }

    /// Reads the folder again (after a save made a new file, say).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.tree.refresh();
        cx.notify();
    }

    /// A click on row `ix`: folders open or close; for a file, a note asks for it to be opened.
    fn click(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.tree.rows().get(ix) else { return };
        let path = row.path.clone();
        if row.is_dir {
            self.tree.toggle(&path);
            cx.notify();
        } else {
            hub::post(Note::OpenFile(path, None), cx);
        }
    }
}

impl Render for Sidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let pad = theme.space(1.0);
        let indent = theme.space(3.0);
        let folder = self.tree.root().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();

        // Header: the root folder's name, quiet.
        let header = div()
            .h(px(theme.row_height))
            .flex_none()
            .flex()
            .items_center()
            .px(px(theme.space(3.0)))
            .text_color(theme.ink_3)
            .child(div().min_w_0().truncate().child(folder));

        // Rows: indent by depth, chevron for folders, name cut with an ellipsis.
        let rows = self.tree.rows().iter().enumerate().map(|(ix, row)| {
            let is_active = self.active.as_deref() == Some(row.path.as_path());
            let chevron = if !row.is_dir { "" } else if row.expanded { "▾" } else { "▸" };
            div()
                .id(("tree-row", ix))
                .h(px(theme.row_height))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(pad))
                .pl(px(pad + indent * row.depth as f32))
                .pr(px(theme.space(2.0)))
                .text_color(if is_active { theme.ink } else { theme.ink_2 })
                .when(is_active, |d| d.bg(theme.active))
                .when(!is_active, |d| d.hover(|s| s.bg(theme.hover)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.click(ix, cx)))
                // Fixed one-glyph slot so folder and file names line up at the same depth.
                .child(div().w(px(theme.space(3.0))).flex_none().text_color(theme.ink_3).child(chevron))
                .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
        });

        // The scrolling list, or one quiet line when there is nothing to show.
        let list = div().id("tree-rows").flex_1().min_h_0().overflow_y_scroll().pb(px(theme.space(2.0)));
        let list = if self.tree.rows().is_empty() {
            list.child(div().h(px(theme.row_height)).flex().items_center().px(px(theme.space(3.0))).text_color(theme.ink_3).child("Empty folder"))
        } else {
            list.children(rows)
        };

        // Fills whatever place the layout gives it; the shell draws the lines between blocks.
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.panel)
            .text_size(px(theme.ui_size))
            .font_family(theme.ui_font.clone())
            .child(header)
            .child(list)
    }
}
