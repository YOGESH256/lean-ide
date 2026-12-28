//! The editor view: shows a buffer, takes keys and mouse.
//!
//! `EditorView` holds the buffer, selection and scroll state and handles actions.
//! `EditorElement` paints only the visible lines (gutter, current line, selection, text, caret)
//! and remembers the shaped lines so mouse clicks can be mapped back to positions.

use crate::packs::pack_for;
use crate::paths;
use crate::theme::Theme;
use config::{CursorShape, Pack};
use gpui::{
    App, BorderStyle, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollEvent, SharedString, Style, TextRun, UnderlineStyle,
    UTF16Selection, Window, actions, div, fill, font, point, prelude::*, px, quad, relative, size,
};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime};
use syntax::{LineStates, TokenKind};
use text::find::{self, Go, Query, Search};
use text::{Buffer, Pos, Selection, Snapshot};

actions!(
    editor,
    [
        Left, Right, Up, Down, LineStart, LineEnd, DocStart, DocEnd, WordLeft, WordRight, PageUp,
        PageDown, SelectLeft, SelectRight, SelectUp, SelectDown, SelectLineStart, SelectLineEnd,
        SelectDocStart, SelectDocEnd, SelectWordLeft, SelectWordRight, SelectPageUp,
        SelectPageDown, SelectAll, Backspace, Delete, Newline, Tab, Undo, Redo, Copy, Cut, Paste,
        ShowSuggestions, Escape,
    ]
);

use drawn_line::{DrawnLine, LONG_LINE, letters_to_lay_out, scrolled_to_caret, spans_in};

// What other blocks and effects need from the text view, each in a file of its own (see there).
mod drawn_line;
mod for_jumps;
mod for_language;
pub mod for_minimap;
mod for_motion;
mod for_suggestions;

/// Sent when the text or the cursor changes, so the window around the editor can update.
/// A problem reported for a stretch of text, for example by the language server.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub range: std::ops::Range<Pos>,
    pub message: String,
    /// Errors are drawn in the error colour, everything else in the warning colour.
    pub is_error: bool,
}

pub enum EditorEvent {
    /// The text or the cursor changed because of something done here.
    Changed,
    /// The text was replaced by what another program wrote to the file.
    Reloaded,
    /// These letters were typed (after `Changed`): maybe there is something to suggest.
    Typed(String),
    /// Backspace took something away (after `Changed`).
    TakenAway,
    /// The person asks for suggestions with a key.
    WantsSuggestions,
    /// The person clicked a name to see where it is defined. The cursor is on it.
    WantsDefinition,
    /// This suggestion was put in, but a change elsewhere that belongs to it could not be made.
    LeftOut(String),
}

/// What a look at the editor's file on disk found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskChange {
    /// Nothing new.
    None,
    /// Another program changed the file, and its new text is shown now.
    Reloaded,
    /// Another program changed the file, but there is unsaved text here: nothing was touched.
    Conflict,
    /// The file is changing, or cannot be read right now: look again in a moment.
    Unsettled,
}

/// How thick a cursor is that is a line under the letter.
const UNDERLINE_CURSOR_H: f32 = 2.0;
/// Gap between the gutter edge and the first character of a line.
const TEXT_PAD: f32 = 16.0;
/// Gap on either side of the line numbers inside the gutter.
const GUTTER_NUM_PAD: f32 = 8.0;
/// Width of the caret bar.
const CARET_W: f32 = 2.0;
/// Width of the tail painted past a line end inside a multi-line selection, as a fraction of the font size.
const EOL_TAIL_EM: f32 = 0.5;
/// How far the caret stays from the left/right edge of the text area when scrolling sideways.
const H_SCROLL_MARGIN: f32 = 32.0;
/// Time constant of the caret glide; it is visually settled after about three of these (~90 ms).
const CARET_GLIDE_TAU_MS: f32 = 30.0;
/// Thickness of the diagnostic squiggle (the wave is three times as tall).
const DIAG_THICKNESS: f32 = 1.0;
/// How strongly the places where the find bar's text is found are tinted, and how strongly the
/// one that is gone to (which also gets a thin edge in the full colour). The tint is the
/// theme's warning colour, thinned out: an amber that is told apart from the selection at a
/// glance, on a dark and on a light background. It is kept thin enough for the quiet colours
/// of code (comments) to stay readable on it, about as on the selection.
const FOUND_TINT: f32 = 0.22;
const FOUND_CHOSEN_TINT: f32 = 0.42;
/// The marks are a little lower than a line and have round corners, so that marks on
/// neighbouring lines stay apart.
const FOUND_INSET: f32 = 1.0;
const FOUND_RADIUS: f32 = 2.0;

pub struct EditorView {
    pub buffer: Buffer,
    pub selection: Selection,
    pub path: Option<PathBuf>,
    /// The language of this file, from its name. None means plain text.
    pack: Option<Arc<Pack>>,
    /// The language the person chose for this file by hand (Language menu), by its pack's
    /// name. It wins over what the file's ending says until the tab is closed.
    chosen_language: Option<String>,
    diagnostics: Vec<Diagnostic>,
    /// Counts up whenever they are replaced, so that the minimap knows when to look again.
    diagnostics_version: u64,
    focus: FocusHandle,
    /// Vertical scroll offset in pixels.
    scroll_y: f32,
    /// The height of a line when `scroll_y` was last set. The template can change the text size
    /// while the app runs; the offset is then converted so the same lines stay in view.
    scroll_line_h: f32,
    /// Horizontal scroll offset of the text area in pixels (the gutter does not scroll).
    scroll_x: f32,
    /// Set when the caret moved: the next paint scrolls sideways to keep it visible.
    autoscroll_x: bool,
    /// The cursor was to be scrolled into view before this editor was ever drawn, so its
    /// height was only a guess. Once the real height is known, it is done again.
    reveal_cursor: bool,
    /// Character column that up/down try to keep; reset by any other movement.
    goal_col: Option<usize>,
    /// Syntax state at the start of each line, as far down as was needed for drawing.
    states: LineStates,
    /// The text those states belong to; None when they have to be worked out from the top.
    states_of: Option<Snapshot>,
    /// IME composition range (on one line), if any.
    marked: Option<Range<Pos>>,
    /// Filled during paint: where the editor is and the shaped visible lines (for hit testing).
    last_bounds: Option<Bounds<Pixels>>,
    text_x: Pixels,
    layouts: Vec<(usize, DrawnLine)>,
    /// Mouse drag in progress.
    dragging: bool,
    /// Caret position as last painted (content coordinates), for the glide animation.
    caret_drawn: Option<(f32, f32)>,
    /// When the caret was last painted, so the glide runs on time, not on frame count.
    caret_time: Option<Instant>,
    /// What moves in the text when the template asks for it: the cursor's trail, sparks.
    motion: for_motion::Moving,
    /// The file on disk as this editor last read or wrote it: when it was changed and how
    /// long it is. Something else there later means another program changed the file.
    disk: Option<(SystemTime, u64)>,
    /// A changed file that was seen once and is not believed yet (it may be half written).
    disk_seen_once: Option<(SystemTime, u64)>,
    /// What the find bar looks for in this text, with the places where it was found. None:
    /// nothing is looked for.
    search: Option<Search>,
    /// Whether those places are marked in the text. They are while the find bar is open.
    show_found: bool,
    /// The list of suggestions under the cursor, and what was asked for it.
    suggesting: suggest::Suggesting,
    /// The language helper runs, so that a name can be clicked to see where it is defined.
    can_jump: bool,
    /// The name under the pointer while Cmd is held: it is underlined.
    link: Option<Range<Pos>>,
    /// The window was the one in front when this was last drawn.
    was_in_front: bool,
}

impl EventEmitter<EditorEvent> for EditorView {}

impl Focusable for EditorView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EditorView {
    pub fn new(text: &str, path: Option<PathBuf>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let buffer = Buffer::new(text);
        let disk = path.as_deref().and_then(paths::stamp);
        Self {
            buffer,
            selection: Selection::default(),
            pack: pack_for(path.as_deref(), cx),
            chosen_language: None,
            path,
            diagnostics: Vec::new(),
            diagnostics_version: 0,
            focus: cx.focus_handle(),
            scroll_y: 0.0,
            scroll_line_h: Self::line_h(cx),
            scroll_x: 0.0,
            autoscroll_x: false,
            reveal_cursor: false,
            goal_col: None,
            states: LineStates::default(),
            states_of: None,
            marked: None,
            last_bounds: None,
            text_x: px(0.),
            layouts: Vec::new(),
            dragging: false,
            caret_drawn: None,
            caret_time: None,
            motion: Default::default(),
            disk,
            disk_seen_once: None,
            search: None,
            show_found: false,
            suggesting: Default::default(),
            can_jump: false,
            link: None,
            was_in_front: false,
        }
    }

