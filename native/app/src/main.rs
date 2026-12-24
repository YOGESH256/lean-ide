// Our own editor: a native window, no browser. Usage: editor [folder | file]

mod blocks;
mod editor;
mod editor_area;
mod hub;
mod language;
mod packs;
mod paths;
mod shell;
mod sidebar;
mod tabs;
mod theme;

use gpui::{
    App, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions, actions, point,
    prelude::*, px, size,
};
use gpui_platform::application;
use std::path::PathBuf;

// App-level commands. The shell offers them to the blocks (Quit it answers itself, and so does
// the app when no window is open).
actions!(lean, [Save, Quit, CloseTab, NextTab, PrevTab, NewFile, OpenFile]);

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

    application().run(move |cx: &mut App| {
        cx.set_global(theme::Theme::for_appearance(cx.window_appearance()));

        // Languages come from pack files: the built-in ones, then the user's in ~/.lean/packs.
        let user_packs = config::user_dir().map(|dir| dir.join("packs"));
        let (packs, pack_problems) = config::Packs::load(user_packs.as_deref());
        for problem in &pack_problems {
            eprintln!("editor: {problem}");
        }
        cx.set_global(packs::PackStore(packs));
        // The board on which blocks leave notes for each other.
        hub::init(cx);

        // Keys and menus.
        cx.bind_keys([
            KeyBinding::new("cmd-s", Save, None),
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-w", CloseTab, None),
            KeyBinding::new("cmd-n", NewFile, None),
            KeyBinding::new("cmd-o", OpenFile, None),
            KeyBinding::new("cmd-}", NextTab, None),
            KeyBinding::new("cmd-shift-]", NextTab, None),
            KeyBinding::new("ctrl-tab", NextTab, None),
            KeyBinding::new("cmd-{", PrevTab, None),
            KeyBinding::new("cmd-shift-[", PrevTab, None),
            KeyBinding::new("ctrl-shift-tab", PrevTab, None),
        ]);
        // Quit that does not reach the window through focus (the app menu, the Dock) still asks
        // the window first, so unsaved work is not dropped without a word.
        cx.on_action(|_: &Quit, cx: &mut App| {
            let shell = cx.windows().into_iter().find_map(|w| w.downcast::<shell::Shell>());
            let leave = match shell {
                Some(window) => window.update(cx, |shell, _window, cx| shell.may_leave(cx)).unwrap_or(true),
                None => true,
            };
            if leave {
                cx.quit();
            }
        });
        cx.set_menus([
            Menu::new("Editor").items([MenuItem::action("Quit", Quit)]),
            Menu::new("File").items([
                MenuItem::action("New", NewFile),
                MenuItem::action("Open…", OpenFile),
                MenuItem::separator(),
                MenuItem::action("Save", Save),
                MenuItem::action("Close Tab", CloseTab),
            ]),
            Menu::new("Edit").items([
                MenuItem::action("Undo", editor::Undo),
                MenuItem::action("Redo", editor::Redo),
                MenuItem::separator(),
                MenuItem::action("Cut", editor::Cut),
                MenuItem::action("Copy", editor::Copy),
                MenuItem::action("Paste", editor::Paste),
                MenuItem::action("Select All", editor::SelectAll),
            ]),
        ]);

        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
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
            cx.new(|cx| {
                let mut shell = shell::Shell::new(root, tab, window, cx);
                // A pack file that could not be used is said in the window, not only in the log.
                if let Some(problem) = pack_problems.first() {
                    shell.show(problem.clone(), true, cx);
                }
                shell
            })
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
