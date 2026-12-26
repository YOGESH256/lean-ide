//! The Changes block: what has changed in the project's git repository, at a glance.
//!
//! Above, the branch and the changed files in groups; below, the changes of the file that is
//! picked. Everything it knows comes from the `changes` crate, which asks git. git is never
//! asked on the thread that draws the window: every question runs in the background, one at a
//! time, and what it found is shown when it is in. So a slow repository makes this block late,
//! and nothing else.

use crate::hub::{self, Note};
use crate::theme::Theme;
// The crate that asks git, not this module of the same name.
use ::changes::{Change, Diff, Entry, Group, LineKind, Look, Mark, Pick, Picked, Problem, Row, Status};
use gpui::{AnyElement, App, ClickEvent, Context, FocusHandle, ListHorizontalSizingBehavior, ScrollStrategy, Subscription, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list};
use std::cell::Cell;
use std::collections::VecDeque;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How often the repository is looked at while the block is on screen and nothing else says
/// that something changed (a commit made in a terminal, say).
const LOOK_EVERY: Duration = Duration::from_secs(3);
/// After a look, the next slow look waits at least this many times as long as the look took.
/// So a repository that takes a second to answer is asked every ten seconds, not every three:
/// git never gets more than a small share of the computer's time.
const REST: u32 = 10;
/// How long after asking to be drawn the block checks whether it was (see `came_back`).
const DRAWN_WITHIN: Duration = Duration::from_millis(250);
/// While a file's changes are shown, the list above them is at most this many rows high (and
/// scrolls); the changes get the rest.
const ROWS_ABOVE_CHANGES: f32 = 9.0;
/// The changes of a file get at least this many lines, however small the block is.
pub(crate) const LEAST_LINES: f32 = 5.0;
/// How strongly the colour of added and removed lines lies behind them.
const TINT: f32 = 0.1;
/// The name under which the parts of a row know that the pointer is over their row.
const ROW: &str = "changes-row";

/// What is known about the repository.
#[derive(PartialEq)]
enum Known {
    /// git has not answered yet.
    NotYet,
    Read(Status),
    /// There is nothing to show, and this is why.
    Stuck(Problem),
}

/// What the lower part has for the picked file.
enum Shown {
    /// Its changes are being read.
    Reading,
    Read(Diff),
    Stuck(Problem),
}

/// Something the user asked git to do.
enum Act {
    Stage(Entry),
    Unstage(Entry),
}

pub struct ChangesArea {
    /// The folder open in the window; None when the window has none.
    root: Option<PathBuf>,
    known: Known,
    /// The list as it is drawn: group names and files, one under the other.
    rows: Vec<Row>,
    /// The row whose changes the lower part shows.
    picked: Option<Pick>,
    shown: Shown,
    /// What the shown diff was made from. With it, a look can tell that nothing changed and
    /// leave the diff unread.
    mark: Option<Mark>,
    /// The picked file is to be opened in the editor as soon as its changes are read: only
    /// then is the line to go to known.
    open_when_read: bool,
    /// What git said when staging or unstaging failed.
    trouble: Option<String>,

    // ---- asking git, one question at a time ----
    /// Staging and unstaging that is still to do, each with the repository's top folder.
    to_do: VecDeque<(PathBuf, Act)>,
    /// A look is wanted. `true`: read the picked file's changes even if nothing seems changed.
    look_wanted: Option<bool>,
    /// A question is with git right now. The next one starts when its answer is in.
    asking: bool,

    // ---- looking by itself ----
    /// The slow look is going: every few seconds it looks, as long as the block is on screen.
    looking: bool,
    /// Raised whenever the shell draws this block or asks for its line in the status bar, both
    /// of which it does only for blocks that are on screen. Each slow look lowers it again. A
    /// look that finds it down knows that nobody can see the block, and rests.
    seen: Cell<bool>,
    /// When the last look ended, and how long it took.
    looked_at: Option<Instant>,
    took: Duration,

