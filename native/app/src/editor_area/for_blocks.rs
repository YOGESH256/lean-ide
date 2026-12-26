//! What other blocks may ask the editor block: which files are open, and what the file in
//! front holds. They hold the editor block's view and read it; to change something they post a
//! note on the hub (`hub::Note::OpenFile`) or call one of the methods here.

#![allow(dead_code)]

use super::*;
use gpui::EntityId;

/// One open file, as another block may list it.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenTab {
    /// What `show_tab` and `close_tab` want back.
    pub id: EntityId,
    /// The file's name as the tab shows it ("Untitled" for a text that has no file yet).
    pub name: String,
    pub path: Option<PathBuf>,
    pub unsaved: bool,
    pub in_front: bool,
}

/// The file in front at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct FrontFile {
    pub path: Option<PathBuf>,
    /// The name of its language's pack ("Python"), or "Plain text".
    pub language: String,
    /// Counts up with every change of the text: the same number means the same text, so a
    /// block need not read the text again.
    pub version: u64,
    /// Where the cursor is.
    pub cursor: text::Pos,
    pub line_count: usize,
}

impl EditorArea {
    /// The folder that is open in the window, if one is.
    pub fn project(&self) -> Option<&std::path::Path> {
        self.root.as_deref()
    }

    /// The open files, in the order of their tabs.
    pub fn open_tabs(&self, cx: &App) -> Vec<OpenTab> {
        self.tabs
            .iter()
            .enumerate()
            .map(|(ix, tab)| {
                let editor = tab.editor.read(cx);
                let name = editor.path.as_deref().map(crate::paths::display_name).unwrap_or_else(|| "Untitled".into());
                OpenTab { id: tab.editor.entity_id(), name: name.to_string(), path: editor.path.clone(), unsaved: editor.is_dirty(), in_front: ix == self.active }
            })
            .collect()
    }

    /// Brings an open file to the front, by the `id` that `open_tabs` gave.
    pub fn show_tab(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_by_id(id, window, cx);
    }

    /// Closes an open file, by the `id` that `open_tabs` gave (asking first if it is unsaved,
    /// as its own close mark does).
    pub fn close_tab(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        self.close_by_id(id, window, cx);
    }

    /// What the file in front is, without its text. None when no file is open.
    pub fn front_file(&self, cx: &App) -> Option<FrontFile> {
        let editor = self.active_editor()?.read(cx);
        Some(FrontFile { path: editor.path.clone(), language: editor.language_name().to_string(), version: editor.buffer.version(), cursor: editor.cursor(), line_count: editor.buffer.line_count() })
    }

    /// The text that is selected in the file in front, when it is part of one line: what a
    /// search starts with.
    pub fn front_selected_line(&self, cx: &App) -> Option<String> {
        self.active_editor()?.read(cx).selected_line()
    }

    /// The whole text of the file in front. Ask `front_file` first and read the text only when
    /// its `version` has changed: a large file is a lot to copy for every frame.
    pub fn front_text(&self, cx: &App) -> Option<String> {
        Some(self.active_editor()?.read(cx).buffer.text())
    }
}