    /// Key bindings for the "Editor" context.
    pub fn bind_keys(cx: &mut App) {
        let c = Some("Editor");
        cx.bind_keys([
            KeyBinding::new("left", Left, c),
            KeyBinding::new("right", Right, c),
            KeyBinding::new("up", Up, c),
            KeyBinding::new("down", Down, c),
            KeyBinding::new("home", LineStart, c),
            KeyBinding::new("end", LineEnd, c),
            KeyBinding::new("cmd-left", LineStart, c),
            KeyBinding::new("cmd-right", LineEnd, c),
            KeyBinding::new("cmd-up", DocStart, c),
            KeyBinding::new("cmd-down", DocEnd, c),
            KeyBinding::new("alt-left", WordLeft, c),
            KeyBinding::new("alt-right", WordRight, c),
            KeyBinding::new("pageup", PageUp, c),
            KeyBinding::new("pagedown", PageDown, c),
            KeyBinding::new("shift-left", SelectLeft, c),
            KeyBinding::new("shift-right", SelectRight, c),
            KeyBinding::new("shift-up", SelectUp, c),
            KeyBinding::new("shift-down", SelectDown, c),
            KeyBinding::new("shift-home", SelectLineStart, c),
            KeyBinding::new("shift-end", SelectLineEnd, c),
            KeyBinding::new("cmd-shift-left", SelectLineStart, c),
            KeyBinding::new("cmd-shift-right", SelectLineEnd, c),
            KeyBinding::new("cmd-shift-up", SelectDocStart, c),
            KeyBinding::new("cmd-shift-down", SelectDocEnd, c),
            KeyBinding::new("alt-shift-left", SelectWordLeft, c),
            KeyBinding::new("alt-shift-right", SelectWordRight, c),
            KeyBinding::new("shift-pageup", SelectPageUp, c),
            KeyBinding::new("shift-pagedown", SelectPageDown, c),
            KeyBinding::new("cmd-a", SelectAll, c),
            KeyBinding::new("backspace", Backspace, c),
            KeyBinding::new("delete", Delete, c),
            KeyBinding::new("enter", Newline, c),
            KeyBinding::new("tab", Tab, c),
            KeyBinding::new("cmd-z", Undo, c),
            KeyBinding::new("cmd-shift-z", Redo, c),
            KeyBinding::new("cmd-c", Copy, c),
            KeyBinding::new("cmd-x", Cut, c),
            KeyBinding::new("cmd-v", Paste, c),
            KeyBinding::new("ctrl-space", ShowSuggestions, c),
            KeyBinding::new("escape", Escape, c),
        ]);
    }

    /// Replaces the problems shown in this editor (drawn as squiggles under their ranges).
    pub fn set_diagnostics(&mut self, items: Vec<Diagnostic>, cx: &mut Context<Self>) {
        self.diagnostics = items;
        self.diagnostics_version += 1;
        cx.notify();
    }

    /// The problem under the cursor, if any, so the status bar can show its message.
    pub fn diagnostic_at_cursor(&self) -> Option<&Diagnostic> {
        let pos = self.cursor();
        self.diagnostics.iter().find(|d| d.range.start <= pos && pos <= d.range.end)
    }

    /// The packs were read again: pick this file's pack again and colour from the top. The
    /// file itself is not touched.
    pub fn packs_changed(&mut self, cx: &mut Context<Self>) {
        // A language chosen by hand stays chosen, in its new form; when its pack is gone the
        // file's ending decides again.
        let chosen = self.chosen_language.as_deref().and_then(|name| crate::packs::pack_named(name, cx));
        if chosen.is_none() {
            self.chosen_language = None;
        }
        self.pack = chosen.or_else(|| pack_for(self.path.as_deref(), cx));
        self.states_of = None;
        cx.notify();
    }

    /// Uses this language for the file from now on, whatever its ending says (Language
    /// menu). It changes the colours, the indentation and the commands; the language helper
    /// goes by the file's ending and is not changed by this.
    pub fn use_language(&mut self, pack: Arc<Pack>, cx: &mut Context<Self>) {
        self.chosen_language = Some(pack.name.clone());
        self.pack = Some(pack);
        self.states_of = None;
        cx.notify();
    }

    /// Gives the buffer a (new) file and writes it there. The buffer keeps its old name when the
    /// write fails, so a failed Save As can simply be tried again.
    pub fn save_as(&mut self, path: PathBuf, cx: &mut Context<Self>) -> std::io::Result<()> {
        write_whole(&path, self.buffer.snapshot())?;
        // A new name can mean a new language: pick the pack again and colour from the top.
        self.chosen_language = None;
        self.pack = pack_for(Some(&path), cx);
        self.states_of = None;
        self.path = Some(path);
        self.saved(cx);
        Ok(())
    }

    /// The language's name for people ("Python"), or "Plain text" when no pack covers the file.
    pub fn language_name(&self) -> &str {
        self.pack.as_ref().map_or("Plain text", |p| p.name.as_str())
    }

    /// The pack in use for this file: the language chosen by hand, or what its ending gives.
    pub fn pack(&self) -> Option<Arc<Pack>> {
        self.pack.clone()
    }

    /// The name of the file's pack; None when no pack covers it.
    pub fn pack_name(&self) -> Option<String> {
        self.pack.as_ref().map(|pack| pack.name.clone())
    }

    pub fn cursor(&self) -> Pos {
        self.selection.head
    }

    pub fn is_dirty(&self) -> bool {
        self.buffer.is_modified()
    }

