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
actions!(lean, [Save, Quit, CloseTab, NextTab, PrevTab, NewFile, OpenFile, Run, Stop]);

/// What the window starts with: a project folder and maybe one file in a tab.
struct Start {
    root: Option<PathBuf>,
    /// Text and path of the first tab; `None` means no tab.
    tab: Option<(String, Option<PathBuf>)>,
}

/// `editor <folder>` opens the folder with no tab; `editor <file>` opens the file and uses its
/// folder as the root; no argument opens the current folder with one untitled tab.
fn start() -> Start {
    let cwd = std::env::current_dir().ok();
    let cwd = cwd.map(|d| paths::canonical(&d));
    let Some(arg) = std::env::args().nth(1).map(PathBuf::from) else {
        return Start { root: cwd, tab: Some((String::new(), None)) };
    };
    // Canonical once here, so the tree, the tabs and the language server agree on every path.
    let path = paths::canonical(&std::path::absolute(&arg).unwrap_or(arg));
    if path.is_dir() {
        return Start { root: Some(path), tab: None };
    }
    // A path that does not exist yet is a new file. A file that exists but cannot be read (not
    // text, no permission) must not open as an empty buffer: saving would wipe the real file.
    let text = if path.exists() {
        match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                eprintln!("editor: cannot open {}: {e}", path.display());
                std::process::exit(1);
            }
        }
    } else {
        String::new()
    };
    Start { root: path.parent().map(PathBuf::from).or(cwd), tab: Some((text, Some(path))) }
}

fn main() {
    let start = start();
    // Started from the Dock, this app is not told where the user's shell finds programs. The
    // shell is asked, on a thread of its own because it takes a moment; until it has answered,
    // programs are looked for where this app was told to look.
    std::thread::spawn(commands::adopt_shell_path);

    application().run(move |cx: &mut App| {
        cx.set_global(theme::Theme::for_appearance(cx.window_appearance()));

        // Until the window has loaded the languages of its kit, there are only the built-in ones.
        cx.set_global(packs::PackStore(config::Packs::load(None).0));
        // The board on which blocks leave notes for each other.
        hub::init(cx);
        // The clock for everything that moves starts now.
        cx.set_global(backdrop::Clock(std::time::Instant::now()));
        cx.set_global(films::Films::default());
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
        menus::set(&[], config::DEFAULT_FILE, &[], cx);

        // A film wants a window of a size it chose (see `demo.rs`); otherwise the usual one.
        let (width, height) = demo::window_size_from_env().unwrap_or((1100., 720.));
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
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
        let Start { root, tab } = start;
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
