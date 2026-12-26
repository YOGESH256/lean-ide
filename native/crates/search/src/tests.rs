use super::*;
use std::sync::atomic::AtomicUsize;

/// A fresh folder under the system's folder for passing things, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("search-test-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> &Self {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        self
    }

    fn search(&self, text: &str) -> Results {
        search(&self.0, &query(text), &Stop::default()).unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn query(text: &str) -> Query {
    Query { text: text.to_string(), ..Query::default() }
}

/// The files with their line numbers, which is short to write down.
fn found(results: &Results) -> Vec<(String, Vec<usize>)> {
    results.files.iter().map(|hits| (hits.path.to_string_lossy().into_owned(), hits.places.iter().map(|place| place.line).collect())).collect()
}

fn files(results: &Results) -> Vec<String> {
    found(results).into_iter().map(|(file, _)| file).collect()
}

#[test]
fn places_are_grouped_by_file_with_their_lines_counted_from_one() {
    let dir = TempDir::new();
    dir.file("main.py", "name = 1\nprint(name)\n\nname, name").file("lib/names.py", "x\r\nNAME\r\n").file("other.txt", "nothing");
    let results = dir.search("name");
    assert_eq!(found(&results), [("lib/names.py".to_string(), vec![2]), ("main.py".to_string(), vec![1, 2, 4, 4])]);
    assert_eq!(results.count_label(), "5 places in 2 files");
    assert_eq!(results.left_out(), "");
    let place = &results.files[1].places[1];
    assert_eq!((place.before.as_str(), place.found.as_str(), place.after.as_str()), ("print(", "name", ")"));
}

#[test]
fn files_come_in_the_order_of_the_file_tree() {
    let dir = TempDir::new();
    for name in ["b.txt", "A.txt", "zoo/x.txt", "Bar/x.txt", "Bar/deep/x.txt"] {
        dir.file(name, "hit");
    }
    assert_eq!(files(&dir.search("hit")), ["Bar/deep/x.txt", "Bar/x.txt", "zoo/x.txt", "A.txt", "b.txt"]);
}

#[test]
fn the_switches_mean_what_they_mean_in_the_find_bar() {
    let dir = TempDir::new();
    dir.file("a.txt", "Cat\ncat\ncategory");
    let lines = |exact_case, whole_word| {
        let query = Query { text: "cat".to_string(), exact_case, whole_word };
        found(&search(&dir.0, &query, &Stop::default()).unwrap()).remove(0).1
    };
    assert_eq!(lines(false, false), [1, 2, 3]);
    assert_eq!(lines(true, false), [2, 3]);
    assert_eq!(lines(false, true), [1, 2]);
    assert_eq!(lines(true, true), [2]);
}

#[test]
fn folders_that_programs_fill_and_hidden_folders_are_skipped_and_named() {
    let dir = TempDir::new();
    for folder in [".git", "node_modules", "target", ".venv", "dist", "build", ".cache"] {
        dir.file(&format!("deep/{folder}/a.txt"), "hit");
    }
    // A hidden file is a file like any other, and only the whole name of a folder counts.
    dir.file(".env", "hit").file("builds/a.txt", "hit");
    let results = dir.search("hit");
    assert_eq!(files(&results), ["builds/a.txt", ".env"]);
    assert_eq!(results.left_out(), "Folders not looked into: .cache, .git, .venv, build, dist and 2 more.");
}

#[test]
fn a_project_that_is_itself_in_a_hidden_folder_is_searched() {
    let dir = TempDir::new();
    dir.file(".config/a.txt", "hit");
    let results = search(&dir.0.join(".config"), &query("hit"), &Stop::default()).unwrap();
    assert_eq!(files(&results), ["a.txt"]);
}

#[test]
fn large_files_and_files_that_are_not_text_are_skipped_and_counted() {
    let dir = TempDir::new();
    let mut large = b"hit".to_vec();
    large.resize(LARGEST_FILE as usize, b' ');
    dir.file("just-fits.txt", &large);
    large.push(b' ');
    dir.file("large.txt", &large).file("program", b"hit\0hit").file("latin.txt", b"hit caf\xe9");
    let results = dir.search("hit");
    assert_eq!(files(&results), ["just-fits.txt"]);
    assert_eq!(results.left_out(), "Skipped 1 file over 1 MB. Skipped 2 files not holding text.");
}

#[test]
fn no_more_than_two_thousand_places_are_listed_and_that_is_said() {
    let dir = TempDir::new();
    dir.file("a.txt", "hit\n".repeat(1500)).file("b.txt", "hit\n".repeat(500));
    let results = dir.search("hit");
    assert_eq!((results.places, results.more_places), (2000, false));
    assert_eq!(results.count_label(), "2,000 places in 2 files");
    // One more than fits.
    dir.file("c.txt", "hit");
    let results = dir.search("hit");
    assert_eq!((results.places, results.more_places), (2000, true));
    assert_eq!(results.count_label(), "First 2,000 places in 2 files");
    assert_eq!(results.left_out(), "Only the first 2,000 places are listed.");
}

#[test]
fn only_so_many_files_are_looked_at_and_that_is_said() {
    let dir = TempDir::new();
    // A file that is skipped counts too: looking at it took time all the same.
    dir.file("a", b"\0").file("b", "hit").file("c", "hit").file("d", "hit");
    let limits = |files| Limits { files, places: 100, file_size: 100 };
    let results = search_within(&dir.0, &query("hit"), &Stop::default(), &limits(3)).unwrap();
    assert_eq!(files(&results), ["b", "c"]);
    assert!(results.left_out().starts_with("Only the first 3 files were looked at."));
    let results = search_within(&dir.0, &query("hit"), &Stop::default(), &limits(4)).unwrap();
    assert!(!results.more_files && results.places == 3);
}

#[test]
fn a_search_that_nobody_waits_for_any_more_gives_nothing() {
    let dir = TempDir::new();
    dir.file("a.txt", "hit");
    let stop = Stop::default();
    stop.clone().ask();
    assert_eq!(search(&dir.0, &query("hit"), &stop), None);
}

#[test]
fn an_empty_text_is_found_nowhere() {
    let dir = TempDir::new();
    dir.file("a.txt", "something");
    let results = dir.search("");
    assert_eq!(results.count_label(), "No places found");
    assert!(results.rows().is_empty());
}

#[test]
fn a_folder_that_is_not_there_is_said_and_not_a_crash() {
    let dir = TempDir::new();
    let results = search(&dir.0.join("gone"), &query("hit"), &Stop::default()).unwrap();
    assert_eq!(results.left_out(), "1 file or folder could not be read.");
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_so_a_circle_of_them_ends() {
    let dir = TempDir::new();
    dir.file("a/real.txt", "hit");
    std::os::unix::fs::symlink(&dir.0, dir.0.join("a/circle")).unwrap();
    std::os::unix::fs::symlink(dir.0.join("a/real.txt"), dir.0.join("again.txt")).unwrap();
    let results = dir.search("hit");
    assert_eq!(files(&results), ["a/real.txt"]);
    assert_eq!(results.left_out(), "2 links not followed.");
}

#[test]
fn the_rows_are_each_file_followed_by_its_places() {
    let dir = TempDir::new();
    dir.file("a.txt", "hit hit").file("b.txt", "hit");
    let results = dir.search("hit");
    assert_eq!(results.rows(), [Row::File(0), Row::Place(0, 0), Row::Place(0, 1), Row::File(1), Row::Place(1, 0)]);
    assert_eq!(dir.search("nowhere").rows(), []);
}

#[test]
fn one_place_in_one_file_is_said_as_one() {
    let dir = TempDir::new();
    dir.file("a.txt", "hit");
    assert_eq!(dir.search("hit").count_label(), "1 place in 1 file");
}

#[test]
fn a_line_is_shown_without_its_indentation() {
    let finder = LineFinder::new(&query("x"));
    let place = places_in("\t    let x\t= 1", &finder, 9).0.remove(0);
    assert_eq!((place.before.as_str(), place.found.as_str(), place.after.as_str()), ("let ", "x", " = 1"));
    // Unless the indentation is what was looked for.
    let place = places_in("    x", &LineFinder::new(&query("  ")), 9).0.remove(0);
    assert_eq!((place.before.as_str(), place.found.as_str(), place.after.as_str()), ("", "  ", "  x"));
}

#[test]
fn a_long_line_is_cut_around_the_place() {
    let letters = |pieces: &[String; 3]| pieces.iter().map(|piece| piece.chars().filter(|c| *c != '…').count()).sum::<usize>();
    // Exactly as long as fits: whole. ("é" is two bytes; letters are counted, not bytes.)
    let line = format!("{}hit{}", "é".repeat(150), "é".repeat(147));
    assert_eq!(cut_around(&line, 300..303).concat(), line);
    // In the middle of a longer line: cut on both sides.
    let line = format!("{}hit{}", "é".repeat(1000), "ü".repeat(1000));
    let pieces = cut_around(&line, 2000..2003);
    assert!(pieces[0].starts_with("…é") && pieces[1] == "hit" && pieces[2].ends_with("ü…"));
    assert_eq!(letters(&pieces), LONGEST_LINE);
    // Near the start or the end, the other side gets the room that is left.
    let line = format!("ab hit{}", "x".repeat(1000));
    let pieces = cut_around(&line, 3..6);
    assert_eq!((pieces[0].as_str(), letters(&pieces)), ("ab ", LONGEST_LINE));
    let line = format!("{}hit yz", "x".repeat(1000));
    let pieces = cut_around(&line, 1000..1003);
    assert_eq!((pieces[2].as_str(), letters(&pieces)), (" yz", LONGEST_LINE));
    // A place that is longer than what is shown is cut itself.
    let line = "x".repeat(1000);
    assert_eq!(cut_around(&line, 0..1000), [String::new(), "x".repeat(LONGEST_LINE), "…".to_string()]);
}

/// Not run with the others: it says how long a search of a real folder takes.
/// `SEARCH_IN=/some/folder SEARCH_FOR=text cargo test --release -p search -- --ignored --nocapture`
#[test]
#[ignore]
fn how_long_a_search_of_a_real_folder_takes() {
    let (Some(root), Ok(wanted)) = (std::env::var_os("SEARCH_IN"), std::env::var("SEARCH_FOR")) else { return };
    for _ in 0..3 {
        let began = std::time::Instant::now();
        let results = search(Path::new(&root), &query(&wanted), &Stop::default()).unwrap();
        println!("{:?}: {}. {}", began.elapsed(), results.count_label(), results.left_out());
    }
}
