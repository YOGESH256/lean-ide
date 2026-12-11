// Our own editor: a native window, no browser. Usage: editor [file]

mod editor;
mod shell;
mod theme;

use gpui::{
    App, Bounds, Focusable, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions, actions,
    point, prelude::*, px, size,
};
use gpui_platform::application;
use std::path::PathBuf;

// App-level commands: Save is handled by the Shell, Quit by the app.
actions!(lean, [Save, Quit]);

fn main() {
    // No argument opens an empty untitled buffer.
    let path = std::env::args().nth(1).map(PathBuf::from);
    // A path that does not exist yet is a new file. A file that exists but cannot be read (not
    // text, no permission) must not open as an empty buffer: saving would wipe the real file.
    let text = match &path {
        Some(p) if p.exists() => match std::fs::read_to_string(p) {
            Ok(text) => text,
            Err(e) => {
                eprintln!("editor: cannot open {}: {e}", p.display());
                std::process::exit(1);
            }
        },
        _ => String::new(),
    };

    application().run(move |cx: &mut App| {
        cx.set_global(theme::Theme::for_appearance(cx.window_appearance()));

        // Keys and menus.
        cx.bind_keys([KeyBinding::new("cmd-s", Save, None), KeyBinding::new("cmd-q", Quit, None)]);
        cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
        cx.set_menus([
            Menu::new("Editor").items([MenuItem::action("Quit", Quit)]),
            Menu::new("File").items([MenuItem::action("Save", Save)]),
        ]);

        let title = path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into());
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(480.), px(320.))),
            // Hide the native title bar; our own bar draws under the traffic lights.
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(14.), px(11.))),
            }),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            let editor = cx.new(|cx| editor::EditorView::new(&text, path, window, cx));
            window.focus(&editor.focus_handle(cx), cx);
            cx.new(|cx| shell::Shell::new(editor, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
