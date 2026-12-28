//! What the editor block asks the language helper about names: which one could stand at the
//! cursor (the list of suggestions), and where one is defined (Go to Definition, and Go Back).
//!
//! The text view says when (`EditorEvent`) and shows what comes of it; here are the questions
//! and the answers, because the helper belongs to the block and not to one file.

use super::*;
use crate::language::Asked;
use motion::{Jumps, Origin};
use suggest::Answered;

/// How long a jump may take before the status bar says that the helper is still looking.
const SLOW: Duration = Duration::from_secs(1);

/// How the line begins that says so.
const LOOKING: &str = "Looking for the definition of";
const NO_HELPER: &str = "This language has no helper running";
const HELPER_STARTS: &str = "The language helper is still starting; try again in a moment";

/// A question about a definition that is with the helper.
struct LookUp {
    id: u64,
    name: String,
    /// Where the person was when they asked: this tab, with this text and the cursor here. If
    /// that has changed when the answer comes, they are doing something else by now.
    editor: EntityId,
    version: u64,
    from: Origin,
    /// The start of the name that is looked up.
    name_at: text::Pos,
}

/// What the block keeps for jumping to definitions.
#[derive(Default)]
pub struct Names {
    look_up: Option<LookUp>,
    /// Where the jump starts that is being made: the file it goes to is not open yet. It is
    /// remembered as a place to go back to only when the jump has really happened.
    leaving: Option<Origin>,
    jumps: Jumps,
}

impl Names {
    /// Forgets the open question about a definition when it was asked from one of these files.
    /// Returns whether it was.
    fn forget_look_up_in(&mut self, files: &[PathBuf]) -> bool {
        self.look_up.take_if(|look_up| files.contains(&look_up.from.path)).is_some()
    }
}

impl EditorArea {
    // ---- suggestions ----

    /// Letters were taken away before the cursor: what the list holds may have been picked for
    /// the longer word, and then the helper is asked again.
    pub(super) fn letters_taken_away(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        if let Some(why) = editor.read(cx).more_suggestions_to_ask() {
            self.ask_for_suggestions(editor, &why, false, cx);
        }
    }

    /// Letters were typed in a tab: asks for suggestions, when there may be some.
    pub(super) fn letters_typed(&mut self, editor: &Entity<EditorView>, letters: &str, cx: &mut Context<Self>) {
        let (Some(language), Some(path)) = (self.language.clone(), editor.read(cx).path.clone()) else { return };
        let wanted_sign = language.update(cx, |language, _| language.wants_asking_after(&path, letters));
        if let Some(why) = editor.read(cx).why_ask(letters, wanted_sign) {
            self.ask_for_suggestions(editor, &why, false, cx);
        }
    }

    /// Asks the helper what could stand at the cursor of a tab. `by_hand`: the person pressed
    /// the key for it, and is told when nothing can come of it.
    pub(super) fn ask_for_suggestions(&mut self, editor: &Entity<EditorView>, why: &lsp::Why, by_hand: bool, cx: &mut Context<Self>) {
        let spot = editor.read(cx).suggestion_spot();
        let asked = self.ask_helper(editor, cx, |language, path| language.ask_suggestions(path, spot.place(), why));
        match asked {
            Asked::Question(id) => editor.update(cx, |editor, _| editor.suggestions_asked(id, spot, why, by_hand)),
            Asked::NotYet if by_hand => self.show(HELPER_STARTS, false, cx),
            Asked::NoHelper if by_hand => self.show(NO_HELPER, false, cx),
            Asked::NotYet | Asked::NoHelper => {}
        }
    }

    /// Suggestions came: they go to the tab that waits for them, if one still does.
    pub(super) fn suggestions_came(&mut self, id: u64, found: lsp::Suggestions, cx: &mut Context<Self>) {
        let waiting = self.tabs.iter().map(|tab| &tab.editor).find(|editor| editor.read(cx).waits_for_suggestions(id));
        let Some(editor) = waiting.cloned() else { return };
        let answered = editor.update(cx, |editor, cx| editor.take_suggestions(id, found, cx));
        // More was typed while the helper was thinking, and what it said is not enough for that.
        if let Some(why) = editor.read(cx).more_suggestions_to_ask() {
            self.ask_for_suggestions(&editor, &why, false, cx);
        } else if answered == (Answered::Nothing { by_hand: true }) {
            self.show("No suggestions here", false, cx);
        }
    }

