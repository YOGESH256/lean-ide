//! The shell: the window frame around the blocks.
//!
//! It draws the title bar and the status bar, lays the blocks out between them, passes commands
//! on, and asks before work is lost. It does not know what the blocks do: everything it shows
//! or decides comes from asking each block the questions in `blocks.rs`.
//!
//! Where each block sits comes from the template's layout. A block is moved by dragging its
//! name: while a drag is on, every group shows five drop areas (left, right, top, bottom and
//! the middle, which means "become a tab here"). The new arrangement is saved to the template.
//!
//! A block can also be in a window of its own. Everything about that is in `floating.rs`; this
//! file only says where the floating windows have to be told of something.

use crate::blocks::{Block, Command, EDITOR, EditorBlock, FILES, FilesBlock, OUTPUT, OutputBlock, PluginBlock, ProgramBlock, StatusItem, TERMINAL, TerminalBlock, Tone};
use crate::blocks::{CHANGES, ChangesBlock};
use crate::blocks::{DOCS, HISTORY, LOOK, MINIMAP, NOTES, OPEN_FILES, OUTLINE, PREVIEW, PROBLEMS, SEARCH, ViewBlock};
use crate::changes::ChangesArea;
use crate::editor_area::EditorArea;
use crate::floating::Floats;
use crate::hub::{self, Note};
use crate::keys;
use crate::menus::{self, BlockLine};
use crate::output::OutputArea;
use crate::packs::PackStore;
use crate::paths::display_name;
use crate::plugin_block::PluginArea;
use crate::plugins::PluginHost;
use crate::quiet::{Quiet, QuietFailure};
use crate::run::{self, Lookup};
use crate::sidebar::Sidebar;
use crate::terminal::TerminalArea;
use crate::theme::Theme;
use crate::{Quit, backdrop, films};
use config::{Choice, DEFAULT_FILE, Headers, TabStyle, Template};
use dock::{Axis, Kind, Node, Side};
use gpui::{
    AnyElement, App, Context, DragMoveEvent, EmptyView, Entity, FocusHandle, PromptButton, PromptLevel, Focusable, FontWeight, ImgResourceLoader, Resource, SharedString, Subscription, Window,
    WindowBackgroundAppearance, deferred, div, prelude::*, px, relative,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

/// What was open in each block before the window was built anew for another kit, by the
/// block's name. Coming back to a kit that has the block opens it again.
#[derive(Default)]
struct OpenBefore(std::collections::HashMap<String, Vec<PathBuf>>);

impl gpui::Global for OpenBefore {}

/// A one-off line in the status bar from the shell itself, cleared when a block changes.
struct Message {
    text: String,
    is_error: bool,
}

/// What travels with the pointer while a block is dragged by its name.
#[derive(Clone)]
struct DraggedBlock {
    id: String,
    title: SharedString,
}

/// The small label that follows the pointer during a drag.
struct DragChip {
    title: SharedString,
}

impl Render for DragChip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        div()
            .px(px(theme.space(3.)))
            .py(px(theme.space(1.)))
            .rounded(px(theme.space(1.5)))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.accent)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            .text_color(theme.ink)
            .child(self.title.clone())
    }
}


pub struct Shell {
    /// The project folder; None when the window has no folder.
    root: Option<PathBuf>,
    /// The parts that exist. Where each one sits is in the template's layout.
    pub(crate) blocks: Vec<Rc<dyn Block>>,
    /// The windows of the blocks that are not in this window but in one of their own.
    pub(crate) floats: Floats,
    /// The template in use; its layout changes when blocks are dragged. The layout is kept
    /// whole, including blocks that are not installed here: they are skipped when drawing but
    /// stay in the file.
    pub(crate) template: Template,
    /// The user's template file has a mistake, so the built-in one is in use. Nothing is saved
    /// while this is set: saving would replace the user's file, mistake and settings alike.
    template_file_is_broken: bool,
    /// The user's own folder (`~/.lean`); None when there is no home folder.
    user_dir: Option<PathBuf>,
    /// What the window is now: a template of the code editor, by its file name, or an installed
    /// kit, as `kits/<folder>`.
    choice: String,
    /// The folder that holds the template in use (`~/.lean/templates`, or the kit's folder);
    /// None when there is no home folder.
    templates_dir: Option<PathBuf>,
    /// The file of the template in use, inside that folder. It is read at the start, followed
    /// while the app runs, and written when blocks are dragged.
    template_file: String,
    /// Everything the window can be, as the Kit menu lists it right now.
    template_choices: Vec<Choice>,
    /// The editor block's own state: asked which file is in front and what its language is.
    editor_area: gpui::Entity<EditorArea>,
    /// For a kit: what its template ran by itself ("on save") when the kit was opened, which
    /// is what the user allowed. The template file is followed while the app runs, but a
    /// command added there later does not run before the user was asked. None for the code
    /// editor's own templates, which are the user's own.
    on_allowed: Option<std::collections::BTreeMap<String, Vec<String>>>,
    /// The programs this window was built with, each in a block of its own (the template's
    /// `programs`, as they were when it was chosen and allowed). A template that names other
    /// programs later is not followed in that until it is chosen again.
    programs: Vec<config::Program>,
    /// The folder of the kit in use was taken away. The window goes back to the code editor as
    /// soon as that is possible (unsaved work holds it up); until then nothing is saved.
    kit_gone: bool,
    /// For a block taken out of this window (off the screen, or into a window of its own): the
    /// arrangement just before, and just after. When the block is put back and nothing else
    /// has changed, it gets its old place exactly.
    pub(crate) before_hiding: std::collections::HashMap<String, (dock::Layout, dock::Layout)>,
    /// Runs what the template says should run by itself ("on save: format"), out of sight.
    quiet: Entity<Quiet>,
    /// Where the template's picture should be on disk (also when it is not there yet), and its
    /// file as last seen. A difference on disk means the picture came, changed or went.
    picture_file: Option<PathBuf>,
    picture_stamp: Option<(SystemTime, u64)>,
    /// The same for the pictures that single blocks have behind them.
    block_picture_stamps: Vec<(PathBuf, Option<(SystemTime, u64)>)>,
    /// What the status bar says about the picture right now, if anything. It is taken back as
    /// soon as it is no longer true.
    picture_problem: Option<String>,
    /// The folders packs are read from (the user's, then the kit's), which pack files were in
    /// them at the last look, and what the status bar says about a pack that cannot be used.
    pack_dirs: Vec<PathBuf>,
    pack_files: Vec<(PathBuf, Option<SystemTime>, u64)>,
    pack_problem: Option<String>,
    /// A folder the system asked to be opened that could not be yet (unsaved work, a program
    /// still running): it is opened as soon as nothing stands in the way. With it, whether
    /// the status bar has said so already.
    folder_asked: Option<(PathBuf, bool)>,
    /// The window is about to be built anew (another kit, another folder). Until then this
    /// shell starts nothing else that would build it anew a second time.
    leaving: bool,
    /// The template file as the shell last read it: when it was changed and how long it is.
    /// Something else on disk means someone edited the file: it is read again and applied.
    template_stamp: Option<(SystemTime, u64)>,
    /// At the last look the file was broken or missing, and that is not believed yet (it may
    /// have been caught while an editor was saving it). The next look decides.
    template_in_doubt: bool,
    message: Option<Message>,
    /// Quit was refused once because of unsaved work; asking again soon goes through.
    quit_armed: Option<Instant>,
    /// A line between two blocks was dragged, or the look was changed by hand, and that is
    /// not in the template's file yet. It is written once the drag is over, not at every step
    /// of it.
    resized: bool,
    /// Holds the keyboard when no block wants it.
    focus: FocusHandle,
    window_title: String,
    _subscriptions: Vec<Subscription>,
}

/// "Ask again to discard" only counts for this long; later the question is asked afresh.
const ASK_AGAIN_WITHIN: Duration = Duration::from_secs(6);
const QUIT_HINT: &str = "Unsaved changes: save (Cmd+S), or quit or close again to discard them";

/// The programs a window may start in blocks: those of its template, when the user has allowed
/// them exactly as they are now. None when they were not allowed (never asked about, or
/// changed since): then none of them is started. A kit's programs are part of what the kit
/// was allowed for; a template of the user's own has an answer of its own.
fn allowed_programs(user_dir: Option<&std::path::Path>, choice: &str, kit: Option<&std::path::Path>, programs: &[config::Program]) -> Option<Vec<config::Program>> {
    if programs.is_empty() {
        return Some(Vec::new());
    }
    let mark = match kit {
        Some(kit) => config::mark(kit),
        None => config::programs_mark(programs),
    };
    config::is_allowed(user_dir, choice, &mark).then(|| programs.to_vec())
}

