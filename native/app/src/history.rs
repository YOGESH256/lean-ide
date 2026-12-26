//! The History block: the past of the file in front.
//!
//! Above, the commits that changed the file, newest first; below, what the picked one changed
//! in it. Like the Changes block it knows only what the `changes` crate finds out from git, and
//! never asks on the thread that draws the window.
//!
//! The file has two halves. `Past` is what is known and what to ask next: plain data, tested
//! without a window. `HistoryArea` draws it and carries the questions to git and back.
//!
//! When does it look? Whatever happens (another file in front, a save, a program that ended)
//! only notes that a look is wanted and asks for the block to be drawn. The question itself is
//! put while drawing. A block that is not on screen is not drawn, so it asks nothing; the note
//! stays, and the look is made when the block is seen again.

use crate::blocks::BlockView;
use crate::changes::{LEAST_LINES, allow_and_note, allowed_before, draw_line, draw_question, hint, tool};
use crate::editor_area::EditorArea;
use crate::hub::{self, Note};
use crate::paths::display_name;
use crate::theme::Theme;
// The crate that asks git, not the block of the same name.
use ::changes::{Commit, Diff, Entry, History, KEEP_COMMITS, Problem};
use gpui::{AnyElement, Context, Div, Entity, FocusHandle, ListHorizontalSizingBehavior, ScrollStrategy, Subscription, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list};
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

/// While a commit's changes are shown, the list above them is at most this many commits high
/// (and scrolls); the changes get the rest.
const COMMITS_ABOVE_CHANGES: f32 = 5.0;
/// Reading a history takes a moment. Only when it takes longer than this does the block say
/// so: words that flash up at every change of tab are worse than none.
const SAY_AFTER: Duration = Duration::from_millis(400);
/// While the question about the folder's programs is shown, this is how often the block checks
/// whether it was answered in the Changes block. (A look into the memory; git is not asked.)
const ANSWERED_ELSEWHERE: Duration = Duration::from_secs(1);

// ---- what is known, and what to ask next ----

/// What is known about the file in front.
#[derive(Debug, PartialEq)]
enum Known {
    /// git has not answered yet.
    NotYet,
    Read(History),
    /// There is nothing to show, and this is why.
    Stuck(Problem),
}

/// The row whose changes are shown below the list.
#[derive(Clone, Debug, PartialEq)]
enum Pick {
    Uncommitted,
    /// A commit, by its full name.
    Commit(String),
}

/// What the lower part has for the picked row.
#[derive(Debug, PartialEq)]
enum Shown {
    Reading,
    Read(Diff),
    Stuck(Problem),
}

/// One row of the list.
#[derive(Debug, PartialEq)]
enum Row<'a> {
    Uncommitted,
    Commit(&'a Commit),
    /// The last row: there are more commits than are listed.
    More,
}

/// A question for git. It holds all it needs, so it can be asked on another thread.
#[derive(Clone, Debug, PartialEq)]
enum Question {
    History { file: PathBuf },
    Uncommitted { file: PathBuf, top: PathBuf, entry: Entry },
    Commit { file: PathBuf, top: PathBuf, commit: Commit },
}

#[derive(Debug)]
enum Answer {
    History(Result<History, Problem>),
    Diff(Result<Diff, Problem>),
}

impl Question {
    /// Asks git and waits for it. Not for the thread that draws.
    fn ask(&self) -> Answer {
        match self {
            Question::History { file } => Answer::History(::changes::history(file)),
            Question::Uncommitted { top, entry, .. } => Answer::Diff(::changes::uncommitted_diff(top, entry)),
            Question::Commit { top, commit, .. } => Answer::Diff(::changes::commit_diff(top, commit)),
        }
    }

    fn file(&self) -> &PathBuf {
        match self {
            Question::History { file } | Question::Uncommitted { file, .. } | Question::Commit { file, .. } => file,
        }
    }

    /// The row the question is about; None for the list itself.
    fn pick(&self) -> Option<Pick> {
        match self {
            Question::History { .. } => None,
            Question::Uncommitted { .. } => Some(Pick::Uncommitted),
            Question::Commit { commit, .. } => Some(Pick::Commit(commit.id.clone())),
        }
    }
}