    /// Writes the buffer to its file. A buffer without a path fails with "no file name",
    /// so the caller can ask for one (and then use `save_as`).
    pub fn save(&mut self, cx: &mut Context<Self>) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no file name"));
        };
        write_whole(path, self.buffer.snapshot())?;
        self.saved(cx);
        Ok(())
    }

    fn saved(&mut self, cx: &mut Context<Self>) {
        self.buffer.mark_saved();
        self.accept_disk();
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    /// Looks whether another program (a formatter, say) changed this editor's file since it
    /// was last read or written here. If so, and nothing is unsaved, the new text is shown. It
    /// replaces the old text in one step, so one Undo brings the old text back. With unsaved
    /// text nothing is touched, and the caller is told.
    ///
    /// `settled` says the writing is known to be over (the program that wrote has ended).
    /// Otherwise the file may be caught half written, so a change is believed only when two
    /// looks find the same file; until then the answer is `Unsettled`.
    pub fn follow_disk(&mut self, settled: bool, cx: &mut Context<Self>) -> DiskChange {
        let Some(path) = self.path.clone() else { return DiskChange::None };
        let stamp = paths::stamp(&path);
        // Unchanged, or gone: the text here stays, and saving writes the file again.
        if stamp == self.disk || stamp.is_none() {
            self.disk_seen_once = None;
            return DiskChange::None;
        }
        if !settled && self.disk_seen_once != stamp {
            self.disk_seen_once = stamp;
            return DiskChange::Unsettled;
        }
        // A file that cannot be read now is looked at again: the change is not forgotten.
        let Ok(on_disk) = std::fs::read_to_string(&path) else { return DiskChange::Unsettled };
        self.disk = stamp;
        self.disk_seen_once = None;
        if self.buffer.same_lines(&on_disk) && !self.is_dirty() {
            // Written again with the same lines; at most the kind of line end is new.
            self.buffer.take_line_ends_from(&on_disk);
            return DiskChange::None;
        }
        if self.is_dirty() {
            // The saved state is gone from disk. Undoing every edit must not make this text
            // look saved: it is not what the file holds.
            self.buffer.forget_saved();
            cx.notify();
            return DiskChange::Conflict;
        }
        let head = self.selection.head;
        self.buffer.take_from_file(&on_disk);
        self.selection = Selection::at(self.buffer.clamp(head));
        self.marked = None;
        self.close_suggestions(cx);
        self.autoscroll(cx);
        self.autoscroll_x = true;
        // Not `Changed`: nobody typed. Listeners that clear messages on an edit must not.
        cx.emit(EditorEvent::Reloaded);
        cx.notify();
        DiskChange::Reloaded
    }

    /// Puts the cursor at the start of a line, counted from 1, and scrolls it into view. A
    /// number past the end means the last line.
    pub fn go_to_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.move_head(Pos::new(line.saturating_sub(1), 0), false, cx);
    }

    /// Takes the file on disk as known, without reading it. For when the text here is about to
    /// be written over it anyway.
    pub fn accept_disk(&mut self) {
        self.disk = self.path.as_deref().and_then(paths::stamp);
        self.disk_seen_once = None;
    }

    // ---- state helpers ----

    fn line_h(cx: &App) -> f32 {
        cx.global::<Theme>().line_height
    }

    /// Works out the syntax states of the lines up to `upto`. After a change of the text only the
    /// lines from the change on are read again. Without a pack every line simply starts in the
    /// normal state.
    fn ensure_states(&mut self, upto: usize) {
        match &self.states_of {
            Some(text) if text.version() == self.buffer.version() => {}
            Some(text) => {
                if let Some(changed) = self.buffer.snapshot().difference_from(text) {
                    self.states.forget_below(changed.start.line);
                }
            }
            None => self.states = LineStates::default(),
        }
        self.states_of = Some(self.buffer.snapshot());
        if let Some(pack) = &self.pack {
            self.states.work_out(upto, &pack.rules, |line| self.buffer.lines_from(line));
        }
    }

    /// One level of indentation for this file, as spaces.
    fn indent_unit(&self) -> String {
        " ".repeat(self.pack.as_ref().map_or(4, |p| p.indent))
    }

    fn viewport_h(&self) -> f32 {
        self.last_bounds.map(|b| f32::from(b.size.height)).unwrap_or(600.0)
    }

    fn clamp_scroll(&mut self, cx: &App) {
        let lh = Self::line_h(cx);
        let max = ((self.buffer.line_count() as f32 - 1.0) * lh).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max);
    }

    /// Scrolls so the cursor line is fully visible.
    fn autoscroll(&mut self, cx: &App) {
        if self.last_bounds.is_none() {
            self.reveal_cursor = true;
        }
        let lh = Self::line_h(cx);
        let y = self.selection.head.line as f32 * lh;
        let h = self.viewport_h();
        if y < self.scroll_y {
            self.scroll_y = y;
        } else if y + lh > self.scroll_y + h {
            self.scroll_y = y + lh - h;
        }
        self.clamp_scroll(cx);
    }

    /// Something changed: scroll to the cursor, tell listeners, repaint.
    fn changed(&mut self, cx: &mut Context<Self>) {
        // What was under the pointer may be somewhere else now.
        self.link = None;
        self.autoscroll(cx);
        self.autoscroll_x = true;
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    /// Moves the head; with `select` the anchor stays, otherwise the selection collapses.
    fn move_head(&mut self, pos: Pos, select: bool, cx: &mut Context<Self>) {
        self.close_suggestions(cx);
        let pos = self.buffer.clamp(pos);
        // A cursor move ends the current undo group, so later typing undoes separately.
        self.buffer.break_undo_group();
        self.selection.head = pos;
        if !select {
            self.selection.anchor = pos;
        }
        self.marked = None;
        self.changed(cx);
    }

    fn motion(&mut self, f: fn(&Buffer, Pos) -> Pos, select: bool, cx: &mut Context<Self>) {
        self.goal_col = None;
        let h = self.selection.head;
        // Left/right without shift on a selection collapse to its edge.
        let pos = f(&self.buffer, h);
        self.move_head(pos, select, cx);
    }

    fn vertical(&mut self, lines: isize, select: bool, cx: &mut Context<Self>) {
        let head = self.buffer.clamp(self.selection.head);
        let here = motion::col_to_chars(self.buffer.line(head.line), head.col);
        let goal = *self.goal_col.get_or_insert(here);
        let mut pos = head;
        for _ in 0..lines.unsigned_abs() {
            pos = if lines < 0 { motion::up_chars(&self.buffer, pos, goal) } else { motion::down_chars(&self.buffer, pos, goal) };
        }
        // move_head keeps goal_col (only `motion` and edits reset it).
        self.move_head(pos, select, cx);
    }

    fn page_lines(&self, cx: &App) -> isize {
        ((self.viewport_h() / Self::line_h(cx)).floor() as isize - 1).max(1)
    }

    /// Replaces the selection (or `range`) with `text` as one edit; cursor goes after it.
    fn replace(&mut self, range: Option<Range<Pos>>, text: &str, cx: &mut Context<Self>) {
        let range = range.unwrap_or_else(|| self.selection.range());
        if range.start == range.end && text.is_empty() {
            return;
        }
        // One buffer call, so replacing a selection is one undo step.
        let end = self.buffer.replace(range, text);
        self.selection = Selection::at(end);
        self.goal_col = None;
        self.marked = None;
        // The list of suggestions goes on while the same word is being typed.
        self.suggesting.follow(&self.buffer, end);
        self.changed(cx);
    }

    // ---- actions ----

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            let p = self.selection.range().start;
            return self.move_head(p, false, cx);
        }
        self.motion(motion::left, false, cx)
    }
    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            let p = self.selection.range().end;
            return self.move_head(p, false, cx);
        }
        self.motion(motion::right, false, cx)
    }
    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if !self.step_suggestion(-1, cx) {
            self.vertical(-1, false, cx)
        }
    }
    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if !self.step_suggestion(1, cx) {
            self.vertical(1, false, cx)
        }
    }
    fn line_start(&mut self, _: &LineStart, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::line_start_smart, false, cx) }
    fn line_end(&mut self, _: &LineEnd, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::line_end, false, cx) }
    fn doc_start(&mut self, _: &DocStart, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::doc_start, false, cx) }
    fn doc_end(&mut self, _: &DocEnd, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::doc_end, false, cx) }
    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::word_left, false, cx) }
    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::word_right, false, cx) }
    fn page_up(&mut self, _: &PageUp, _: &mut Window, cx: &mut Context<Self>) { let n = self.page_lines(cx); self.vertical(-n, false, cx) }
    fn page_down(&mut self, _: &PageDown, _: &mut Window, cx: &mut Context<Self>) { let n = self.page_lines(cx); self.vertical(n, false, cx) }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::left, true, cx) }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::right, true, cx) }
    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) { self.vertical(-1, true, cx) }
    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) { self.vertical(1, true, cx) }
    fn select_line_start(&mut self, _: &SelectLineStart, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::line_start_smart, true, cx) }
    fn select_line_end(&mut self, _: &SelectLineEnd, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::line_end, true, cx) }
    fn select_doc_start(&mut self, _: &SelectDocStart, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::doc_start, true, cx) }
    fn select_doc_end(&mut self, _: &SelectDocEnd, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::doc_end, true, cx) }
    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::word_left, true, cx) }
    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) { self.motion(motion::word_right, true, cx) }
    fn select_page_up(&mut self, _: &SelectPageUp, _: &mut Window, cx: &mut Context<Self>) { let n = self.page_lines(cx); self.vertical(-n, true, cx) }
    fn select_page_down(&mut self, _: &SelectPageDown, _: &mut Window, cx: &mut Context<Self>) { let n = self.page_lines(cx); self.vertical(n, true, cx) }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selection.anchor = motion::doc_start(&self.buffer, self.selection.head);
        let end = motion::doc_end(&self.buffer, self.selection.head);
        self.move_head(end, true, cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            let h = self.selection.head;
            let from = motion::left(&self.buffer, h);
            if from == h {
                return;
            }
            self.replace(Some(from..h), "", cx);
        } else {
            self.replace(None, "", cx);
        }
        cx.emit(EditorEvent::TakenAway);
    }
    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            let h = self.selection.head;
            let to = motion::right(&self.buffer, h);
            if to == h {
                return;
            }
            self.replace(Some(h..to), "", cx)
        } else {
            self.replace(None, "", cx)
        }
    }
    /// Enter keeps the current indentation, plus one level when the text before the cursor ends
    /// in one of the pack's `indent_after` marks (`:` in Python, `{` in JavaScript). While the
    /// list of suggestions is shown it takes the marked one instead.
    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        if self.take_marked(true, cx) {
            return;
        }
        let start = self.buffer.clamp(self.selection.range().start);
        let no_marks: &[String] = &[];
        let indent_after = self.pack.as_ref().map_or(no_marks, |p| p.indent_after.as_slice());
        let text = newline_text(self.buffer.line(start.line), start.col, indent_after, &self.indent_unit());
        self.replace(None, &text, cx)
    }
    fn tab(&mut self, _: &Tab, _: &mut Window, cx: &mut Context<Self>) {
        if self.take_marked(false, cx) {
            return;
        }
        let unit = self.indent_unit();
        self.replace(None, &unit, cx)
    }
    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.undo_step(cx)
    }
    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.redo_step(cx)
    }
    /// Takes back the last change. Also called by the find bar: its inputs have no undo of
    /// their own, so Cmd+Z there takes back the last change of the text (a Replace All, say).
    pub fn undo_step(&mut self, cx: &mut Context<Self>) {
        self.close_suggestions(cx);
        if let Some(p) = self.buffer.undo() {
            self.selection = Selection::at(self.buffer.clamp(p));
            self.goal_col = None;
            self.marked = None;
            self.changed(cx);
        }
    }
    /// Makes the change again that was last taken back.
    pub fn redo_step(&mut self, cx: &mut Context<Self>) {
        self.close_suggestions(cx);
        if let Some(p) = self.buffer.redo() {
            self.selection = Selection::at(self.buffer.clamp(p));
            self.goal_col = None;
            self.marked = None;
            self.changed(cx);
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.buffer.slice(self.selection.range())));
        }
    }
    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.buffer.slice(self.selection.range())));
            self.replace(None, "", cx)
        }
    }
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
            // Whatever line ends the clipboard has (Windows, old Mac), the buffer gets plain ones.
            self.replace(None, &text.replace("\r\n", "\n").replace('\r', "\n"), cx)
        }
    }

    // ---- find and replace ----
    //
    // The find bar belongs to the editor block (`find.rs`). It tells the editor in front what
    // is looked for; the editor knows its own text, so the searching, the going to a place and
    // the replacing happen here. The search itself is in the `text` crate.

    /// Says what is looked for in this text (None: nothing), and whether the places where it
    /// is found are to be marked. Nothing is searched here: that happens when the places are
    /// asked for, and then only if the text or what is looked for has changed since.
    pub fn set_search(&mut self, query: Option<Query>, marked: bool, cx: &mut Context<Self>) {
        if self.search.as_ref().map(Search::query) != query.as_ref() {
            self.search = query.map(Search::new);
            cx.notify();
        }
        if self.show_found != marked {
            self.show_found = marked;
            cx.notify();
        }
    }

    /// What the find bar says about the places found ("3 of 12", "No results"), and whether
    /// that is "nothing found". None when nothing is looked for.
    pub fn found_label(&mut self) -> Option<(String, bool)> {
        let selection = self.selection;
        let found = self.search.as_mut()?.found(&self.buffer);
        let label = find::count_label(find::current(&found.matches, &selection), found);
        Some((label, found.matches.is_empty()))
    }

    /// The text to look for when the find bar opens: what is selected, if that is part of
    /// one line.
    pub fn selected_line(&self) -> Option<String> {
        find::selected_line(&self.buffer, &self.selection)
    }

    /// Goes to a place where the text looked for is found: selects it and brings it into
    /// view. After the last place comes the first again, and the other way round. Returns
    /// whether there was a place to go to.
    pub fn find_go(&mut self, go: Go, cx: &mut Context<Self>) -> bool {
        let Some(search) = self.search.as_mut() else { return false };
        let Some(place) = search.step(&self.buffer, &self.selection, go) else { return false };
        self.select_found(Selection { anchor: place.start, head: place.end }, cx);
        true
    }

    /// One press of "Replace": puts `with` in the place the selection is on and goes on to
    /// the next place. With the selection on no place it only goes to the next one, so that
    /// nothing is replaced unseen. Returns whether something was replaced.
    pub fn replace_found(&mut self, with: &str, cx: &mut Context<Self>) -> bool {
        let Some(search) = self.search.as_mut() else { return false };
        let step = search.replace_step(&mut self.buffer, &self.selection, with);
        if step.replaced || step.selection != self.selection {
            self.select_found(step.selection, cx);
        }
        step.replaced
    }

    /// Puts the selection on a place that was found (or the cursor behind a replacement),
    /// brings it into view and tells everyone that something changed.
    fn select_found(&mut self, selection: Selection, cx: &mut Context<Self>) {
        self.close_suggestions(cx);
        // Like every move of the cursor, this ends the current undo group.
        self.buffer.break_undo_group();
        self.selection = selection;
        self.goal_col = None;
        self.marked = None;
        self.center_cursor(cx);
        self.changed(cx);
    }

    /// Puts `with` in every place where the text looked for is found, as one undo step.
    /// Returns how many places that was.
    pub fn replace_all_found(&mut self, with: &str, cx: &mut Context<Self>) -> usize {
        let Some(query) = self.search.as_ref().map(|search| search.query().clone()) else { return 0 };
        let head = self.selection.head;
        let count = find::replace_all(&mut self.buffer, &query, with);
        if count > 0 {
            self.close_suggestions(cx);
            // The cursor stays on its line, as near to where it was as the new text allows.
            self.selection = Selection::at(self.buffer.clamp(head));
            self.goal_col = None;
            self.marked = None;
            self.changed(cx);
        }
        count
    }

    /// The places to mark on the lines `lines`, in the order of the text. Empty while the
    /// find bar is closed.
    fn found_in_lines(&mut self, lines: Range<usize>) -> Vec<Range<Pos>> {
        if !self.show_found {
            return Vec::new();
        }
        let Some(search) = self.search.as_mut() else { return Vec::new() };
        search.in_lines(&self.buffer, lines)
    }

    /// The room for the text is about to get lower (the find bar opens above it, or grows a
    /// line). If the cursor's line can be seen now, it is kept in view: the next drawing,
    /// which knows the new height, scrolls to it if it would otherwise be cut off at the
    /// bottom. A cursor that the person has scrolled away from is left where it is.
    pub fn keep_cursor_in_view(&mut self, cx: &mut Context<Self>) {
        let lh = Self::line_h(cx);
        if line_in_view(self.scroll_y, self.selection.head.line as f32 * lh, lh, self.viewport_h()) {
            self.reveal_cursor = true;
            cx.notify();
        }
    }

    /// Scrolls so that the cursor's line is in the middle of the view, unless it can be seen
    /// already. A place that was found is read more easily with its neighbours around it
    /// than on the very first or last line.
    fn center_cursor(&mut self, cx: &App) {
        let lh = Self::line_h(cx);
        self.scroll_y = centred_scroll(self.scroll_y, self.selection.head.line as f32 * lh, lh, self.viewport_h());
        self.clamp_scroll(cx);
    }

    // ---- mouse ----

    /// Maps a window point to a buffer position using the lines shaped at the last paint.
    fn pos_for_point(&self, p: Point<Pixels>, cx: &App) -> Pos {
        let Some(b) = self.last_bounds else { return self.selection.head };
        let lh = Self::line_h(cx);
        let y = f32::from(p.y - b.top()) + self.scroll_y;
        let line = if y < 0.0 { 0 } else { (y / lh) as usize };
        let line = line.min(self.buffer.line_count().saturating_sub(1));
        let x = p.x - b.left() - self.text_x + px(self.scroll_x);
        let col = match self.layouts.iter().find(|(i, _)| *i == line) {
            Some((_, l)) => l.closest_index_for_x(x),
            None => 0,
        };
        self.buffer.clamp(Pos::new(line, col))
    }

    fn on_mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if self.click_name(e, cx) {
            return;
        }
        let pos = self.pos_for_point(e.position, cx);
        self.goal_col = None;
        match e.click_count {
            // Double-click: the word (or punctuation / space run) under the pointer.
            2 => {
                self.dragging = false;
                let w = motion::word_at(&self.buffer, pos);
                self.selection.anchor = w.start;
                self.move_head(w.end, true, cx);
            }
            // Triple-click: the whole line, including its line end when there is a next line.
            n if n >= 3 => {
                self.dragging = false;
                let line = pos.line;
                let end = if line + 1 < self.buffer.line_count() { Pos::new(line + 1, 0) } else { Pos::new(line, self.buffer.line_len(line)) };
                self.selection.anchor = Pos::new(line, 0);
                self.move_head(end, true, cx);
            }
            _ => {
                self.dragging = true;
                self.move_head(pos, e.modifiers.shift, cx);
            }
        }
    }
    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.dragging = false;
    }
    fn on_mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.dragging && e.pressed_button == Some(MouseButton::Left) {
            let pos = self.pos_for_point(e.position, cx);
            if pos != self.selection.head {
                self.move_head(pos, true, cx);
            }
        }
        self.update_link(e.position, e.modifiers, cx);
    }
    fn on_scroll_event(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let lh = Self::line_h(cx);
        let d = e.delta.pixel_delta(px(lh));
        let (mut dx, dy) = (f32::from(d.x), f32::from(d.y));
        // A mouse wheel with shift held scrolls sideways.
        if e.modifiers.shift && dx == 0.0 {
            dx = dy;
        } else {
            self.scroll_y -= dy;
        }
        self.scrolled_away(cx);
        // Clamped against line widths at the next paint.
        self.scroll_x = (self.scroll_x - dx).max(0.0);
        self.clamp_scroll(cx);
        cx.notify();
    }

    /// The text is scrolled by hand: the list of suggestions and the underlined name belong to
    /// places that are somewhere else now.
    fn scrolled_away(&mut self, cx: &mut Context<Self>) {
        self.close_suggestions(cx);
        self.link = None;
    }

    // ---- UTF-16 conversions for the platform input handler (whole-document offsets) ----
    //
    // macOS asks for these several times for every key. The buffer knows them without reading
    // the text from the top.

    fn to_utf16(&self, p: Pos) -> usize {
        self.buffer.utf16_before(p)
    }

    fn from_utf16(&self, off: usize) -> Pos {
        self.buffer.pos_at_utf16(off)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<Pos> {
        self.from_utf16(r.start)..self.from_utf16(r.end)
    }
}

