//! The Notes block: a scratchpad that belongs to the project.
//!
//! Not built yet: this is the empty shell it grows in. The block has its name ("notes"), its
//! title and its place in the list of blocks already (`shell.rs`), so that building it means
//! filling in this file.

use crate::blocks::{BlockView, not_built};
use crate::theme::Theme;
use gpui::{Context, Window, prelude::*};
use std::path::PathBuf;

pub struct NotesArea {
    /// The folder that is open in the window, if one is.
    root: Option<PathBuf>,
}

impl NotesArea {
    pub fn new(root: Option<PathBuf>, _cx: &mut Context<Self>) -> Self {
        Self { root }
    }
}

impl BlockView for NotesArea {}

impl Render for NotesArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.root;
        not_built(cx.global::<Theme>(), "Notes")
    }
}