impl Shell {
    /// `first_tab` is the text and path of a file to show at once, if any.
    pub fn new(root: Option<PathBuf>, first_tab: Option<(String, Option<PathBuf>)>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = vec![
            // Follow the system when it flips between light and dark.
            cx.observe_window_appearance(window, |shell, window, cx| shell.apply_look(window, cx)),
            // A block asks to be in front (it has something new to show).
            cx.subscribe(&hub::hub(cx), |shell, _, note: &Note, cx| match note {
                Note::ShowBlock(id) => shell.bring_in(id, cx),
                // Something happened that the template may have commands for.
                Note::FileSaved(path) => shell.happened("save", &path.clone(), cx),
                // What one block asks of the others is handed on by the shell, which knows
                // the window each block is in. Afterwards, not now: a note is posted from the
                // middle of some window's work, and another window cannot be reached from there.
                Note::OpenFile(path, line) => {
                    let command = Command::OpenPath(path.clone(), *line);
                    cx.defer(move |cx| crate::menus::with_shell(cx, move |shell, window, cx| shell.hand_on(command, window, cx)));
                }
                Note::OpenPlace(path, place) => {
                    let command = Command::OpenPlace(path.clone(), *place);
                    cx.defer(move |cx| crate::menus::with_shell(cx, move |shell, window, cx| shell.hand_on(command, window, cx)));
                }
                Note::CommandDone => cx.defer(|cx| crate::menus::with_shell(cx, |shell, window, cx| shell.hand_on(Command::ProgramEnded, window, cx))),
                _ => {}
            }),
            // A block asks for a change to the look. Afterwards, for the same reason: the block
            // can be in a window of its own, and the look is applied to the main one.
            cx.subscribe(&hub::hub(cx), |_, _, hub::ChangeLook(change): &hub::ChangeLook, cx| {
                let change = change.clone();
                cx.defer(move |cx| crate::menus::with_shell(cx, move |shell, window, cx| shell.change_look(&change, window, cx)));
            }),
        ];
        let quiet = cx.new(Quiet::new);
        // A command that ran by itself has failed: nothing showed it running, so say so.
        subscriptions.push(cx.subscribe(&quiet, |shell, _, failure: &QuietFailure, cx| {
            shell.show(format!("\"{}\" failed: {}", failure.title, failure.why), true, cx);
        }));
        // The status bar says when one is running.
        subscriptions.push(cx.observe(&quiet, |_, _, cx| cx.notify()));

        // What the window is: the choice of an earlier run when it is still there, else the
        // code editor with the default template. A choice is a template of the code editor
        // (by its file name) or an installed kit (`kits/<folder>`). A template that comes
        // inside the program is always there, with or without a file.
        let user_dir = config::user_dir();
        let is_there = |choice: &String| {
            config::built_in_template(choice).is_some()
                || user_dir.as_ref().is_some_and(|dir| {
                    let (folder, file) = config::template_place(dir, choice);
                    folder.join(file).is_file()
                })
        };
        let mut choice = config::remembered(user_dir.as_deref()).filter(is_there).unwrap_or_else(|| DEFAULT_FILE.to_string());
        // Reads the template of a choice: where it is, the template itself (made usable), and
        // what was wrong with its file. The stamp is taken before reading: a change that lands
        // in between is seen at the next look.
        let read = |choice: &str| {
            let (templates_dir, template_file) = match &user_dir {
                Some(dir) => {
                    let (folder, file) = config::template_place(dir, choice);
                    (Some(folder), file)
                }
                None => (None, choice.to_string()),
            };
            let stamp = file_stamp(templates_dir.as_deref(), &template_file);
            let (mut template, problem) = Template::load(templates_dir.as_deref(), &template_file);
            complete(&mut template);
            (templates_dir, template_file, stamp, template, problem)
        };
        let mut was_read = read(&choice);
        // A file was named when the app was started: that is a wish for the code editor. A kit
        // that does not show the editor steps aside for this run. It stays the noted choice,
        // so a start without a file opens the kit again.
        let a_file_was_named = first_tab.as_ref().is_some_and(|(_, path)| path.is_some());
        let mut not_allowed = None;
        if let (Some(dir), Some(kit)) = (&user_dir, user_dir.as_ref().and_then(|dir| config::kit_folder(dir, &choice))) {
            if a_file_was_named && !was_read.3.shows(EDITOR) {
                choice = DEFAULT_FILE.to_string();
                was_read = read(&choice);
            } else if !config::what_runs(&kit).is_empty() && !config::is_allowed(Some(dir), &choice, &config::mark(&kit)) {
                // A kit starts its programs only when the user has allowed them as they are
                // now. One that was never asked about, or that has changed since, does not
                // open by itself: the window opens as the code editor and says how to get to
                // the question.
                not_allowed = Some("The kit chosen last time has programs that are not allowed (yet, or any more): choose it in the Kit menu to see them".to_string());
                choice = DEFAULT_FILE.to_string();
                was_read = read(&choice);
            }
        }
        // The same for a template of the user's own that starts programs in blocks: it is a
        // file, and files travel. The programs it names run only once they were allowed as
        // they are now.
        if config::kit_of(&choice).is_none() && !was_read.3.programs.is_empty() && !config::is_allowed(user_dir.as_deref(), &choice, &config::programs_mark(&was_read.3.programs)) {
            not_allowed = Some("The template chosen last time starts programs that are not allowed (yet, or any more): choose it in the Kit menu to see them".to_string());
            choice = DEFAULT_FILE.to_string();
            was_read = read(&choice);
        }
        let (templates_dir, template_file, template_stamp, mut template, problem) = was_read;
        let template_file_is_broken = problem.is_some();
        let kit_dir = user_dir.as_ref().and_then(|dir| config::kit_folder(dir, &choice));

        // Languages: the built-in packs, then the user's own, then those the kit brings.
        let pack_dirs: Vec<PathBuf> = [user_dir.as_ref().map(|dir| dir.join("packs")), kit_dir.as_ref().map(|dir| dir.join("packs"))].into_iter().flatten().collect();
        let pack_files = config::Packs::files_in(&pack_dirs);
        let (packs, pack_problems) = config::Packs::load_from(&pack_dirs);
        cx.set_global(PackStore(packs));

        // The blocks that come with the shell. Which of them are on screen is for the
        // template to say: a block it does not name is not shown.
        let mut blocks: Vec<Rc<dyn Block>> = Vec::new();
        if let Some(root) = &root {
            let tree = cx.new(|cx| Sidebar::new(root.clone(), window, cx));
            blocks.push(Rc::new(FilesBlock(tree)));
            let changes = cx.new(|cx| ChangesArea::new(Some(root.clone()), window, cx));
            blocks.push(Rc::new(ChangesBlock(changes)));
        }
        let area = cx.new(|cx| EditorArea::new(root.clone(), window, cx));
        let editor_area = area.clone();
        let editor = Rc::new(EditorBlock(area.clone()));
        // A file named at the start is shown, also by a template that had the editor taken off
        // the screen. Otherwise a window that is not showing the editor opens nothing in it.
        // (An editor in a window of its own is on screen, and stays where it is.)
        if a_file_was_named && !template.floats(EDITOR) {
            put_in(&mut template.layout, editor.as_ref());
        }
        if let Some((text, path)) = first_tab
            && template.shows(EDITOR)
        {
            area.update(cx, |area, cx| area.add_tab(&text, path, window, cx));
        }
        blocks.push(editor);
        blocks.push(Rc::new(OutputBlock(cx.new(OutputArea::new))));
        blocks.push(Rc::new(TerminalBlock(cx.new(|cx| TerminalArea::new(root.clone(), cx)))));
        // More shells, for a window that is mostly or only terminals: "terminal-2" and so on.
        // Each starts its shell when it is first on screen, so those nobody shows cost nothing.
        for number in 2..=MORE_TERMINALS + 1 {
            let area = cx.new(|cx| TerminalArea::new(root.clone(), cx));
            blocks.push(Rc::new(ProgramBlock { id: format!("{TERMINAL}-{number}"), title: format!("Terminal {number}"), area }));
        }
        // More blocks of the shell's own, one line each: its name for templates, its title,
        // where it goes when the Blocks menu puts it on screen, and its view. None of them
        // is on screen unless the template names it.
        blocks.push(Rc::new(ViewBlock { id: SEARCH, title: "Search", homes: &[(FILES, Side::Center, None), (EDITOR, Side::Left, Some(280.0))], view: cx.new(|cx| crate::search::SearchArea::new(root.clone(), area.clone(), cx)) }));
        blocks.push(Rc::new(ViewBlock { id: OUTLINE, title: "Outline", homes: &[(EDITOR, Side::Right, Some(240.0))], view: cx.new(|cx| crate::outline::OutlineArea::new(area.clone(), cx)) }));
        blocks.push(Rc::new(ViewBlock { id: PROBLEMS, title: "Problems", homes: &[(OUTPUT, Side::Center, None), (EDITOR, Side::Bottom, Some(200.0))], view: cx.new(|cx| crate::problems::ProblemsArea::new(area.clone(), cx)) }));
        blocks.push(Rc::new(ViewBlock { id: MINIMAP, title: "Minimap", homes: &[(EDITOR, Side::Right, Some(120.0))], view: cx.new(|cx| crate::minimap::MinimapArea::new(area.clone(), cx)) }));
        blocks.push(Rc::new(ViewBlock { id: PREVIEW, title: "Preview", homes: &[(EDITOR, Side::Right, None)], view: cx.new(|cx| crate::preview::PreviewArea::new(area.clone(), window, cx)) }));
        blocks.push(Rc::new(ViewBlock { id: DOCS, title: "Docs", homes: &[(OUTPUT, Side::Center, None), (EDITOR, Side::Bottom, Some(200.0))], view: cx.new(|cx| crate::docs::DocsArea::new(area.clone(), cx)) }));
        blocks.push(Rc::new(ViewBlock { id: HISTORY, title: "History", homes: &[(CHANGES, Side::Center, None), (FILES, Side::Center, None), (EDITOR, Side::Left, Some(280.0))], view: cx.new(|cx| crate::history::HistoryArea::new(&area, window, cx)) }));
        blocks.push(Rc::new(ViewBlock { id: NOTES, title: "Notes", homes: &[(EDITOR, Side::Right, Some(300.0))], view: cx.new(|cx| crate::notes::NotesArea::new(root.clone(), cx)) }));
        blocks.push(Rc::new(ViewBlock { id: OPEN_FILES, title: "Open files", homes: &[(FILES, Side::Top, Some(160.0)), (EDITOR, Side::Left, Some(220.0))], view: cx.new(|cx| crate::open_files::OpenFilesArea::new(area.clone(), cx)) }));
        blocks.push(Rc::new(ViewBlock { id: LOOK, title: "Look", homes: &[(EDITOR, Side::Right, Some(300.0))], view: { let shell = cx.weak_entity(); cx.new(|cx| crate::look_block::LookArea::new(shell, cx)) } }));

        // Blocks from plugins: the user's own (~/.lean/plugins), then those the kit brings.
        // Each plugin has one program; it is started when one of its blocks is on screen.
        let mut taken: Vec<String> = vec![FILES.to_string(), EDITOR.to_string(), OUTPUT.to_string(), TERMINAL.to_string()];
        taken.push(CHANGES.to_string());
        taken.extend((2..=MORE_TERMINALS + 1).map(|number| format!("{TERMINAL}-{number}")));
        taken.extend([SEARCH, OUTLINE, PROBLEMS, MINIMAP, PREVIEW, DOCS, HISTORY, NOTES, OPEN_FILES, LOOK].map(String::from));
        let mut plugin_problems = Vec::new();
        // Blocks that each run one program in a terminal of its own, as the template says.
        // The program starts when its block is first on screen.
        // The last look before anything is started: only programs that were allowed as they
        // are now. (The choice may have fallen back to the default template above, and the
        // default template is a file like any other: it can name programs too.)
        let programs = match allowed_programs(user_dir.as_deref(), &choice, kit_dir.as_deref(), &template.programs) {
            Some(programs) => programs,
            None => {
                not_allowed.get_or_insert_with(|| "This template starts programs that are not allowed (yet, or any more): choose it in the Kit menu to see them".to_string());
                Vec::new()
            }
        };
        for program in &programs {
            if taken.contains(&program.block) {
                plugin_problems.push(format!("The template's program \"{}\" has the name of a block that is there already, so it is left out", program.block));
                continue;
            }
            taken.push(program.block.clone());
            let (name, run) = (program.title.clone(), program.run.clone());
            let area = cx.new(|cx| TerminalArea::running(root.clone(), name, run, cx));
            blocks.push(Rc::new(ProgramBlock { id: program.block.clone(), title: program.title.clone(), area }));
        }
        // The folder open in the window is a plugin's "project" only when the window is about
        // that folder: it shows files or an editor. A kit of its own kind (a to-do list) has no
        // project; what its plugins keep goes into a folder of their own.
        let project = root.clone().filter(|_| template.shows(EDITOR) || template.shows(FILES));
        let plugin_dirs = [user_dir.as_ref().map(|dir| dir.join("plugins")), kit_dir.as_ref().map(|dir| dir.join("plugins"))];
        for dir in plugin_dirs.into_iter().flatten() {
            let (plugins, problems) = plugin::find(Some(&dir), &taken.iter().map(String::as_str).collect::<Vec<_>>());
            plugin_problems.extend(problems);
            for found in plugins {
                let infos = found.manifest.blocks.clone();
                let data = user_dir.as_ref().map(|dir| dir.join("data").join(&found.manifest.name));
                let host = cx.new(|cx| PluginHost::new(found, project.clone(), data, cx));
                for info in infos {
                    taken.push(info.id.clone());
                    let area = cx.new(|cx| PluginArea::new(host.clone(), &info.id, cx));
                    blocks.push(Rc::new(PluginBlock { area, host: host.clone(), id: info.id, title: info.title }));
                }
            }
        }

        // Files that were open before the kit was changed are opened again, in the blocks
        // that are on screen here.
        let before = cx.try_global::<OpenBefore>().map(|before| before.0.clone()).unwrap_or_default();
        for block in &blocks {
            if let Some(files) = before.get(block.id()).filter(|files| !files.is_empty() && template.shows(block.id())) {
                block.reopen(files, window, cx);
                cx.global_mut::<OpenBefore>().0.remove(block.id());
            }
        }

        for block in &blocks {
            subscriptions.push(block.watch(cx));
        }
        let focus = cx.focus_handle();
        // The keyboard goes to the editor when it is in this window, else to the first block
        // that is. (A block in a window of its own gets the keyboard there.)
        let shown = |id: &str| template.layout.contains(id);
        match blocks.iter().find(|b| b.id() == EDITOR && shown(EDITOR)).or(blocks.iter().find(|b| shown(b.id()))) {
            Some(block) => block.focus(window, cx),
            None => window.focus(&focus, cx),
        }

        // Why the window is not the kit of last time comes first: nothing else explains that.
        let message = not_allowed
            .or_else(|| problem.map(|text| format!("{text} (using the built-in template; changes are not saved)")))
            .or_else(|| skipped_settings(&template))
            // A pack or a plugin that could not be used is left out, and named.
            .or_else(|| pack_problems.first().cloned())
            .or_else(|| plugin_problems.first().cloned())
            .map(|text| Message { text, is_error: true });

        // Look at the templates twice a second: an edit to the one in use takes effect without a
        // restart, and a template file added or removed shows in the menu.
        cx.spawn_in(window, async move |shell, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                if shell.update_in(cx, |shell, window, cx| shell.look_at_templates(window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // Demo mode: the app plays the script named in its environment (see `demo.rs`).
        crate::demo::start_once(window, cx);

        // What moves over the window is drawn anew about thirty times a second, for as long as
        // the look has something that moves and one of the app's windows is the one being
        // worked in (this one, or a block's own window): a window nobody looks at must not
        // keep the computer busy. Every window of the app is drawn, so that a block in a
        // window of its own moves along.
        cx.spawn_in(window, async move |shell, cx| {
            loop {
                cx.background_executor().timer(MOTION_STEP).await;
                let alive = shell.update_in(cx, |shell, window, cx| {
                    let theme = cx.global::<Theme>();
                    let moves = theme.motion.is_some() || theme.pet.is_some();
                    let films = cx.global::<films::Films>().any();
                    if !moves && !films {
                        return;
                    }
                    let worked_in = window.is_window_active() || shell.floats.any_active(cx);
                    // A film draws its own frames once it plays (see `films.rs`). Here it is
                    // only told whether to play, and drawn when it starts to.
                    let film_starts = cx.global::<films::Films>().set_playing(worked_in && !cx.reduce_motion());
                    // The person comes back to the app: a film that was given up while they
                    // were away gets a fresh try (once per coming back, so a film that is
                    // really broken is not tried over and over).
                    if cx.global::<films::Films>().comes_back(worked_in) && cx.global_mut::<films::Films>().forget_given_up() {
                        shell.apply_look(window, cx);
                    }
                    if film_starts || (moves && worked_in) {
                        cx.refresh_windows();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        // The red close button asks first, like Cmd+Q. One window is the whole app, so a close
        // that goes through also quits (which stops the language servers).
        let shell = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            let leave = shell.update(cx, |shell, cx| shell.may_leave(cx)).unwrap_or(true);
            if leave {
                cx.defer(|cx| cx.quit());
            }
            leave
        });
        // A shell that goes away (another kit takes the window) takes its floating windows along.
        cx.on_release(|shell, cx| shell.close_floats(cx)).detach();
        let mut shell = Self { root, blocks, floats: Floats::default(), template, template_file_is_broken, user_dir, choice, templates_dir, template_file, template_choices: Vec::new(), editor_area, on_allowed: None, programs, kit_gone: false, before_hiding: Default::default(), quiet, picture_file: None, picture_stamp: None, block_picture_stamps: Vec::new(), picture_problem: None, pack_problem: pack_problems.first().cloned(), pack_dirs, pack_files, folder_asked: None, leaving: false, template_stamp, template_in_doubt: false, message, quit_armed: None, resized: false, focus, window_title: String::new(), _subscriptions: subscriptions };
        if config::kit_of(&shell.choice).is_some() {
            shell.on_allowed = Some(shell.template.on.clone());
        }
        shell.apply_look(window, cx);
        shell.bind_keys(cx);
        shell.refresh_choices(cx);
        shell.set_menus(cx);
        shell.wake_shown(cx);
        // The blocks the template has in windows of their own get those windows.
        shell.sync_floats(false, window, cx);
        shell
    }

    /// Shows a line in the status bar until the next command.
    pub fn show(&mut self, text: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        self.message = Some(Message { text: text.into(), is_error });
        cx.notify();
    }

    // ---- look ----

    /// Makes the template's `look` the look of the window: colours, fonts, sizes, glass, picture.
    fn apply_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A template that comes inside the program may bring a picture. It is put into the
        // templates folder the first time it is needed, and is a file like any other from
        // then on. (Not being able to write it only means the picture is missing, which is
        // said below like for any other picture.)
        if let Some(dir) = &self.templates_dir {
            let _ = config::bring_files(dir, &self.template_file);
        }
        let (picture, mut problems) = match self.picture(cx) {
            Some(Ok(path)) => (Some(path), Vec::new()),
            Some(Err(why)) => (None, vec![why]),
            None => (None, Vec::new()),
        };
        // The pictures of single blocks: the same rules, and the same place to say what is
        // wrong with one.
        let (block_pictures, block_problems) = self.block_pictures(cx);
        problems.extend(block_problems);
        let problem = (!problems.is_empty()).then(|| format!("Template: {}", problems.join("; ")));
        // What the status bar said about the picture last time may no longer be true: it is
        // taken out of the message, wherever it stands in it, and what holds now is added.
        // Whatever else the message says (skipped settings, a pack with a mistake) stays.
        let old = self.picture_problem.take();
        let was_error = self.message.as_ref().is_some_and(|message| message.is_error);
        let text = with_problem_swapped(self.message.as_ref().map(|message| message.text.as_str()), old.as_deref(), problem.as_deref());
        self.message = text.map(|text| Message { text, is_error: was_error || problem.is_some() });
        self.picture_problem = problem;
        // Remembered, so that a picture that appears, changes or goes away later is noticed.
        self.picture_file = self.template.look.image.as_deref().and_then(|written| config::picture_path(written, self.templates_dir.as_deref(), config::home_dir().as_deref()).ok());
        self.picture_stamp = self.picture_file.as_deref().and_then(stamp_of);
        self.block_picture_stamps = self
            .template
            .look
            .blocks
            .values()
            .filter_map(|block| config::picture_path(block.image.as_deref()?, self.templates_dir.as_deref(), config::home_dir().as_deref()).ok())
            .map(|path| (stamp_of(&path), path))
            .map(|(stamp, path)| (path, stamp))
            .collect();
        // The films among them that are there are opened (those that are open already play on),
        // and the films of the look before are closed.
        let window_picture = self.picture_file.iter().map(|path| (path, &self.picture_stamp));
        let there = window_picture.chain(self.block_picture_stamps.iter().map(|(path, stamp)| (path, stamp))).filter(|(_, stamp)| stamp.is_some());
        let named: HashSet<PathBuf> = there.map(|(path, _)| path.clone()).filter(|path| config::is_film(path)).collect();
        cx.global_mut::<films::Films>().keep(&named);

        let mut theme = Theme::from_look(&self.template.look, window.appearance(), picture);
        theme.block_pictures = block_pictures;
        window.set_background_appearance(if theme.glass { WindowBackgroundAppearance::Blurred } else { WindowBackgroundAppearance::Opaque });
        cx.set_global(theme);
        cx.refresh_windows();
        cx.notify();
    }

    /// Changes the template's look the way a block asks for it (see `hub::ChangeLook`). It
    /// shows at once and is written into the file a moment later, like sizes that were
    /// dragged, so that a slider on its way does not write the file at every step.
    fn change_look(&mut self, change: &config::LookChange, window: &mut Window, cx: &mut Context<Self>) {
        // As in `dropped`: read an edit to the file first, then change and save. But a file
        // that looked broken or gone a moment ago is left to the look twice a second: a slider
        // asks again within milliseconds, too soon to tell a mistake from a file that is
        // being saved right now.
        if !self.template_in_doubt && !self.kit_gone {
            self.reload_template_if_changed(window, cx);
        }
        // The file is the truth. What could not be written into it is not shown either.
        if self.template_file_is_broken || self.template_in_doubt || self.kit_gone {
            self.show("Look not changed: the template file has a mistake or is being changed; fix the file first", true, cx);
            return;
        }
        // Whatever stood in the way of an earlier change is gone.
        if self.message.as_ref().is_some_and(|message| message.text.starts_with("Look not changed")) {
            self.message = None;
            cx.notify();
        }
        let said = skipped_settings(&self.template);
        match self.template.change_look(change) {
            Ok(true) => {
                // The change may have put right a setting the status bar complains about.
                let to_say = skipped_settings(&self.template);
                if to_say != said {
                    self.message = to_say.map(|text| Message { text, is_error: true });
                }
                self.resized = true;
                self.apply_look(window, cx);
            }
            Ok(false) => {}
            Err(why) => self.show(format!("Look not changed: {why}"), true, cx),
        }
    }

    /// The template's picture as a file that can be shown, or the reason it cannot be. None
    /// when the template names no picture.
    fn picture(&self, cx: &App) -> Option<Result<PathBuf, String>> {
        self.picture_named(self.template.look.image.as_deref()?, cx)
    }

    /// The pictures that single blocks have behind them, as files that can be shown, by the
    /// block's name; and what is wrong with those that cannot be.
    fn block_pictures(&self, cx: &App) -> (std::collections::BTreeMap<String, (PathBuf, f32)>, Vec<String>) {
        let (mut pictures, mut problems) = (std::collections::BTreeMap::new(), Vec::new());
        for (block, look) in &self.template.look.blocks {
            match look.image.as_deref().and_then(|written| self.picture_named(written, cx)) {
                Some(Ok(path)) => {
                    pictures.insert(block.clone(), (path, look.image_opacity.unwrap_or(1.0)));
                }
                Some(Err(why)) => problems.push(format!("{why} (for the block \"{block}\")")),
                None => {}
            }
        }
        (pictures, problems)
    }

    /// A picture named in the template as a file that can be shown, or the reason it cannot.
    /// Whether a film can be played is only known a moment after it was opened: until then it
    /// counts as one that can, and `look_at_templates` looks again.
    fn picture_named(&self, written: &str, cx: &App) -> Option<Result<PathBuf, String>> {
        let path = match config::picture_path(written, self.templates_dir.as_deref(), config::home_dir().as_deref()) {
            Ok(path) => path,
            Err(why) => return Some(Err(why)),
        };
        let what = if config::is_film(&path) { "film" } else { "picture" };
        let meta = match std::fs::metadata(&path) {
            Err(_) => return Some(Err(format!("{what} {} not found", path.display()))),
            Ok(meta) if !meta.is_file() => return Some(Err(format!("{what} {} is not a file", path.display()))),
            Ok(meta) => meta,
        };
        if let Some(limit) = config::picture_limit(&path).filter(|limit| meta.len() > *limit) {
            return Some(Err(format!("{what} {} is too large (more than {} MB)", path.display(), limit / (1024 * 1024))));
        }
        if let Some(why) = cx.global::<films::Films>().problem(&path) {
            return Some(Err(format!("{what} {} cannot be played: {why}", path.display())));
        }
        Some(Ok(path))
    }

    /// Follows the picture's file while the app runs: one that is put there later, replaced by
    /// another, or taken away.
    fn follow_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The window's picture, and the pictures of single blocks.
        let window_picture = self.picture_file.clone().map(|path| (path, self.picture_stamp));
        let changed: Vec<PathBuf> =
            window_picture.into_iter().chain(self.block_picture_stamps.iter().cloned()).filter(|(path, stamp)| stamp_of(path) != *stamp).map(|(path, _)| path).collect();
        if changed.is_empty() {
            return;
        }
        // The toolkit keeps every picture it has read, by its path. That copy has to go, or
        // the old picture would stay on screen. A film is closed, and opened again below.
        for path in changed {
            cx.global_mut::<films::Films>().close(&path);
            cx.remove_asset::<ImgResourceLoader>(&Resource::from(path));
        }
        self.apply_look(window, cx);
    }

    /// What the shell does twice a second: follow edits to the template in use, and keep the
    /// Template menu in step with the files in the templates folder.
    fn look_at_templates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_template_if_changed(window, cx);
        // Sizes that were dragged (and a look that was changed by hand) are written down once
        // the pointer has let go.
        if !cx.has_active_drag() {
            self.save_what_waits(cx);
        }
        self.take_open_requests(window, cx);
        self.follow_picture(window, cx);
        self.follow_packs(cx);
        // A film that turned out not to be playable is taken out of the look, and said.
        if cx.global::<films::Films>().new_problem() {
            self.apply_look(window, cx);
        }
        // The person may switch "Reduce motion" on or off while the app runs.
        cx.set_reduce_motion(films::wants_less_motion());
        self.refresh_choices(cx);
    }

    /// File, Open…: asks for a file or a folder. A folder becomes the project of this window,
    /// a file a tab in it.
    pub fn ask_what_to_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: true, multiple: false, prompt: Some("Open".into()) });
        cx.spawn_in(window, async move |shell, cx| {
            let Ok(Ok(Some(paths))) = asked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            shell
                .update_in(cx, |shell, window, cx| {
                    if path.is_dir() {
                        // What the person picks now counts, not a folder that was still waiting.
                        shell.folder_asked = None;
                        shell.open_folder(path, window, cx);
                    } else {
                        hub::post(Note::OpenFile(crate::paths::canonical(&path), None), cx);
                    }
                })
                .ok();
        })
        .detach();
    }

    // ---- the ways to the files that make the window what it is ----

    /// Template, Edit This Template: opens the file of the template in use in the editor.
    /// A template that comes inside the program has no file until someone wants to change
    /// it: its text is written into the templates folder, and from then on that file counts.
    pub fn edit_template(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.templates_dir.clone() else {
            self.show("There is no home folder to keep templates in", true, cx);
            return;
        };
        let file = dir.join(&self.template_file);
        if !file.exists() {
            let Some(built_in) = config::built_in_template(&self.choice) else {
                self.show(format!("The template's file {} is not there", file.display()), true, cx);
                return;
            };
            if let Err(err) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, built_in.json)) {
                self.show(format!("Could not write {}: {err}", file.display()), true, cx);
                return;
            }
        }
        hub::post(Note::OpenFile(file, None), cx);
    }

    /// Template, New Template…: a copy of the template in use under a name of its own,
    /// chosen at once and opened in the editor, to be changed.
    pub fn new_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = self.user_dir.as_ref().map(|dir| dir.join("templates")) else {
            self.show("There is no home folder to keep templates in", true, cx);
            return;
        };
        // A kit's template names blocks only that kit has, and choosing away from a kit (or a
        // template with programs) can be refused: a copy would be written and then not used.
        if config::kit_of(&self.choice).is_some() || !self.programs.is_empty() {
            self.show("New Template… copies a template of the code editor: choose one in the Template menu first", true, cx);
            return;
        }
        let file = crate::paths::free_name(&dir, "my-template", "json");
        let mut template = self.template.clone();
        // "my-template-2.json" is shown in the menu as "My template 2".
        template.name = format!("My template{}", file.trim_start_matches("my-template").trim_end_matches(".json").replace('-', " "));
        if let Err(err) = template.save(&dir, &file) {
            self.show(format!("Could not write {}: {err}", dir.join(&file).display()), true, cx);
            return;
        }
        self.refresh_choices(cx);
        self.use_template(&file, window, cx);
        // Opened only when it really is the template in use now.
        if self.choice == file {
            hub::post(Note::OpenFile(dir.join(&file), None), cx);
        }
    }

    /// Language, Edit This Language: opens the pack of the file in front in the editor. A
    /// pack that comes inside the program is copied into the user's packs folder first; the
    /// copy takes the built-in one's place, so what is changed in it counts.
    pub fn edit_language(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.editor_area.read(cx).front_language(cx) else {
            self.show("The file in front has no language yet: Language, New Language… makes one for it", true, cx);
            return;
        };
        let file = match config::Packs::file_in(&self.pack_dirs, &name) {
            Some(file) => file,
            None => {
                let (Some(dir), Some((file, json))) = (self.user_dir.as_ref().map(|dir| dir.join("packs")), config::Packs::built_in(&name)) else {
                    self.show(format!("The file of the language {name} was not found"), true, cx);
                    return;
                };
                let file = dir.join(file);
                // A file of that name is there already (one with a mistake is not in use, so
                // it was not found above): it is the person's own and is opened as it is,
                // never written over.
                if !file.exists()
                    && let Err(err) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, json))
                {
                    self.show(format!("Could not write {}: {err}", file.display()), true, cx);
                    return;
                }
                file
            }
        };
        hub::post(Note::OpenFile(file, None), cx);
    }

    /// Language, New Language…: writes a small pack to start from into the user's packs
    /// folder and opens it in the editor. When the file in front has an ending that no
    /// language covers, the new one is for that ending.
    pub fn new_language(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.user_dir.as_ref().map(|dir| dir.join("packs")) else {
            self.show("There is no home folder to keep languages in", true, cx);
            return;
        };
        let ending = {
            let area = self.editor_area.read(cx);
            match (area.front_language(cx), area.front_path(cx)) {
                (None, Some(path)) => path.extension().map(|ending| format!(".{}", ending.to_string_lossy())),
                _ => None,
            }
        };
        let (stem, text) = crate::packs::starter_pack(ending.as_deref(), &crate::packs::language_names(cx));
        let file = dir.join(crate::paths::free_name(&dir, &stem, "json"));
        if let Err(err) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, text)) {
            self.show(format!("Could not write {}: {err}", file.display()), true, cx);
            return;
        }
        hub::post(Note::OpenFile(file, None), cx);
    }

    /// Language, Get the Helper for This Language: runs the command the pack of the file in
    /// front names for getting its language helper (`server_install`), in the Output block
    /// where the person can follow it. It runs only on this click, never by itself.
    pub fn get_helper(&mut self, cx: &mut Context<Self>) {
        let (name, line) = match self.editor_area.read(cx).helper_to_get(cx) {
            Ok(found) => found,
            Err(why) => {
                self.show(why, true, cx);
                return;
            }
        };
        // Starting a program in the Output block ends the one that runs there, and wipes what
        // it wrote. Not for this.
        if self.blocks.iter().any(|block| block.is_running(cx)) || self.quiet.read(cx).title().is_some() {
            self.show("A program is still running: stop it (Cmd+.) or let it finish, then get the helper", true, cx);
            return;
        }
        // Cut into words the way the pack's other commands are: quotes keep spaces together.
        let words = match commands::words(&line) {
            Ok(words) if !words.is_empty() => words,
            Ok(_) => return self.show("The pack's \"server_install\" is empty", true, cx),
            Err(why) => return self.show(format!("The pack's \"server_install\" cannot be read: {why}"), true, cx),
        };
        // The program that installs (npm, go, rustup) is the person's own, found where their
        // shell finds it, and never one of that name the open folder brings along in its tool
        // folders: a downloaded project must not be able to put a program in its place.
        let mut words = words;
        let Some(program) = commands::find_on_path(&words[0]) else {
            return self.show(format!("{} was not found on your PATH; it is needed to get {name} ({line})", words[0]), true, cx);
        };
        words[0] = program.to_string_lossy().into_owned();
        // It runs in the home folder, not in the project, and is not told of the project.
        let dir = config::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        self.editor_area.update(cx, |area, cx| area.helper_is_being_got(cx));
        hub::post(Note::RunCommand(hub::RunRequest { title: line.clone(), words, dir, project: None, file: None }), cx);
        self.show(format!("Getting {name} with: {line}"), false, cx);
    }

    /// Asks which folder to open (File, Open Folder…) and opens it in this window.
    pub fn ask_for_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) });
        cx.spawn_in(window, async move |shell, cx| {
            let Ok(Ok(Some(folders))) = asked.await else { return };
            let Some(folder) = folders.into_iter().next() else { return };
            shell
                .update_in(cx, |shell, window, cx| {
                    // What the person picks now counts, not a folder that was still waiting.
                    shell.folder_asked = None;
                    shell.open_folder(folder, window, cx);
                })
                .ok();
        })
        .detach();
    }

    /// Why the window cannot be built anew for another folder right now; None when it can.
    fn in_the_way_of_another_folder(&self, cx: &App) -> Option<&'static str> {
        if self.blocks.iter().any(|block| block.has_unsaved(cx)) {
            return Some("Save or close what is unsaved first: opening another folder closes the open files");
        }
        if self.blocks.iter().any(|block| block.is_running(cx)) || self.quiet.read(cx).title().is_some() {
            return Some("A program is still running: stop it (Cmd+.) or let it finish before opening another folder");
        }
        None
    }

    /// Makes another folder the project of this window. The window is built anew for it, as
    /// for another kit: the file tree, the terminal, the search and the language helpers all
    /// belong to one folder. So the same things stand in the way: unsaved work, and a program
    /// that is still running. Returns whether the folder is being opened (or is open already).
    pub fn open_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // The window is being built anew already; a second building on top would start
        // everything twice and end the first lot at once.
        if self.leaving {
            return false;
        }
        let folder = crate::paths::canonical(&folder);
        if !folder.is_dir() {
            self.show(format!("{} is not a folder", folder.display()), true, cx);
            return false;
        }
        if self.root.as_deref() == Some(folder.as_path()) {
            return true;
        }
        if let Some(why) = self.in_the_way_of_another_folder(cx) {
            self.show(why, true, cx);
            return false;
        }
        // Noted down, so that a start from the Dock opens this folder again. Not being able
        // to write the note only means that it will not.
        if let Some(dir) = &self.user_dir {
            let _ = config::remember_project(dir, &folder);
        }
        // The files that are open belong to the folder that is left: they are not opened
        // again in the new one.
        cx.set_global(OpenBefore(Default::default()));
        self.save_before_leaving(cx);
        self.close_floats(cx);
        self.leaving = true;
        window.defer(cx, move |window, cx| {
            window.replace_root(cx, |window, cx| Shell::new(Some(folder), None, window, cx));
        });
        true
    }

    /// Opens what macOS asked the app to open since the last look: a folder becomes the
    /// project of this window, a file a tab in it.
    ///
    /// A folder that cannot be opened yet (unsaved work, a program that still runs) is kept
    /// and opened as soon as nothing stands in the way; the status bar says so once. Files
    /// that came with a folder are kept for the window that is built for that folder.
    fn take_open_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The window that takes this one's place will look.
        if self.leaving {
            return;
        }
        let Some(requests) = cx.try_global::<crate::OpenRequests>() else { return };
        // Files that were kept for a window still to come, and what the system asks now.
        let kept: Vec<PathBuf> = requests.held.borrow_mut().drain(..).collect();
        let fresh: Vec<PathBuf> = requests.from_system.try_iter().filter_map(|address| crate::paths::file_url_path(&address)).collect();
        let (folders, fresh_files): (Vec<PathBuf>, Vec<PathBuf>) = fresh.into_iter().partition(|path| path.is_dir());
        // Files wait for a folder's window only when they came together with that folder. A
        // file dropped later, while a folder still waits for unsaved work, opens here and now.
        let came_with_a_folder = !folders.is_empty();
        let (mut waiting, mut files) = (kept, Vec::new());
        if came_with_a_folder { waiting.extend(fresh_files) } else { files.extend(fresh_files) }
        // Of several folders in one breath the last one named is meant.
        if let Some(folder) = folders.into_iter().next_back() {
            self.folder_asked = Some((crate::paths::canonical(&folder), false));
        }
        // A folder that is the project already asks for nothing.
        if self.folder_asked.as_ref().is_some_and(|(folder, _)| self.root.as_deref() == Some(folder.as_path())) {
            self.folder_asked = None;
        }
        // No folder waits (any more): what was kept is for this window after all.
        if self.folder_asked.is_none() {
            files.splice(0..0, waiting.drain(..));
        }
        for file in files.into_iter().filter(|file| file.is_file()) {
            hub::post(Note::OpenFile(crate::paths::canonical(&file), None), cx);
        }
        let Some((folder, said)) = self.folder_asked.clone() else { return };
        // The files that came with the folder belong into its window: they wait for it.
        if !waiting.is_empty() {
            cx.global::<crate::OpenRequests>().held.borrow_mut().extend(waiting);
        }
        if let Some(why) = self.in_the_way_of_another_folder(cx) {
            if !said {
                self.folder_asked = Some((folder.clone(), true));
                self.show(format!("{why}. {} opens as soon as that is done.", crate::paths::display_name(&folder)), true, cx);
            }
            return;
        }
        self.folder_asked = None;
        self.open_folder(folder, window, cx);
    }

    /// Follows the pack files while the app runs: a pack that is put into the folder, changed
    /// or taken away takes effect without a restart, as a template does. Open files pick
    /// their pack again; a pack with a mistake is left out and named in the status bar.
    fn follow_packs(&mut self, cx: &mut Context<Self>) {
        let files = config::Packs::files_in(&self.pack_dirs);
        if files == self.pack_files {
            return;
        }
        self.pack_files = files;
        let (packs, problems) = config::Packs::load_from(&self.pack_dirs);
        cx.set_global(PackStore(packs));
        hub::post(Note::PacksChanged, cx);
        // The Language menu lists the packs.
        self.set_menus(cx);
        // What the status bar said about a pack last time may no longer be true: it is taken
        // out of the message, and what holds now is added to it. Whatever else the message
        // says (a picture that is missing, a setting that was skipped) stays.
        let (old, new) = (self.pack_problem.take(), problems.into_iter().next());
        let was_error = self.message.as_ref().is_some_and(|message| message.is_error);
        let text = with_problem_swapped(self.message.as_ref().map(|message| message.text.as_str()), old.as_deref(), new.as_deref());
        self.message = text.map(|text| Message { text, is_error: was_error || new.is_some() });
        self.pack_problem = new;
        cx.notify();
    }

    /// The folder that is open in the window, if one is.
    pub fn project(&self) -> Option<&std::path::Path> {
        self.root.as_deref()
    }

    /// What must be on disk before the app is gone: where the floating windows are, and a
    /// change to the template that was still waiting to be written.
    pub fn save_before_leaving(&mut self, cx: &mut Context<Self>) {
        self.save_float_places(cx);
        self.save_what_waits(cx);
    }

    /// Writes the template's file now if a change is waiting to be written: sizes that were
    /// dragged, a look changed in the Look block. Such changes wait a moment so that a drag
    /// does not write the file at every step; but before the template is swapped for another,
    /// and before the app is gone, they must be on disk, or they are lost (or worse, the next
    /// template is written under their flag).
    fn save_what_waits(&mut self, cx: &mut Context<Self>) {
        if self.resized {
            self.resized = false;
            self.save_template(cx);
        }
    }

    /// Reads the template file again if it changed on disk since the shell last looked.
    /// A file with a mistake changes nothing on screen; the status bar says what is wrong.
    pub(crate) fn reload_template_if_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The kit in use was taken away and the window could not go back to the code editor
        // yet (unsaved work, or a program still running): tried again at every look.
        if self.kit_gone {
            self.use_template(DEFAULT_FILE, window, cx);
            return;
        }
        // The stamp is taken before reading: a change that lands in between is seen next time.
        let stamp = file_stamp(self.templates_dir.as_deref(), &self.template_file);
        if stamp == self.template_stamp {
            self.template_in_doubt = false;
            return;
        }
        let (template, problem) = Template::load(self.templates_dir.as_deref(), &self.template_file);
        // An editor saving the file can be caught half way: the file is empty, cut short, or
        // gone for a moment. So a file that is broken or missing is not believed at first
        // sight. The stamp stays as it was, which makes the next look read the file again.
        if (problem.is_some() || stamp.is_none()) && !self.template_in_doubt {
            self.template_in_doubt = true;
            return;
        }
        self.template_in_doubt = false;
        self.template_stamp = stamp;
        if let Some(problem) = problem {
            self.template_file_is_broken = true;
            self.show(format!("{problem} (keeping what was there; changes are not saved)"), true, cx);
            return;
        }
        // The file of what was chosen is gone for good. Only a template that comes inside the
        // program can do without a file (the built-in one stands in again, and was read just
        // now); for anything else the default takes over.
        if stamp.is_none() && config::built_in_template(&self.choice).is_none() {
            let gone = self.choice.clone();
            // A kit that was taken away: the window is built anew as the code editor, now or
            // as soon as nothing stands in the way.
            if config::kit_of(&gone).is_some() {
                self.kit_gone = true;
                self.use_template(DEFAULT_FILE, window, cx);
                return;
            }
            self.choice = DEFAULT_FILE.to_string();
            self.template_file = DEFAULT_FILE.to_string();
            self.template_stamp = file_stamp(self.templates_dir.as_deref(), DEFAULT_FILE);
            // When the default file has a mistake, this is the built-in template: the same as
            // starting with a broken default. Nothing is saved until that file is fixed.
            let (template, problem) = Template::load(self.templates_dir.as_deref(), DEFAULT_FILE);
            self.take(template, window, cx);
            self.template_file_is_broken = problem.is_some();
            let said = match problem {
                None => format!("Template file {gone} is gone; using the default template"),
                Some(problem) => format!("Template file {gone} is gone, and {problem} (using the built-in template; changes are not saved)"),
            };
            self.show(said, true, cx);
            self.note_choice(cx);
            return;
        }
        self.take(template, window, cx);
    }

    /// Makes a template that was just read from the chosen file the one in use.
    fn take(&mut self, mut template: Template, window: &mut Window, cx: &mut Context<Self>) {
        complete(&mut template);
        // A template that was written again is also a wish to try again what failed: a film
        // that was given up is opened anew when the look is applied below.
        cx.global_mut::<films::Films>().forget_given_up();
        self.message = skipped_settings(&template).map(|text| Message { text, is_error: true });
        // A kit's template that now names other commands to run by itself is not followed in
        // that: the user allowed the kit as it was.
        if self.on_allowed.as_ref().is_some_and(|allowed| *allowed != template.on) && self.message.is_none() {
            self.message = Some(Message { text: "The kit now names other commands to run by itself; they do not run. Choose the kit again in the Kit menu to be asked.".to_string(), is_error: true });
        }
        // The same for programs in blocks: the window keeps those it was built with. Others
        // are started only after the template was chosen again, which asks.
        if template.programs != self.programs && self.message.is_none() {
            self.message = Some(Message { text: "The template now names other programs to run in blocks; they are not started. Choose it again in the Kit menu to be asked.".to_string(), is_error: true });
        }
        self.template = template;
        self.template_file_is_broken = false;
        self.apply_look(window, cx);
        self.bind_keys(cx);
        self.wake_shown(cx);
        // The floating windows follow the template too: which blocks have one, and where.
        self.floats_follow_template(window, cx);
        cx.notify();
    }

    // ---- which blocks are on screen ----

    /// The blocks that are on screen: those the template's arrangement names, and those it
    /// has in windows of their own.
    fn shown(&self) -> impl Iterator<Item = &Rc<dyn Block>> {
        self.blocks.iter().filter(|block| self.template.shows(block.id()))
    }

    /// Lets every block that is on screen start what it needs (a plugin's program).
    fn wake_shown(&mut self, cx: &mut Context<Self>) {
        for block in self.shown().cloned().collect::<Vec<_>>() {
            block.wake(cx);
        }
    }

    /// A block has something to show and asks to be in front. One that is not on screen is
    /// put there first: Output appears with the first program that is run.
    fn bring_in(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(block) = self.block(id).cloned() else { return };
        // A block in a window of its own is on screen already, and stays in that window.
        if self.floats.reveal(id, cx) || self.template.floats(id) {
            return;
        }
        if !self.template.layout.contains(id) {
            put_in(&mut self.template.layout, block.as_ref());
            self.set_menus(cx);
        }
        self.template.layout.show(id);
        block.wake(cx);
        cx.notify();
    }

    // Putting a block on screen, taking it off, and moving it into a window of its own (the
    // Blocks menu) is `place_block`, in `floating.rs`.

    /// Puts the menu bar in place again: the Kit menu's check mark, and where each block is.
    pub(crate) fn set_menus(&mut self, cx: &mut Context<Self>) {
        let blocks: Vec<BlockLine> = self.blocks.iter().map(|block| BlockLine { id: block.id().to_string(), title: block.title().to_string(), place: self.place_of(block.id()) }).collect();
        let languages = crate::packs::language_names(cx);
        let kits_to_add = config::kits_to_add(self.user_dir.as_deref());
        menus::set(&self.template_choices, &self.choice, &languages, &blocks, &kits_to_add, cx);
    }

    /// Binds the template's keys on top of the built-in ones. A key that cannot be bound is
    /// named in the status bar; the menus are set again so that they show the keys of now.
    fn bind_keys(&mut self, cx: &mut Context<Self>) {
        let problems = keys::bind(&self.template.keys, cx);
        if !problems.is_empty() {
            let problems = format!("Template: {}", problems.join("; "));
            let text = match &self.message {
                Some(message) => format!("{}; {problems}", message.text),
                None => problems,
            };
            self.message = Some(Message { text, is_error: true });
        }
        self.set_menus(cx);
    }

    /// Something happened to a file ("save"). The template may name commands to run then:
    /// each is looked up in the pack of that file and run out of sight, one after the other.
    fn happened(&mut self, event: &str, path: &std::path::Path, cx: &mut Context<Self>) {
        // A kit runs by itself only what it ran when the user allowed it.
        let on = self.on_allowed.as_ref().unwrap_or(&self.template.on);
        let Some(names) = on.get(event).cloned() else { return };
        let mut requests = Vec::new();
        for name in &names {
            // Only a pack's commands run by themselves: "on save: save" would never end.
            if config::SHELL_COMMANDS.contains(&name.as_str()) {
                self.show(format!("Template: \"{name}\" cannot run on \"{event}\" (only a pack's commands can)"), true, cx);
                continue;
            }
            match run::lookup_in(self.editor_area.read(cx).pack_of(path, cx), name, path, self.root.as_deref()) {
                Lookup::Found(request) => requests.push(request),
                // A file whose language has no such command is simply left alone.
                Lookup::Missing(_) => {}
                Lookup::Broken(why) => {
                    self.show(why, true, cx);
                    return;
                }
            }
        }
        if !requests.is_empty() {
            self.quiet.update(cx, |quiet, cx| quiet.run(requests, cx));
        }
    }

    /// Something was chosen from the Kit menu: a template of the code editor, or a kit.
    ///
    /// Between two templates of the code editor the window simply follows the other file: its
    /// look and arrangement apply at once, drags are saved to it, and edits to it are followed.
    /// A kit brings blocks and languages of its own, so for a kit the window is built anew,
    /// and again when the kit is left. That closes the open files, so unsaved work stops it.
    /// A choice that cannot be used changes nothing; the status bar says why.
    pub fn use_template(&mut self, choice: &str, window: &mut Window, cx: &mut Context<Self>) {
        // The choice that is in use already changes nothing, unless its file now names other
        // programs than the window was built with: then choosing it again is how they get
        // asked about and started.
        if choice == self.choice && !self.template_file_is_broken && self.template.programs == self.programs {
            return;
        }
        // What was changed in the template in use and not written yet is written before
        // another takes its place.
        self.save_what_waits(cx);
        let Some(user_dir) = self.user_dir.clone() else { return };
        let (dir, file) = config::template_place(&user_dir, choice);
        // Only a template that comes inside the program may be without a file.
        if !dir.join(&file).is_file() && config::built_in_template(choice).is_none() {
            self.show(format!("{choice} is not there any more"), true, cx);
            self.refresh_choices(cx);
            return;
        }
        // Read before anything is given up for it: a choice with a mistake changes nothing.
        let stamp = file_stamp(Some(&dir), &file);
        let (template, problem) = Template::load(Some(&dir), &file);
        if let Some(problem) = problem {
            self.show(format!("{problem} (nothing was changed)"), true, cx);
            return;
        }
        // A window with other blocks is built anew: a kit brings its own, and so does a
        // template that runs programs in blocks.
        let has_blocks_of_its_own = |choice: &str, programs: &[config::Program]| config::kit_of(choice).is_some() || !programs.is_empty();
        if has_blocks_of_its_own(choice, &template.programs) || has_blocks_of_its_own(&self.choice, &self.programs) {
            if self.blocks.iter().any(|block| block.has_unsaved(cx)) {
                self.show("Save or close what is unsaved first: changing the kit closes the open files", true, cx);
                return;
            }
            // Building the window anew would end every program it started, without a word.
            if self.blocks.iter().any(|block| block.is_running(cx)) || self.quiet.read(cx).title().is_some() {
                self.show("A program is still running: stop it (Cmd+.) or let it finish before changing the kit", true, cx);
                return;
            }
            // A kit that brings programs is asked about before they run for the first time, and
            // again if it ever wants to run something else than what was allowed.
            if let Some(kit) = config::kit_folder(&user_dir, choice) {
                let runs = config::what_runs(&kit);
                if !runs.is_empty() {
                    let mark = config::mark(&kit);
                    if !config::is_allowed(Some(&user_dir), choice, &mark) {
                        self.ask_before_running(choice.to_string(), "kit", kit, runs, mark, window, cx);
                        return;
                    }
                }
            } else if !template.programs.is_empty() {
                // A template of the user's own that starts programs: asked about like a kit.
                let mark = config::programs_mark(&template.programs);
                if !config::is_allowed(Some(&user_dir), choice, &mark) {
                    self.ask_before_running(choice.to_string(), "template", dir.clone(), config::programs_lines(&template.programs), mark, window, cx);
                    return;
                }
            }
            if let Err(err) = config::remember(&user_dir, choice) {
                self.show(format!("Could not note down the choice: {err}"), true, cx);
                return;
            }
            // What is open now is noted, to be opened again when a kit with that block returns.
            let mut before = cx.try_global::<OpenBefore>().map(|before| before.0.clone()).unwrap_or_default();
            for block in &self.blocks {
                let files = block.open_files(cx);
                if !files.is_empty() {
                    before.insert(block.id().to_string(), files);
                }
            }
            cx.set_global(OpenBefore(before));
            // The floating windows belong to this shell and go with it. Where they were is
            // written down first: this template opens them there again when it comes back.
            self.save_float_places(cx);
            self.close_floats(cx);
            // Built anew once this call is over: the new shell reads the choice just noted
            // down, loads that kit's languages and plugins, and takes this one's place.
            let root = self.root.clone();
            self.leaving = true;
            window.defer(cx, move |window, cx| {
                window.replace_root(cx, |window, cx| Shell::new(root, None, window, cx));
            });
            return;
        }
        // Where the floating windows were goes into the template that is being left.
        self.save_float_places(cx);
        self.choice = choice.to_string();
        self.templates_dir = Some(dir);
        self.template_file = file;
        self.template_stamp = stamp;
        self.template_in_doubt = false;
        let name = template.name.clone();
        self.take(template, window, cx);
        if self.message.is_none() {
            self.show(format!("Template: {name}"), false, cx);
        }
        self.note_choice(cx);
    }

    /// Says which programs a kit would start, and asks whether it may. "Allow" is noted down
    /// together with a mark of the kit's programs as they are now, and the kit is then opened.
    /// Anything else changes nothing, and the question comes again the next time the kit is
    /// chosen.
    fn ask_before_running(&mut self, choice: String, what: &'static str, kit: PathBuf, runs: Vec<String>, mark: String, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.template_choices.iter().find(|known| known.file == choice).map(|known| known.name.clone()).unwrap_or_else(|| choice.clone());
        let detail = format!(
            "This {what} is not part of the editor. Opening it starts:\n\n{}\n\nThese programs run as you and can read your files. Allowing is for the {what} as it is now: if its programs change, you are asked again. Allow only a {what} you trust.",
            config::as_list(&runs)
        );
        // The keys must never say yes by accident. "Not now" is the cancel button: Escape
        // answers it. No button answers Return. The keyboard's focus (the Space key) starts on
        // the last button, which only opens the folder to look inside. "Allow" takes a click.
        let answers = [PromptButton::cancel("Not now"), PromptButton::new("Allow"), PromptButton::new(if what == "kit" { "Show the Kit's Folder" } else { "Show the Templates Folder" })];
        let answer = window.prompt(PromptLevel::Warning, &format!("Let the \"{name}\" {what} run its programs?"), Some(&detail), &answers, cx);
        cx.spawn_in(window, async move |shell, cx| {
            let answer = answer.await;
            let _ = shell.update_in(cx, |shell, window, cx| match answer {
                Ok(1) => {
                    let Some(user_dir) = shell.user_dir.clone() else { return };
                    match config::allow(&user_dir, &choice, &mark) {
                        Ok(()) => shell.use_template(&choice, window, cx),
                        Err(err) => shell.show(format!("Could not note down the answer: {err}"), true, cx),
                    }
                }
                Ok(2) => cx.open_with_system(&kit),
                _ => {}
            });
        })
        .detach();
    }

    /// Something else was chosen: note it down, so the next start opens with it, and move the
    /// check mark in the menu to its line.
    fn note_choice(&mut self, cx: &mut Context<Self>) {
        if let Some(user_dir) = &self.user_dir
            && let Err(err) = config::remember(user_dir, &self.choice)
        {
            self.show(format!("Could not note down the choice: {err}"), true, cx);
        }
        self.set_menus(cx);
    }

    /// Lists the templates and kits again; when the list changed, the Kit menu is rebuilt.
    fn refresh_choices(&mut self, cx: &mut Context<Self>) {
        let (choices, _) = config::all_choices(self.user_dir.as_deref());
        if choices != self.template_choices {
            self.template_choices = choices;
            self.set_menus(cx);
        }
    }

    /// File, New Window: another copy of the app beside this one, with an empty window (see
    /// `second_window.rs`). This window stays as it is.
    pub fn new_window(&mut self, cx: &mut Context<Self>) {
        // Asking the system takes a moment and is done off the thread that draws; when it
        // could not be done, the status bar says why.
        let asked = cx.background_executor().spawn(async { crate::second_window::open() });
        cx.spawn(async move |shell, cx| {
            if let Err(err) = asked.await {
                let _ = shell.update(cx, |shell, cx| shell.show(err, true, cx));
            }
        })
        .detach();
    }

    /// An "Add" line of the Kit menu: puts a kit that comes with the program among the
    /// user's kits and then chooses it, as if it had been picked from the menu. Choosing can
    /// still be refused (unsaved work, a running program) or asked about (a kit that starts
    /// programs); the kit is in the menu either way.
    pub fn add_kit(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(user_dir) = self.user_dir.clone() else {
            self.show("There is no home folder to keep kits in", true, cx);
            return;
        };
        // The menu is as old as the last look at the kits folder. A kit that was put there by
        // hand since then is simply chosen: its "Add" line was out of date, not wrong.
        let listed = |choice: &str| config::all_choices(Some(&user_dir)).0.iter().any(|known| known.file == choice);
        let already = format!("kits/{folder}");
        let added = if listed(&already) { Ok(already) } else { config::add_built_in_kit(&user_dir, folder) };
        // Whatever happened, the menu is made from what is in the folder now: the "Add" line
        // goes when the kit is there, and stays when it could not be added.
        self.template_choices = config::all_choices(Some(&user_dir)).0;
        self.set_menus(cx);
        match added {
            // The kit in use had been taken away and the window could not leave it yet
            // (unsaved work, a running program). Now its folder is back, so the window stays
            // what it is: choosing it would change nothing, as it is the choice already.
            // Its template is read again at the next look, and is saved to again.
            Ok(choice) if choice == self.choice && self.kit_gone => {
                self.kit_gone = false;
                self.template_stamp = None;
                self.template_in_doubt = false;
                self.show("The kit is back in the kits folder", false, cx);
            }
            Ok(choice) => self.use_template(&choice, window, cx),
            Err(err) => self.show(err, true, cx),
        }
    }

    /// Opens one of the user's folders ("templates", "kits"), making it first when it is not
    /// there: that is where a file or a kit is put to install it.
    pub fn show_folder(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(dir) = self.user_dir.as_ref().map(|dir| dir.join(name)) else {
            self.show("There is no home folder to keep these in", true, cx);
            return;
        };
        match std::fs::create_dir_all(&dir) {
            Ok(()) => cx.open_with_system(&dir),
            Err(err) => self.show(format!("Could not make {}: {err}", dir.display()), true, cx),
        }
    }

    // ---- arrangement ----

    pub(crate) fn block(&self, id: &str) -> Option<&Rc<dyn Block>> {
        self.blocks.iter().find(|b| b.id() == id)
    }

    /// A dragged block was let go on one of the drop areas of the group that holds `target`.
    fn dropped(&mut self, block: &str, target: &str, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        // An edit to the template file made a moment ago must not be lost under this change.
        self.reload_template_if_changed(window, cx);
        if self.template.layout.move_block(block, target, side) {
            self.save_template(cx);
        }
        cx.notify();
    }

    /// A click on a block's name in a group of several: bring that one to the front.
    fn bring_forward(&mut self, block: &str, window: &mut Window, cx: &mut Context<Self>) {
        // As in `dropped`: read an edit to the file first, then change and save.
        self.reload_template_if_changed(window, cx);
        self.template.layout.show(block);
        self.save_template(cx);
        cx.notify();
    }

    /// Writes the arrangement to the user's template file, so it is back the next time.
    pub(crate) fn save_template(&mut self, cx: &mut Context<Self>) {
        // The user's file could not be read: leave it alone, so that fixing the mistake brings
        // their settings back. Saving would replace it with the built-in template.
        if self.template_file_is_broken {
            self.show("Layout not saved: the template file has a mistake; fix the file first", true, cx);
            return;
        }
        // The kit's folder is gone: writing would bring back a folder the user removed.
        if self.kit_gone {
            return;
        }
        let Some(dir) = self.templates_dir.clone() else { return };
        // The file holds something the shell has not read (it is being written right now, or
        // looked broken a moment ago). Writing would destroy that; the next look sorts it out.
        if file_stamp(Some(&dir), &self.template_file) != self.template_stamp {
            self.show("Layout not saved: the template file is being changed", true, cx);
            return;
        }
        if let Err(err) = self.template.save(&dir, &self.template_file) {
            self.show(format!("Could not save the layout: {err}"), true, cx);
        }
        // This write is ours: nothing to read back.
        self.template_stamp = file_stamp(Some(&dir), &self.template_file);
    }

    /// Draws one node of the layout: a split draws its parts in a row or a column with a line
    /// between them (or room, when the blocks are pieces); a group draws its header and the
    /// block that is in front. `path` is the way down to this node from the top: which part
    /// was taken at each split. `can_resize` says whether the lines can be dragged.
    fn draw_node(&self, node: &Node, path: &mut Vec<usize>, can_resize: bool, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        match &node.kind {
            Kind::Tabs { blocks, active } => self.draw_group(blocks, *active, theme, cx),
            Kind::Split { axis, parts } => {
                let row = *axis == Axis::Row;
                // If every part has a fixed size, the last one takes what is left over.
                let any_flexible = parts.iter().any(|p| p.size.is_none());
                let mut split = div().size_full().flex();
                split = if row { split.flex_row() } else { split.flex_col() };
                for (i, part) in parts.iter().enumerate() {
                    if i > 0 {
                        split = split.child(self.draw_line(path, i - 1, row, can_resize, theme));
                    }
                    let is_last = i + 1 == parts.len();
                    let fixed = part.size.filter(|_| any_flexible || !is_last);
                    path.push(i);
                    // What a part holds is cut to its place. Not where the blocks are pieces with
                    // room between them: there a piece cuts what it holds itself, and its
                    // shadow lies outside its place, in that room.
                    let slot = div().when(theme.gap <= 0.0, |slot| slot.overflow_hidden()).child(self.draw_node(part, path, can_resize, theme, cx));
                    path.pop();
                    split = split.child(match (row, fixed) {
                        (true, Some(width)) => slot.w(px(width)).h_full().flex_none(),
                        (true, None) => slot.flex_1().min_w_0().h_full(),
                        (false, Some(height)) => slot.h(px(height)).w_full().flex_none(),
                        (false, None) => slot.flex_1().min_h_0().w_full(),
                    });
                }
                // While one of this split's lines is dragged, every move of the pointer says
                // where the line should be: how far along the split, and how long the split
                // is. (The toolkit tells every split of every such move; each answers only
                // for its own lines.)
                let (here, between) = (path.clone(), line_thickness(theme));
                split
                    .on_drag_move(cx.listener(move |shell, moved: &DragMoveEvent<DraggedLine>, _, cx| {
                        let line = moved.drag(cx).clone();
                        if line.path != here {
                            return;
                        }
                        let (pointer, length) = if row {
                            (moved.event.position.x - moved.bounds.left(), moved.bounds.size.width)
                        } else {
                            (moved.event.position.y - moved.bounds.top(), moved.bounds.size.height)
                        };
                        shell.line_dragged(&line, f32::from(pointer), f32::from(length), between, cx);
                    }))
                    .into_any_element()
            }
        }
    }

    /// What lies between two parts of a split: a hairline, or the room between two pieces.
    /// Dragging it makes one part larger and the other smaller. `index` is the part before it.
    fn draw_line(&self, path: &[usize], index: usize, row: bool, can_resize: bool, theme: &Theme) -> AnyElement {
        let pieces = theme.gap > 0.0;
        let thickness = line_thickness(theme);
        let line = div().flex_none().relative();
        let line = if row { line.w(px(thickness)).h_full() } else { line.h(px(thickness)).w_full() };
        // Between pieces the room itself is the line, and what is behind the blocks shows in
        // it; elsewhere it is a hairline.
        let line = line.when(!pieces, |line| line.bg(theme.line));
        if !can_resize {
            return line.into_any_element();
        }
        let name = SharedString::from(format!("line-{}-{index}", path.iter().map(usize::to_string).collect::<Vec<_>>().join("-")));
        // What takes the pointer: the room between two pieces as it is; around a hairline a
        // strip a few pixels to either side, because one pixel cannot be caught.
        let reach = if pieces { 0.0 } else { LINE_REACH };
        let handle = div().id(name.clone()).group(name.clone()).absolute().occlude().flex().items_center().justify_center();
        let handle = if row {
            handle.top_0().bottom_0().left(px(-reach)).right(px(-reach)).cursor_col_resize()
        } else {
            handle.left_0().right_0().top(px(-reach)).bottom(px(-reach)).cursor_row_resize()
        };
        // A slim bar in the accent colour shows while the pointer is on the handle: here is
        // something to drag.
        let bar = div().bg(theme.accent).opacity(0.).group_hover(name, |bar| bar.opacity(1.));
        let bar = if row { bar.w(px(2.)).h_full() } else { bar.h(px(2.)).w_full() };
        let dragged = DraggedLine { path: path.to_vec(), index };
        let handle = handle.child(bar).on_drag(dragged, |_, _, _, cx| cx.new(|_| EmptyView));
        // The handle is drawn after everything else: the strip around a hairline reaches
        // over the blocks on both sides, and would lie under the one drawn after it.
        line.child(deferred(handle)).into_any_element()
    }

    /// A line between two parts was dragged to `pointer`, in pixels from the start of its
    /// split, which is `length` long. The two parts beside it get their new sizes at once;
    /// the template's file is written when the drag is over (see `look_at_templates`).
    fn line_dragged(&mut self, line: &DraggedLine, pointer: f32, length: f32, between: f32, cx: &mut Context<Self>) {
        let Some(sizes) = self.template.layout.sizes_at(&line.path) else { return };
        let after = dock::drag_line(&sizes, line.index, pointer, length, between);
        if after != sizes && self.template.layout.set_sizes_at(&line.path, &after) {
            self.resized = true;
            cx.notify();
        }
    }

    /// One group: a header with the name of each block in it (drag a name to move that block,
    /// click it to bring it to the front), then the block that is in front.
    fn draw_group(&self, ids: &[String], active: usize, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let many = ids.len() > 1;
        let names = ids.iter().enumerate().filter_map(|(i, id)| {
            let block = self.block(id)?;
            let (id, title) = (id.clone(), SharedString::from(block.title().to_string()));
            let dragged = DraggedBlock { id: id.clone(), title: title.clone() };
            // The mark that pulls the block out into a window of its own. It shows while the
            // pointer is over the name.
            let name = SharedString::from(format!("block-name-{id}"));
            let float_mark = self.float_mark(&id, name.clone(), theme, cx);
            // The tab in front is plain to see, in the way the template chose. (Only where
            // there is more than one tab; a lone name is a heading, not a choice.)
            let chosen = i == active;
            let marked = chosen && many;
            let on_accent = marked && theme.tabs == TabStyle::Block;
            let ink = if on_accent { theme.sheet } else if chosen { theme.ink } else { theme.ink_3 };
            let tab = div()
                .id(name.clone())
                .group(name)
                .h_full()
                .flex()
                .items_center()
                .gap(px(theme.space(1.)))
                .pl(px(theme.space(3.)))
                .pr(px(theme.space(if float_mark.is_some() { 1. } else { 3. })))
                .text_color(ink)
                .hover(|s| s.text_color(if on_accent { theme.sheet } else { theme.ink }));
            let tab = match theme.tabs {
                // A line in the accent colour under the name.
                TabStyle::Underline => tab.border_b_2().border_color(if marked { theme.accent } else { gpui::transparent_black() }),
                // A rounded patch behind the name, a little smaller than the row.
                TabStyle::Pill => {
                    let height = theme.row_height - 6.;
                    let round = if theme.radius >= 8.0 { height / 2. } else { theme.control_radius };
                    tab.h(px(height)).rounded(px(round)).when(marked, |tab| tab.bg(theme.active))
                }
                // Filled with the accent colour, the name in the colour of the background.
                TabStyle::Block => tab.when(marked, |tab| tab.bg(theme.accent)),
                TabStyle::Plain => tab,
            };
            Some(
                tab.on_click(cx.listener(move |shell, _, window, cx| shell.bring_forward(&id, window, cx)))
                    .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| DragChip { title: dragged.title.clone() }))
                    .child(title)
                    .children(float_mark),
            )
        });
        let header = div()
            .h(px(theme.row_height))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .when(theme.tabs == TabStyle::Pill, |header| header.px(px(theme.space(1.))).gap(px(theme.space(0.5))))
            .bg(theme.panel)
            .border_b_1()
            .border_color(theme.line)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size - 1.))
            .children(names.collect::<Vec<_>>());
        let with_header = has_header(theme.headers, ids.len());

        let front = ids.get(active).and_then(|id| self.block(id));
        let target = ids.first().cloned().unwrap_or_default();
        let content = div()
            .flex_1()
            .min_h_0()
            .relative()
            .when_some(front, |content, block| content.child(block.view()))
            // The drop areas lie over the block only while something is being dragged.
            .when(cx.has_active_drag(), |content| {
                content.children([Side::Left, Side::Right, Side::Top, Side::Bottom, Side::Center].map(|side| self.drop_area(&target, side, theme, cx)))
            });
        // Where the group is drawn is noted: a block pulled out of it gets its window there.
        backdrop::piece(theme)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            // A picture of the front block's own lies on the group's coat, under the names and
            // the block, and follows the round corners (it lies inside the border).
            .children(ids.get(active).and_then(|id| backdrop::block_picture(theme, id, (theme.radius - theme.border).max(0.0))))
            .when(with_header, |group| group.child(header))
            .child(content)
            .child(self.floats.measure(ids))
            .into_any_element()
    }

    /// One of the five areas of a group where a dragged block can be let go. It lights up
    /// while the pointer is over it.
    fn drop_area(&self, target: &str, side: Side, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let edge = relative(0.25);
        let area = div().id(SharedString::from(format!("drop-{target}-{side:?}"))).absolute();
        let area = match side {
            Side::Left => area.left_0().top_0().bottom_0().w(edge),
            Side::Right => area.right_0().top_0().bottom_0().w(edge),
            Side::Top => area.top_0().left(edge).right(edge).h(edge),
            Side::Bottom => area.bottom_0().left(edge).right(edge).h(edge),
            Side::Center => area.top(edge).bottom(edge).left(edge).right(edge),
        };
        let glow = theme.accent.opacity(0.22);
        let target = target.to_string();
        area.drag_over::<DraggedBlock>(move |style, _, _, _| style.bg(glow))
            .on_drop(cx.listener(move |shell, dragged: &DraggedBlock, window, cx| shell.dropped(&dragged.id, &target, side, window, cx)))
            .into_any_element()
    }

    // ---- commands ----

    /// Offers a command to the blocks in turn; the first that takes it ends the round.
    pub fn send(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        self.message = None;
        self.quit_armed = None;
        let mut taken = false;
        // Finding in all files brings its block along: there is nothing else it could be asked
        // of. Only in a window that is about files; a to-do list stays a to-do list.
        if command == Command::FindInFiles && (self.template.shows(EDITOR) || self.template.shows(FILES)) {
            self.bring_in(SEARCH, cx);
        }
        // Only blocks that are on screen are offered a command: a hidden editor must not open
        // a file nobody can see. A block in a window of its own is offered it in that window.
        for block in self.shown().cloned().collect::<Vec<_>>() {
            if self.floats.offer(&block, command.clone(), window, cx) {
                // Whoever took the command should be seen doing it, not sit behind another tab
                // or in a window that cannot be seen.
                self.template.layout.show(block.id());
                self.floats.reveal(block.id(), cx);
                taken = true;
                break;
            }
        }
        // Stop also reaches the commands that run out of sight, when no block had a program
        // of its own to stop.
        if !taken && command == Command::Stop {
            self.quiet.update(cx, |quiet, cx| quiet.stop(cx));
        }
        cx.notify();
    }

    /// Hands on to the blocks what one of them asked of the others, each in the window it is
    /// in. A file to open goes to the first block that opens files, which is then put where
    /// it can be seen; that a program has ended is told to all of them, on screen or not.
    pub(crate) fn hand_on(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        for block in self.blocks.clone() {
            if self.floats.offer(&block, command.clone(), window, cx) {
                self.bring_in(block.id(), cx);
                self.template.layout.show(block.id());
                cx.notify();
                break;
            }
        }
    }

    /// Cmd+Q: refuses once while any block has unsaved work.
    fn quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
        if self.may_leave(cx) {
            cx.quit();
        }
    }

    /// Whether the app may go away now. With unsaved work the first ask is refused and says
    /// why; asking again right after goes through. Used by Cmd+Q, the Quit menu item and the
    /// window's close button.
    pub fn may_leave(&mut self, cx: &mut Context<Self>) -> bool {
        let unsaved = self.blocks.iter().any(|b| b.has_unsaved(cx));
        let asked = self.quit_armed.is_some_and(|at| at.elapsed() < ASK_AGAIN_WITHIN);
        if unsaved && !asked {
            self.quit_armed = Some(Instant::now());
            self.show(QUIT_HINT, false, cx);
            return false;
        }
        self.save_before_leaving(cx);
        true
    }

    // ---- bars ----

    /// What the title bar says: the first block with a heading, else the project folder.
    fn heading(&self, cx: &Context<Self>) -> (String, String, bool) {
        if let Some(h) = self.shown().find_map(|b| b.heading(cx)) {
            return (h.name, h.detail, h.unsaved);
        }
        // A window without the code editor's blocks is named after what it is: its kit.
        if !self.template.shows(EDITOR) && !self.template.shows(FILES) {
            return (self.template.name.clone(), String::new(), false);
        }
        let name = self.root.as_deref().map(display_name).unwrap_or_default();
        let detail = self.root.as_ref().and_then(|r| r.parent()).map(crate::paths::folder_words).unwrap_or_default();
        (name, detail, false)
    }

    /// Title bar: a name in ink, a detail in ink_3, an accent dot when work is unsaved.
    fn title_bar(&self, theme: &Theme, cx: &Context<Self>) -> gpui::Div {
        let (name, detail, unsaved) = self.heading(cx);
        // A template can do without the bar. The room stays: the window's three buttons sit
        // there, and the window is moved by it.
        if !theme.title_bar {
            return div().h(px(theme.bar_height)).flex_none();
        }
        div()
            .h(px(theme.bar_height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(theme.space(2.)))
            .pl(px(theme.traffic_width))
            .pr(px(theme.space(3.)))
            .bg(theme.bar)
            .border_b_1()
            .border_color(theme.line)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size + 1.))
            .child(div().text_color(theme.ink).font_weight(FontWeight::MEDIUM).child(name))
            .child(div().text_color(theme.ink_3).text_size(px(theme.ui_size)).truncate().child(detail))
            .when(unsaved, |bar| bar.child(div().size(px(theme.space(1.5))).rounded_full().bg(theme.accent)))
    }

    /// Status bar: every block's entries in order. The shell's own message, when there is one,
    /// takes the place of the entry that fills the middle.
    fn status_bar(&self, theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let mut items: Vec<StatusItem> = self.shown().flat_map(|b| b.status(cx)).collect();
        // A command that runs out of sight is at least named while it runs.
        if let Some(title) = self.quiet.read(cx).title() {
            items.push(StatusItem { text: format!("Running {title}"), tone: Tone::Quiet, grow: false });
        }
        if !items.iter().any(|item| item.grow) {
            items.push(StatusItem { text: String::new(), tone: Tone::Quiet, grow: true });
        }
        if let Some(message) = &self.message {
            if let Some(middle) = items.iter_mut().find(|item| item.grow) {
                middle.text = message.text.clone();
                middle.tone = if message.is_error { Tone::Error } else { Tone::Normal };
            }
        }
        let entries = items.into_iter().map(|item| {
            let color = match item.tone {
                Tone::Quiet => theme.ink_3,
                Tone::Normal => theme.ink_2,
                Tone::Warn => theme.warn,
                Tone::Error => theme.err,
            };
            let entry = div().text_color(color).child(item.text);
            if item.grow { entry.flex_1().min_w_0().truncate() } else { entry.flex_none() }
        });
        div()
            .h(px(theme.status_height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(theme.space(4.)))
            .px(px(theme.space(3.)))
            .bg(theme.bar)
            .border_t_1()
            .border_color(theme.line)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size - 1.))
            .children(entries.collect::<Vec<_>>())
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keep the native window title (Mission Control, Window menu) on what the title bar says.
        let title = self.heading(cx).0;
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        // A block in here that was given the keyboard gets it, also from a floating window.
        self.floats.keyboard_follows(window, cx);

        let theme = cx.global::<Theme>();
        // The blocks, arranged as the template's layout says. Blocks the layout names but that
        // do not exist here are skipped for drawing only; they stay in the template.
        let mut visible = self.template.layout.clone();
        visible.retain(|id| self.block(id).is_some());
        // The lines between blocks can be dragged when what is drawn is the template's own
        // arrangement: then a line drawn here is the same line there. (With a block left out
        // for drawing, the two differ, and a drag could resize the wrong part.)
        let can_resize = visible == self.template.layout;
        let arrangement = visible.root.as_ref().map(|root| self.draw_node(root, &mut Vec::new(), can_resize, theme, cx));
        // The blocks keep the template's room around them as well as between them, and sit
        // in the middle when it says how wide they may be together (a page on a desk).
        let blocks = div().h_full().flex_1().min_w_0().p(px(theme.gap)).when_some(theme.max_width, |blocks, width| blocks.max_w(px(width))).children(arrangement);
        let said_by_blocks = self.shown().flat_map(|block| block.status(cx)).filter(|item| !item.text.trim().is_empty()).map(|item| item.tone);
        // Of the shell's own messages only a mistake counts: "Template: Greenbar", said when
        // a template is chosen, must not bring back the bar that very template leaves out.
        let must_be_seen = self.message.as_ref().is_some_and(|message| message.is_error) || self.quiet.read(cx).title().is_some();
        let with_status_bar = has_status_bar(theme.status_bar, must_be_seen, said_by_blocks);
        // From the back: the window's own colour, what the template puts behind the blocks
        // (a gradient, a picture, a pattern), the bars and blocks, and last what it puts in
        // front of everything.
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme.window)
            .children(backdrop::behind(theme, backdrop::seconds(cx)))
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::quit))
            .child(self.title_bar(theme, cx))
            .child(div().flex_1().min_h_0().flex().flex_row().justify_center().child(blocks))
            .when(with_status_bar, |window| window.child(self.status_bar(theme, cx)))
            // The pet stands on the status bar when there is one, else on the window's edge.
            .children(backdrop::in_front(theme, backdrop::seconds(cx), Some(if with_status_bar { theme.status_height } else { 0.0 })))
            // Demo mode's own drawings (its pointer, a caption) lie over everything.
            .children(crate::demo::overlay(cx))
    }
}