impl EntityInputHandler for EditorView {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&r);
        actual.replace(self.to_utf16(range.start)..self.to_utf16(range.end));
        Some(self.buffer.slice(range))
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let r = self.selection.range();
        Some(UTF16Selection {
            range: self.to_utf16(r.start)..self.to_utf16(r.end),
            reversed: self.selection.head < self.selection.anchor,
        })
    }

    fn set_selected_text_range(&mut self, r: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        let r = self.range_from_utf16(&r);
        self.selection = Selection { anchor: r.start, head: r.end };
        self.close_suggestions(cx);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(motion::doc_end(&self.buffer, Pos::default())))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.to_utf16(r.start)..self.to_utf16(r.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = r.map(|r| self.range_from_utf16(&r)).or(self.marked.clone());
        self.replace(range, text, cx);
        // A letter was typed: sparks, when the template asks for them.
        if cx.global::<Theme>().typing_sparks {
            self.motion.typed();
        }
        cx.emit(EditorEvent::Typed(text.to_string()));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = r.map(|r| self.range_from_utf16(&r)).or(self.marked.clone());
        let start = range.clone().unwrap_or_else(|| self.selection.range()).start;
        self.replace(range, text, cx);
        self.marked = if text.is_empty() { None } else { Some(start..self.selection.head) };
        // The letter is still being put together: Enter and the arrows belong to that.
        self.close_suggestions(cx);
    }

    fn bounds_for_range(&mut self, r: Range<usize>, _bounds: Bounds<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let b = self.last_bounds?;
        let p = self.from_utf16(r.start);
        let lh = Self::line_h(cx);
        let (_, l) = self.layouts.iter().find(|(i, _)| *i == p.line)?;
        let x = b.left() + self.text_x + l.x_for_index(p.col) - px(self.scroll_x);
        let y = b.top() + px(p.line as f32 * lh - self.scroll_y);
        Some(Bounds::new(point(x, y), size(px(CARET_W), px(lh))))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let pos = self.pos_for_point(p, cx);
        Some(self.to_utf16(pos))
    }
}

