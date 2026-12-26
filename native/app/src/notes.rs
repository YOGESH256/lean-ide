//! The Notes block: a scratchpad that belongs to the project.
//!
//! It holds one text view of the same kind as the editor block's (`EditorView`), so typing, undo,
//! copy and paste are the ones people know. The file behind it is in the user's own folder, not
//! in the project (see `files::notes`). Nobody saves notes: they are written by themselves a
//! moment after the typing stops, and whenever the block is left.

use crate::blocks::{BlockView, StatusItem, Tone};
use crate::editor::{DiskChange, EditorEvent, EditorView};
use crate::paths::{canonical, display_name};
use crate::theme::Theme;
use files::notes::{keep_copy, notes_file};
use gpui::{AnyWindowHandle, App, Context, Entity, FocusHandle, Focusable, Subscription, Task, Window, div, prelude::*, px};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::Duration;

/// How long after the last letter the notes are written.
const SAVE_AFTER: Duration = Duration::from_secs(1);
/// How long to wait before trying again when they could not be written (a full disk, say).
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(5);

enum Notes {
    /// The file was not read yet. That happens when the block is first drawn and not when it is
    /// made: when the window is built anew for another kit, the new block is made while the old
    /// one still has its last words to write.
    NotRead,
    Open(Entity<EditorView>),
    /// The notes cannot be shown, and this is why. They are then not written either: an empty
    /// page saved over a file that could not be read would wipe it.
    Stuck(String),
}

pub struct NotesArea {
    /// The notes file; None when there is no home folder to keep it in.
    file: Option<PathBuf>,
    notes: Notes,
    /// The version of the text that saving was last arranged for. The text view also reports
    /// moves of the cursor, and those must not put the saving off.
    seen_version: u64,
    /// Waits for the typing to stop, then saves. A new letter puts a new one in its place.
    save_soon: Option<Task<()>>,
    /// Why the notes could not be written, until they could.
    trouble: Option<String>,
    /// Another program's text is in the file and has to be copied aside before anything is
    /// written there. Remembered, because the text view reports such a text only once, and the
    /// copying may fail and be tried again.
    copy_first: bool,
    /// Where another program's text was put when it had to give way to the one here.
    kept: Option<PathBuf>,
    /// Holds the keyboard until there is a text view that can take it.
    focus: FocusHandle,
    /// The window the block was last drawn in, and what is listened for there. A block can move
    /// to a window of its own; then the listening moves too.
    watched: Option<(AnyWindowHandle, [Subscription; 2])>,
    typing: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl NotesArea {
    pub fn new(root: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![
            // Quitting, or changing the kit, must not cost what was typed in the last second.
            cx.on_app_quit(|area, cx| {
                area.save_now(cx);
                async {}
            }),
            cx.on_release(|area, cx| {
                // There is no status bar left to say it in.
                if let Err(why) = area.write(cx) {
                    eprintln!("editor: notes not saved: {why}");
                }
            }),
            // The packs were read again: the notes' own editor picks its pack again, as the
            // editor's tabs do.
            cx.subscribe(&crate::hub::hub(cx), |area, _, note: &crate::hub::Note, cx| {
                if let (crate::hub::Note::PacksChanged, Notes::Open(editor)) = (note, &area.notes) {
                    editor.update(cx, |editor, cx| editor.packs_changed(cx));
                }
            }),
        ];
        let file = config::user_dir().map(|dir| notes_file(&dir, root.as_deref().map(canonical).as_deref()));
        Self { file, notes: Notes::NotRead, seen_version: 0, save_soon: None, trouble: None, copy_first: false, kept: None, focus: cx.focus_handle(), watched: None, typing: None, _subscriptions: subscriptions }
    }

    /// Reads the notes, if that was not done yet. A file that is not there is an empty page; it
    /// is made when something is written on it.
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.notes, Notes::NotRead) {
            return;
        }
        let Some(file) = self.file.clone() else {
            self.notes = Notes::Stuck("There is no home folder to keep notes in".to_string());
            return;
        };
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(err) if err.kind() == ErrorKind::NotFound => String::new(),
            Err(err) => {
                self.notes = Notes::Stuck(format!("The notes in {} cannot be read: {err}", file.display()));
                return;
            }
        };
        let editor = cx.new(|cx| EditorView::new(&text, Some(file), window, cx));
        self.seen_version = editor.read(cx).buffer.version();
        self.typing = Some(cx.subscribe(&editor, |area, editor, _: &EditorEvent, cx| {
            let version = editor.read(cx).buffer.version();
            if version != area.seen_version {
                area.seen_version = version;
                area.save_in(SAVE_AFTER, cx);
            }
        }));
        self.notes = Notes::Open(editor);
    }

    /// Listens for the block being left, in the window it is in: the keyboard goes elsewhere, or
    /// the person goes to another program.
    fn watch_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = window.window_handle();
        let Notes::Open(editor) = &self.notes else { return };
        if self.watched.as_ref().is_some_and(|(window, _)| *window == here) {
            return;
        }
        let keyboard = editor.focus_handle(cx);
        let left = cx.on_focus_out(&keyboard, window, |area, _, _, cx| area.save_now(cx));
        let activation = cx.observe_window_activation(window, |area, window, cx| if window.is_window_active() { area.look_at_disk(cx) } else { area.save_now(cx) });
        self.watched = Some((here, [left, activation]));
    }

    fn save_in(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.save_soon = Some(cx.spawn(async move |area, cx| {
            cx.background_executor().timer(wait).await;
            let _ = area.update(cx, |area, cx| area.save_now(cx));
        }));
    }

    fn save_now(&mut self, cx: &mut Context<Self>) {
        let trouble = match self.write(cx) {
            Ok(kept) => {
                if kept.is_some() {
                    self.kept = kept;
                    cx.notify();
                }
                None
            }
            Err(why) => {
                self.save_in(TRY_AGAIN_AFTER, cx);
                Some(why)
            }
        };
        if trouble != self.trouble {
            self.trouble = trouble;
            cx.notify();
        }
    }

    /// Writes the notes if they changed. When another program (a second window on the same
    /// project) wrote the file meanwhile, its text is first copied aside, and the copy's name
    /// is returned: neither text is lost.
    fn write(&mut self, cx: &mut App) -> Result<Option<PathBuf>, String> {
        let (Notes::Open(editor), Some(file)) = (&self.notes, &self.file) else { return Ok(None) };
        if !editor.read(cx).is_dirty() {
            return Ok(None);
        }
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|err| err.to_string())?;
        }
        editor.update(cx, |editor, cx| {
            match editor.follow_disk(true, cx) {
                DiskChange::Conflict => self.copy_first = true,
                DiskChange::Unsettled => return Err("the file was changed by another program and cannot be read".to_string()),
                DiskChange::None | DiskChange::Reloaded => {}
            }
            let kept = if self.copy_first && file.exists() { Some(keep_copy(file).map_err(|err| err.to_string())?) } else { None };
            self.copy_first = false;
            editor.save(cx).map_err(|err| err.to_string())?;
            Ok(kept)
        })
    }

    /// Another window on the same project may have written the notes. Text that is not saved yet
    /// is left alone here; `write` deals with that.
    fn look_at_disk(&mut self, cx: &mut Context<Self>) {
        match &self.notes {
            Notes::Open(editor) => {
                if !editor.read(cx).is_dirty() {
                    editor.update(cx, |editor, cx| editor.follow_disk(true, cx));
                }
            }
            // Whatever was in the way may be gone.
            Notes::Stuck(_) => {
                self.notes = Notes::NotRead;
                cx.notify();
            }
            Notes::NotRead => {}
        }
    }
}