struct Past {
    /// The file in front; None when there is none, or a text that was never saved.
    file: Option<PathBuf>,
    known: Known,
    picked: Option<Pick>,
    shown: Shown,
    look_wanted: bool,
    diff_wanted: bool,
    /// A question is with git right now. The next one waits for its answer, so that going
    /// through twenty tabs quickly does not start twenty gits.
    asking: bool,
}

impl Past {
    fn new(file: Option<PathBuf>) -> Self {
        Self { file, known: Known::NotYet, picked: None, shown: Shown::Reading, look_wanted: true, diff_wanted: false, asking: false }
    }

    /// Another file may be in front now. Returns whether it is another one.
    fn front(&mut self, file: Option<PathBuf>) -> bool {
        if self.file == file {
            return false;
        }
        self.file = file;
        self.unpick();
        // Without git there is none for the next file either (see `something_changed`).
        if self.known != Known::Stuck(Problem::NoGit) {
            self.known = Known::NotYet;
            self.look_wanted = true;
        }
        true
    }

    /// A file was saved or a program has ended: what is shown may be out of date. Without git
    /// there is no use in asking again each time (on a Mac every try offers to install the
    /// developer tools); that is for `look_again`.
    fn something_changed(&mut self) {
        if self.known != Known::Stuck(Problem::NoGit) {
            self.look_wanted = true;
        }
    }

    /// The block has come on screen or the window is back in front: look in any case.
    fn look_again(&mut self) {
        self.look_wanted = true;
    }

    /// The next question for git, if there is one and none is out. What the person clicked on
    /// comes first.
    fn next_question(&mut self) -> Option<Question> {
        if self.asking {
            return None;
        }
        let file = self.file.clone()?;
        let mut question = None;
        if std::mem::take(&mut self.diff_wanted)
            && let Known::Read(history) = &self.known
        {
            let top = history.top.clone();
            question = match self.picked.as_ref() {
                Some(Pick::Uncommitted) => history.uncommitted.clone().map(|entry| Question::Uncommitted { file: file.clone(), top, entry }),
                Some(Pick::Commit(id)) => history.commits.iter().find(|commit| commit.id == *id).map(|commit| Question::Commit { file: file.clone(), top, commit: commit.clone() }),
                None => None,
            };
        }
        if question.is_none() && std::mem::take(&mut self.look_wanted) {
            question = Some(Question::History { file });
        }
        self.asking = question.is_some();
        question
    }

    /// Takes the answer to a question. One about a file that is no longer in front, or about a
    /// row that is no longer picked, is dropped.
    fn take(&mut self, question: &Question, answer: Answer) {
        self.asking = false;
        if self.file.as_ref() != Some(question.file()) {
            return;
        }
        match answer {
            Answer::History(Ok(history)) => {
                let still_there = match &self.picked {
                    None => true,
                    Some(Pick::Uncommitted) => history.uncommitted.is_some(),
                    Some(Pick::Commit(id)) => history.commits.iter().any(|commit| commit.id == *id),
                };
                if !still_there {
                    self.unpick();
                }
                // A commit never changes, so what was read of it holds. The file on disk does:
                // its changes are read again, and the old ones stay on screen until then.
                if self.picked == Some(Pick::Uncommitted) || (self.picked.is_some() && !matches!(self.shown, Shown::Read(_))) {
                    self.diff_wanted = true;
                }
                self.known = Known::Read(history);
            }
            Answer::History(Err(problem)) => {
                self.unpick();
                self.known = Known::Stuck(problem);
            }
            Answer::Diff(diff) if question.pick() == self.picked => {
                self.shown = match diff {
                    Ok(diff) => Shown::Read(diff),
                    // The folder's settings came to name programs in between: the whole block
                    // puts the question, as it does when the list is read.
                    Err(problem @ Problem::Asks { .. }) => {
                        self.unpick();
                        self.known = Known::Stuck(problem);
                        return;
                    }
                    Err(problem) => Shown::Stuck(problem),
                };
            }
            Answer::Diff(_) => {}
        }
    }

    fn pick(&mut self, pick: Pick) {
        if self.picked.as_ref() != Some(&pick) {
            self.picked = Some(pick);
            self.shown = Shown::Reading;
            self.diff_wanted = true;
        }
    }

    fn unpick(&mut self) {
        self.picked = None;
        self.shown = Shown::Reading;
        self.diff_wanted = false;
    }

    /// The question about the folder's programs was answered with yes: ask git now.
    fn allowed(&mut self) {
        self.known = Known::NotYet;
        self.look_wanted = true;
    }

