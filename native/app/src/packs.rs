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
/// `taken` are the names of the languages there are: a pack with the name of another takes
/// that one's place, so the new one gets a name of its own ("C" becomes "C 2").
/// Everything in it is an example to be changed: the pack is followed while the app runs,
/// so every save shows at once in a file of that ending.
pub fn starter_pack(ending: Option<&str>, taken: &[String]) -> (String, String) {
    // The ending goes into the pack as it is (".c++" stays ".c++"); only the file's name and
    // the language's name are made of its plain letters.
    let ending = ending.map(|ending| ending.trim_start_matches('.')).filter(|ending| !ending.is_empty()).unwrap_or("mylang");
    let word: String = ending.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
    let word = if word.is_empty() { "mylang".to_string() } else { word.to_lowercase() };
    // "sql" is shown as "Sql": the person gives it its real name.
    let plain: String = word.chars().take(1).flat_map(char::to_uppercase).chain(word.chars().skip(1)).collect();
    let is_taken = |name: &str| taken.iter().any(|other| other.eq_ignore_ascii_case(name));
    let name = (1..).map(|n| if n == 1 { plain.clone() } else { format!("{plain} {n}") }).find(|name| !is_taken(name)).unwrap_or(plain);
    let files = serde_json::Value::from(format!(".{ending}"));
    let text = format!(
        r##"{{
  "name": "{name}",
  "files": [{files}],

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
        let (stem, text) = starter_pack(Some(".sql"), &[]);
        let pack = Pack::parse(&text).expect("the starter must be a valid pack");
        assert_eq!((stem.as_str(), pack.name.as_str(), pack.files.as_slice()), ("sql", "Sql", [".sql".to_string()].as_slice()));
        // No ending to go by: a made-up one.
        let (stem, text) = starter_pack(None, &[]);
        assert_eq!((stem.as_str(), Pack::parse(&text).unwrap().files.as_slice()), ("mylang", [".mylang".to_string()].as_slice()));
    }

    #[test]
    fn a_new_language_never_takes_the_place_of_one_that_is_there() {
        // ".c++" must not become a pack called "C" for ".c" files, which would replace C.
        let taken = ["C".to_string(), "Python".to_string()];
        let (stem, text) = starter_pack(Some(".c++"), &taken);
        let pack = Pack::parse(&text).unwrap();
        assert_eq!((stem.as_str(), pack.name.as_str(), pack.files.as_slice()), ("c", "C 2", [".c++".to_string()].as_slice()));
        // An ending with a quote in it still gives valid JSON.
        let (_, text) = starter_pack(Some(".a\"b"), &taken);
        assert_eq!(Pack::parse(&text).unwrap().files, [".a\"b".to_string()]);
    }
}