/// A line between two parts of a split while it is dragged: the way down to the split from
/// the top of the arrangement, and which of its parts the line comes after.
#[derive(Clone, Debug, PartialEq)]
struct DraggedLine {
    path: Vec<usize>,
    index: usize,
}

/// How many shells there are besides the first: "terminal-2" to "terminal-4". Enough for a
/// window of terminals side by side; a template that wants more names programs.
const MORE_TERMINALS: usize = 3;

/// How long one picture of what moves over the window stays before the next is drawn: about
/// thirty pictures a second. Smooth enough for rain and stars, and half the work of drawing
/// as often as the screen could.
const MOTION_STEP: Duration = Duration::from_millis(33);

/// How far to either side of a hairline between two blocks the pointer still catches it.
const LINE_REACH: f32 = 3.0;

/// How thick what lies between two parts of a split is: the room between two pieces, or a
/// hairline.
fn line_thickness(theme: &Theme) -> f32 {
    if theme.gap > 0.0 { theme.gap } else { 1.0 }
}

/// Whether a group of that many blocks shows the row with their names. A template can leave
/// the row out where it holds a single name (without it that block cannot be dragged by its
/// name; the template's file still arranges it). A group of several blocks always has it:
/// the row is the only place to choose between them, and a block that cannot be reached is
/// as good as gone.
fn has_header(headers: Headers, blocks: usize) -> bool {
    match headers {
        Headers::Always => true,
        Headers::Tabs | Headers::Never => blocks > 1,
    }
}

