//! The folder shown in the file tree. No screen code here.
//!
//! The tree is kept as the flat list of rows that are visible right now, top to bottom, so the
//! view can draw it with a plain loop. The only other state is the set of open folders; the rows
//! are rebuilt from the disk and that set whenever something changes. Simple beats fast here.

pub mod names;
pub mod notes;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Names never shown in the tree (besides anything starting with '.').
const IGNORED: &[&str] = &["__pycache__", "node_modules", "target"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    /// 0 for things directly inside the root folder.
    pub depth: usize,
    /// For folders: whether their contents are shown.
    pub expanded: bool,
}

pub struct Tree {
    root: PathBuf,
    /// Folders whose contents are shown, if all their ancestors are open too. A folder closed
    /// by `toggle` keeps its open descendants here, so opening it again restores them.
    expanded: HashSet<PathBuf>,
    rows: Vec<Entry>,
}

impl Tree {
    /// Lists `root`. Folders start closed. A root that is missing or unreadable gives no rows.
    pub fn new(root: PathBuf) -> Self {
        let mut tree = Self { root, expanded: HashSet::new(), rows: Vec::new() };
        tree.rebuild();
        tree
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The visible rows in display order: folders first, then files, each sorted by name
    /// ignoring case. Children of an open folder follow it, one level deeper.
    pub fn rows(&self) -> &[Entry] {
        &self.rows
    }

    /// True when there is nothing to show.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row number of `path`, if its row is visible.
    pub fn index_of(&self, path: &Path) -> Option<usize> {
        self.rows.iter().position(|e| e.path == path)
    }

    /// Whether the folder at `path` is open.
    pub fn is_expanded(&self, path: &Path) -> bool {
        self.expanded.contains(path)
    }

    /// Opens or closes the folder at `path`, reading it from disk when it opens.
    /// Does nothing unless `path` is a visible folder row.
    pub fn toggle(&mut self, path: &Path) {
        let is_folder_row = self.rows.iter().any(|e| e.is_dir && e.path == path);
        if !is_folder_row {
            return;
        }
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_path_buf());
        }
        self.rebuild();
    }

    /// Opens every folder on the way to `path`, so its row is visible.
    /// Does nothing for paths outside the root.
    pub fn reveal(&mut self, path: &Path) {
        let Some(relative) = self.relative(path) else { return };
        let mut folder = self.root.clone();
        let mut components: Vec<_> = relative.components().collect();
        components.pop(); // `path` itself is not opened, only its ancestors.
        for part in components {
            folder.push(part);
            if is_real_dir(&folder) {
                self.expanded.insert(folder.clone());
            }
        }
        self.rebuild();
    }

    /// Reads the disk again, keeping open folders open. Folders that are gone are forgotten.
    pub fn refresh(&mut self) {
        self.expanded.retain(|p| is_real_dir(p));
        self.rebuild();
    }

    /// `path` relative to the root, or None if it is outside it (or is the root itself).
    /// Falls back to comparing canonical paths, so `/tmp/x` and `/private/tmp/x` match.
    fn relative(&self, path: &Path) -> Option<PathBuf> {
        let relative = match path.strip_prefix(&self.root) {
            Ok(r) => r.to_path_buf(),
            Err(_) => {
                let root = fs::canonicalize(&self.root).ok()?;
                let path = fs::canonicalize(path).ok()?;
                path.strip_prefix(root).ok()?.to_path_buf()
            }
        };
        if relative.as_os_str().is_empty() { None } else { Some(relative) }
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        self.list(&self.root, 0, &mut rows);
        self.rows = rows;
    }

    /// Appends the rows for the contents of `dir`, recursing into open folders.
    fn list(&self, dir: &Path, depth: usize, rows: &mut Vec<Entry>) {
        for mut entry in read_children(dir, depth) {
            let open = entry.is_dir && self.expanded.contains(&entry.path);
            entry.expanded = open;
            let path = entry.path.clone();
            rows.push(entry);
            if open {
                self.list(&path, depth + 1, rows);
            }
        }
    }
}