impl BlockView for NotesArea {
    fn status(&self, _cx: &App) -> Vec<StatusItem> {
        let mut items = Vec::new();
        if let Some(why) = &self.trouble {
            items.push(StatusItem { text: format!("Notes not saved: {why}"), tone: Tone::Error, grow: false });
        }
        if let Some(copy) = &self.kept {
            items.push(StatusItem { text: format!("Notes were also changed elsewhere; that text is in {}", display_name(copy)), tone: Tone::Warn, grow: false });
        }
        items
    }

    fn focus_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keyboard = match &self.notes {
            Notes::Open(editor) => editor.focus_handle(cx),
            _ => self.focus.clone(),
        };
        window.focus(&keyboard, cx);
    }

    fn woke(&mut self, cx: &mut Context<Self>) {
        self.look_at_disk(cx);
    }

    fn came_back(&mut self, cx: &mut Context<Self>) {
        self.look_at_disk(cx);
    }
}

impl Render for NotesArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Both do something only the first time (and when the block has moved to another window).
        self.open(window, cx);
        self.watch_window(window, cx);
        // The block was given the keyboard before there was a text to type in: it goes on to the
        // text now. Not in the middle of drawing, but right after.
        if matches!(self.notes, Notes::Open(_)) && self.focus.is_focused(window) {
            cx.defer_in(window, |area, window, cx| area.focus_now(window, cx));
        }
        let theme = cx.global::<Theme>();
        div().size_full().track_focus(&self.focus).map(|block| match &self.notes {
            Notes::Open(editor) => block.child(editor.clone()),
            Notes::NotRead => block,
            Notes::Stuck(why) => block
                .flex()
                .flex_col()
                .justify_center()
                .p(px(theme.space(4.)))
                .font_family(theme.ui_font.clone())
                .text_size(px(theme.ui_size))
                .text_color(theme.err)
                .child(div().w_full().text_center().child(why.clone())),
        })
    }
}