    // ---- the rows ----

    fn row_count(&self) -> usize {
        let Known::Read(history) = &self.known else { return 0 };
        usize::from(history.uncommitted.is_some()) + history.commits.len() + usize::from(history.more)
    }

    fn row(&self, ix: usize) -> Option<Row<'_>> {
        let Known::Read(history) = &self.known else { return None };
        let first = usize::from(history.uncommitted.is_some());
        if ix < first {
            return Some(Row::Uncommitted);
        }
        match history.commits.get(ix - first) {
            Some(commit) => Some(Row::Commit(commit)),
            None => (history.more && ix - first == history.commits.len()).then_some(Row::More),
        }
    }

    /// What to say in place of the list, and whether it is bad news; None when there is a list
    /// (or a question to put).
    fn instead(&self) -> Option<(String, bool)> {
        if self.file.is_none() {
            return Some(("There is no file in front, so there is no history to show".to_string(), false));
        }
        match &self.known {
            Known::NotYet => Some(("Reading the history…".to_string(), false)),
            Known::Stuck(Problem::Asks { .. }) => None,
            // Not being a repository, or having no git, is no fault of anyone's: quiet words.
            Known::Stuck(problem) => Some((problem.to_string(), matches!(problem, Problem::Failed(_)))),
            Known::Read(history) if history.commits.is_empty() => Some(("No history yet: this file was never committed".to_string(), false)),
            Known::Read(_) => None,
        }
    }

    /// A few quiet words to go after the file's name.
    fn count(&self) -> String {
        match &self.known {
            Known::Read(history) if history.more => format!("more than {KEEP_COMMITS} commits"),
            Known::Read(history) => match history.commits.len() {
                0 => String::new(),
                1 => "1 commit".to_string(),
                count => format!("{count} commits"),
            },
            _ => String::new(),
        }
    }
}

// ---- the block ----

