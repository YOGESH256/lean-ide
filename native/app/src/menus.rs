//! The menu bar.
//!
//! It is built again whenever what it lists changes. The Template menu has one line per
//! template of the code editor, the Kit menu one per installed kit, the Language menu one per
//! pack, and the Blocks menu one per block, which opens into the three places a block can be
//! in, with a check mark on the one it is in.

use crate::blocks::Command;
use crate::find::{Find, FindNext, FindPrevious, Replace};
use crate::floating::Place;
use crate::search::FindInFiles;
use crate::shell::Shell;
use crate::keys::RunNamed;
use crate::{CloseTab, GoBack, GoToDefinition, NewFile, NewWindow, NextTab, OpenFile, OpenFolder, PrevTab, Quit, Run, Save, Stop, editor};
use config::Choice;
use gpui::{Action, App, Context, Menu, MenuItem, Window, actions};

/// "Be this": sent by a line of the Kit menu. `file` names a template of the code editor by
/// its file name, or a kit as `kits/<folder>`. (`no_json`: this command is never read from a
/// settings file.)
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = lean, no_json)]
pub struct UseTemplate {
    pub file: String,
}

/// "Add this kit": sent by an "Add" line of the Kit menu. `folder` names one of the kits that
/// come inside the program.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = lean, no_json)]
pub struct AddKit {
    pub folder: String,
}

/// "Put this block there": sent by a line of the Blocks menu. `to` is one of the three places
/// a block can be in: the main window, a window of its own, or not shown.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = lean, no_json)]
pub struct PlaceBlock {
    pub id: String,
    pub to: Place,
}

/// "Use this language for the file in front": sent by a line of the Language menu.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = lean, no_json)]
pub struct UseLanguage {
    pub name: String,
}

actions!(lean, [ShowTemplatesFolder, ShowKitsFolder, EditTemplate, NewTemplate, EditLanguage, NewLanguage, ShowLanguagesFolder, GetHelper]);

/// One line of the Blocks menu: a block that exists, and where it is.
pub struct BlockLine {
    pub id: String,
    pub title: String,
    pub place: Place,
}

/// The three places, in the words of the Blocks menu.
const PLACES: [(Place, &str); 3] = [(Place::Main, "In the Main Window"), (Place::Floating, "Floating, in a Window of Its Own"), (Place::Hidden, "Not Shown")];