impl Render for EditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The keyboard is somewhere else now, or the person is in another program: the list of
        // suggestions goes. (Only when the window was in front before. One that never was, as
        // in demo mode behind other windows, is not left either.)
        let in_front = window.is_window_active();
        if !self.focus.is_focused(window) || (self.was_in_front && !in_front) {
            self.close_suggestions(cx);
        }
        self.was_in_front = in_front;
        // The text size changed (the template's look can change while the app runs). The scroll
        // offset counts pixels, so without this the editor would jump to other lines, or past
        // the end of the file.
        let line_h = Self::line_h(cx);
        if line_h != self.scroll_line_h {
            self.scroll_y = rescaled_scroll(self.scroll_y, self.scroll_line_h, line_h, self.buffer.line_count());
            self.scroll_line_h = line_h;
        }
        let theme = cx.global::<Theme>();
        let suggestions = self.suggestion_list(theme, cx);
        div()
            .key_context("Editor")
            .track_focus(&self.focus)
            // Over a name that can be clicked, the pointer is a hand.
            .cursor(if self.link.is_some() { CursorStyle::PointingHand } else { CursorStyle::IBeam })
            .relative()
            .size_full()
            .bg(theme.bg)
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::line_start))
            .on_action(cx.listener(Self::line_end))
            .on_action(cx.listener(Self::doc_start))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_line_start))
            .on_action(cx.listener(Self::select_line_end))
            .on_action(cx.listener(Self::select_doc_start))
            .on_action(cx.listener(Self::select_doc_end))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_page_up))
            .on_action(cx.listener(Self::select_page_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::ask_for_suggestions))
            .on_action(cx.listener(Self::escape))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(Self::on_scroll_event))
            .on_modifiers_changed(cx.listener(Self::on_modifiers))
            .child(EditorElement { view: cx.entity() })
            .children(suggestions)
    }
}

/// Paints the visible part of an `EditorView`.
struct EditorElement {
    view: Entity<EditorView>,
}

fn kind_color(kind: TokenKind, t: &Theme) -> Hsla {
    match kind {
        TokenKind::Keyword => t.syn_keyword,
        TokenKind::String => t.syn_string,
        TokenKind::Comment => t.syn_comment,
        TokenKind::Number => t.syn_number,
        TokenKind::Definition => t.syn_definition,
        TokenKind::Call => t.syn_call,
        TokenKind::Builtin => t.syn_builtin,
        TokenKind::Decorator => t.syn_builtin,
        TokenKind::Operator => t.ink_2,
        #[allow(unreachable_patterns)]
        _ => t.ink,
    }
}

/// Text runs covering `line`, coloured from syntax spans; gaps are plain ink.
fn runs_for(line: &str, spans: &[syntax::Span], t: &Theme) -> Vec<TextRun> {
    let f = font(t.mono_font.clone());
    let run = |len: usize, color: Hsla| TextRun { len, font: f.clone(), color, background_color: None, underline: None, strikethrough: None };
    let mut runs = Vec::new();
    let mut at = 0;
    for s in spans {
        let (start, end) = (s.range.start.max(at).min(line.len()), s.range.end.min(line.len()));
        if end <= start || !line.is_char_boundary(start) || !line.is_char_boundary(end) {
            continue;
        }
        if start > at {
            runs.push(run(start - at, t.ink));
        }
        runs.push(run(end - start, kind_color(s.kind, t)));
        at = end;
    }
    if at < line.len() {
        runs.push(run(line.len() - at, t.ink));
    }
    runs
}