pub struct HistoryArea {
    past: Past,
    /// When the wait for the history of the file in front began.
    waiting_since: Instant,
    /// A check whether the question was answered elsewhere is on its way.
    checking: bool,
    /// The answer to the question could not be noted.
    trouble: Option<String>,
    list_scroll: UniformListScrollHandle,
    diff_scroll: UniformListScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl HistoryArea {
    pub fn new(editor: &Entity<EditorArea>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The file the window was opened with was announced before this block was there to
        // hear it, so the editor is asked once. From then on the notes say it.
        let file = editor.read(cx).front_file(cx).and_then(|front| front.path);
        let subscriptions = vec![
            cx.subscribe(&hub::hub(cx), |area, _, note: &Note, cx| match note {
                Note::ActiveFile(file) => area.front(file.clone(), cx),
                // Also the save of another file, and a program that may have changed any.
                Note::FileSaved(_) | Note::CommandDone => {
                    area.past.something_changed();
                    cx.notify();
                }
                _ => {}
            }),
            // Coming back to the window: a commit may have been made elsewhere meanwhile. (For
            // a floating window the shell says so, see `came_back` below.)
            cx.observe_window_activation(window, |area, window, cx| {
                if window.is_window_active() {
                    area.look_again(cx);
                }
            }),
        ];
        Self {
            past: Past::new(file),
            waiting_since: Instant::now(),
            checking: false,
            trouble: None,
            list_scroll: UniformListScrollHandle::new(),
            diff_scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn front(&mut self, file: Option<PathBuf>, cx: &mut Context<Self>) {
        if !self.past.front(file) {
            return;
        }
        self.trouble = None;
        self.list_scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        self.wait_for_answer(cx);
        cx.notify();
    }

    /// Notes when the wait began, and has the block drawn once more when it has become long
    /// enough to say something about it.
    fn wait_for_answer(&mut self, cx: &mut Context<Self>) {
        self.waiting_since = Instant::now();
        cx.spawn(async move |area, cx| {
            cx.background_executor().timer(SAY_AFTER).await;
            let _ = area.update(cx, |area, cx| {
                if area.past.known == Known::NotYet {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn look_again(&mut self, cx: &mut Context<Self>) {
        self.past.look_again();
        cx.notify();
    }

    /// Puts the next question to git, if there is one. Called while drawing, and only there:
    /// so nothing is asked while nobody can see the block.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let Some(question) = self.past.next_question() else { return };
        let asked = cx.background_executor().spawn(async move {
            let answer = question.ask();
            (question, answer)
        });
        cx.spawn(async move |area, cx| {
            let (question, answer) = asked.await;
            let _ = area.update(cx, |area, cx| {
                area.past.take(&question, answer);
                // The person said yes to exactly these programs at an earlier start: the
                // answer holds, and is not asked for again.
                if let Known::Stuck(Problem::Asks { top, mark, .. }) = &area.past.known
                    && !::changes::is_trusted(top, mark)
                    && allowed_before(top, mark)
                {
                    area.past.allowed();
                }
                // Drawing also puts the next question, if one came up meanwhile.
                cx.notify();
            });
        })
        .detach();
    }

    /// The question is on screen here, and in the Changes block too if that is on screen. An
    /// answer given there counts here, so the block checks for one as long as it is drawn.
    fn check_for_answer(&mut self, cx: &mut Context<Self>) {
        if self.checking || !matches!(self.past.known, Known::Stuck(Problem::Asks { .. })) {
            return;
        }
        self.checking = true;
        cx.spawn(async move |area, cx| {
            cx.background_executor().timer(ANSWERED_ELSEWHERE).await;
            let _ = area.update(cx, |area, cx| {
                area.checking = false;
                if let Known::Stuck(Problem::Asks { top, mark, .. }) = &area.past.known
                    && ::changes::is_trusted(top, mark)
                {
                    area.past.allowed();
                    area.wait_for_answer(cx);
                }
                // On screen, being drawn starts the next check; off the screen this was the last.
                cx.notify();
            });
        })
        .detach();
    }

    fn allow_programs(&mut self, cx: &mut Context<Self>) {
        let Known::Stuck(Problem::Asks { top, mark, .. }) = &self.past.known else { return };
        self.trouble = allow_and_note(top, mark).err();
        self.past.allowed();
        self.wait_for_answer(cx);
        cx.notify();
    }

    fn click_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        let pick = match self.past.row(ix) {
            Some(Row::Uncommitted) => Pick::Uncommitted,
            Some(Row::Commit(commit)) => Pick::Commit(commit.id.clone()),
            Some(Row::More) | None => return,
        };
        if self.past.picked.as_ref() != Some(&pick) {
            self.past.pick(pick);
            self.diff_scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
            // The list gets shorter when changes are shown under it.
            self.list_scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    // ---- drawing ----

    /// One row of the list. Every row is two lines high, because a commit needs two: its
    /// message, and under it who, when and which.
    fn draw_row(&self, ix: usize, now: i64, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let row = div().w_full().h(px(row_height(theme))).flex().flex_col().justify_center().px(px(theme.space(3.)));
        let (above, below, is_picked) = match self.past.row(ix) {
            None => return row.into_any_element(),
            Some(Row::More) => return row.text_color(theme.ink_3).child(div().w_full().truncate().child(format!("Older commits are not listed: only the newest {KEEP_COMMITS} are"))).into_any_element(),
            Some(Row::Uncommitted) => ("Not committed yet".to_string(), div().min_w_0().truncate().child("Changed since the last commit"), self.past.picked == Some(Pick::Uncommitted)),
            Some(Row::Commit(commit)) => {
                let is_picked = matches!(&self.past.picked, Some(Pick::Commit(id)) if *id == commit.id);
                let date = commit.date.clone();
                let below = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(theme.space(2.)))
                    // In a narrow column the name gives way; when and which stay whole.
                    .child(div().min_w_0().truncate().child(commit.author.clone()))
                    .child(div().id(("history-when", ix)).flex_none().child(::changes::ago(commit.when, now)).tooltip(move |_, cx| cx.new(|_| FullDate(date.clone())).into()))
                    .child(div().flex_1())
                    .child(div().flex_none().text_color(theme.ink_3.opacity(0.7)).child(commit.short.clone()));
                (if commit.subject.is_empty() { "(no message)".to_string() } else { commit.subject.clone() }, below, is_picked)
            }
        };
        row.id(("history-row", ix))
            .when(is_picked, |row| row.bg(theme.active))
            .when(!is_picked, |row| row.hover(|style| style.bg(theme.hover)))
            .on_click(cx.listener(move |area, _, _, cx| area.click_row(ix, cx)))
            .child(div().w_full().truncate().text_color(if is_picked { theme.ink } else { theme.ink_2 }).child(above))
            .child(below.text_size(px(theme.ui_size - 1.)).text_color(theme.ink_3))
            .into_any_element()
    }

    /// The lower part: which commit, then what it changed in the file.
    fn draw_changes(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (Some(pick), Known::Read(history)) = (&self.past.picked, &self.past.known) else { return None };
        let commit = match pick {
            Pick::Uncommitted => None,
            Pick::Commit(id) => Some(history.commits.iter().find(|commit| commit.id == *id)?),
        };
        let was = match commit {
            Some(commit) => commit.was.as_ref(),
            None => history.uncommitted.as_ref().and_then(|entry| entry.was.as_ref()),
        };
        let name = commit.map_or("Not committed yet".to_string(), |commit| commit.short.clone());
        let title = div()
            .h(px(theme.row_height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(theme.space(2.)))
            .pl(px(theme.space(3.)))
            .pr(px(theme.space(1.5)))
            .child(div().flex_none().text_color(theme.ink_2).child(name))
            .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_3).children(was.map(|was| format!("was {}", was.to_string_lossy()))))
            .child(tool("history-close", "×", theme).on_click(cx.listener(|area, _, _, cx| {
                area.past.unpick();
                cx.notify();
            })));

        let body = match &self.past.shown {
            Shown::Reading => div().flex_1().into_any_element(),
            Shown::Stuck(problem) => hint(problem.to_string(), true, theme),
            Shown::Read(diff) => {
                let instead = match (commit, &history.uncommitted) {
                    (Some(commit), _) => ::changes::instead_of_commit(diff, commit),
                    (None, Some(entry)) => ::changes::instead_of_uncommitted(diff, entry),
                    (None, None) => None,
                };
                match instead {
                    Some(why) => hint(why.to_string(), false, theme),
                    None => {
                        // As in the Changes block: only the lines in view are built, and long
                        // ones are reached by scrolling sideways.
                        let lines = cx.processor(|area: &mut Self, range: Range<usize>, _window, cx| {
                            let theme = cx.global::<Theme>();
                            let Shown::Read(diff) = &area.past.shown else { return Vec::new() };
                            range.map(|ix| draw_line(diff, ix, theme)).collect::<Vec<_>>()
                        });
                        let count = diff.lines.len() + usize::from(diff.more > 0);
                        uniform_list("history-lines", count, lines)
                            .track_scroll(&self.diff_scroll)
                            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                            .with_width_from_item(diff.widest())
                            .flex_1()
                            .min_h_0()
                            .into_any_element()
                    }
                }
            }
        };
        Some(div().flex_1().min_h(px(theme.line_height * LEAST_LINES)).flex().flex_col().border_t_1().border_color(theme.line).child(title).child(body).into_any_element())
    }

    fn draw_list(&self, with_changes: bool, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let rows = cx.processor(|area: &mut Self, range: Range<usize>, _window, cx| {
            let theme = cx.global::<Theme>().clone();
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |passed| passed.as_secs() as i64);
            range.map(|ix| area.draw_row(ix, now, &theme, cx)).collect::<Vec<_>>()
        });
        let count = self.past.row_count();
        let list = uniform_list("history-rows", count, rows).track_scroll(&self.list_scroll).flex_1().min_h_0();
        let part = div().flex().flex_col().min_h_0().pb(px(theme.space(1.))).child(list);
        if with_changes {
            part.h(px((count as f32).min(COMMITS_ABOVE_CHANGES) * row_height(theme) + theme.space(1.)))
        } else {
            part.flex_1()
        }
    }
}

/// The height of one commit in the list: two lines of text and a little air.
fn row_height(theme: &Theme) -> f32 {
    theme.row_height * 1.5 + theme.space(1.)
}

/// The full date of a commit, next to the pointer.
struct FullDate(String);

impl Render for FullDate {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        div()
            .px(px(theme.space(2.)))
            .py(px(theme.space(1.)))
            .rounded(px(theme.control_radius))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.line)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size - 1.))
            .text_color(theme.ink_2)
            .child(self.0.clone())
    }
}

impl BlockView for HistoryArea {
    fn focus_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }
    fn woke(&mut self, cx: &mut Context<Self>) {
        self.look_again(cx);
    }
    fn came_back(&mut self, cx: &mut Context<Self>) {
        self.look_again(cx);
    }
}

impl Render for HistoryArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ask(cx);
        self.check_for_answer(cx);
        let theme = cx.global::<Theme>().clone();