/// What a block's line in the Blocks menu says. A check mark can only say yes or no, and a
/// block is in one of three places, so the line itself says where the block is whenever that
/// is not the main window.
fn block_line_title(title: &str, place: Place) -> String {
    match place {
        Place::Main => title.to_string(),
        Place::Floating => format!("{title} (floating)"),
        Place::Hidden => format!("{title} (not shown)"),
    }
}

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
    // Open… takes a file or a folder: which of the two, the shell finds out from the answer.
    cx.on_action(|_: &OpenFile, cx: &mut App| cx.defer(|cx| with_shell(cx, |shell, window, cx| shell.ask_what_to_open(window, cx))));
    cx.on_action(|_: &Stop, cx: &mut App| pass(Command::Stop, cx));
    cx.on_action(|_: &Find, cx: &mut App| pass(Command::Find, cx));
    cx.on_action(|_: &Replace, cx: &mut App| pass(Command::Replace, cx));
    cx.on_action(|_: &FindNext, cx: &mut App| pass(Command::FindNext, cx));
    cx.on_action(|_: &FindPrevious, cx: &mut App| pass(Command::FindPrevious, cx));
    cx.on_action(|_: &FindInFiles, cx: &mut App| pass(Command::FindInFiles, cx));
    cx.on_action(|_: &GoToDefinition, cx: &mut App| pass(Command::GoToDefinition, cx));
    cx.on_action(|_: &GoBack, cx: &mut App| pass(Command::GoBack, cx));
    cx.on_action(|_: &Run, cx: &mut App| pass(Command::Pack("run".to_string()), cx));
    // A key from the template that names a command of the pack.
    cx.on_action(|named: &RunNamed, cx: &mut App| pass(Command::Pack(named.name.clone()), cx));
    cx.on_action(|chosen: &UseTemplate, cx: &mut App| {
        let file = chosen.file.clone();
        cx.defer(move |cx| with_shell(cx, move |shell, window, cx| shell.use_template(&file, window, cx)));
    });
    cx.on_action(|added: &AddKit, cx: &mut App| {
        let folder = added.folder.clone();
        cx.defer(move |cx| with_shell(cx, move |shell, window, cx| shell.add_kit(&folder, window, cx)));
    });
    cx.on_action(|_: &NewWindow, cx: &mut App| cx.defer(|cx| with_shell(cx, |shell, _window, cx| shell.new_window(cx))));
    cx.on_action(|_: &OpenFolder, cx: &mut App| {
        cx.defer(|cx| with_shell(cx, |shell, window, cx| shell.ask_for_folder(window, cx)));
    });
    cx.on_action(|_: &EditTemplate, cx: &mut App| cx.defer(|cx| with_shell(cx, |shell, _window, cx| shell.edit_template(cx))));
    cx.on_action(|_: &NewTemplate, cx: &mut App| cx.defer(|cx| with_shell(cx, |shell, window, cx| shell.new_template(window, cx))));
    cx.on_action(|_: &EditLanguage, cx: &mut App| cx.defer(|cx| with_shell(cx, |shell, _window, cx| shell.edit_language(cx))));
    cx.on_action(|_: &NewLanguage, cx: &mut App| cx.defer(|cx| with_shell(cx, |shell, _window, cx| shell.new_language(cx))));
    cx.on_action(|_: &ShowLanguagesFolder, cx: &mut App| cx.defer(|cx| with_shell(cx, |shell, _window, cx| shell.show_folder("packs", cx))));
    cx.on_action(|_: &GetHelper, cx: &mut App| cx.defer(|cx| with_shell(cx, |shell, _window, cx| shell.get_helper(cx))));
    cx.on_action(|chosen: &UseLanguage, cx: &mut App| {
        let name = chosen.name.clone();
        cx.defer(move |cx| with_shell(cx, move |shell, window, cx| shell.send(Command::Language(name), window, cx)));
    });
    cx.on_action(|_: &ShowTemplatesFolder, cx: &mut App| {
        cx.defer(|cx| with_shell(cx, |shell, _window, cx| shell.show_folder("templates", cx)));
    });
    cx.on_action(|_: &ShowKitsFolder, cx: &mut App| {
        cx.defer(|cx| with_shell(cx, |shell, _window, cx| shell.show_folder("kits", cx)));
    });
    cx.on_action(|placed: &PlaceBlock, cx: &mut App| {
        let (id, to) = (placed.id.clone(), placed.to);
        cx.defer(move |cx| with_shell(cx, move |shell, window, cx| shell.place_block(&id, to, window, cx)));
    });
}

/// Runs `f` on the shell of the open window, when there is one. That is the main window: a
/// floating window shows a single block and has no shell of its own, so a command given while
/// a floating window has the keyboard is passed to the main window's shell all the same.
pub(crate) fn with_shell(cx: &mut App, f: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)) {
    let window = cx.windows().into_iter().find_map(|window| window.downcast::<Shell>());
    if let Some(window) = window
        && let Err(err) = window.update(cx, f)
    {
        eprintln!("editor: a menu command did not reach the window: {err}");
    }
}

/// What an "Add" line of the Kit menu says: `Add "To do"`.
pub(crate) fn add_line_title(name: &str) -> String {
    format!("Add \u{201c}{name}\u{201d}")
}