impl EditorElement {
    /// Lays out the piece of the long line `i` that is around the view.
    fn lay_out_piece(&self, i: usize, letter_w: f32, scroll_x: f32, view_w: f32, window: &Window, cx: &App) -> DrawnLine {
        let view = self.view.read(cx);
        let (buffer, theme) = (&view.buffer, cx.global::<Theme>());
        let len = buffer.line_len(i);
        // Letters are counted in UTF-16 units: the buffer knows their number without reading
        // the line, and an emoji, which is about two letters wide, counts as two.
        let (line_start, line_end) = (buffer.utf16_before(Pos::new(i, 0)), buffer.utf16_before(Pos::new(i, len)));
        let units = letters_to_lay_out(line_end - line_start, letter_w, scroll_x, view_w);
        let (from, to) = (buffer.pos_at_utf16(line_start + units.start), buffer.pos_at_utf16(line_start + units.end));
        let text = buffer.slice(from..to);
        let spans = match &view.pack {
            // Its colours can only be worked out from the start of the line.
            Some(pack) if len <= syntax::LONGEST_COLOURED => syntax::highlight_line(buffer.line(i), view.states.at(i), &pack.rules).0,
            _ => Vec::new(),
        };
        let runs = runs_for(&text, &spans_in(&spans, from.col..to.col), theme);
        let shaped = window.text_system().shape_line(SharedString::from(text), px(theme.font_size), &runs, None);
        let place = |units: usize| px(units as f32 * letter_w);
        DrawnLine::piece(shaped, from.col, place(buffer.utf16_before(from) - line_start), place(line_end - line_start))
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut Window, _: &mut App) {}

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);
        let focused = focus.is_focused(window);

        let t = cx.global::<Theme>();
        let lh = t.line_height;
        let font_size = px(t.font_size);
        let mono = font(t.mono_font.clone());
        let (ink, ink_3, current_line, selection_c, caret_c, err_c, warn_c) = (t.ink, t.ink_3, t.current_line, t.selection, t.caret, t.err, t.warn);
        let (found_c, found_chosen_c) = (warn_c.opacity(FOUND_TINT), warn_c.opacity(FOUND_CHOSEN_TINT));

        // Which lines are visible.
        let (scroll_y, mut scroll_x, autoscroll_x, line_count, sel, head) = {
            let v = self.view.read(cx);
            (v.scroll_y, v.scroll_x, v.autoscroll_x, v.buffer.line_count(), v.selection, v.buffer.clamp(v.selection.head))
        };
        let first = (scroll_y / lh).floor().max(0.0) as usize;
        let rows = (f32::from(bounds.size.height) / lh).ceil() as usize + 1;
        let last = (first + rows).min(line_count);
        self.view.update(cx, |v, _| v.ensure_states(last));

        // Gutter width from the widest line number.
        let digits = line_count.max(1).to_string().len().max(3);
        let num_run = |len: usize, color: Hsla| [TextRun { len, font: mono.clone(), color, background_color: None, underline: None, strikethrough: None }];
        let probe = window.text_system().shape_line(SharedString::from("0".repeat(digits)), font_size, &num_run(digits, ink_3), None);
        // What the template says about the editor itself: numbered lines or not, room beside
        // the code, tinted bands across it, and the shape of the cursor.
        let (line_numbers, margin, bands, band_c, cursor_shape) = {
            let t = cx.global::<Theme>();
            (t.line_numbers, fitting_margin(t.margin, f32::from(bounds.size.width)), t.bands, t.band, t.cursor)
        };
        // The width of one letter of the code font, for a cursor that covers a letter.
        let letter_w = f32::from(probe.width()) / digits as f32;
        // Without numbers there is no gutter. The template's room comes to the left of it.
        let gutter_w = px(margin) + if line_numbers { probe.width() + px(2.0 * GUTTER_NUM_PAD) } else { px(0.) };
        let text_x = gutter_w + px(TEXT_PAD);
        let sel_range = sel.range();
        let tail = px(f32::from(font_size) * EOL_TAIL_EM);

        // How wide the text's part of the editor is.
        let view_w = (f32::from(bounds.size.width) - f32::from(text_x) - margin).max(1.0);
        // The cursor moved along a long line: where it will be is worked out before the line is
        // laid out, because only what is in view then is laid out.
        let long_line = |view: &EditorView, line: usize| view.buffer.line_len(line) > LONG_LINE;
        if autoscroll_x && long_line(self.view.read(cx), head.line) {
            let view = self.view.read(cx);
            // Where it is in the piece that was drawn last; elsewhere, about where it will be.
            let drawn = view.layouts.iter().find(|(line, drawn)| *line == head.line && drawn.cols().contains(&head.col));
            let x = drawn.map_or_else(|| view.buffer.snapshot().utf16_col(head) as f32 * letter_w, |(_, drawn)| f32::from(drawn.x_for_index(head.col)));
            scroll_x = scrolled_to_caret(scroll_x, x, CARET_W, view_w, H_SCROLL_MARGIN).max(0.0);
        }

        // Shape visible lines, coloured by the file's pack (plain when it has none).
        let pack = self.view.read(cx).pack.clone();
        let mut layouts = Vec::with_capacity(last.saturating_sub(first));
        for i in first..last {
            if long_line(self.view.read(cx), i) {
                layouts.push((i, self.lay_out_piece(i, letter_w, scroll_x, view_w, window, cx)));
                continue;
            }
            let (line, state) = {
                let v = self.view.read(cx);
                (v.buffer.line(i).to_string(), v.states.at(i))
            };
            let spans = match &pack {
                Some(pack) => syntax::highlight_line(&line, state, &pack.rules).0,
                None => Vec::new(),
            };
            let runs = runs_for(&line, &spans, cx.global::<Theme>());
            let shaped = window.text_system().shape_line(SharedString::from(line), font_size, &runs, None);
            layouts.push((i, DrawnLine::whole(shaped)));
        }

        // Horizontal scroll: after a caret move keep it in view with a margin; never scroll
        // further than the widest visible line (or the caret) needs.
        let widest = layouts.iter().map(|(_, l)| f32::from(l.width())).fold(0.0, f32::max);
        let caret_x = layouts.iter().find(|(i, _)| *i == head.line).map(|(_, l)| f32::from(l.x_for_index(head.col)));
        let mut max_x = widest + H_SCROLL_MARGIN - view_w;
        if let Some(x) = caret_x {
            if autoscroll_x {
                scroll_x = scrolled_to_caret(scroll_x, x, CARET_W, view_w, H_SCROLL_MARGIN);
            }
            max_x = max_x.max(x + CARET_W + H_SCROLL_MARGIN - view_w);
        }
        let scroll_x = scroll_x.clamp(0.0, max_x.max(0.0));
        let text_left = bounds.left() + text_x - px(scroll_x);
        // Text, selection, squiggles and caret are clipped at the gutter edge, and on the right
        // where the template's room beside the code begins.
        let text_mask = ContentMask { bounds: Bounds::from_corners(point(bounds.left() + gutter_w, bounds.top()), point(bounds.right() - px(margin), bounds.bottom())) };

        // Diagnostics, clamped to the current buffer (they may be stale while the user types).
        let diags: Vec<(Pos, Pos, Hsla)> = {
            let v = self.view.read(cx);
            v.diagnostics
                .iter()
                .filter(|d| d.range.start.line < last && d.range.end.line.max(d.range.start.line) >= first)
                .map(|d| {
                    let (a, b) = (v.buffer.clamp(d.range.start), v.buffer.clamp(d.range.end));
                    let (a, b) = if b < a { (b, a) } else { (a, b) };
                    (a, b, if d.is_error { err_c } else { warn_c })
                })
                .collect()
        };

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (i, _) in &layouts {
                let i = *i;
                let y = bounds.top() + px(i as f32 * lh - scroll_y);
                let row = Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(lh)));
                // Every other band of lines is tinted, like the paper that listings were
                // printed on. The bands belong to the lines: they scroll with the text.
                if bands.is_some_and(|high| (i / high as usize) % 2 == 1) {
                    window.paint_quad(fill(row, band_c));
                }
                if i == head.line && sel.is_empty() {
                    window.paint_quad(fill(row, current_line));
                }
                if line_numbers {
                    // Line number, right-aligned in the gutter.
                    let num = (i + 1).to_string();
                    let color = if i == head.line { ink } else { ink_3 };
                    let n = window.text_system().shape_line(SharedString::from(num.clone()), font_size, &num_run(num.len(), color), None);
                    let nx = bounds.left() + gutter_w - px(GUTTER_NUM_PAD) - n.width();
                    let _ = n.paint(point(nx, y), px(lh), gpui::TextAlign::Left, None, window, cx);
                }
            }
        });

        // The places where the find bar's text is found, on the lines in view. Asking for them
        // searches only when the text or what is looked for has changed since the last time.
        let found = self.view.update(cx, |v, _| v.found_in_lines(first..last));
        // The selection is on one of them: that place is drawn as "the one gone to", and the
        // selection's own colour is left out, or the two tints would mix into a muddy third.
        let on_found = find::current(&found, &sel).is_some();

        // The name under the pointer while Cmd is held.
        let (link, link_c) = (self.view.read(cx).link.clone(), cx.global::<Theme>().accent);

        window.with_content_mask(Some(text_mask.clone()), |window| {
            for (i, shaped) in &layouts {
                let i = *i;
                let y = bounds.top() + px(i as f32 * lh - scroll_y);
                // Marks on the places found, behind the text. A place is on one line, and its
                // columns are byte offsets into that line, like the selection's.
                let on_line = find::in_lines(&found, i..i + 1);
                if !on_line.is_empty() {
                    // Only the marks in the part of the line that is in view are drawn. A file
                    // packed into one long line can hold thousands of places, and finding where
                    // on screen a column is takes longer the further along the line it is.
                    // (The view starts at the gutter's edge, a little before the text does.)
                    let (first_col, last_col) = (shaped.closest_index_for_x(px((scroll_x - TEXT_PAD).max(0.0))), shaped.closest_index_for_x(px(scroll_x + view_w)));
                    for place in find::in_columns(on_line, first_col, last_col) {
                        let (x0, x1) = (shaped.x_for_index(place.start.col), shaped.x_for_index(place.end.col));
                        let mark = Bounds::from_corners(point(text_left + x0, y + px(FOUND_INSET)), point(text_left + x1, y + px(lh - FOUND_INSET)));
                        let (tint, edge) = if *place == sel_range { (found_chosen_c, warn_c) } else { (found_c, gpui::transparent_black()) };
                        window.paint_quad(quad(mark, px(FOUND_RADIUS), tint, px(1.0), edge, BorderStyle::default()));
                    }
                }
                // Selection behind the text.
                if !on_found && !sel.is_empty() && i >= sel_range.start.line && i <= sel_range.end.line {
                    let x0 = if i == sel_range.start.line { shaped.x_for_index(sel_range.start.col) } else { px(0.) };
                    let x1 = if i == sel_range.end.line { shaped.x_for_index(sel_range.end.col) } else { shaped.width() + tail };
                    if x1 > x0 {
                        window.paint_quad(fill(Bounds::from_corners(point(text_left + x0, y), point(text_left + x1, y + px(lh))), selection_c));
                    }
                }
                shaped.paint(point(text_left, y), px(lh), window, cx);
                if let Some(name) = link.as_ref().filter(|name| name.start.line == i) {
                    let (x0, x1) = (shaped.x_for_index(name.start.col), shaped.x_for_index(name.end.col));
                    let style = UnderlineStyle { thickness: px(1.0), color: Some(link_c), wavy: false };
                    window.paint_underline(point(text_left + x0, y + px(lh - 3.0)), x1 - x0, &style);
                }
                // Squiggles under the part of each diagnostic on this line.
                let cols = shaped.cols();
                for &(a, b, color) in &diags {
                    if i < a.line || i > b.line {
                        continue;
                    }
                    let c0 = if i == a.line { a.col.clamp(cols.start, cols.end) } else { cols.start };
                    let mut c1 = if i == b.line { b.col.clamp(cols.start, cols.end) } else { cols.end };
                    if a == b {
                        // An empty range marks the character after it (or the line end).
                        c1 = shaped.next_col(c0).unwrap_or(c0);
                    } else if c1 <= c0 {
                        continue;
                    }
                    let x0 = shaped.x_for_index(c0);
                    let mut x1 = shaped.x_for_index(c1);
                    if x1 - x0 < px(1.0) {
                        x1 = x0 + tail;
                    }
                    let style = UnderlineStyle { thickness: px(DIAG_THICKNESS), color: Some(color), wavy: true };
                    window.paint_underline(point(text_left + x0, y + px(lh - 3.0 * DIAG_THICKNESS - 1.0)), x1 - x0, &style);
                }
            }
        });

        // Caret: eases from where it was painted toward the head, on wall-clock time.
        let now = Instant::now();
        let (prev, prev_t) = {
            let v = self.view.read(cx);
            (v.caret_drawn, v.caret_time)
        };
        let view_h = f32::from(bounds.size.height);
        let mut drawn = None;
        let mut glide_t = None;
        if let Some(tx) = caret_x {
            let ty = head.line as f32 * lh;
            // Start from the target when the caret was not on screen at the last paint.
            let (mut x, mut y) = match prev {
                Some((px_, py)) if py >= scroll_y - lh && py <= scroll_y + view_h => (px_, py),
                _ => (tx, ty),
            };
            // First frame of a new glide counts as one ~120 Hz frame.
            let dt_ms = prev_t.map_or(8.0, |p| now.duration_since(p).as_secs_f32() * 1000.0).min(100.0);
            let k = 1.0 - (-dt_ms / CARET_GLIDE_TAU_MS).exp();
            x += (tx - x) * k;
            y += (ty - y) * k;
            if (tx - x).abs() < 0.5 && (ty - y).abs() < 0.5 {
                (x, y) = (tx, ty);
            } else {
                glide_t = Some(now);
                window.request_animation_frame();
            }
            drawn = Some((x, y));
            if focused {
                // How wide the letter under the cursor is: a box or a line as wide as it. At
                // the end of a line there is no letter; then as wide as a letter usually is.
                let under = layouts.iter().find(|(i, _)| *i == head.line).and_then(|(_, line)| {
                    let next = line.next_col(head.col)?;
                    Some(f32::from(line.x_for_index(next) - line.x_for_index(head.col)))
                });
                let wide = under.filter(|width| *width >= 1.0).unwrap_or(letter_w);
                window.with_content_mask(Some(text_mask.clone()), |window| {
                    let p = point(text_left + px(x), bounds.top() + px(y - scroll_y));
                    let (place, colour) = cursor_mark(cursor_shape, wide, lh, caret_c);
                    window.paint_quad(fill(Bounds::new(p + point(px(place.0), px(place.1)), size(px(place.2), px(place.3))), colour));
                });
            }
        }

        // What moves, when the template asks for it: the trail the cursor leaves and the
        // sparks of typing. Both are worked out in `for_motion.rs` from where the cursor is
        // painted right now; while something still moves, the next moment is asked for.
        let (trail, sparks) = {
            let t = cx.global::<Theme>();
            (t.cursor_trail, t.typing_sparks)
        };
        if trail || sparks {
            let cursor = drawn.filter(|_| focused);
            let (dots, moving) = self.view.update(cx, |v, _| v.motion.frame(cursor, lh, now, trail, sparks));
            window.with_content_mask(Some(text_mask), |window| {
                for dot in dots {
                    let place = Bounds::new(point(text_left + px(dot.x), bounds.top() + px(dot.y - scroll_y)), size(px(dot.width), px(dot.height)));
                    window.paint_quad(fill(place, caret_c.opacity(dot.opacity)));
                }
            });
            if moving {
                window.request_animation_frame();
            }
        }

        self.view.update(cx, |v, cx| {
            // Another height shows more or fewer lines: the minimap's frame has to follow.
            if v.reveal_cursor || v.last_bounds.map(|b| b.size.height) != Some(bounds.size.height) {
                v.tell_after_drawing(cx);
            }
            let moved = v.last_bounds != Some(bounds);
            v.last_bounds = Some(bounds);
            // The first drawing of an editor whose cursor was placed before its height was
            // known (a file opened at a line): now the cursor can really be brought into view.
            if v.reveal_cursor {
                v.reveal_cursor = false;
                v.autoscroll(cx);
                cx.notify();
            }
            // The list of suggestions was placed by the drawing before this one. When the text
            // moved sideways since, or the editor has another size, it is placed again.
            if v.suggesting.shown().is_some() && (v.scroll_x != scroll_x || v.text_x != text_x || moved) {
                cx.notify();
            }
            v.text_x = text_x;
            v.layouts = layouts;
            v.scroll_x = scroll_x;
            v.autoscroll_x = false;
            v.caret_drawn = drawn;
            v.caret_time = glide_t;
        });
    }
}

