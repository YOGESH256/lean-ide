//! Finding a text in every file of a project. No screen code here.
//!
//! `search` walks the project's folders, looks into every file that is text, and gives back the
//! places it found, grouped by file. What counts as a place is decided by the same code that the
//! find bar uses for one file (`text::find`), so both always agree.
//!
//! A project can be huge, so there are limits. Whatever they leave out is noted in the results
//! and can be said in words (`Results::left_out`): a search that quietly skipped half of the
//! project would be worse than none.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use text::find::{LineFinder, Query, grouped};

/// Folders that are not looked into: what is in them was made by a program or belongs to one.
/// Hidden folders (their name starts with a dot) are left out as well.
pub const SKIPPED_FOLDERS: &[&str] = &[".git", "node_modules", "target", ".venv", "dist", "build"];
/// At most this many files are looked at.
pub const MOST_FILES: usize = 20_000;
/// At most this many places are listed.
pub const MOST_PLACES: usize = 2_000;
/// Larger files are skipped: they are data more often than something a person wrote.
pub const LARGEST_FILE: u64 = 1024 * 1024;
/// A line with more letters than this is shown cut around the place.
pub const LONGEST_LINE: usize = 300;
/// How many names of skipped folders are listed before it says "and 3 more".
const MOST_NAMES: usize = 5;

/// Tells a search that nobody waits for it any more. Every copy is the same switch: one goes
/// with the search, the other stays with whoever started it.
#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn ask(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_asked(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// One place where the text was found. The line comes in three pieces, so that whoever draws it
/// can mark the middle one without counting letters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The number of the line, counted from 1 as people do.
    pub line: usize,
    pub before: String,
    pub found: String,
    pub after: String,
}

/// The places in one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHits {
    /// The file, from the project's top: `src/main.rs`.
    pub path: PathBuf,
    pub places: Vec<Place>,
}

/// One row of the list as it is drawn: a file, or a place in it. The numbers say where in
/// `Results::files` (and in the file's `places`) it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    File(usize),
    Place(usize, usize),
}

/// What a search found, and what it left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    /// Only files with at least one place, in the order of the file tree.
    pub files: Vec<FileHits>,
    /// How many places are listed, over all files.
    pub places: usize,
    /// There are more places than are listed.
    pub more_places: bool,
    /// How many files were looked at, those that were skipped among them.
    pub looked_at: usize,
    /// There are more files than were looked at.
    pub more_files: bool,
    /// The names of the folders that were skipped, each once.
    pub skipped_folders: BTreeSet<String>,
    pub too_large: usize,
    pub not_text: usize,
    /// Files and folders that the system would not let us read.
    pub unreadable: usize,
    /// Links to files or folders. What they lead to is either in the project anyway, and would
    /// be found twice, or not part of it; and a link can lead round in a circle.
    pub links: usize,
}

impl Results {
    /// The list as rows, one under the other: each file, then its places.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::with_capacity(self.files.len() + self.places);
        for (file, hits) in self.files.iter().enumerate() {
            rows.push(Row::File(file));
            rows.extend((0..hits.places.len()).map(|place| Row::Place(file, place)));
        }
        rows
    }

    /// What stands above the list: "38 places in 7 files".
    pub fn count_label(&self) -> String {
        if self.places == 0 {
            return "No places found".to_string();
        }
        let first = if self.more_places { "First " } else { "" };
        format!("{first}{} in {}", counted(self.places, "place"), counted(self.files.len(), "file"))
    }

    /// Everything that the limits left out, in words; empty when nothing was.
    pub fn left_out(&self) -> String {
        let mut said = Vec::new();
        if self.more_places {
            said.push(format!("Only the first {} places are listed.", grouped(self.places)));
        }
        if self.more_files {
            said.push(format!("Only the first {} files were looked at.", grouped(self.looked_at)));
        }
        if !self.skipped_folders.is_empty() {
            let names: Vec<&str> = self.skipped_folders.iter().take(MOST_NAMES).map(String::as_str).collect();
            let rest = self.skipped_folders.len() - names.len();
            let more = if rest > 0 { format!(" and {rest} more") } else { String::new() };
            said.push(format!("Folders not looked into: {}{more}.", names.join(", ")));
        }
        if self.too_large > 0 {
            said.push(format!("Skipped {} over 1 MB.", counted(self.too_large, "file")));
        }
        if self.not_text > 0 {
            said.push(format!("Skipped {} not holding text.", counted(self.not_text, "file")));
        }
        if self.links > 0 {
            said.push(format!("{} not followed.", counted(self.links, "link")));
        }
        if self.unreadable > 0 {
            said.push(format!("{} could not be read.", counted(self.unreadable, "file or folder").replace("file or folders", "files or folders")));
        }
        said.join(" ")
    }
}

