//! What the blocks that ask the language helper (Outline, Docs) need from the editor's text view.
//!
//! Kept in a file of its own so that several things can be built at the same time without
//! all of them changing `editor.rs`. Code in here can see everything the text view has.

use super::*;

impl EditorView {
    /// Where the cursor is, counted the way language servers count: the line from 0, and the
    /// column in UTF-16 units, not in bytes.
    pub fn cursor_place(&self) -> lsp::Place {
        let cursor = self.buffer.clamp(self.cursor());
        (cursor.line, lsp::byte_to_utf16(self.buffer.line(cursor.line), cursor.col))
    }
}
