// Our own editor: a native window, no browser. Usage: editor [folder | file]

mod backdrop;
mod blocks;
mod changes;
mod demo;
mod controls;
mod docs;
mod editor;
mod editor_area;
mod films;
mod find;
mod floating;
mod history;
mod hub;
mod keys;
mod language;
mod line_input;
mod look_block;
mod menus;
mod minimap;
mod moving;
mod notes;
mod open_files;
mod outline;
mod output;
mod packs;
mod pet;
mod paths;
mod plugin_block;
mod plugins;
mod preview;
mod problems;
mod quiet;
mod run;
mod search;
mod second_window;
mod shell;
mod sidebar;
mod tabs;
mod terminal;
mod theme;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, actions, point, prelude::*, px, size};
use gpui_platform::application;
use std::path::PathBuf;

// App-level commands. The shell offers them to the blocks (Quit it answers itself, and so does
// the app when no window is open).
actions!(lean, [Save, Quit, CloseTab, NextTab, PrevTab, NewFile, NewWindow, OpenFile, OpenFolder, Run, Stop, GoToDefinition, GoBack]);

/// Folders and files that macOS asks the app to open: one dropped on its icon, or handed over
/// by `open -a`. They arrive from the system at any moment, so they are queued here and the
/// window takes them when it next looks (twice a second).
pub struct OpenRequests {
    /// Addresses (`file://...`) as the system hands them over.
    pub from_system: std::sync::mpsc::Receiver<String>,
    /// Paths that wait for a window to take them: a file named when the app was started that
    /// cannot be a tab of text, and files that came together with a folder and belong into
    /// the window that is being built for it.
    pub held: std::cell::RefCell<Vec<PathBuf>>,
}

impl gpui::Global for OpenRequests {}

/// What the window starts with: a project folder and maybe one file in a tab.
struct Start {
    root: Option<PathBuf>,
    /// Text and path of the first tab; `None` means no tab.
    tab: Option<(String, Option<PathBuf>)>,
    /// A file to hand to the window once it is there, the way a file dropped on the app's
    /// icon is: one that cannot be shown as text in a tab. The window shows it where it can
    /// (a picture in the Preview block) or says in the status bar why it cannot.
    then_open: Option<PathBuf>,
}

/// `editor <folder>` opens the folder with no tab; `editor <file>` opens the file and uses its
/// folder as the root; no argument opens the current folder with one untitled tab.
fn start() -> Start {
    let cwd = std::env::current_dir().ok();
    let cwd = cwd.map(|d| paths::canonical(&d));
    start_with(std::env::args().nth(1), cwd, || config::remembered_project(config::user_dir().as_deref()))
}

/// `start`, with everything it looks up handed in: the first argument, the folder the
/// command was typed in, and a way to ask for the project of the last run.
fn start_with(arg: Option<String>, cwd: Option<PathBuf>, last: impl FnOnce() -> Option<PathBuf>) -> Start {
    // A second window (File, New Window) starts with nothing: not the folder it happens to
    // be started in, and not the project of last time, which the first window has open.
    if arg.as_deref() == Some(second_window::EMPTY_WINDOW) {
        return Start { root: None, tab: Some((String::new(), None)), then_open: None };
    }
    let Some(arg) = arg.map(PathBuf::from) else {
        return start_without_argument(cwd, last());
    };
    // Canonical once here, so the tree, the tabs and the language server agree on every path.
    let path = paths::canonical(&std::path::absolute(&arg).unwrap_or(arg));
    if path.is_dir() {
        return Start { root: Some(path), tab: None, then_open: None };
    }
    let folder = path.parent().map(PathBuf::from).or(cwd);
    // A path that does not exist yet is a new file. A file that exists but cannot be read as
    // text (a picture, no permission) must not open as an empty buffer: saving would wipe the
    // real file. Its folder is opened and the file is handed to the window, which shows it
    // where it can or says why not. (Ending the app here with a message would be a message
    // nobody sees when the app was started from the Dock or by the `lean` command.)
    let text = if path.exists() {
        match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(_) => return Start { root: folder, tab: None, then_open: Some(path) },
        }
    } else {
        String::new()
    };
    Start { root: folder, tab: Some((text, Some(path))), then_open: None }
}

/// Started without being told a folder or a file. From a terminal that means the folder the
/// command was typed in, with one untitled tab. Started from the Dock or the Finder there is
/// no such folder (the app then runs in `/`, the whole disk, which nobody means): the project
/// of the last run is opened again, or no folder at all when there was none.
fn start_without_argument(cwd: Option<PathBuf>, last: Option<PathBuf>) -> Start {
    let untitled = Some((String::new(), None));
    match cwd.filter(|cwd| cwd.parent().is_some()) {
        Some(cwd) => Start { root: Some(cwd), tab: untitled, then_open: None },
        None => match last {
            Some(project) => Start { root: Some(project), tab: None, then_open: None },
            None => Start { root: None, tab: untitled, then_open: None },
        },
    }
}