        let header = self.past.file.as_ref().map(|file| {
            div()
                .h(px(theme.row_height))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(theme.space(2.)))
                .px(px(theme.space(3.)))
                .child(div().min_w_0().truncate().text_color(theme.ink_2).child(display_name(file)))
                .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_3).child(self.past.count()))
        });
        let trouble = self.trouble.clone().map(|trouble| div().flex_none().px(px(theme.space(3.))).py(px(theme.space(1.))).text_color(theme.err).child(trouble));

        let changes = self.draw_changes(&theme, cx);
        let list = if let (Some(_), Known::Stuck(Problem::Asks { programs, .. })) = (&self.past.file, &self.past.known) {
            draw_question(programs, "no history is shown", &theme, cx.listener(|area, _, _, cx| area.allow_programs(cx)))
        } else if let Some((words, bad)) = self.past.instead() {
            let too_soon = self.past.file.is_some() && self.past.known == Known::NotYet && self.waiting_since.elapsed() < SAY_AFTER;
            if too_soon { div().flex_1().into_any_element() } else { hint(words, bad, &theme) }
        } else {
            self.draw_list(changes.is_some(), &theme, cx).into_any_element()
        };

        // No background of its own: the group the block sits in has one, which a template may
        // have made see-through or round.
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            .children(header)
            .children(trouble)
            .child(list)
            .children(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::changes::Did;

    fn commit(letter: &str) -> Commit {
        Commit { id: letter.repeat(40), short: letter.repeat(7), when: 0, date: String::new(), author: "Ann".into(), subject: format!("commit {letter}"), did: Did::Changed, path: "a.txt".into(), was: None }
    }

    fn history(commits: &[&str], uncommitted: bool) -> History {
        let entry = Entry { path: "a.txt".into(), was: None, staged: None, unstaged: Some(::changes::Change::Modified), ids: String::new() };
        History { top: "/repo".into(), uncommitted: uncommitted.then_some(entry), commits: commits.iter().map(|letter| commit(letter)).collect(), more: false }
    }

    /// The block with `a.txt` in front and this history read.
    fn read(history: History) -> Past {
        let mut past = Past::new(Some("/repo/a.txt".into()));
        let question = past.next_question().expect("nothing was asked");
        past.take(&question, Answer::History(Ok(history)));
        past
    }

    fn lines() -> Diff {
        Diff { first_change: Some(3), ..Diff::default() }
    }

    #[test]
    fn an_answer_about_a_file_that_is_no_longer_in_front_is_dropped() {
        let mut past = Past::new(Some("/repo/a.txt".into()));
        let question = past.next_question().unwrap();
        assert!(past.front(Some("/repo/b.txt".into())));
        // One question at a time: the next waits for the answer of the first.
        assert_eq!(past.next_question(), None);
        past.take(&question, Answer::History(Ok(history(&["a"], false))));
        assert_eq!(past.known, Known::NotYet);
        assert_eq!(past.next_question(), Some(Question::History { file: "/repo/b.txt".into() }));
    }

    #[test]
    fn the_same_file_named_again_is_not_read_again() {
        let mut past = read(history(&["a"], false));
        past.pick(Pick::Commit("a".repeat(40)));
        assert!(!past.front(Some("/repo/a.txt".into())));
        assert!(past.picked.is_some());
    }

    #[test]
    fn a_click_on_a_commit_reads_what_it_changed_and_a_later_click_wins() {
        let mut past = read(history(&["a", "b"], false));
        assert_eq!(past.next_question(), None);
        past.pick(Pick::Commit("a".repeat(40)));
        let first = past.next_question().unwrap();
        assert_eq!(first.pick(), Some(Pick::Commit("a".repeat(40))));
        past.pick(Pick::Commit("b".repeat(40)));
        past.take(&first, Answer::Diff(Ok(lines())));
        assert_eq!(past.shown, Shown::Reading, "the changes of another commit were shown");
        let second = past.next_question().unwrap();
        past.take(&second, Answer::Diff(Ok(lines())));
        assert_eq!(past.shown, Shown::Read(lines()));
    }

    #[test]
    fn after_a_save_a_commit_stays_as_it_was_read_and_uncommitted_changes_are_read_again() {
        for (pick, again) in [(Pick::Commit("a".repeat(40)), false), (Pick::Uncommitted, true)] {
            let mut past = read(history(&["a"], true));
            past.pick(pick.clone());
            let question = past.next_question().unwrap();
            past.take(&question, Answer::Diff(Ok(lines())));
            past.something_changed();
            let question = past.next_question().unwrap();
            assert!(matches!(question, Question::History { .. }));
            past.take(&question, Answer::History(Ok(history(&["a"], true))));
            // What was on screen stays there meanwhile.
            assert_eq!(past.shown, Shown::Read(lines()));
            assert_eq!(past.next_question().is_some(), again, "{pick:?}");
        }
    }

    #[test]
    fn what_is_picked_goes_when_it_is_no_longer_in_the_history() {
        // The changes were committed; or the commit was replaced by another one.
        for (pick, now) in [(Pick::Uncommitted, history(&["b", "a"], false)), (Pick::Commit("a".repeat(40)), history(&["c"], true))] {
            let mut past = read(history(&["a"], true));
            past.pick(pick);
            let question = past.next_question().unwrap();
            past.take(&question, Answer::Diff(Ok(lines())));
            past.look_again();
            let question = past.next_question().unwrap();
            past.take(&question, Answer::History(Ok(now)));
            assert_eq!(past.picked, None);
            assert_eq!(past.next_question(), None);
        }
    }

    #[test]
    fn the_list_starts_with_what_is_not_committed_and_ends_by_saying_there_is_more() {
        let past = read(History { more: true, ..history(&["a", "b"], true) });
        assert_eq!(past.row_count(), 4);
        assert_eq!(past.row(0), Some(Row::Uncommitted));
        assert_eq!((past.row(1), past.row(2)), (Some(Row::Commit(&commit("a"))), Some(Row::Commit(&commit("b")))));
        assert_eq!((past.row(3), past.row(4)), (Some(Row::More), None));
        let past = read(history(&["a"], false));
        assert_eq!((past.row_count(), past.row(0), past.row(1)), (1, Some(Row::Commit(&commit("a"))), None));
    }

    #[test]
    fn every_reason_for_having_no_list_is_said_plainly() {
        let mut past = Past::new(None);
        assert_eq!(past.next_question(), None, "git was asked about no file");
        assert_eq!(past.instead().unwrap(), ("There is no file in front, so there is no history to show".to_string(), false));
        past.front(Some("/repo/a.txt".into()));
        let mut said = |answer| {
            past.look_again();
            let question = past.next_question().unwrap();
            past.take(&question, Answer::History(answer));
            past.instead()
        };
        assert_eq!(said(Ok(history(&[], true))), Some(("No history yet: this file was never committed".to_string(), false)));
        assert_eq!(said(Err(Problem::NotARepository)), Some(("This folder is not a git repository".to_string(), false)));
        assert_eq!(said(Err(Problem::NoGit)), Some(("git was not found".to_string(), false)));
        assert_eq!(said(Err(Problem::Failed("git: broken".into()))), Some(("git: broken".to_string(), true)));
        // The question takes the place of the list; there are no words beside it.
        assert_eq!(said(Err(Problem::Asks { top: "/repo".into(), programs: vec!["x".into()], mark: "m".into() })), None);
        assert_eq!(said(Ok(history(&["a"], false))), None);
    }

    #[test]
    fn without_git_it_is_only_tried_again_when_the_window_or_the_block_comes_back() {
        let mut past = Past::new(Some("/repo/a.txt".into()));
        let question = past.next_question().unwrap();
        past.take(&question, Answer::History(Err(Problem::NoGit)));
        past.something_changed();
        past.front(Some("/repo/b.txt".into()));
        assert_eq!(past.next_question(), None);
        past.look_again();
        assert_eq!(past.next_question(), Some(Question::History { file: "/repo/b.txt".into() }));
    }

    #[test]
    fn a_question_that_comes_up_while_reading_a_commit_takes_the_place_of_the_list() {
        let asks = Problem::Asks { top: "/repo".into(), programs: vec!["x".into()], mark: "m".into() };
        let mut past = read(history(&["a"], false));
        past.pick(Pick::Commit("a".repeat(40)));
        let question = past.next_question().unwrap();
        past.take(&question, Answer::Diff(Err(asks.clone())));
        assert_eq!((&past.picked, &past.known), (&None, &Known::Stuck(asks)));
        // Nothing more is asked until the person has answered; then the list is read.
        assert_eq!(past.next_question(), None);
        past.allowed();
        assert!(matches!(past.next_question(), Some(Question::History { .. })));
    }
}
