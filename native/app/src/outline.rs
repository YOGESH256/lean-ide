//! The Outline block: the functions and classes of the file in front.
//!
//! Not built yet: this is the empty shell it grows in. The block has its name ("outline"), its
//! title and its place in the list of blocks already (`shell.rs`), so that building it means
//! filling in this file.

use crate::blocks::{BlockView, not_built};
use crate::editor_area::EditorArea;
use crate::theme::Theme;
use gpui::{Context, Entity, Window, prelude::*};

pub struct OutlineArea {
    /// The editor block: where the file in front is.
    editor: Entity<EditorArea>,
}

impl OutlineArea {
    pub fn new(editor: Entity<EditorArea>, _cx: &mut Context<Self>) -> Self {
        Self { editor }
    }
}

impl BlockView for OutlineArea {}

impl Render for OutlineArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.editor;
        not_built(cx.global::<Theme>(), "Outline")
    }
}
