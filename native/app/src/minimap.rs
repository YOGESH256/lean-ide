//! The Minimap block: the whole file in front, small, with marks on it.
//!
//! Not built yet: this is the empty shell it grows in. The block has its name ("minimap"), its
//! title and its place in the list of blocks already (`shell.rs`), so that building it means
//! filling in this file.

use crate::blocks::{BlockView, not_built};
use crate::editor_area::EditorArea;
use crate::theme::Theme;
use gpui::{Context, Entity, Window, prelude::*};

pub struct MinimapArea {
    /// The editor block: where the file in front is.
    editor: Entity<EditorArea>,
}

impl MinimapArea {
    pub fn new(editor: Entity<EditorArea>, _cx: &mut Context<Self>) -> Self {
        Self { editor }
    }
}

impl BlockView for MinimapArea {}

impl Render for MinimapArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.editor;
        not_built(cx.global::<Theme>(), "Minimap")
    }
}