/// Puts the menu bar in place. `choices` is everything the window can be (the templates of
/// the code editor and the installed kits) and `current` the one it is now; `languages` are
/// the names of the packs; `blocks` are the lines of the Blocks menu; `kits_to_add` are the
/// kits that come with the program and are not installed, as (folder, name).
pub fn set(choices: &[Choice], current: &str, languages: &[String], blocks: &[BlockLine], kits_to_add: &[(String, String)], cx: &mut App) {
    let line = |choice: &Choice| MenuItem::action(choice.name.clone(), UseTemplate { file: choice.file.clone() }).checked(choice.file == current);
    let (kits, templates): (Vec<&Choice>, Vec<&Choice>) = choices.iter().partition(|choice| config::kit_of(&choice.file).is_some());

    // Template: how the window is arranged and how it looks. One file each; the lines below
    // the list are the ways to that file.
    let mut template_lines: Vec<MenuItem> = templates.into_iter().map(line).collect();
    if !template_lines.is_empty() {
        template_lines.push(MenuItem::separator());
    }
    template_lines.push(MenuItem::action("Edit This Template", EditTemplate));
    template_lines.push(MenuItem::action("New Template…", NewTemplate));
    template_lines.push(MenuItem::action("Show Templates Folder", ShowTemplatesFolder));

    // Kit: what was installed, a folder with a template, blocks and languages of its own.
    let mut kit_lines: Vec<MenuItem> = kits.into_iter().map(line).collect();
    if !kit_lines.is_empty() {
        kit_lines.push(MenuItem::separator());
    }
    // Below them, the kits that come with the program and are not installed yet. Adding one
    // puts its folder among the person's kits, where it is theirs to read and change.
    if !kits_to_add.is_empty() {
        kit_lines.extend(kits_to_add.iter().map(|(folder, name)| MenuItem::action(add_line_title(name), AddKit { folder: folder.clone() })));
        kit_lines.push(MenuItem::separator());
    }
    kit_lines.push(MenuItem::action("Show Kits Folder", ShowKitsFolder));

    // Language: one line per pack; choosing one uses it for the file in front.
    let mut language_lines: Vec<MenuItem> = languages.iter().map(|name| MenuItem::action(name.clone(), UseLanguage { name: name.clone() })).collect();
    if !language_lines.is_empty() {
        language_lines.push(MenuItem::separator());
    }
    language_lines.push(MenuItem::action("Edit This Language", EditLanguage));
    language_lines.push(MenuItem::action("New Language…", NewLanguage));
    language_lines.push(MenuItem::action("Get the Helper for This Language", GetHelper));
    language_lines.push(MenuItem::action("Show Languages Folder", ShowLanguagesFolder));

    // Every block there is. Each line opens into the three places a block can be in, with a
    // check mark on the one it is in; choosing another moves the block there.
    let block_lines: Vec<MenuItem> = blocks
        .iter()
        .map(|block| {
            let places = PLACES.map(|(to, name)| MenuItem::action(name, PlaceBlock { id: block.id.clone(), to }).checked(block.place == to));
            MenuItem::submenu(Menu::new(block_line_title(&block.title, block.place)).items(places))
        })
        .collect();

    cx.set_menus([
        Menu::new("Editor").items([MenuItem::action("Quit", Quit)]),
        Menu::new("File").items([
            MenuItem::action("New", NewFile),
            MenuItem::action("New Window", NewWindow),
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
            MenuItem::separator(),
            // These four act on the file in front wherever the keyboard is, like Save.
            MenuItem::action("Find…", Find),
            MenuItem::action("Find Next", FindNext),
            MenuItem::action("Find Previous", FindPrevious),
            MenuItem::action("Replace…", Replace),
            MenuItem::action("Find in All Files…", FindInFiles),
            MenuItem::separator(),
            MenuItem::action("Go to Definition", GoToDefinition),
            MenuItem::action("Go Back", GoBack),
        ]),
        Menu::new("Run").items([MenuItem::action("Run", Run), MenuItem::action("Stop", Stop)]),
        Menu::new("Template").items(template_lines),
        Menu::new("Language").items(language_lines),
        Menu::new("Blocks").items(block_lines),
        Menu::new("Kit").items(kit_lines),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocks_line_says_where_the_block_is_when_that_is_not_the_main_window() {
        assert_eq!(block_line_title("Output", Place::Main), "Output");
        assert_eq!(block_line_title("Output", Place::Floating), "Output (floating)");
        assert_eq!(block_line_title("Output", Place::Hidden), "Output (not shown)");
    }

    #[test]
    fn the_blocks_menu_offers_each_of_the_three_places_once() {
        for place in [Place::Main, Place::Floating, Place::Hidden] {
            assert_eq!(PLACES.iter().filter(|(to, _)| *to == place).count(), 1, "{place:?}");
        }
    }
}