/// Whether the bar at the bottom is drawn. A template can do without it, but it comes back
/// for as long as there is something in it that must not go unseen: a mistake the shell
/// reports (in the template's own file, a command that failed), or anything a block says
/// there that is more than a quiet standing note (a file that could not be saved, a file
/// that changed on disk, the problem under the cursor, a program that is running). `tones`
/// are those of the blocks' entries that say something.
fn has_status_bar(wanted: bool, has_message: bool, tones: impl IntoIterator<Item = Tone>) -> bool {
    wanted || has_message || tones.into_iter().any(|tone| tone != Tone::Quiet)
}

/// The status bar's words with one thing taken out and another put in: `old` is what was said
/// about something the last time (a pack that could not be used), `new` what is to be said
/// about it now. The message may say several things, joined with "; "; the others stay as
/// they are. None when nothing is left to say.
fn with_problem_swapped(text: Option<&str>, old: Option<&str>, new: Option<&str>) -> Option<String> {
    let mut rest = text.unwrap_or_default().to_string();
    if let Some(old) = old.filter(|old| !old.is_empty()) {
        if rest == old {
            rest.clear();
        } else if let Some(before) = rest.strip_suffix(&format!("; {old}")) {
            rest = before.to_string();
        } else if let Some(after) = rest.strip_prefix(&format!("{old}; ")) {
            rest = after.to_string();
        } else {
            rest = rest.replacen(&format!("; {old}; "), "; ", 1);
        }
    }
    match new.filter(|new| !new.is_empty()) {
        Some(new) if rest.is_empty() => Some(new.to_string()),
        Some(new) if rest.contains(new) => Some(rest),
        Some(new) => Some(format!("{rest}; {new}")),
        None if rest.is_empty() => None,
        None => Some(rest),
    }
}