/// "1 file", "2 files", "1,234 files".
fn counted(number: usize, thing: &str) -> String {
    format!("{} {thing}{}", grouped(number), if number == 1 { "" } else { "s" })
}

/// How much one search may do. Fixed for the app; the tests use smaller ones.
struct Limits {
    files: usize,
    places: usize,
    file_size: u64,
}

/// Looks for `query` in every file under `root`. None when it was asked to stop before it was
/// done: half a result is of no use to anyone. This can take seconds, so it is not for the
/// thread that draws the window.
pub fn search(root: &Path, query: &Query, stop: &Stop) -> Option<Results> {
    search_within(root, query, stop, &Limits { files: MOST_FILES, places: MOST_PLACES, file_size: LARGEST_FILE })
}

/// Something the walk has still to look at.
enum Next {
    Folder(PathBuf),
    File(PathBuf),
}

fn search_within(root: &Path, query: &Query, stop: &Stop, limits: &Limits) -> Option<Results> {
    let finder = LineFinder::new(query);
    let mut results = Results::default();
    // What is still to do, the next thing last. A list of our own and not a function that calls
    // itself: folders can be nested deeper than such calls can.
    let mut to_do = vec![Next::Folder(root.to_path_buf())];
    while let Some(next) = to_do.pop() {
        if stop.is_asked() {
            return None;
        }
        let path = match next {
            Next::Folder(folder) => {
                list(&folder, &mut to_do, &mut results, stop);
                continue;
            }
            Next::File(path) => path,
        };
        // Files that turn out to be too large or not text count too. Otherwise a folder with
        // a million pictures would keep the search going for minutes.
        if results.looked_at == limits.files {
            results.more_files = true;
            break;
        }
        results.looked_at += 1;
        let text = match read(&path, limits.file_size) {
            Content::Text(text) => text,
            Content::TooLarge => {
                results.too_large += 1;
                continue;
            }
            Content::NotText => {
                results.not_text += 1;
                continue;
            }
            Content::Unreadable => {
                results.unreadable += 1;
                continue;
            }
        };
        let (places, more) = places_in(&text, &finder, limits.places - results.places);
        if !places.is_empty() {
            results.places += places.len();
            let path = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            results.files.push(FileHits { path, places });
        }
        if more {
            results.more_places = true;
            break;
        }
    }
    Some(results)
}

/// Puts what is in a folder on the list of things to do, so that it comes up in the order of
/// the file tree: folders first, then files, each by name without minding capitals.
fn list(folder: &Path, to_do: &mut Vec<Next>, results: &mut Results, stop: &Stop) {
    let Ok(read) = fs::read_dir(folder) else {
        results.unreadable += 1;
        return;
    };
    let (mut folders, mut files) = (Vec::new(), Vec::new());
    for entry in read.flatten() {
        if stop.is_asked() {
            return;
        }
        // This does not follow links: a link says "link" here, whatever it leads to.
        let Ok(kind) = entry.file_type() else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if kind.is_dir() {
            if name.starts_with('.') || SKIPPED_FOLDERS.contains(&name.as_str()) {
                results.skipped_folders.insert(name);
            } else {
                folders.push((name, entry.path()));
            }
        } else if kind.is_file() {
            files.push((name, entry.path()));
        } else if kind.is_symlink() {
            results.links += 1;
        }
        // Anything else is a pipe or a device. Reading one can wait for ever.
    }
    // The last thing on the list is the next to be done, so everything goes on backwards.
    for (_, path) in sorted(files).into_iter().rev() {
        to_do.push(Next::File(path));
    }
    for (_, path) in sorted(folders).into_iter().rev() {
        to_do.push(Next::Folder(path));
    }
}