    /// Puts away the lists of all tabs: another tab comes to the front.
    pub(super) fn close_all_suggestions(&mut self, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            tab.editor.update(cx, |editor, cx| editor.close_suggestions(cx));
        }
    }

    // ---- jumping to a definition ----

    /// Asks where the name at the cursor is defined. The jump follows with the answer.
    pub(super) fn go_to_definition(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else { return self.show("No file is open to look up a name in", false, cx) };
        let view = editor.read(cx);
        let Some(name_at) = view.name_at_cursor() else { return self.show("There is no name at the cursor", false, cx) };
        let (name, version, pos, path) = (view.buffer.slice(name_at.clone()), view.buffer.version(), view.cursor(), view.path.clone());
        // Asked about the start of the name: a cursor right behind it is not in it any more.
        let place = (name_at.start.line, lsp::byte_to_utf16(view.buffer.line(name_at.start.line), name_at.start.col));
        let asked = self.ask_helper(&editor, cx, |language, path| language.ask_definition(path, place));
        match (asked, path) {
            (Asked::Question(id), Some(path)) => {
                self.names.look_up = Some(LookUp { id, name, editor: editor.entity_id(), version, from: Origin { path, pos }, name_at: name_at.start });
                self.say_when_slow(id, cx);
            }
            (Asked::NotYet, _) => self.show(HELPER_STARTS, false, cx),
            _ => self.show(NO_HELPER, false, cx),
        }
    }

    /// Says so in the status bar when the question with this number is not answered soon.
    fn say_when_slow(&mut self, id: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |area, cx| {
            cx.background_executor().timer(SLOW).await;
            let _ = area.update(cx, |area, cx| {
                if let Some(look_up) = area.names.look_up.as_ref().filter(|look_up| look_up.id == id) {
                    let words = format!("{LOOKING} {}…", look_up.name);
                    area.show(words, false, cx);
                }
            });
        })
        .detach();
    }

    /// The helper has said where a name is defined. The file is opened by a note on the hub,
    /// like any file another block asks for: the shell knows the window this block is in.
    pub(super) fn definition_came(&mut self, id: u64, targets: Vec<lsp::Target>, cx: &mut Context<Self>) {
        let Some(look_up) = self.names.look_up.take_if(|look_up| look_up.id == id) else { return };
        // It is not being looked for any more.
        self.message.take_if(|message| message.text.starts_with(LOOKING));
        cx.notify();
        // The person has gone on to something else: to be thrown elsewhere now would disturb.
        let still_there = self.active_editor().is_some_and(|editor| {
            let view = editor.read(cx);
            editor.entity_id() == look_up.editor && view.buffer.version() == look_up.version && view.cursor() == look_up.from.pos
        });
        if !still_there {
            return;
        }
        let Some(target) = targets.into_iter().next() else {
            return self.show(format!("No definition found for {}", look_up.name), false, cx);
        };
        self.names.leaving = Some(look_up.from).filter(|from| !self.is_same_name(from, look_up.name_at, &target, cx));
        hub::post(Note::OpenPlace(target.path, target.place), cx);
    }

    /// Whether the jump would end at the very name it started from (the cursor was on the
    /// definition already). That is no jump, and nothing to go back from.
    fn is_same_name(&self, from: &Origin, name_at: text::Pos, target: &lsp::Target, cx: &App) -> bool {
        let Some(editor) = self.active_editor() else { return false };
        let line = editor.read(cx).buffer.line(name_at.line);
        canonical(&target.path) == from.path && target.place == (name_at.line, lsp::byte_to_utf16(line, name_at.col))
    }

    /// Opens a file and puts the cursor at a place in it: the end of a jump.
    pub(super) fn open_place(&mut self, path: &Path, place: lsp::Place, window: &mut Window, cx: &mut Context<Self>) {
        let leaving = self.names.leaving.take();
        if let Some(editor) = self.open_in_front(path, window, cx) {
            editor.update(cx, |editor, cx| editor.go_to_place(place, cx));
            if let Some(origin) = leaving {
                self.names.jumps.left(origin);
            }
        }
    }

    /// Goes back to where the latest jump started.
    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(origin) = self.names.jumps.back() else { return self.show("Nowhere to go back to", false, cx) };
        if let Some(editor) = self.open_in_front(&origin.path, window, cx) {
            editor.update(cx, |editor, cx| editor.go_to(origin.pos, cx));
        }
    }

    /// Opens a file and returns its editor. None when it could not be opened, which the
    /// status bar says then.
    pub(super) fn open_in_front(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<EditorView>> {
        self.open_path(path.to_path_buf(), window, cx);
        let path = canonical(path);
        self.active_editor().filter(|editor| editor.read(cx).path.as_deref() == Some(path.as_path())).cloned()
    }

    // ---- both ----

    /// A helper is gone that these open files were on, and what was asked of it about them will
    /// not be answered. Files on other helpers are not touched.
    pub(super) fn helper_stopped(&mut self, files: &[PathBuf], cx: &mut Context<Self>) {
        for tab in &self.tabs {
            if tab.editor.read(cx).path.as_ref().is_some_and(|path| files.contains(path)) {
                tab.editor.update(cx, |editor, cx| editor.close_suggestions(cx));
            }
        }
        if self.names.forget_look_up_in(files) {
            self.show(NO_HELPER, false, cx);
        }
    }

    /// Asks the helper of a tab's file something. A text without a file has no helper.
    fn ask_helper(&self, editor: &Entity<EditorView>, cx: &mut Context<Self>, ask: impl FnOnce(&mut Language, &Path) -> Asked) -> Asked {
        match (&self.language, editor.read(cx).path.clone()) {
            (Some(language), Some(path)) => language.update(cx, |language, _| ask(language, &path)),
            _ => Asked::NoHelper,
        }
    }

    /// Tells the editor in front whether its names can be clicked: only while a helper runs
    /// that could say where they are defined.
    pub(super) fn tell_can_jump(&self, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor() else { return };
        let can_jump = match (&self.language, &editor.read(cx).path) {
            (Some(language), Some(path)) => language.read(cx).has_helper(path),
            _ => false,
        };
        editor.update(cx, |editor, _| editor.set_can_jump(can_jump));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_question_from_a_file_of_the_stopped_helper_is_forgotten() {
        let from = Origin { path: "/p/a.py".into(), pos: text::Pos::new(0, 0) };
        let look_up = LookUp { id: 7, name: "total".into(), editor: EntityId::from(1), version: 0, from, name_at: text::Pos::new(0, 0) };
        let mut names = Names { look_up: Some(look_up), ..Names::default() };
        // The helper of a TypeScript tab stopped: the question to pyright stays open.
        assert!(!names.forget_look_up_in(&["/p/b.ts".into()]));
        assert!(names.look_up.is_some());
        assert!(names.forget_look_up_in(&["/p/c.py".into(), "/p/a.py".into()]));
        assert!(names.look_up.is_none());
    }
}