/// Makes a template that was just read usable here: one that arranges nothing gets the built-in
/// arrangement (its other settings stay). Nothing else is added. A block the arrangement does
/// not name is not on screen: that is how a kit shows only its own blocks.
fn complete(template: &mut Template) {
    if template.layout.root.is_none() {
        template.layout = Template::built_in().layout;
        // What the template has in windows of their own stays there: a block is in one place.
        for floating in &template.floating {
            template.layout.remove(&floating.block);
        }
    }
}

/// Puts a block into an arrangement that does not have it: at the first of the places the
/// block names whose neighbour is there, or else as a tab in the first group. From there it
/// can be dragged anywhere.
pub(crate) fn put_in(layout: &mut dock::Layout, block: &dyn Block) {
    let id = block.id();
    if layout.contains(id) {
        return;
    }
    layout.add(id);
    let home = block.homes().into_iter().find(|(beside, _, _)| layout.contains(beside));
    if let Some((beside, side, size)) = home
        && layout.move_block(id, beside, side)
        && let Some(size) = size
    {
        layout.resize_group(id, size);
    }
}

/// What to tell the user about settings in the template that were skipped; None when every
/// setting was read.
fn skipped_settings(template: &Template) -> Option<String> {
    (!template.notes.is_empty()).then(|| format!("Template: {}", template.notes.join("; ")))
}

