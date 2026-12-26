//! The Look block: the look of the window, to change by hand and see at once.
//!
//! Not built yet: this is the empty shell it grows in. The block has its name ("look"), its
//! title and its place in the list of blocks already (`shell.rs`), so that building it means
//! filling in this file.

use crate::blocks::{BlockView, not_built};
use crate::theme::Theme;
use gpui::{Context, Window, prelude::*};

pub struct LookArea {
}

impl LookArea {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {}
    }
}

impl BlockView for LookArea {}

impl Render for LookArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        not_built(cx.global::<Theme>(), "Look")
    }
}