fn main() {
    let start = start();
    // The folder that is open is noted down, so that a start from the Dock finds it again.
    // (When the note cannot be written, the app only forgets the folder; nothing is lost.)
    if let (Some(dir), Some(root)) = (config::user_dir(), &start.root) {
        let _ = config::remember_project(&dir, root);
    }
    // Started from the Dock, this app is not told where the user's shell finds programs. The
    // shell is asked, on a thread of its own because it takes a moment; until it has answered,
    // programs are looked for where this app was told to look.
    std::thread::spawn(commands::adopt_shell_path);

    // What the system asks to be opened (a folder dropped on the icon) is queued for the window.
    let (asked, requests) = std::sync::mpsc::channel();
    let app = application();
    app.on_open_urls(move |urls| {
        for url in urls {
            let _ = asked.send(url);
        }
    });
    let Start { root, tab, then_open } = start;
    app.run(move |cx: &mut App| {
        cx.set_global(theme::Theme::for_appearance(cx.window_appearance()));

        // Until the window has loaded the languages of its kit, there are only the built-in ones.
        cx.set_global(packs::PackStore(config::Packs::load(None).0));
        // The board on which blocks leave notes for each other.
        hub::init(cx);
        // The clock for everything that moves starts now.
        cx.set_global(backdrop::Clock(std::time::Instant::now()));
        cx.set_global(films::Films::default());
        cx.set_global(OpenRequests { from_system: requests, held: std::cell::RefCell::new(then_open.into_iter().collect()) });
        cx.set_reduce_motion(films::wants_less_motion());

        // Keys and menus. The window binds the keys again when it knows its template.
        keys::bind(&[], cx);
        // Quit that does not reach the window through focus (the app menu, the Dock, a floating
        // window) still asks the main window first, so unsaved work is not dropped without a
        // word.
        //
        // The asking is put off until the command has finished travelling, like every other
        // command (see `menus.rs`). The command can come from the main window itself: nothing
        // in that window has the keyboard once the block that had it was moved into a window
        // of its own. A window cannot be asked while it is being worked on, and taking "cannot
        // be asked" for "may quit" would throw unsaved work away.
        cx.on_action(|_: &Quit, cx: &mut App| {
            cx.defer(|cx| {
                let shell = cx.windows().into_iter().find_map(|w| w.downcast::<shell::Shell>());
                let leave = match shell {
                    Some(window) => window
                        .update(cx, |shell, window, cx| {
                            let leave = shell.may_leave(cx);
                            // Why not is said in the main window's status bar. When the
                            // keyboard is in a floating window, the main window may be behind
                            // it: it comes to the front, or asking again would discard work
                            // without the user ever having seen the reason.
                            if !leave {
                                window.activate_window();
                            }
                            leave
                        })
                        .unwrap_or(true),
                    None => true,
                };
                if leave {
                    cx.quit();
                }
            });
        });
        menus::init(cx);
        // The window fills in the Template menu as soon as it knows which templates there are.
        menus::set(&[], config::DEFAULT_FILE, &[], &[], &[], cx);

        // A film wants a window of a size it chose (see `demo.rs`); otherwise the usual one.
        let (width, height) = demo::window_size_from_env().unwrap_or((1100., 720.));
        let mut bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        // A second window would open exactly on top of the first and look as if nothing had
        // happened. It is set off down and to the right, by a step that differs from one
        // new window to the next.
        if std::env::args().nth(1).as_deref() == Some(second_window::EMPTY_WINDOW) {
            let step = px(28. * (1 + std::process::id() % 4) as f32);
            bounds.origin.x += step;
            bounds.origin.y += step;
        }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(480.), px(320.))),
            // Hide the native title bar; our own bar draws under the traffic lights.
            titlebar: Some(TitlebarOptions {
                title: Some("Editor".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(14.), px(11.))),
            }),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| shell::Shell::new(root, tab, window, cx))
        })
        .detach_and_log_err(cx);
        // The app comes to the front when it starts, as an app does. Not when it was started
        // only to be looked at from outside (by a test, by a script that takes a picture of
        // the window): then it must not take the keyboard from whatever the person is typing
        // into. The system's own "open in the background" tells an app nothing, so the wish
        // is told in the environment.
        if std::env::var_os("LEAN_STAY_BEHIND").is_none() {
            cx.activate(true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_window_starts_with_nothing() {
        // Whatever folder it is started in and whatever was open last time: no project, one
        // untitled tab, nothing handed over. The project of last time is not even asked for.
        let start = start_with(Some("--new-window".to_string()), Some(PathBuf::from("/Users/meera/shop")), || panic!("the last project must not be looked up"));
        assert_eq!((start.root, start.tab, start.then_open), (None, Some((String::new(), None)), None));
        // Without an argument the start is as before.
        let start = start_with(None, Some(PathBuf::from("/Users/meera/shop")), || None);
        assert_eq!(start.root, Some(PathBuf::from("/Users/meera/shop")));
    }

    #[test]
    fn a_start_from_the_dock_opens_the_project_of_last_time() {
        let (shop, disk) = (PathBuf::from("/Users/meera/shop"), PathBuf::from("/"));
        // From a terminal: the folder the command was typed in, whatever was open last time.
        let start = start_without_argument(Some(shop.clone()), Some(PathBuf::from("/other")));
        assert_eq!((start.root, start.tab.is_some()), (Some(shop.clone()), true));
        // From the Dock (the app runs in `/`): the project of last time, without a tab.
        let start = start_without_argument(Some(disk.clone()), Some(shop.clone()));
        assert_eq!((start.root, start.tab.is_some()), (Some(shop), false));
        // From the Dock with nothing noted down: no folder, one untitled tab.
        let start = start_without_argument(Some(disk), None);
        assert_eq!((start.root, start.tab.is_some()), (None, true));
        let start = start_without_argument(None, None);
        assert_eq!((start.root, start.tab.is_some()), (None, true));
    }
}