    list_scroll: UniformListScrollHandle,
    diff_scroll: UniformListScrollHandle,
    pub focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ChangesArea {
    pub fn new(root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![
            // A save changes a file; a program that was run may have changed any of them.
            cx.subscribe(&hub::hub(cx), |area, _, note: &Note, cx| {
                if matches!(note, Note::FileSaved(_) | Note::CommandDone) {
                    area.something_changed(cx);
                }
            }),
            // Coming back to the window: a commit may have been made elsewhere meanwhile.
            cx.observe_window_activation(window, |area, window, cx| {
                if window.is_window_active() {
                    area.came_back(cx);
                }
            }),
        ];
        Self {
            root,
            known: Known::NotYet,
            rows: Vec::new(),
            picked: None,
            shown: Shown::Reading,
            mark: None,
            open_when_read: false,
            trouble: None,
            to_do: VecDeque::new(),
            look_wanted: None,
            asking: false,
            looking: false,
            seen: Cell::new(false),
            looked_at: None,
            took: Duration::ZERO,
            list_scroll: UniformListScrollHandle::new(),
            diff_scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// The branch, for the status bar. The shell asks this of the blocks that are on screen
    /// and of no others, so being asked also tells this block that it is on screen (`seen`).
    pub fn branch(&self) -> Option<String> {
        self.seen.set(true);
        match &self.known {
            Known::Read(status) => Some(status.head.label()),
            _ => None,
        }
    }

    // ---- when to look ----

    /// The block is on screen: look now, and keep looking.
    pub fn wake(&mut self, cx: &mut Context<Self>) {
        self.seen.set(true);
        self.want_look(true, cx);
        if self.looking || self.root.is_none() {
            return;
        }
        self.looking = true;
        cx.spawn(async move |area, cx| {
            loop {
                cx.background_executor().timer(LOOK_EVERY).await;
                // Ends when nobody can see the block any more, and with the block itself.
                if !matches!(area.update(cx, |area, cx| area.slow_look(cx)), Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// One turn of the slow look. Returns false when it goes to rest.
    fn slow_look(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.seen.replace(false) {
            self.looking = false;
            return false;
        }
        // Asks to be drawn. On screen, that raises `seen` again before the next turn; off the
        // screen nothing is drawn, and the next turn is the last.
        cx.notify();
        let resting = self.looked_at.is_some_and(|at| at.elapsed() < self.took * REST);
        if !resting && !self.has_no_git() {
            self.want_look(false, cx);
        }
        true
    }

    /// A file was saved or a program has ended: what is shown may be out of date.
    fn something_changed(&mut self, cx: &mut Context<Self>) {
        // At rest nobody sees the block; waking reads everything anew.
        if self.looking && !self.has_no_git() {
            self.want_look(true, cx);
        }
    }

    /// The window is in front again.
    pub fn came_back(&mut self, cx: &mut Context<Self>) {
        if self.looking {
            // Also without git: this is the moment it may just have been installed.
            self.want_look(true, cx);
            return;
        }
        // The slow look is at rest. That is right while the block is off the screen. But it
        // also rests when the whole window was out of sight, where nothing is drawn. So: ask
        // to be drawn, and wake if that happens.
        self.seen.set(false);
        cx.notify();
        cx.spawn(async move |area, cx| {
            cx.background_executor().timer(DRAWN_WITHIN).await;
            let _ = area.update(cx, |area, cx| {
                if area.seen.get() && !area.looking {
                    area.wake(cx);
                }
            });
        })
        .detach();
    }

    /// Without git, asking again after every save and every few seconds helps nobody (and on a
    /// Mac each try offers to install the developer tools). It is tried again when the window
    /// comes back to the front, which is when git may have been installed.
    fn has_no_git(&self) -> bool {
        self.known == Known::Stuck(Problem::NoGit)
    }

    // ---- asking git ----

    fn want_look(&mut self, fresh: bool, cx: &mut Context<Self>) {
        self.look_wanted = Some(fresh || self.look_wanted == Some(true));
        self.ask(cx);
    }

    /// Puts the next question to git, unless one is with it already: first what the user asked
    /// to be done, then a look. Runs again by itself when an answer is in, so nothing that was
    /// asked meanwhile is lost and no two questions ever run at once.
    fn ask(&mut self, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        if let Some((top, act)) = self.to_do.pop_front() {
            self.asking = true;
            let done = cx.background_executor().spawn(async move {
                match &act {
                    Act::Stage(entry) => ::changes::stage(&top, entry),
                    Act::Unstage(entry) => ::changes::unstage(&top, entry),
                }
            });
            cx.spawn(async move |area, cx| {
                let done = done.await;
                let _ = area.update(cx, |area, cx| {
                    area.asking = false;
                    area.trouble = done.err().map(|problem| problem.to_string());
                    // Show what it did. The picked file is followed if it changed its group.
                    area.look_wanted = Some(true);
                    cx.notify();
                    area.ask(cx);
                });
            })
            .detach();
            return;
        }
        let Some(root) = self.root.clone() else { return };
        let Some(fresh) = self.look_wanted.take() else { return };
        self.asking = true;
        let asked = self.picked.clone();
        let have = self.mark.clone().filter(|_| !fresh);
        let began = Instant::now();
        let look = cx.background_executor().spawn({
            let asked = asked.clone();
            async move { ::changes::look(&root, asked.as_ref(), have.as_ref()) }
        });
        cx.spawn(async move |area, cx| {
            let look = look.await;
            let _ = area.update(cx, |area, cx| {
                area.asking = false;
                area.took = began.elapsed();
                area.looked_at = Some(Instant::now());
                area.take_look(look, asked, cx);
                area.ask(cx);
            });
        })
        .detach();
    }

    /// The answer to "may this folder's git settings start their programs?": yes. It is noted
    /// for this folder and these settings, so that it is asked once and not at every start;
    /// when the settings name other programs, it is asked again.
    fn allow_programs(&mut self, cx: &mut Context<Self>) {
        let Known::Stuck(Problem::Asks { top, mark, .. }) = &self.known else { return };
        if let Err(trouble) = allow_and_note(top, mark) {
            self.trouble = Some(trouble);
        }
        self.known = Known::NotYet;
        self.want_look(true, cx);
        cx.notify();
    }

    /// Shows what a look found. `asked` is the row that was picked when the look began.
    fn take_look(&mut self, look: Look, asked: Option<Pick>, cx: &mut Context<Self>) {
        // A question that was answered before, for this folder and these very settings, is
        // not asked again: the answer is taken, and git is asked anew.
        if let Err(Problem::Asks { top, mark, .. }) = &look.status
            && allowed_before(top, mark)
        {
            self.want_look(true, cx);
            return;
        }
        let known = match look.status {
            Ok(status) => Known::Read(status),
            Err(problem) => Known::Stuck(problem),
        };
        // Most looks find what the last one found. Then nothing is touched, so that nothing
        // on screen moves.
        if known != self.known {
            self.rows = match &known {
                Known::Read(status) => status.rows(),
                _ => Vec::new(),
            };
            self.known = known;
            cx.notify();
        }
        // What the look says about the picked row counts only while that row is still the
        // one picked: a click may have come in between, and a new look is then on its way.
        if asked == self.picked {
            match look.picked {
                Picked::Nothing | Picked::Same => {}
                Picked::Gone => self.unpick(cx),
                Picked::Read { pick, mark, diff } => {
                    // The file may have gone to another group (it was staged, say): its row
                    // is somewhere else in the list now, and is kept in view.
                    if self.picked.as_ref() != Some(&pick) {
                        self.picked = Some(pick);
                        self.keep_picked_in_view();
                    }
                    // A diff that could not be read is tried again at the next look.
                    self.mark = diff.is_ok().then_some(mark);
                    self.shown = match diff {
                        Ok(diff) => Shown::Read(diff),
                        Err(problem) => Shown::Stuck(problem),
                    };
                    cx.notify();
                }
            }
        }
        if self.open_when_read && !matches!(self.shown, Shown::Reading) {
            self.open_when_read = false;
            self.open_picked(cx);
        }
    }

    // ---- what the user does ----

    /// The row at this place in the list, if it is a file: the pick, the file, and what
    /// happened to it.
    fn file_at(&self, ix: usize) -> Option<(Pick, &Entry, Change)> {
        let (Known::Read(status), Some(Row::File { group, entry, change })) = (&self.known, self.rows.get(ix)) else { return None };
        let entry = status.entries.get(*entry)?;
        Some((Pick { group: *group, path: entry.path.clone() }, entry, *change))
    }

    /// A click on a row shows that file's changes below; a double click also opens the file.
    fn click_row(&mut self, ix: usize, clicks: usize, cx: &mut Context<Self>) {
        let Some((pick, _, _)) = self.file_at(ix) else { return };
        self.trouble = None;
        if self.picked.as_ref() != Some(&pick) {
            self.picked = Some(pick);
            self.shown = Shown::Reading;
            self.mark = None;
            self.open_when_read = false;
            self.diff_scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
            // The list gets shorter when changes are shown under it.
            self.keep_picked_in_view();
            self.want_look(true, cx);
        }
        if clicks >= 2 {
            self.open(cx);
        }
        cx.notify();
    }

    /// Opens the picked file in the editor, at its first changed line. That line is known
    /// once the changes are read; until then the wish is noted.
    fn open(&mut self, cx: &mut Context<Self>) {
        if matches!(self.shown, Shown::Reading) {
            self.open_when_read = true;
        } else {
            self.open_picked(cx);
        }
    }

    fn open_picked(&mut self, cx: &mut Context<Self>) {
        let (Some(pick), Known::Read(status)) = (&self.picked, &self.known) else { return };
        let Some((entry, change)) = status.find(pick) else { return };
        if !can_open(entry, change) {
            return;
        }
        let line = match &self.shown {
            Shown::Read(diff) => diff.first_change,
            _ => None,
        };
        // Which block opens it, this one does not know.
        hub::post(Note::OpenFile(status.top.join(&pick.path), line), cx);
    }

    /// Stages the file of a row, or unstages it when the row is among the staged ones.
    fn stage_or_unstage(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some((pick, entry, _)) = self.file_at(ix) else { return };
        let Known::Read(status) = &self.known else { return };
        let act = if pick.group == Group::Staged { Act::Unstage(entry.clone()) } else { Act::Stage(entry.clone()) };
        self.to_do.push_back((status.top.clone(), act));
        self.trouble = None;
        self.ask(cx);
        cx.notify();
    }

    /// Scrolls the list, if it has to, so that the picked row is in it.
    fn keep_picked_in_view(&self) {
        let (Some(pick), Known::Read(status)) = (&self.picked, &self.known) else { return };
        let is_picked = |row: &Row| matches!(row, Row::File { group, entry, .. } if *group == pick.group && status.entries.get(*entry).is_some_and(|entry| entry.path == pick.path));
        if let Some(ix) = self.rows.iter().position(is_picked) {
            self.list_scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
    }

    /// Takes the picked file's changes off the screen.
    fn unpick(&mut self, cx: &mut Context<Self>) {
        self.picked = None;
        self.shown = Shown::Reading;
        self.mark = None;
        self.open_when_read = false;
        cx.notify();
    }

    // ---- drawing ----

    /// One row of the list: the name of a group, or a file.
    fn draw_row(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        // As wide as the list: the mark of the picked row and the hover run from edge to edge,
        // and the tools of a row sit at its right end.
        let line = div().w_full().h(px(theme.row_height)).flex().items_center().gap(px(theme.space(2.))).px(px(theme.space(3.)));
        match self.rows.get(ix) {
            Some(Row::Heading { group, count }) => line.text_color(theme.ink_3).child(group.title()).child(div().text_color(theme.ink_3.opacity(0.6)).child(count.to_string())).into_any_element(),
            Some(Row::More(count)) => line.text_color(theme.ink_3).child(div().min_w_0().truncate().child(format!("…and {count} more files"))).into_any_element(),
            Some(Row::File { .. }) => {
                let Some((pick, entry, change)) = self.file_at(ix) else { return line.into_any_element() };
                let is_picked = self.picked.as_ref() == Some(&pick);
                // What can be done with the file. These take no room until the pointer is
                // over the row; then the name gives way to them.
                let mut tools = Vec::new();
                if can_open(entry, change) {
                    tools.push(tool(("changes-open", ix), "Open", theme).on_click(cx.listener(move |area, _, _, cx| {
                        // The click is for the tool, not also for the row under it.
                        cx.stop_propagation();
                        area.click_row(ix, 2, cx);
                    })));
                }
                // A file with a conflict is not staged from here: staging says "settled", and
                // one click must not say that about a file that still has both sides in it.
                let sign = match pick.group {
                    Group::Staged => Some("−"),
                    Group::Changed | Group::New if !entry.is_folder() => Some("+"),
                    _ => None,
                };
                if let Some(sign) = sign {
                    tools.push(tool(("changes-stage", ix), sign, theme).on_click(cx.listener(move |area, _, _, cx| {
                        cx.stop_propagation();
                        area.stage_or_unstage(ix, cx);
                    })));
                }
                let tools = div().id(("changes-tools", ix)).flex_none().flex().items_center().w(px(0.)).overflow_hidden().group_hover(ROW, |style| style.w_auto()).children(tools);

                let is_gone = change == Change::Deleted;
                line.id(("changes-row", ix))
                    .group(ROW)
                    .text_color(if is_picked { theme.ink } else { theme.ink_2 })
                    .when(is_picked, |row| row.bg(theme.active))
                    .when(!is_picked, |row| row.hover(|style| style.bg(theme.hover)))
                    .on_click(cx.listener(move |area, event: &ClickEvent, _, cx| area.click_row(ix, event.click_count(), cx)))
                    // A slot of one width, so that the names line up whatever the letter.
                    .child(div().w(px(theme.space(3.))).flex_none().text_color(if change == Change::Conflict { theme.warn } else { theme.ink_3 }).child(change.letter().to_string()))
                    // The name keeps its room as long as there is any; the folder gets what is
                    // left. Neither ever wraps.
                    .child(div().min_w_0().truncate().when(is_gone, |name| name.line_through().text_color(theme.ink_3)).child(entry.name()))
                    .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_3).child(entry.folder()))
                    .child(tools)
                    .into_any_element()
            }
            None => line.into_any_element(),
        }
    }

    /// The lower part: the picked file's name, then its changes.
    fn draw_changes(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (Some(pick), Known::Read(status)) = (&self.picked, &self.known) else { return None };
        let (entry, change) = status.find(pick)?;

        let what = match (pick.group, &entry.was) {
            (Group::Staged, Some(was)) => format!("staged, was {}", was.to_string_lossy()),
            (Group::Staged, None) => "staged".to_string(),
            (Group::Changed, _) => "not staged".to_string(),
            (Group::New, _) => "new".to_string(),
            (Group::Conflicts, _) => "conflict".to_string(),
        };
        let title = div()
            .h(px(theme.row_height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(theme.space(2.)))
            .pl(px(theme.space(3.)))
            .pr(px(theme.space(1.5)))
            .child(div().min_w_0().truncate().text_color(theme.ink_2).child(entry.name()))
            .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_3).child(what))
            .when(can_open(entry, change), |title| title.child(tool("changes-open-picked", "Open", theme).on_click(cx.listener(|area, _, _, cx| area.open(cx)))))
            .child(tool("changes-close", "×", theme).on_click(cx.listener(|area, _, _, cx| area.unpick(cx))));

        let body = match &self.shown {
            // Reading takes a moment at most; a word that flashes up and goes is worse than none.
            Shown::Reading => div().flex_1().into_any_element(),
            Shown::Stuck(problem) => hint(problem.to_string(), true, theme),
            Shown::Read(diff) => match diff.instead(entry, pick.group) {
                Some(why) => hint(why.to_string(), false, theme),
                None => {
                    // Only the lines in view are built, however long the diff is.
                    let lines = cx.processor(|area: &mut Self, range: Range<usize>, _window, cx| {
                        let theme = cx.global::<Theme>();
                        let Shown::Read(diff) = &area.shown else { return Vec::new() };
                        range.map(|ix| draw_line(diff, ix, theme)).collect::<Vec<_>>()
                    });
                    // One more line than the diff has, when it was cut: the line that says so.
                    let count = diff.lines.len() + usize::from(diff.more > 0);
                    // Lines are never wrapped. Long ones are reached by scrolling sideways, for
                    // which the list has to know how wide the widest line is.
                    uniform_list("changes-lines", count, lines)
                        .track_scroll(&self.diff_scroll)
                        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                        .with_width_from_item(diff.widest())
                        .flex_1()
                        .min_h_0()
                        .into_any_element()
                }
            },
        };
        Some(div().flex_1().min_h(px(theme.line_height * LEAST_LINES)).flex().flex_col().border_t_1().border_color(theme.line).child(title).child(body).into_any_element())
    }
}

/// Whether there is a file to open: one that was deleted is gone, and a folder is no file.
fn can_open(entry: &Entry, change: Change) -> bool {
    change.has_file() && !entry.is_folder()
}

/// A small thing to click, in a row or beside a title.
pub(crate) fn tool(id: impl Into<gpui::ElementId>, label: &'static str, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    let (hover, ink) = (theme.active, theme.ink);
    div()
        .id(id)
        .flex_none()
        .h(px(theme.row_height - theme.space(1.5)))
        .px(px(theme.space(1.5)))
        .flex()
        .items_center()
        .rounded(px(theme.control_radius))
        .text_color(theme.ink_2)
        .hover(move |style| style.bg(hover).text_color(ink))
        .child(label)
}

// ---- shared with the History block, which asks the same git about the same folders ----

/// The question, in place of what a block shows: what would run, and the button that allows it.
/// `so` says what is missing until then.
pub(crate) fn draw_question(programs: &[String], so: &str, theme: &Theme, on_allow: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    let allow = div()
        .id("changes-allow")
        .flex_none()
        .h(px(theme.row_height + 2.))
        .px(px(theme.space(3.)))
        .flex()
        .items_center()
        .rounded(px(theme.control_radius))
        .border_1()
        .border_color(theme.line)
        .text_color(theme.ink_2)
        .hover(|style| style.bg(theme.hover).text_color(theme.ink))
        .active(|style| style.bg(theme.active))
        .on_click(on_allow)
        .child("Allow for This Folder");
    div()
        .id("changes-question")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(theme.space(2.)))
        .p(px(theme.space(3.)))
        .child(div().text_color(theme.ink).child("This folder's git settings name programs that git starts by itself, whenever it looks at or stages files:"))
        .children(programs.iter().take(20).map(|program| div().font_family(theme.mono_font.clone()).text_size(px(theme.font_size - 1.)).text_color(theme.ink_2).child(program.clone())))
        .child(div().text_color(theme.ink_3).child(format!("They run as you and can read your files. Until you allow them, git is not asked about this folder, so {so}. Allow only a folder you trust.")))
        .child(div().flex().child(allow))
        .into_any_element()
}

/// The person said yes to the programs of the folder at `top`, as its settings are now: it
/// holds from this moment, for every block, and is noted for the next start. An error says that
/// it could not be noted; it holds for now all the same, and is asked again at the next start.
pub(crate) fn allow_and_note(top: &Path, mark: &str) -> Result<(), String> {
    ::changes::trust(top, mark);
    let Some(home) = config::user_dir() else { return Ok(()) };
    config::allow(&home, &noted_as(top), &config::mark_of_text(mark)).map_err(|problem| format!("The answer could not be noted: {problem}"))
}

/// Whether the person said yes to exactly this at an earlier start. If so, it holds again.
pub(crate) fn allowed_before(top: &Path, mark: &str) -> bool {
    let allowed = config::is_allowed(config::user_dir().as_deref(), &noted_as(top), &config::mark_of_text(mark));
    if allowed {
        ::changes::trust(top, mark);
    }
    allowed
}

/// The name under which the answer for a folder's git programs is kept in the notes, next to
/// the answers for kits.
fn noted_as(top: &Path) -> String {
    format!("git:{}", top.display())
}

/// A few quiet words in the middle of an empty part, or in the error colour when they are bad
/// news. They may wrap: a narrow column must still show all of them.
pub(crate) fn hint(text: String, bad: bool, theme: &Theme) -> AnyElement {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .justify_center()
        .p(px(theme.space(4.)))
        .child(div().w_full().text_center().text_color(if bad { theme.err } else { theme.ink_3 }).child(text))
        .into_any_element()
}

/// One line of a diff, in the code font: its sign, then its text.
pub(crate) fn draw_line(diff: &Diff, ix: usize, theme: &Theme) -> AnyElement {
    // Every line is as wide as the list (the widest line, or the room there is): the coat of
    // colour behind an added or removed line then runs from edge to edge, not only under its text.
    let row = div().w_full().h(px(theme.line_height)).px(px(theme.space(3.))).flex().items_center().whitespace_nowrap().font_family(theme.mono_font.clone()).text_size(px(theme.font_size));
    let Some(line) = diff.lines.get(ix) else {
        return row.text_color(theme.ink_3).child(format!("…and {} more lines", diff.more)).into_any_element();
    };
    // Added lines take the colour that strings have in code: it reads as green in the dark
    // and in the light look alike.
    let (sign, ink, tint) = match line.kind {
        LineKind::Added => ("+", theme.syn_string, Some(theme.syn_string.opacity(TINT))),
        LineKind::Removed => ("−", theme.err, Some(theme.err.opacity(TINT))),
        LineKind::Context => ("", theme.ink_2, None),
        LineKind::Hunk | LineKind::Note => ("", theme.ink_3, None),
    };
    row.text_color(ink)
        // A thin coat of the same colour behind the line. It is see-through, so it also sits
        // well on a window whose background is glass or a picture.
        .when_some(tint, |row, tint| row.bg(tint))
        // The sign has a slot of its own, so that the text of every line starts at one place.
        .child(div().w(px(theme.font_size)).flex_none().child(sign))
        .child(line.text.clone())
        .into_any_element()
}

impl Render for ChangesArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Being drawn means being on screen.
        self.seen.set(true);
        let theme = cx.global::<Theme>().clone();

        // The branch, and how far it is from the branch it follows.
        let header = match &self.known {
            Known::Read(status) => Some(
                div()
                    .h(px(theme.row_height))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(theme.space(2.)))
                    .px(px(theme.space(3.)))
                    .child(div().min_w_0().truncate().text_color(theme.ink_2).child(status.head.label()))
                    .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_3).child(status.standing())),
            ),
            _ => None,
        };
        let trouble = self.trouble.clone().map(|trouble| div().flex_none().px(px(theme.space(3.))).py(px(theme.space(1.))).text_color(theme.err).child(trouble));

        let changes = self.draw_changes(&theme, cx);
        let list = match (&self.root, &self.known) {
            (None, _) => hint("This window has no folder open, so there are no changes to show".to_string(), false, &theme),
            (_, Known::NotYet) => hint("Looking for changes…".to_string(), false, &theme),
            // The folder's own git settings name programs: asked about before git is.
            (_, Known::Stuck(Problem::Asks { programs, .. })) => draw_question(programs, "no changes are shown", &theme, cx.listener(|area, _, _, cx| area.allow_programs(cx))),
            // Not being a repository, or having no git, is no fault of anyone's: quiet words.
            (_, Known::Stuck(problem)) => hint(problem.to_string(), matches!(problem, Problem::Failed(_)), &theme),
            (_, Known::Read(status)) if status.is_clean() => hint("Nothing has changed".to_string(), false, &theme),
            (_, Known::Read(_)) => {
                // Only the rows in view are built: two thousand files cost no more than twenty.
                let rows = cx.processor(|area: &mut Self, range: Range<usize>, _window, cx| {
                    let theme = cx.global::<Theme>().clone();
                    range.map(|ix| area.draw_row(ix, &theme, cx)).collect::<Vec<_>>()
                });
                let list = uniform_list("changes-rows", self.rows.len(), rows).track_scroll(&self.list_scroll).flex_1().min_h_0();
                let part = div().flex().flex_col().min_h_0().pb(px(theme.space(1.))).child(list);
                if changes.is_some() {
                    // As high as its rows, up to a few of them; the changes get the rest.
                    let rows = (self.rows.len() as f32).min(ROWS_ABOVE_CHANGES);
                    part.h(px(rows * theme.row_height + theme.space(1.))).into_any_element()
                } else {
                    part.flex_1().into_any_element()
                }
            }
        };

        // Fills whatever place the layout gives it; the shell draws the lines between blocks.
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.panel)
            .track_focus(&self.focus)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            .children(header)
            .children(trouble)
            .child(list)
            .children(changes)
    }
}