/// The room beside the code that an editor of that width can afford: what the template asks
/// for, but never more than a quarter of the width on each side. A narrow editor (in a small
/// part of a split, in a small window) must still show its code: with the full room on both
/// sides there could be none left for it.
fn fitting_margin(asked: f32, width: f32) -> f32 {
    asked.min(width / 4.0).max(0.0)
}

/// Where the cursor's mark is painted, from the top left corner of the letter it is at (how far
/// right, how far down, how wide, how high), and in which colour. A thin upright line in
/// front of the letter; a box over it, see-through so that the letter can still be read; or
/// a line under it.
fn cursor_mark(shape: CursorShape, letter_w: f32, line_h: f32, colour: Hsla) -> ((f32, f32, f32, f32), Hsla) {
    match shape {
        CursorShape::Bar => ((0.0, 0.0, CARET_W, line_h), colour),
        CursorShape::Block => ((0.0, 0.0, letter_w, line_h), colour.opacity(0.55)),
        CursorShape::Underline => ((0.0, line_h - UNDERLINE_CURSOR_H - 1.0, letter_w, UNDERLINE_CURSOR_H), colour),
    }
}

/// What Enter inserts with the cursor at byte `col` of `line`: a line end, then the indentation
/// of the text before the cursor, plus one `unit` when that text ends in one of `indent_after`.
/// Only what is before the cursor counts: whitespace after it moves down with the rest of the
/// line, and counting it too would indent that text twice.
fn newline_text(line: &str, col: usize, indent_after: &[String], unit: &str) -> String {
    let before = &line[..col.min(line.len())];
    let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let mut text = format!("\n{indent}");
    if indent_after.iter().any(|mark| before.trim_end().ends_with(mark.as_str())) {
        text.push_str(unit);
    }
    text
}

