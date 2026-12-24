//! The loaded packs, kept where every view can reach them.

use config::{Pack, Packs};
use gpui::{App, Global};
use std::path::Path;
use std::sync::Arc;

pub struct PackStore(pub Packs);

impl Global for PackStore {}

/// The pack for the file at `path`. None for an untitled buffer or a file no pack covers.
pub fn pack_for(path: Option<&Path>, cx: &App) -> Option<Arc<Pack>> {
    cx.try_global::<PackStore>()?.0.for_path(path?)
}
