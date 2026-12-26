//! The History block: the past of the file in front.
//!
//! Not built yet: this is the empty shell it grows in. The block has its name ("history"), its
//! title and its place in the list of blocks already (`shell.rs`), so that building it means
//! filling in this file.

use crate::blocks::{BlockView, not_built};
use crate::theme::Theme;
use gpui::{Context, Window, prelude::*};
use std::path::PathBuf;

pub struct HistoryArea {
    /// The folder that is open in the window, if one is.
    root: Option<PathBuf>,
}

impl HistoryArea {
    pub fn new(root: Option<PathBuf>, _cx: &mut Context<Self>) -> Self {
        Self { root }
    }
}

impl BlockView for HistoryArea {}

impl Render for HistoryArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.root;
        not_built(cx.global::<Theme>(), "History")
    }
}
