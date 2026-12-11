# Own editor: plan

A code editor we write ourselves. Native window, no browser. As simple as it can be, every line ours.

## Rules

- **GPUI only** (Zed's drawing toolkit), pinned to an exact version. No gpui-kit, no other new dependencies.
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

### Known gaps

- No horizontal scroll: long lines are cut off at the right edge.
- A failed save shows nothing in the window; Cmd+S on an untitled buffer does nothing (no Save As).
- Up and down keep a byte column, so the cursor drifts on lines with non-ASCII text
  (`motion::up_chars` and `down_chars` exist for this and are not used yet).
- No double-click word selection (`motion::word_at` is ready), no Edit menu.
- Undoing back to the saved text still shows "Unsaved".
- Typing over a selection takes two undos; repeated forward-delete is not grouped.
- The caret is not drawn while its line is scrolled out of view.

## Later rounds

- pyright errors underlined (client already written in the trial).
- Run file, output below.
- Funky layer: warm code (recent edits glow), time slider (scrub through edits), reactions to errors and runs.