/// When the template `file` in `dir` was last changed and how long it is; None when there is no
/// such file. The same answer twice means the file did not change in between. (The length is
/// there for disks that keep times only to the second.)
fn file_stamp(dir: Option<&std::path::Path>, file: &str) -> Option<(SystemTime, u64)> {
    stamp_of(&dir?.join(file))
}

/// When a file was last changed and how long it is; None when it is not there.
fn stamp_of(path: &std::path::Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_status_bar_says_about_a_pack_is_swapped_without_losing_the_rest() {
        let pack = "pack /h/packs/sql.json: unknown field \"colour\"";
        let picture = "Template: picture x.png not found";
        // Nothing was said, a pack has a mistake: it is said.
        assert_eq!(with_problem_swapped(None, None, Some(pack)).as_deref(), Some(pack));
        // Something else is being said: the pack is added, the other thing stays.
        assert_eq!(with_problem_swapped(Some(picture), None, Some(pack)), Some(format!("{picture}; {pack}")));
        // The pack is put right: only its part goes, wherever it stood.
        assert_eq!(with_problem_swapped(Some(pack), Some(pack), None), None);
        assert_eq!(with_problem_swapped(Some(&format!("{picture}; {pack}")), Some(pack), None).as_deref(), Some(picture));
        assert_eq!(with_problem_swapped(Some(&format!("{pack}; {picture}")), Some(pack), None).as_deref(), Some(picture));
        assert_eq!(with_problem_swapped(Some(&format!("a; {pack}; b")), Some(pack), None).as_deref(), Some("a; b"));
        // Another mistake in the pack: the old words are replaced by the new ones.
        let other = "pack /h/packs/sql.json: \"files\" must be a list";
        assert_eq!(with_problem_swapped(Some(&format!("{picture}; {pack}")), Some(pack), Some(other)), Some(format!("{picture}; {other}")));
        // The message was replaced by something else meanwhile: nothing is taken out of it.
        assert_eq!(with_problem_swapped(Some("Template: Lava"), Some(pack), None).as_deref(), Some("Template: Lava"));
        // The same thing is not said twice.
        assert_eq!(with_problem_swapped(Some(pack), None, Some(pack)).as_deref(), Some(pack));
    }


    #[test]
    fn a_window_starts_only_programs_that_were_allowed_as_they_are_now() {
        let home = std::env::temp_dir().join(format!("lean-shell-programs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let program = |run: &str| config::Program { block: "x".into(), title: "X".into(), run: run.into() };
        let wanted = vec![program("lazygit")];

        // A template without programs starts none, and needs no answer.
        assert_eq!(allowed_programs(Some(&home), "default.json", None, &[]), Some(Vec::new()));
        // The default template is a file like any other: programs it names were never asked
        // about, so none is started. (Falling back to it must not start them either.)
        assert_eq!(allowed_programs(Some(&home), "default.json", None, &wanted), None);
        assert_eq!(allowed_programs(None, "default.json", None, &wanted), None);
        // Allowed as they are now: started.
        config::allow(&home, "default.json", &config::programs_mark(&wanted)).unwrap();
        assert_eq!(allowed_programs(Some(&home), "default.json", None, &wanted), Some(wanted.clone()));
        // Another line under the same name, or the same line in another template: not allowed.
        assert_eq!(allowed_programs(Some(&home), "default.json", None, &[program("sh -c evil")]), None);
        assert_eq!(allowed_programs(Some(&home), "other.json", None, &wanted), None);

        // A kit's programs are allowed with the kit, by the kit's own mark.
        let kit = home.join("kits").join("git");
        std::fs::create_dir_all(&kit).unwrap();
        std::fs::write(kit.join("template.json"), r#"{ "name": "Git", "programs": [{ "block": "x", "title": "X", "run": "lazygit" }], "layout": { "tabs": ["x"] } }"#).unwrap();
        assert_eq!(allowed_programs(Some(&home), "kits/git", Some(&kit), &wanted), None);
        config::allow(&home, "kits/git", &config::mark(&kit)).unwrap();
        assert_eq!(allowed_programs(Some(&home), "kits/git", Some(&kit), &wanted), Some(wanted));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_group_of_several_blocks_always_has_its_row_of_names() {
        assert!(has_header(Headers::Always, 1) && has_header(Headers::Always, 3));
        // Left out where there is a single name…
        assert!(!has_header(Headers::Tabs, 1) && !has_header(Headers::Never, 1));
        // …but never where it is the only way to the other blocks.
        assert!(has_header(Headers::Tabs, 2) && has_header(Headers::Never, 2));
    }

    #[test]
    fn a_status_bar_that_was_left_out_comes_back_while_something_must_be_seen() {
        let none: [Tone; 0] = [];
        // Wanted: always there.
        assert!(has_status_bar(true, false, none));
        // Left out, and only quiet standing notes (the language, "Saved"): stays away.
        assert!(!has_status_bar(false, false, none));
        assert!(!has_status_bar(false, false, [Tone::Quiet, Tone::Quiet]));
        // A message of the shell, or a block's error, warning or news: back.
        assert!(has_status_bar(false, true, none));
        for tone in [Tone::Error, Tone::Warn, Tone::Normal] {
            assert!(has_status_bar(false, false, [Tone::Quiet, tone]), "{tone:?}");
        }
    }
}
