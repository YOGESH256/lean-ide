# Own editor: plan

A code editor we write ourselves. Native window, no browser. As simple as it can be, every line ours.

> **2026-12-24:** the direction changed. The rules below describe rounds 1 and 2 as they were built. What we are building from here on is in [DESIGN.md](DESIGN.md).

## Rules

- **GPUI only** (Zed's drawing toolkit), pinned to an exact version. No gpui-kit. The one other outside crate is `serde_json`, used only by the language-server client.
- gpui-kit's editor is reference reading, not something we link.
- Look: Linear's design language. Calm surfaces, hairlines instead of shadows, one accent colour.
- One file, one window. No tabs, no file tree, no settings yet.
- Python first.

## Pieces

```
native/
  crates/text     text storage, edits, undo          (no screen code)
  crates/motion   cursor movement                    (no screen code)
  crates/syntax   Python colouring, line by line     (no screen code)
  app/
    theme.rs      colours, type, spacing
    editor.rs     the editor view: draws text, takes keys and mouse
    shell.rs      window around the editor: title bar, status bar
    main.rs       start, open file, save
```

The three crates know nothing about the screen and are tested on their own.
The app is the only part that talks to GPUI.

## Fixed interfaces

These are already in the skeleton and must not change shape:

- `text::Pos { line, col }` (col = byte offset in the line), `text::Selection { anchor, head }`
- `text::Buffer`: `new, text, line_count, line, version, clamp, insert, delete, slice, undo, redo`
- `motion::{left, right, up, down, line_start, line_end, doc_start, doc_end, word_left, word_right}`
- `syntax::highlight_line(line, state) -> (Vec<Span>, LineState)`
- `theme::Theme` field names; read with `cx.global::<Theme>()`
- `editor::EditorView`: `new, cursor, is_dirty, save`, fields `buffer, selection, path`, event `EditorEvent::Changed`

## Round 1 (done): a file you can edit

`editor file.py` opens the file in a native window; it can be edited and saved.

- text: lines in a list, insert and delete, undo and redo grouped by word, Windows line ends kept.
- motion: character, word, line and document movement; word under the cursor; smart Home.
- syntax: hand-written Python scanner, one line at a time, multi-line strings carried over.
- editor view: gutter, coloured text, current line, caret that glides, selection, typing through
  the system input method, Enter with indentation, undo and redo, clipboard, mouse, vertical scroll.
- shell and theme: Linear look ported from the web app's tokens (dark and light, follows the
  system), title bar with file name and unsaved dot, status bar, Cmd+S, Cmd+Q.

Tested: 60 unit tests across text, motion and syntax. Seen in the running window: drawing, click
to place the cursor, typing, status and unsaved state. Not yet tried by hand: the other keys,
selection, undo, clipboard, drag, scroll, the caret glide, saving, the light theme.

## Round 2 (done): a project you can work in

Round 1 was one file in one window. Round 2 adds the folder on the left and tabs on top, closes
the known gaps, and underlines the language server's errors.

New pieces:

```
crates/files      the folder tree as a flat list of visible rows   (no screen code)
crates/lsp        talks to pyright over stdin/stdout               (no screen code; uses serde_json)
app/sidebar.rs    draws the file tree, says which file was chosen
app/language.rs   connects open files to the language server
app/shell.rs      now also: tabs, layout, open and close, Save As
```

Interfaces added in the skeleton (shape is fixed):

- `text::Buffer`: `replace(range, text) -> Pos`, `mark_saved()`, `is_modified()`, `text_for_file()`
- `files::Tree`: `new(root), root(), rows() -> &[Entry], toggle(path), reveal(path), refresh()`;
  `Entry { path, name, is_dir, depth, expanded }`
- `lsp::Client`: `start(program, root, on_event), open, change, close`; `lsp::Event::Diagnostics`;
  `lsp::Diagnostic` (lines and UTF-16 columns); `lsp::find_server(root)`; `lsp::utf16_to_byte`
- `editor::Diagnostic { range, message, is_error }`; `EditorView::set_diagnostics`,
  `diagnostic_at_cursor`, `save_as`
- `sidebar::Sidebar`: `new(root, window, cx)`, `set_active(path, cx)`, event `SidebarEvent::Open(path)`
- `language::Language`: `new(root, cx)`, `opened, changed, closed`, event
  `LanguageEvent::Diagnostics`; `language::to_editor_diagnostics(buffer, items)`
- `theme::Theme`: `hover, active, raised, warn, sidebar_width, tab_height, row_height`

What round 2 delivered:

- Folder tree on the left: folders open and close, junk folders hidden, the open file highlighted.
- Tabs: open from the tree or Cmd+O, switch, close, new untitled tab, unsaved dot.
- pyright's errors underlined in the editor, the message under the cursor in the status bar.
- Save As for untitled files; save errors in the status bar; saves replace the file in one step.
- Leaving with unsaved work (tab close, Cmd+Q, the close button, Quit from the menu) is refused
  once with a hint; asking again within a few seconds discards.
- Round 1 gaps closed: horizontal scroll, up and down on non-ASCII lines, double and triple click,
  one undo for typing over a selection, "Unsaved" follows undo, Edit menu.

Tested: 98 unit tests (text 26, motion 24, syntax 19, files 12, lsp 10 including one against a
real pyright when it is installed, app 7). Seen in the running window: tree, tabs, switching tabs,
the error underline, the status bar. Not yet tried by hand: Save As, closing with unsaved work,
the light theme, most keys.

### Known gaps

- A file opened from outside the project folder is not shown in the tree.
- The tree does not watch the disk; it refreshes after a save.
- No keyboard navigation in the tree, no file icons, no scroll to the active row.
- Underlines are not moved while typing; they can sit slightly off until pyright answers again.
- The language server is not restarted if it dies; stopping it can hold the window for up to 1.5 s.
- Started with no argument, the project is the current folder, whatever that is.
- Dragging after a double click does not extend by word.

## Later rounds

- Run file, output below.
- Funky layer: warm code (recent edits glow), time slider (scrub through edits), reactions to errors and runs.
