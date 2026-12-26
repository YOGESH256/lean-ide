//! Reading the files the Preview block can show. No screen code here.
//!
//! Each reader takes the text of a file and gives back something simple to draw:
//!
//! - `markdown`: a list of blocks (a heading, a paragraph, a row of a table), one under the
//!   other, each with its pieces of text and how they look;
//! - `json`: a tree, as a list of rows with their depth;
//! - `table`: the rows and columns of a CSV or TSV file.
//!
//! The text is read while someone is typing it, so half of it may be missing at any moment.
//! No reader may ever stop on that, and none may leave a line out because of it.

pub mod inline;
pub mod json;
pub mod markdown;
pub mod table;

use std::path::Path;

/// What kind of preview a file has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Markdown,
    Picture,
    Json,
    /// Rows of fields with this character between them: a comma or a tab.
    Table(char),
    /// No preview for this kind of file.
    Other,
}

impl Kind {
    /// Tells the kind from the end of the file's name, in small or capital letters.
    pub fn of(path: &Path) -> Self {
        let ending = path.extension().map(|ending| ending.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ending.as_str() {
            "md" | "markdown" => Self::Markdown,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" => Self::Picture,
            "json" => Self::Json,
            "csv" => Self::Table(','),
            "tsv" => Self::Table('\t'),
            _ => Self::Other,
        }
    }
}

/// Some programs begin a file with an invisible mark that says how it is stored. It is no part
/// of the text.
pub(crate) fn without_mark(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_the_name_tells_the_kind_in_small_and_capital_letters() {
        assert_eq!(Kind::of(Path::new("/a/README.md")), Kind::Markdown);
        assert_eq!(Kind::of(Path::new("notes.MARKDOWN")), Kind::Markdown);
        assert_eq!(Kind::of(Path::new("photo.JPG")), Kind::Picture);
        assert_eq!(Kind::of(Path::new("sign.svg")), Kind::Picture);
        assert_eq!(Kind::of(Path::new("package.json")), Kind::Json);
        assert_eq!(Kind::of(Path::new("list.csv")), Kind::Table(','));
        assert_eq!(Kind::of(Path::new("list.tsv")), Kind::Table('\t'));
        assert_eq!(Kind::of(Path::new("main.rs")), Kind::Other);
        assert_eq!(Kind::of(Path::new("Makefile")), Kind::Other);
    }
}
