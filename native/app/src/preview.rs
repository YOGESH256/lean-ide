//! The Preview block: the file in front as it will look.
//!
//! Not built yet: this is the empty shell it grows in. The block has its name ("preview"), its
//! title and its place in the list of blocks already (`shell.rs`), so that building it means
//! filling in this file.

use crate::blocks::{BlockView, not_built};
use crate::editor_area::EditorArea;
use crate::theme::Theme;
use gpui::{Context, Entity, Window, prelude::*};

pub struct PreviewArea {
    /// The editor block: where the file in front is.
    editor: Entity<EditorArea>,
}

impl PreviewArea {
    pub fn new(editor: Entity<EditorArea>, _cx: &mut Context<Self>) -> Self {
        Self { editor }
    }
}

impl BlockView for PreviewArea {}

impl Render for PreviewArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.editor;
        not_built(cx.global::<Theme>(), "Preview")
    }
}
