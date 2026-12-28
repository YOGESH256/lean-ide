//! Every key of the app is bound here, in one go.
//!
//! A template can give keys of its own, and a template can change while the app runs. The
//! toolkit cannot take single keys back, so on every change all keys are dropped and bound
//! again: first the built-in ones, then the editor's, then the template's on top.

use crate::editor::EditorView;
use crate::find::{Find, FindNext, FindPrevious, Replace};
use crate::search::FindInFiles;
use crate::{CloseTab, GoBack, GoToDefinition, NewFile, NewWindow, NextTab, OpenFile, OpenFolder, PrevTab, Quit, Run, Save, Stop};
use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate};
use std::rc::Rc;

/// "Run the command with this name": what a template's key does when the name is not one of
/// the shell's own commands. The name is looked up in the pack of the file in front.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = lean, no_json)]
pub struct RunNamed {
    pub name: String,
}

/// Binds all keys: the built-in ones and, on top of them, those of the template (each as
/// written, with the command it names). Returns the template's keys that could not be bound,
/// in words for the status bar.
pub fn bind(template_keys: &[(String, String)], cx: &mut App) -> Vec<String> {
    cx.clear_key_bindings();
    cx.bind_keys([
        KeyBinding::new("cmd-s", Save, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-n", NewFile, None),
        KeyBinding::new("cmd-shift-n", NewWindow, None),
        KeyBinding::new("cmd-o", OpenFile, None),
        KeyBinding::new("cmd-shift-o", OpenFolder, None),
        KeyBinding::new("cmd-r", Run, None),
        KeyBinding::new("cmd-.", Stop, None),
        KeyBinding::new("cmd-f", Find, None),
        KeyBinding::new("cmd-alt-f", Replace, None),
        KeyBinding::new("cmd-g", FindNext, None),
        KeyBinding::new("cmd-shift-g", FindPrevious, None),
        KeyBinding::new("cmd-shift-f", FindInFiles, None),
        KeyBinding::new("cmd-}", NextTab, None),
        KeyBinding::new("cmd-shift-]", NextTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("cmd-{", PrevTab, None),
        KeyBinding::new("cmd-shift-[", PrevTab, None),
        KeyBinding::new("ctrl-shift-tab", PrevTab, None),
        // Only while the keyboard is in the text: a program in the Terminal block may want
        // these two for itself.
        KeyBinding::new("f12", GoToDefinition, Some("Editor")),
        KeyBinding::new("ctrl--", GoBack, Some("Editor")),
    ]);
    EditorView::bind_keys(cx);

    // A key the editor also uses would lose to the editor's while the keyboard is in the
    // editor, because the more specific binding wins. So each template key is bound a second
    // time for the editor; bound later, it wins there too.
    let in_editor: Rc<KeyBindingContextPredicate> = KeyBindingContextPredicate::parse("Editor").expect("a plain name is a valid place for a key").into();
    let mut problems = Vec::new();
    for (key, command) in template_keys {
        let everywhere = KeyBinding::load(key, action_for(command), None, false, None, cx);
        let editor = KeyBinding::load(key, action_for(command), Some(in_editor.clone()), false, None, cx);
        match (everywhere, editor) {
            (Ok(everywhere), Ok(editor)) => cx.bind_keys([everywhere, editor]),
            _ => problems.push(format!("\"{key}\" in \"keys\" is not a key: write it like cmd-shift-f (ignored)")),
        }
    }
    problems
}

/// What a command name stands for: one of the shell's own commands, or else "run the command
/// of that name from the pack". The shell's own are bound as themselves, so that the menus
/// show the key next to them.
fn action_for(command: &str) -> Box<dyn Action> {
    match command {
        "save" => Box::new(Save),
        "close_tab" => Box::new(CloseTab),
        "next_tab" => Box::new(NextTab),
        "prev_tab" => Box::new(PrevTab),
        "new_file" => Box::new(NewFile),
        "new_window" => Box::new(NewWindow),
        "open_file" => Box::new(OpenFile),
        "open_folder" => Box::new(OpenFolder),
        "find" => Box::new(Find),
        "replace" => Box::new(Replace),
        "find_next" => Box::new(FindNext),
        "find_previous" => Box::new(FindPrevious),
        "find_in_files" => Box::new(FindInFiles),
        "go_to_definition" => Box::new(GoToDefinition),
        "go_back" => Box::new(GoBack),
        "stop" => Box::new(Stop),
        "quit" => Box::new(Quit),
        "run" => Box::new(Run),
        name => Box::new(RunNamed { name: name.to_string() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_of_the_shell_is_bound_as_itself() {
        let named = RunNamed { name: String::new() }.name();
        for command in config::SHELL_COMMANDS {
            assert_ne!(action_for(command).name(), named, "\"{command}\" would be looked up in a pack");
        }
        // Anything else is a pack's command.
        let action = action_for("format");
        assert_eq!(action.name(), named);
        assert!(action.partial_eq(&RunNamed { name: "format".to_string() }));
    }
}
