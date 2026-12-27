//! From a command's name to a program that can be started.
//!
//! "run" means something else for every language. The pack of the file says what: this is
//! where the name, the file and the pack come together.

use crate::hub::RunRequest;
use crate::paths::display_name;
use std::path::{Path, PathBuf};

/// What came of looking a command up for a file.
pub enum Lookup {
    /// The program to start.
    Found(RunRequest),
    /// There is no such command for this file (no pack covers the file, or its pack does not
    /// have the command). The text says which, for whoever asked by hand.
    Missing(String),
    /// The pack has the command, but it cannot be turned into a program. The text says why.
    Broken(String),
}

/// Looks up the command `name` for the file at `path` in its pack, takes the command's text
/// from it, and fills in the places. The pack is the one in use for the file: what its ending
/// gives, or the language the person chose for it by hand, which wins.
pub fn lookup_in(pack: Option<std::sync::Arc<config::Pack>>, name: &str, path: &Path, project: Option<&Path>) -> Lookup {
    let Some(pack) = pack else {
        return Lookup::Missing(format!("No language pack covers {}, so there is no \"{name}\" for it", display_name(path)));
    };
    let Some(command) = pack.commands.get(name) else {
        return Lookup::Missing(format!("The {} pack has no \"{name}\" command", pack.name));
    };
    let words = match commands::build(command, &commands::Places { file: Some(path), project }) {
        Ok(words) => words,
        Err(why) => return Lookup::Broken(format!("\"{name}\" of the {} pack: {why}", pack.name)),
    };
    // Where people read it, the file goes by its name, not by its whole path.
    let whole = path.to_string_lossy();
    let title = words.iter().map(|word| if *word == whole { display_name(path) } else { word.clone() }).collect::<Vec<_>>().join(" ");
    // In the project folder when there is one, else next to the file.
    let dir = project.map(PathBuf::from).or_else(|| path.parent().map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("."));
    Lookup::Found(RunRequest { title, words, dir, project: project.map(PathBuf::from), file: Some(path.to_path_buf()) })
}
