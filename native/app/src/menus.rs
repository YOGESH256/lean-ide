//! The menu bar.
//!
//! It is built again whenever the list of templates changes, because the Template menu has one
//! line per template file, with a check mark on the one in use.

use crate::blocks::Command;
use crate::shell::Shell;
use crate::keys::RunNamed;
use crate::{CloseTab, NewFile, NextTab, OpenFile, PrevTab, Quit, Run, Save, Stop, editor};
use config::Choice;
use gpui::{Action, App, Context, Menu, MenuItem, Window, actions};

/// "Use this template": sent by a line of the Template menu. `file` is the template's file name
/// inside the templates folder. (`no_json`: this command is never read from a settings file.)
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = lean, no_json)]
pub struct UseTemplate {
    pub file: String,
}

actions!(lean, [ShowTemplatesFolder]);

/// The commands of the menus and of the keys are for the window as a whole, not for the part
/// that has the keyboard. So the app answers them here and passes them to the window: they work
/// while the keyboard is in the editor, in the file tree, in the output, or nowhere. (A menu
/// line that only a focused part could answer is greyed out whenever that part is not in focus.)
///
/// The work is put off with `defer` until the command has finished travelling. When the window
/// is the active one, the command reaches these handlers while that window is already being
/// worked on, and a window cannot be worked on twice at once: without `defer` nothing would
/// happen, silently.
pub fn init(cx: &mut App) {
    fn pass(command: Command, cx: &mut App) {
        cx.defer(move |cx| with_shell(cx, move |shell, window, cx| shell.send(command, window, cx)));
    }
    cx.on_action(|_: &Save, cx: &mut App| pass(Command::Save, cx));
    cx.on_action(|_: &CloseTab, cx: &mut App| pass(Command::CloseTab, cx));
    cx.on_action(|_: &NextTab, cx: &mut App| pass(Command::NextTab, cx));
    cx.on_action(|_: &PrevTab, cx: &mut App| pass(Command::PrevTab, cx));
    cx.on_action(|_: &NewFile, cx: &mut App| pass(Command::NewFile, cx));
    cx.on_action(|_: &OpenFile, cx: &mut App| pass(Command::OpenFile, cx));
    cx.on_action(|_: &Stop, cx: &mut App| pass(Command::Stop, cx));
    cx.on_action(|_: &Run, cx: &mut App| pass(Command::Pack("run".to_string()), cx));
    // A key from the template that names a command of the pack.
    cx.on_action(|named: &RunNamed, cx: &mut App| pass(Command::Pack(named.name.clone()), cx));
    cx.on_action(|chosen: &UseTemplate, cx: &mut App| {
        let file = chosen.file.clone();
        cx.defer(move |cx| with_shell(cx, move |shell, window, cx| shell.use_template(&file, window, cx)));
    });
    cx.on_action(|_: &ShowTemplatesFolder, cx: &mut App| {
        cx.defer(|cx| with_shell(cx, |shell, _window, cx| shell.show_templates_folder(cx)));
    });
}

/// Runs `f` on the shell of the open window, when there is one.
fn with_shell(cx: &mut App, f: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)) {
    let window = cx.windows().into_iter().find_map(|window| window.downcast::<Shell>());
    if let Some(window) = window
        && let Err(err) = window.update(cx, f)
    {
        eprintln!("editor: a menu command did not reach the window: {err}");
    }
}

/// Puts the menu bar in place. `templates` are the lines of the Template menu; `current` is the
/// file of the template in use.
pub fn set(templates: &[Choice], current: &str, cx: &mut App) {
    let mut template_lines: Vec<MenuItem> = templates
        .iter()
        .map(|choice| MenuItem::action(choice.name.clone(), UseTemplate { file: choice.file.clone() }).checked(choice.file == current))
        .collect();
    if !template_lines.is_empty() {
        template_lines.push(MenuItem::separator());
    }
    template_lines.push(MenuItem::action("Show Templates Folder", ShowTemplatesFolder));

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
        Menu::new("Run").items([MenuItem::action("Run", Run), MenuItem::action("Stop", Stop)]),
        Menu::new("Template").items(template_lines),
    ]);
}