fn sorted(mut entries: Vec<(String, PathBuf)>) -> Vec<(String, PathBuf)> {
    entries.sort_by_cached_key(|(name, _)| (name.to_lowercase(), name.clone()));
    entries
}

/// What is in a file, as far as a search cares.
enum Content {
    Text(String),
    TooLarge,
    NotText,
    Unreadable,
}

fn read(path: &Path, largest: u64) -> Content {
    let Ok(file) = File::open(path) else { return Content::Unreadable };
    let Ok(size) = file.metadata().map(|meta| meta.len()) else { return Content::Unreadable };
    if size > largest {
        return Content::TooLarge;
    }
    let mut bytes = Vec::with_capacity(size as usize);
    // The file may be growing right now (a log), so the reading itself has an end too.
    if file.take(largest + 1).read_to_end(&mut bytes).is_err() {
        return Content::Unreadable;
    }
    if bytes.len() as u64 > largest {
        return Content::TooLarge;
    }
    // A zero byte is allowed in text but never typed. Files with one are programs or data that
    // happen to look like text.
    if bytes.contains(&0) {
        return Content::NotText;
    }
    String::from_utf8(bytes).map_or(Content::NotText, Content::Text)
}

/// The places in one text, at most `room` of them, and whether there are more.
fn places_in(text: &str, finder: &LineFinder, room: usize) -> (Vec<Place>, bool) {
    let mut places = Vec::new();
    // Lines are counted the way the editor counts them, or a click would go to the wrong one.
    for (index, line) in text.split('\n').enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let indent = line.len() - line.trim_start().len();
        for found in finder.places(line) {
            if places.len() == room {
                return (places, true);
            }
            // The indentation says nothing in a list and takes the room of what does. It stays
            // when the place itself is in it.
            let from = indent.min(found.start);
            let [before, found, after] = cut_around(&line[from..], found.start - from..found.end - from);
            places.push(Place { line: index + 1, before, found, after });
        }
    }
    (places, false)
}

/// A line in three pieces: before the place, the place, after it. Of a line with more than
/// `LONGEST_LINE` letters only that many are kept, with the place in their middle where
/// possible; `…` stands where something was cut off.
///
/// Only letters near the place are looked at. One line can be a whole file (a script packed for
/// the web) with thousands of places in it; walking all of it for each would take minutes.
fn cut_around(line: &str, place: Range<usize>) -> [String; 3] {
    let (before, found, after) = (&line[..place.start], &line[place.clone()], &line[place.end..]);
    if line.chars().nth(LONGEST_LINE).is_none() {
        return [shown(before), shown(found), shown(after)];
    }
    let kept_found = first_letters(found, LONGEST_LINE);
    let room = LONGEST_LINE - kept_found.chars().count();
    let there_before = before.chars().rev().take(room).count();
    let there_after = after.chars().take(room).count();
    // Half of the room for each side; what one side does not need, the other gets.
    let letters_before = there_before.min((room / 2).max(room - there_after));
    let kept_before = last_letters(before, letters_before);
    let kept_after = first_letters(after, room - letters_before);
    let mark = |cut: bool| if cut { "…" } else { "" };
    let cut_after = kept_found.len() < found.len() || kept_after.len() < after.len();
    [format!("{}{}", mark(kept_before.len() < before.len()), shown(kept_before)), shown(kept_found), format!("{}{}", shown(kept_after), mark(cut_after))]
}

fn first_letters(text: &str, count: usize) -> &str {
    text.char_indices().nth(count).map_or(text, |(end, _)| &text[..end])
}

fn last_letters(text: &str, count: usize) -> &str {
    if count == 0 {
        return "";
    }
    text.char_indices().rev().nth(count - 1).map_or(text, |(start, _)| &text[start..])
}

/// Text for one row of a list: a tab and other signs that are not letters become a space.
fn shown(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

#[cfg(test)]
mod tests;