/// Writes `text` to `path` so that the file is never left half written: the text goes to a
/// temporary file beside it first, which then takes the real file's place in one step.
fn write_whole(path: &std::path::Path, text: impl Into<Snapshot>) -> std::io::Result<()> {
    let name = path.file_name().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a file name"))?;
    let temp = path.with_file_name(format!(".{}.saving", name.to_string_lossy()));
    write_text(&temp, &text.into())?;
    // Keep the permissions the file already had (an executable script stays executable).
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&temp, meta.permissions());
    }
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

/// Writes a text into a file of its own, piece by piece: the whole text is never put together
/// in memory. The pieces are small, so they are gathered into larger ones for the disk.
fn write_text(path: &std::path::Path, text: &Snapshot) -> std::io::Result<()> {
    let mut file = std::io::BufWriter::with_capacity(256 * 1024, std::fs::File::create(path)?);
    text.write_to(&mut file)?;
    std::io::Write::flush(&mut file)
}

/// The scroll offset that shows the line at `line_y` (its distance from the top of the text):
/// unchanged when the whole line is in view already, else the one that puts the line in the
/// middle. Near the top of the text there is nothing to scroll to above the first line.
fn centred_scroll(scroll_y: f32, line_y: f32, line_h: f32, view_h: f32) -> f32 {
    if line_in_view(scroll_y, line_y, line_h, view_h) { scroll_y } else { (line_y - (view_h - line_h) / 2.0).max(0.0) }
}

/// Whether the whole line at `line_y` (its distance from the top of the text) can be seen in
/// a view `view_h` high that is scrolled to `scroll_y`.
fn line_in_view(scroll_y: f32, line_y: f32, line_h: f32, view_h: f32) -> bool {
    line_y >= scroll_y && line_y + line_h <= scroll_y + view_h
}

/// The scroll offset that keeps the same lines in view after the height of a line changed.
fn rescaled_scroll(scroll_y: f32, old_line_h: f32, new_line_h: f32, line_count: usize) -> f32 {
    let lines_above = if old_line_h > 0.0 { scroll_y / old_line_h } else { 0.0 };
    let max = (line_count as f32 - 1.0).max(0.0) * new_line_h;
    (lines_above * new_line_h).clamp(0.0, max)
}

#[cfg(test)]
mod tests {
    use super::{CARET_W, centred_scroll, cursor_mark, CursorShape, fitting_margin, line_in_view, newline_text, rescaled_scroll, UNDERLINE_CURSOR_H, write_whole};

    #[test]
    fn a_line_cut_off_at_an_edge_does_not_count_as_in_view() {
        // Lines 20 pixels high, a view of 400 pixels showing lines 100 to 119.
        let in_view = |line: f32| line_in_view(2000.0, line * 20.0, 20.0, 400.0);
        assert!(in_view(100.0) && in_view(119.0));
        assert!(!in_view(99.0) && !in_view(120.0));
        // The view gets 35 pixels lower (the find bar opens): the last line is now cut off.
        assert!(!line_in_view(2000.0, 119.0 * 20.0, 20.0, 365.0));
        assert!(line_in_view(2000.0, 117.0 * 20.0, 20.0, 365.0));
    }

    #[test]
    fn a_place_out_of_view_is_brought_to_the_middle_and_one_in_view_moves_nothing() {
        // Lines 20 pixels high, a view of 400 pixels showing lines 100 to 119.
        let (line_h, view_h, scroll_y) = (20.0, 400.0, 2000.0);
        // In view (the first line shown, one in the middle, the last one): nothing moves.
        for line in [100.0, 110.0, 119.0] {
            assert_eq!(centred_scroll(scroll_y, line * line_h, line_h, view_h), scroll_y);
        }
        // Below the view, above it, or cut off at its edge: the line comes to the middle.
        for line in [300.0, 50.0, 99.0, 120.0] {
            let scrolled = centred_scroll(scroll_y, line * line_h, line_h, view_h);
            assert_eq!(scrolled, line * line_h - 190.0);
            // As much room above the line as below it.
            assert_eq!(line * line_h - scrolled, scrolled + view_h - (line + 1.0) * line_h);
        }
        // Near the top there is no room above: the text starts at its first line.
        assert_eq!(centred_scroll(scroll_y, 3.0 * line_h, line_h, view_h), 0.0);
    }

    #[test]
    fn the_same_lines_stay_in_view_when_the_text_size_changes() {
        // Line 500 is at the top, with lines 32 pixels high; then lines become 16 pixels high.
        assert_eq!(rescaled_scroll(500.0 * 32.0, 32.0, 16.0, 2000), 500.0 * 16.0);
        // Half a line scrolled stays half a line.
        assert_eq!(rescaled_scroll(10.5 * 20.0, 20.0, 30.0, 100), 10.5 * 30.0);
        // Scrolled to the very end of a 2000-line file: still the last line, never past it.
        assert_eq!(rescaled_scroll(1999.0 * 32.0, 32.0, 16.0, 2000), 1999.0 * 16.0);
        assert_eq!(rescaled_scroll(5000.0, 10.0, 10.0, 3), 20.0);
        assert_eq!(rescaled_scroll(0.0, 21.0, 26.0, 1), 0.0);
    }

    #[test]
    fn enter_indents_like_the_text_before_the_cursor() {
        let colon = [":".to_string()];
        // In the middle or at the end of an indented line: keep its indentation.
        assert_eq!(newline_text("    return x", 12, &colon, "    "), "\n    ");
        // After a mark that opens a block: one level deeper.
        assert_eq!(newline_text("    if x:", 9, &colon, "    "), "\n        ");
        assert_eq!(newline_text("if x:   ", 8, &colon, "  "), "\n  ");
        // At the very start of an indented line: nothing is added, so the line that moves down
        // keeps exactly the indentation it had.
        assert_eq!(newline_text("    return x", 0, &colon, "    "), "\n");
        // Inside the leading spaces: only the spaces before the cursor.
        assert_eq!(newline_text("    return x", 2, &colon, "    "), "\n  ");
        // Without a pack nothing opens a block.
        assert_eq!(newline_text("if x:", 5, &[], "    "), "\n");
    }

    #[test]
    fn saving_replaces_the_file_and_leaves_no_temporary_file() {
        let dir = std::env::temp_dir().join(format!("editor-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.py");
        write_whole(&file, "one\n").unwrap();
        write_whole(&file, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\n");
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("a.py")]);
        assert!(write_whole(&dir.join("missing").join("b.py"), "x").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_cursor_is_a_line_a_box_or_a_line_under_the_letter() {
        let colour = gpui::red();
        // A thin upright line, as high as the line of text.
        assert_eq!(cursor_mark(CursorShape::Bar, 8.0, 20.0, colour), ((0.0, 0.0, CARET_W, 20.0), colour));
        // A box as wide as the letter, see-through so that the letter can be read.
        let (place, box_colour) = cursor_mark(CursorShape::Block, 8.0, 20.0, colour);
        assert_eq!(place, (0.0, 0.0, 8.0, 20.0));
        assert!(box_colour.a < 1.0 && box_colour.a > 0.3);
        // A line under the letter, inside the line of text.
        let ((x, y, width, height), _) = cursor_mark(CursorShape::Underline, 8.0, 20.0, colour);
        assert_eq!((x, width, height), (0.0, 8.0, UNDERLINE_CURSOR_H));
        assert!(y > 10.0 && y + height < 20.0);
    }

    #[test]
    fn the_room_beside_the_code_never_takes_the_code_away() {
        // A wide editor gets the room that was asked for.
        assert_eq!(fitting_margin(44.0, 900.0), 44.0);
        // A narrow one gets less: at most a quarter of its width on each side, so that half
        // of it is left for numbers and code.
        assert_eq!(fitting_margin(200.0, 420.0), 105.0);
        assert_eq!(fitting_margin(200.0, 0.0), 0.0);
        assert_eq!(fitting_margin(0.0, 900.0), 0.0);
    }
}