/// The shown children of `dir`, sorted: folders first, then files, by name ignoring case.
/// Anything unreadable is skipped.
fn read_children(dir: &Path, depth: usize) -> Vec<Entry> {
    let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
    let mut entries: Vec<Entry> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            if name.starts_with('.') || IGNORED.contains(&name.as_str()) {
                return None;
            }
            // `file_type` does not follow symlinks. A symlink to a folder is skipped, so a link
            // loop cannot hang the tree; a symlink to a file is shown as a file. Broken links
            // are skipped.
            let kind = e.file_type().ok()?;
            let is_dir = if kind.is_symlink() {
                if fs::metadata(e.path()).ok()?.is_dir() {
                    return None;
                }
                false
            } else {
                kind.is_dir()
            };
            Some(Entry { path: e.path(), name, is_dir, depth, expanded: false })
        })
        .collect();
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    entries
}

/// A folder that is not a symlink.
fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).map(|m| m.is_dir()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A fresh folder under the system temp dir, removed when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!("files-test-{}-{}-{}", name, std::process::id(), n));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }

        fn dir(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(&p).unwrap();
            p
        }

        fn file(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, "x").unwrap();
            p
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Rows as "  name/" strings, two spaces per depth, '/' after folders.
    fn shape(tree: &Tree) -> Vec<String> {
        tree.rows()
            .iter()
            .map(|e| format!("{}{}{}", "  ".repeat(e.depth), e.name, if e.is_dir { "/" } else { "" }))
            .collect()
    }

    #[test]
    fn folders_first_then_files_sorted_ignoring_case() {
        let t = TempDir::new("order");
        t.file("b.py");
        t.file("A.txt");
        t.file("c.md");
        t.dir("zeta");
        t.dir("Alpha");
        t.dir("beta");
        let tree = Tree::new(t.0.clone());
        assert_eq!(shape(&tree), ["Alpha/", "beta/", "zeta/", "A.txt", "b.py", "c.md"]);
        assert!(tree.rows().iter().all(|e| e.depth == 0 && !e.expanded));
        assert!(!tree.is_empty());
        assert_eq!(tree.index_of(&t.0.join("b.py")), Some(4));
        assert_eq!(tree.index_of(&t.0.join("nope")), None);
    }

    #[test]
    fn toggle_expands_and_collapses() {
        let t = TempDir::new("toggle");
        let src = t.dir("src");
        t.file("src/main.py");
        t.dir("src/util");
        t.file("readme.md");
        let mut tree = Tree::new(t.0.clone());
        assert_eq!(shape(&tree), ["src/", "readme.md"]);

        tree.toggle(&src);
        assert_eq!(shape(&tree), ["src/", "  util/", "  main.py", "readme.md"]);
        assert!(tree.rows()[0].expanded);
        assert_eq!(tree.rows()[1].depth, 1);

        tree.toggle(&src);
        assert_eq!(shape(&tree), ["src/", "readme.md"]);
        assert!(!tree.rows()[0].expanded);

        // Files and unknown paths are ignored.
        tree.toggle(&t.0.join("readme.md"));
        tree.toggle(&t.0.join("missing"));
        assert_eq!(shape(&tree), ["src/", "readme.md"]);
    }

    #[test]
    fn toggle_reads_disk_when_opening() {
        let t = TempDir::new("toggle-disk");
        let a = t.dir("a");
        let mut tree = Tree::new(t.0.clone());
        t.file("a/new.txt");
        tree.toggle(&a);
        assert_eq!(shape(&tree), ["a/", "  new.txt"]);
    }

    #[test]
    fn nested_expansion_is_remembered_across_collapse() {
        let t = TempDir::new("nested");
        let a = t.dir("a");
        let b = t.dir("a/b");
        t.file("a/b/deep.txt");
        let mut tree = Tree::new(t.0.clone());
        tree.toggle(&a);
        tree.toggle(&b);
        assert_eq!(shape(&tree), ["a/", "  b/", "    deep.txt"]);

        tree.toggle(&a);
        assert_eq!(shape(&tree), ["a/"]);
        // A hidden folder cannot be toggled.
        tree.toggle(&b);
        tree.toggle(&a);
        assert_eq!(shape(&tree), ["a/", "  b/", "    deep.txt"]);
    }

    #[test]
    fn reveal_opens_every_ancestor() {
        let t = TempDir::new("reveal");
        let deep = t.file("a/b/c/deep.py");
        t.file("a/other.py");
        t.dir("x");
        let mut tree = Tree::new(t.0.clone());
        tree.reveal(&deep);
        assert_eq!(shape(&tree), ["a/", "  b/", "    c/", "      deep.py", "  other.py", "x/"]);
        assert_eq!(tree.index_of(&deep), Some(3));
        assert!(tree.is_expanded(&t.0.join("a/b/c")));
    }

    #[test]
    fn reveal_ignores_paths_outside_the_root() {
        let t = TempDir::new("reveal-out");
        let other = TempDir::new("reveal-other");
        let outside = other.file("q/r.txt");
        t.dir("a");
        let mut tree = Tree::new(t.0.clone());
        tree.reveal(&outside);
        tree.reveal(&t.0);
        tree.reveal(Path::new("/"));
        assert_eq!(shape(&tree), ["a/"]);
    }

    #[test]
    fn reveal_matches_canonical_paths() {
        // On macOS the temp dir is behind a symlink (/var -> /private/var).
        let t = TempDir::new("reveal-canon");
        let file = t.file("a/f.txt");
        let mut tree = Tree::new(t.0.clone());
        tree.reveal(&fs::canonicalize(&file).unwrap());
        assert_eq!(shape(&tree), ["a/", "  f.txt"]);
    }

    #[test]
    fn refresh_picks_up_new_files_and_drops_deleted_folders() {
        let t = TempDir::new("refresh");
        let a = t.dir("a");
        let b = t.dir("a/b");
        t.file("a/b/x.txt");
        let mut tree = Tree::new(t.0.clone());
        tree.toggle(&a);
        tree.toggle(&b);
        assert_eq!(shape(&tree), ["a/", "  b/", "    x.txt"]);

        t.file("a/new.txt");
        t.file("top.txt");
        tree.refresh();
        assert_eq!(shape(&tree), ["a/", "  b/", "    x.txt", "  new.txt", "top.txt"]);

        fs::remove_dir_all(&b).unwrap();
        tree.refresh();
        assert_eq!(shape(&tree), ["a/", "  new.txt", "top.txt"]);
        assert!(!tree.is_expanded(&b));

        // A folder recreated with the same name starts closed.
        t.file("a/b/y.txt");
        tree.refresh();
        assert_eq!(shape(&tree), ["a/", "  b/", "  new.txt", "top.txt"]);
    }

    #[test]
    fn hidden_and_ignored_names_are_skipped() {
        let t = TempDir::new("ignored");
        t.dir(".git");
        t.file(".env");
        t.dir("__pycache__");
        t.dir("node_modules");
        t.dir("target");
        t.file("main.py");
        let tree = Tree::new(t.0.clone());
        assert_eq!(shape(&tree), ["main.py"]);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_folders_are_skipped_and_linked_files_shown() {
        let t = TempDir::new("symlink");
        let a = t.dir("a");
        t.file("a/f.txt");
        // A loop: a/loop -> a.
        std::os::unix::fs::symlink(&a, a.join("loop")).unwrap();
        std::os::unix::fs::symlink(t.0.join("a/f.txt"), t.0.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(t.0.join("missing"), t.0.join("broken")).unwrap();
        let mut tree = Tree::new(t.0.clone());
        tree.toggle(&a);
        assert_eq!(shape(&tree), ["a/", "  f.txt", "link.txt"]);
    }

    #[test]
    fn missing_or_unreadable_root_gives_an_empty_tree() {
        let t = TempDir::new("missing");
        let missing = t.0.join("does-not-exist");
        let mut tree = Tree::new(missing.clone());
        assert!(tree.is_empty());
        tree.refresh();
        tree.toggle(&missing);
        tree.reveal(&missing.join("x/y.txt"));
        assert!(tree.is_empty());
        assert_eq!(tree.root(), missing.as_path());

        // A file as root is no better.
        let file = t.file("plain.txt");
        assert!(Tree::new(file).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_folder_shows_no_children() {
        use std::os::unix::fs::PermissionsExt;
        let t = TempDir::new("noperm");
        let locked = t.dir("locked");
        t.file("locked/secret.txt");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let mut tree = Tree::new(t.0.clone());
        tree.toggle(&locked);
        let readable = fs::read_dir(&locked).is_ok(); // true when running as root
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if !readable {
            assert_eq!(shape(&tree), ["locked/"]);
            assert!(tree.rows()[0].expanded);
        }
    }
}
