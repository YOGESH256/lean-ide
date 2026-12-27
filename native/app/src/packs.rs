//! The loaded packs, kept where every view can reach them.

use config::{Pack, Packs};
use gpui::{App, Global};
use std::path::Path;
use std::sync::Arc;

pub struct PackStore(pub Packs);

impl Global for PackStore {}

/// The pack for the file at `path`. None for an untitled buffer or a file no pack covers.
pub fn pack_for(path: Option<&Path>, cx: &App) -> Option<Arc<Pack>> {
    cx.try_global::<PackStore>()?.0.for_path(path?)
}

/// The pack with this name (any letter case), as the Language menu names it.
pub fn pack_named(name: &str, cx: &App) -> Option<Arc<Pack>> {
    cx.try_global::<PackStore>()?.0.all().iter().find(|pack| pack.name.eq_ignore_ascii_case(name)).cloned()
}

/// The names of all packs, in the order of the alphabet, for the Language menu.
pub fn language_names(cx: &App) -> Vec<String> {
    let mut names: Vec<String> = cx.try_global::<PackStore>().map(|store| store.0.all().iter().map(|pack| pack.name.clone()).collect()).unwrap_or_default();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// A pack to start from, for Language, New Language…: the stem of its file's name and its
/// text. `ending` is the file ending it is for (".sql"), when the file in front has one that
/// no language covers yet; without one it is for a made-up ending the person replaces.
/// Everything in it is an example to be changed: the pack is followed while the app runs,
/// so every save shows at once in a file of that ending.
pub fn starter_pack(ending: Option<&str>) -> (String, String) {
    let word: String = ending.unwrap_or(".mylang").trim_start_matches('.').chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
    let word = if word.is_empty() { "mylang".to_string() } else { word.to_lowercase() };
    // "sql" is shown as "Sql": the person gives it its real name.
    let name: String = word.chars().take(1).flat_map(char::to_uppercase).chain(word.chars().skip(1)).collect();
    let text = format!(
        r##"{{
  "name": "{name}",
  "files": [".{word}"],

  "comment": "#",
  "strings": ["\"", "'"],
  "keywords": ["if", "else", "for", "while", "return"],
  "builtins": [],

  "indent": 4,
  "indent_after": ["{{"]
}}
"##
    );
    (word, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pack_to_start_from_is_a_pack_that_can_be_used() {
        let (stem, text) = starter_pack(Some(".sql"));
        let pack = Pack::parse(&text).expect("the starter must be a valid pack");
        assert_eq!((stem.as_str(), pack.name.as_str(), pack.files.as_slice()), ("sql", "Sql", [".sql".to_string()].as_slice()));
        // No ending to go by: a made-up one.
        let (stem, text) = starter_pack(None);
        assert_eq!((stem.as_str(), Pack::parse(&text).unwrap().files.as_slice()), ("mylang", [".mylang".to_string()].as_slice()));
        // An ending with odd signs in it still gives a file name and a pack.
        let (stem, text) = starter_pack(Some(".c++"));
        assert_eq!(stem, "c");
        assert!(Pack::parse(&text).is_ok());
    }
}
