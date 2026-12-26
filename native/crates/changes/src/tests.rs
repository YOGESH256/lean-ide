//! Tests against a real git. Each one makes a repository of its own in the system's temporary
//! folder and removes it afterwards; no other repository is touched, and nothing leaves the
//! computer. Where git is not installed they are skipped, with a note.

use super::*;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A fresh folder for one test, removed when the test is over.
struct Folder(PathBuf);

impl Folder {
    /// An empty folder. None, with a note, when there is no git to test against.
    fn new(test: &str) -> Option<Folder> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        // Spelled out in full (on a Mac the temporary folder is reached through a link),
        // because that is how git names the folders it reports.
        let temp = std::env::temp_dir().canonicalize().expect("no temporary folder");
        if git::ask(&temp, &[OsStr::new("--version")], &mut |_| {}) == Err(Problem::NoGit) {
            println!("skipped: git is not installed");
            return None;
        }
        let path = temp.join(format!("lean-changes-test-{}-{}-{test}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Some(Folder(path))
    }

    /// A folder with a new repository in it, on a branch called "main", and a made-up person
    /// to make commits as.
    fn repo(test: &str) -> Option<Folder> {
        let folder = Folder::new(test)?;
        folder.git(&["init", "--quiet"]);
        // Not `init --initial-branch`: that needs a newer git than this does.
        folder.git(&["symbolic-ref", "HEAD", "refs/heads/main"]);
        folder.person();
        Some(folder)
    }

    fn person(&self) {
        self.git(&["config", "user.name", "Test Person"]);
        self.git(&["config", "user.email", "test@example.invalid"]);
        // Files stay byte for byte as the tests write them, on every system.
        self.git(&["config", "core.autocrlf", "false"]);
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// Runs git here, the way the crate itself runs it, and returns what it printed.
    fn git(&self, args: &[&str]) -> String {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        let mut printed = Vec::new();
        if let Err(problem) = git::ask(&self.0, &args, &mut |bytes| printed.extend_from_slice(bytes)) {
            panic!("git {args:?} failed: {problem}");
        }
        String::from_utf8_lossy(&printed).into_owned()
    }

    /// Runs git here as a person would in a terminal, for what the crate itself never does:
    /// copying a repository and fetching from one. (The crate's own git is kept from reaching
    /// any other repository.)
    fn git_by_hand(&self, args: &[&str]) {
        let done = std::process::Command::new("git").args(args).current_dir(&self.0).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
        assert!(done.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&done.stderr));
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    /// Commits everything as it is now.
    fn commit(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "--message", message]);
    }

    fn status(&self) -> Status {
        status(&self.0).expect("status failed")
    }

    /// The files of one group as short text: "M a.txt".
    fn group(&self, group: Group) -> Vec<String> {
        self.status().group(group).map(|(_, entry, change)| format!("{} {}", change.letter(), entry.path.to_string_lossy())).collect()
    }

    /// The entry of a file, which must be among the changes.
    fn entry(&self, name: &str) -> Entry {
        self.status().entries.into_iter().find(|entry| entry.path == Path::new(name)).unwrap_or_else(|| panic!("{name} is not among the changes"))
    }

    fn diff(&self, name: &str, staged: bool) -> Diff {
        diff(&self.0, &self.entry(name), staged).expect("diff failed")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The lines of one kind, as text.
fn of_kind(diff: &Diff, kind: LineKind) -> Vec<&str> {
    diff.lines.iter().filter(|line| line.kind == kind).map(|line| line.text.as_str()).collect()
}

const FIVE_LINES: &str = "one\ntwo\nthree\nfour\nfive\n";

// ---- status ----

#[test]
fn a_repository_where_nothing_changed_is_clean() {
    let Some(repo) = Folder::repo("clean") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    let status = repo.status();
    assert!(status.is_clean());
    assert!(status.rows().is_empty());
    assert_eq!(status.top, repo.path());
}

#[test]
fn a_changed_file_is_under_changes_and_a_staged_one_under_staged() {
    let Some(repo) = Folder::repo("changed") else { return };
    repo.write("changed.txt", FIVE_LINES);
    repo.write("staged.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("changed.txt", "one\n");
    repo.write("staged.txt", "one\n");
    repo.git(&["add", "staged.txt"]);
    assert_eq!(repo.group(Group::Changed), ["M changed.txt"]);
    assert_eq!(repo.group(Group::Staged), ["M staged.txt"]);
    assert!(repo.group(Group::New).is_empty());
}

#[test]
fn a_file_with_staged_and_further_changes_is_in_both_groups() {
    let Some(repo) = Folder::repo("both") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("a.txt", "one\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", "one\nmore\n");
    assert_eq!(repo.group(Group::Staged), ["M a.txt"]);
    assert_eq!(repo.group(Group::Changed), ["M a.txt"]);
}

#[test]
fn a_new_file_is_under_new_files_also_inside_a_new_folder() {
    let Some(repo) = Folder::repo("new") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("new.txt", "hello\n");
    repo.write("new folder/inside.txt", "hello\n");
    assert_eq!(repo.group(Group::New), ["? new folder/inside.txt", "? new.txt"]);
    assert!(repo.group(Group::Changed).is_empty() && repo.group(Group::Staged).is_empty());
}

#[test]
fn a_deleted_file_is_reported_as_deleted() {
    let Some(repo) = Folder::repo("deleted") else { return };
    repo.write("gone.txt", FIVE_LINES);
    repo.write("removed.txt", FIVE_LINES);
    repo.commit("first");
    fs::remove_file(repo.path().join("gone.txt")).unwrap();
    repo.git(&["rm", "--quiet", "removed.txt"]);
    assert_eq!(repo.group(Group::Changed), ["D gone.txt"]);
    assert_eq!(repo.group(Group::Staged), ["D removed.txt"]);
    assert!(!repo.entry("gone.txt").unstaged.unwrap().has_file());
}

#[test]
fn a_renamed_file_shows_its_new_name() {
    let Some(repo) = Folder::repo("renamed") else { return };
    repo.write("old name.txt", FIVE_LINES);
    repo.commit("first");
    repo.git(&["mv", "old name.txt", "new name.txt"]);
    assert_eq!(repo.group(Group::Staged), ["R new name.txt"]);
    assert_eq!(repo.entry("new name.txt").was, Some(PathBuf::from("old name.txt")));
    // The old name is not a row of its own.
    assert_eq!(repo.status().entries.len(), 1);
}

#[test]
fn names_with_a_space_an_apostrophe_and_other_letters_survive() {
    let Some(repo) = Folder::repo("names") else { return };
    let names = ["with space.txt", "it's.txt", "ünï cödé.txt", "日本語/ファイル.txt", "dollar $HOME.txt"];
    for name in names {
        repo.write(name, "first\n");
    }
    let mut found: Vec<String> = repo.status().group(Group::New).map(|(_, entry, _)| entry.path.to_string_lossy().into_owned()).collect();
    let mut wanted: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    found.sort();
    wanted.sort();
    assert_eq!(found, wanted);

    // The names also go back to git unharmed: each file can be staged, read and unstaged.
    for name in names {
        let entry = repo.entry(name);
        assert_eq!(of_kind(&diff(repo.path(), &entry, false).unwrap(), LineKind::Added), ["first"], "{name}");
        stage(repo.path(), &entry).unwrap();
        assert_eq!(repo.entry(name).staged, Some(Change::Added), "{name}");
        assert_eq!(of_kind(&repo.diff(name, true), LineKind::Added), ["first"], "{name}");
        unstage(repo.path(), &repo.entry(name)).unwrap();
        assert_eq!(repo.entry(name).unstaged, Some(Change::New), "{name}");
    }
}

/// On Unix a file name may hold a quote and a star, which mean something to shells and to git.
#[cfg(unix)]
#[test]
fn a_star_or_a_quote_in_a_name_means_that_one_file_only() {
    let Some(repo) = Folder::repo("star") else { return };
    for name in ["*.txt", "plain.txt", "quo\"te.txt"] {
        repo.write(name, "old\n");
    }
    repo.commit("first");
    repo.write("*.txt", "starred\n");
    repo.write("plain.txt", "plain\n");
    repo.write("quo\"te.txt", "quoted\n");

    // Read as a pattern, "*.txt" would be every text file.
    assert_eq!(of_kind(&repo.diff("*.txt", false), LineKind::Added), ["starred"]);
    assert_eq!(of_kind(&repo.diff("quo\"te.txt", false), LineKind::Added), ["quoted"]);
    stage(repo.path(), &repo.entry("*.txt")).unwrap();
    assert_eq!(repo.group(Group::Staged), ["M *.txt"]);
    unstage(repo.path(), &repo.entry("*.txt")).unwrap();
    assert!(repo.group(Group::Staged).is_empty());
    assert_eq!(repo.group(Group::Changed).len(), 3);
}

#[test]
fn the_branch_and_how_far_it_is_ahead_and_behind_are_read() {
    let Some(origin) = Folder::repo("origin") else { return };
    origin.write("a.txt", FIVE_LINES);
    origin.commit("first");
    // A copy that follows the first repository. Both are folders of this test.
    let Some(copy) = Folder::new("copy") else { return };
    copy.git_by_hand(&["clone", "--quiet", &origin.path().to_string_lossy(), "."]);
    copy.person();

    let status = copy.status();
    assert_eq!(status.head, Head::Branch("main".into()));
    assert_eq!(status.upstream.as_deref(), Some("origin/main"));
    assert_eq!((status.ahead, status.behind), (0, 0));
    assert_eq!(status.standing(), "");

    copy.commit("second, here");
    copy.commit("third, here");
    origin.commit("second, there");
    copy.git_by_hand(&["fetch", "--quiet"]);
    let status = copy.status();
    assert_eq!((status.ahead, status.behind), (2, 1));
    assert_eq!(status.standing(), "2 ahead, 1 behind");

    // The first repository follows nothing.
    assert_eq!((origin.status().upstream, origin.status().ahead), (None, 0));
}

#[test]
fn a_repository_without_any_commit_is_on_an_unborn_branch() {
    let Some(repo) = Folder::repo("unborn") else { return };
    let status = repo.status();
    assert_eq!(status.head, Head::Unborn("main".into()));
    assert!(status.is_clean());
    repo.write("a.txt", FIVE_LINES);
    repo.git(&["add", "a.txt"]);
    assert_eq!(repo.group(Group::Staged), ["A a.txt"]);
}

#[test]
fn a_detached_head_is_named_by_its_commit() {
    let Some(repo) = Folder::repo("detached") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.git(&["checkout", "--quiet", "--detach"]);
    let commit = repo.git(&["rev-parse", "HEAD"]);
    assert_eq!(repo.status().head, Head::Detached(commit[..7].to_string()));
}

#[test]
fn a_folder_that_is_no_repository_says_so() {
    let Some(folder) = Folder::new("no-repository") else { return };
    folder.write("a.txt", FIVE_LINES);
    assert_eq!(status(folder.path()), Err(Problem::NotARepository));
    assert_eq!(Problem::NotARepository.to_string(), "This folder is not a git repository");
    let found = look(folder.path(), None, None);
    assert_eq!((found.status, found.picked), (Err(Problem::NotARepository), Picked::Nothing));
}

#[test]
fn a_folder_inside_a_repository_reports_the_whole_repository() {
    let Some(repo) = Folder::repo("inside") else { return };
    repo.write("top.txt", FIVE_LINES);
    repo.write("deep/down/inner.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("top.txt", "one\n");
    repo.write("deep/down/inner.txt", "one\n");
    let status = status(&repo.path().join("deep").join("down")).unwrap();
    assert_eq!(status.top, repo.path());
    let paths: Vec<_> = status.entries.iter().map(|entry| entry.path.to_string_lossy().into_owned()).collect();
    assert_eq!(paths, ["deep/down/inner.txt", "top.txt"]);
    // Counted from the top, the paths lead to the files.
    assert!(status.entries.iter().all(|entry| status.top.join(&entry.path).is_file()));
}

#[test]
fn a_conflict_is_in_a_group_of_its_own_with_both_sides_in_its_diff() {
    let Some(repo) = Folder::repo("conflict") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.git(&["checkout", "--quiet", "-b", "side"]);
    repo.write("a.txt", "one\ntwo from the side\nthree\nfour\nfive\n");
    repo.commit("side");
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write("a.txt", "one\ntwo from main\nthree\nfour\nfive\n");
    repo.commit("main");
    // The merge stops with a conflict, which git reports as a failure.
    let _ = git::ask(repo.path(), &["merge", "--quiet", "side"].map(OsStr::new), &mut |_| {});

    assert_eq!(repo.group(Group::Conflicts), ["! a.txt"]);
    assert!(repo.group(Group::Changed).is_empty() && repo.group(Group::Staged).is_empty());
    let diff = repo.diff("a.txt", false);
    let added = of_kind(&diff, LineKind::Added);
    assert!(added.contains(&"two from main") && added.contains(&"two from the side"), "{added:?}");
    assert_eq!(diff.first_change, Some(2));
}

#[test]
fn looking_does_not_write_to_the_repository() {
    let Some(repo) = Folder::repo("no-lock") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    // The same text with another date: git's notes about the file are out of date now, and a
    // plain `git status` would lock the repository to bring them up to date. (An older date,
    // not just "written again": git does not trust a date as fresh as its own notes.)
    let file = fs::File::options().write(true).open(repo.path().join("a.txt")).unwrap();
    file.set_modified(SystemTime::now() - std::time::Duration::from_secs(1000)).unwrap();
    drop(file);
    let index = repo.path().join(".git").join("index");
    let before = fs::read(&index).unwrap();
    assert!(repo.status().is_clean());
    let _ = look(repo.path(), None, None);
    assert_eq!(fs::read(&index).unwrap(), before);
    assert!(!repo.path().join(".git").join("index.lock").exists());
}

// ---- stage and unstage ----

#[test]
fn staging_and_unstaging_move_a_changed_file_between_the_groups() {
    let Some(repo) = Folder::repo("stage") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("a.txt", "one\n");

    stage(repo.path(), &repo.entry("a.txt")).unwrap();
    assert_eq!((repo.group(Group::Staged), repo.group(Group::Changed)), (vec!["M a.txt".to_string()], vec![]));
    unstage(repo.path(), &repo.entry("a.txt")).unwrap();
    assert_eq!((repo.group(Group::Staged), repo.group(Group::Changed)), (vec![], vec!["M a.txt".to_string()]));
    // The file itself was never touched.
    assert_eq!(repo.read("a.txt"), "one\n");
}

#[test]
fn staging_and_unstaging_move_a_new_file_between_the_groups() {
    let Some(repo) = Folder::repo("stage-new") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("new.txt", "hello\n");

    stage(repo.path(), &repo.entry("new.txt")).unwrap();
    assert_eq!((repo.group(Group::Staged), repo.group(Group::New)), (vec!["A new.txt".to_string()], vec![]));
    unstage(repo.path(), &repo.entry("new.txt")).unwrap();
    assert_eq!((repo.group(Group::Staged), repo.group(Group::New)), (vec![], vec!["? new.txt".to_string()]));
    assert_eq!(repo.read("new.txt"), "hello\n");
}

#[test]
fn a_file_can_be_unstaged_in_a_repository_without_any_commit() {
    let Some(repo) = Folder::repo("stage-unborn") else { return };
    repo.write("new.txt", "hello\n");
    stage(repo.path(), &repo.entry("new.txt")).unwrap();
    // Changed again after it was staged: git is wary of that, and must still do it.
    repo.write("new.txt", "hello\nagain\n");
    assert_eq!(repo.group(Group::Staged), ["A new.txt"]);
    unstage(repo.path(), &repo.entry("new.txt")).unwrap();
    assert!(repo.group(Group::Staged).is_empty());
    assert_eq!(repo.group(Group::New), ["? new.txt"]);
    assert_eq!(repo.read("new.txt"), "hello\nagain\n");
}

#[test]
fn a_deletion_can_be_staged_and_unstaged() {
    let Some(repo) = Folder::repo("stage-deleted") else { return };
    repo.write("gone.txt", FIVE_LINES);
    repo.commit("first");
    fs::remove_file(repo.path().join("gone.txt")).unwrap();

    stage(repo.path(), &repo.entry("gone.txt")).unwrap();
    assert_eq!((repo.group(Group::Staged), repo.group(Group::Changed)), (vec!["D gone.txt".to_string()], vec![]));
    unstage(repo.path(), &repo.entry("gone.txt")).unwrap();
    assert_eq!((repo.group(Group::Staged), repo.group(Group::Changed)), (vec![], vec!["D gone.txt".to_string()]));
    assert!(!repo.path().join("gone.txt").exists());
}

#[test]
fn unstaging_a_renamed_file_unstages_both_of_its_names() {
    let Some(repo) = Folder::repo("stage-renamed") else { return };
    repo.write("old.txt", FIVE_LINES);
    repo.commit("first");
    repo.git(&["mv", "old.txt", "new.txt"]);
    unstage(repo.path(), &repo.entry("new.txt")).unwrap();
    assert!(repo.group(Group::Staged).is_empty());
    assert_eq!(repo.group(Group::Changed), ["D old.txt"]);
    assert_eq!(repo.group(Group::New), ["? new.txt"]);
    assert_eq!(repo.read("new.txt"), FIVE_LINES);
}

#[test]
fn unstaging_a_copied_file_leaves_the_file_it_was_copied_from_alone() {
    let Some(repo) = Folder::repo("stage-copied") else { return };
    // With this setting git reports a new file that is like a changed one as a copy of it,
    // and names both.
    repo.git(&["config", "status.renames", "copies"]);
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("b.txt", FIVE_LINES);
    repo.write("a.txt", &format!("{FIVE_LINES}six\n"));
    repo.git(&["add", "a.txt", "b.txt"]);
    let copy = repo.entry("b.txt");
    assert_eq!(copy.was.as_deref(), Some(Path::new("a.txt")), "git did not report a copy: {copy:?}");
    unstage(repo.path(), &copy).unwrap();
    // Only the copy is taken out. Its source is still staged as changed, not as deleted.
    assert_eq!(repo.group(Group::Staged), ["M a.txt"]);
    assert_eq!(repo.group(Group::New), ["? b.txt"]);
    assert!(repo.group(Group::Changed).is_empty());
}

#[cfg(unix)]
#[test]
fn a_program_the_folder_itself_names_is_not_started_until_the_person_allows_it() {
    use std::os::unix::fs::PermissionsExt;
    let Some(repo) = Folder::repo("planted") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.write(".gitattributes", "*.txt filter=planted\n");
    repo.commit("first");
    // What an unpacked archive can bring along in its .git folder: a "filter" that every text
    // file is run through whenever git compares or stages it, marked as required, and a "hook"
    // that is run whenever git writes down what is staged. Each leaves a file behind when it
    // runs. The filter also changes what goes through it (to capital letters), the way a real
    // one encrypts.
    let ran = |name: &str| repo.path().join(name).exists();
    let hook = repo.path().join(".git/hooks/post-index-change");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, format!("#!/bin/sh\ntouch \"{}/HOOK-RAN\"\n", repo.path().display())).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    repo.write("a.txt", &format!("{FIVE_LINES}six\n"));
    // The changed file as git reports it, taken while git still answers without a question.
    let entry = repo.entry("a.txt");
    repo.git(&["config", "filter.planted.required", "true"]);
    let program = format!("sh -c 'touch \"{}/FILTER-RAN\"; tr a-z A-Z'", repo.path().display());
    repo.git(&["config", "filter.planted.clean", &program]);

    // Looking, reading what changed and staging: each is refused with the question, and says
    // what would run. Nothing was started.
    let asked = status(repo.path()).unwrap_err();
    let Problem::Asks { top, programs, mark } = &asked else { panic!("git was asked without a question: {asked:?}") };
    assert_eq!(top, repo.path());
    assert_eq!(programs, &[format!("{program}   (for files marked \"planted\", on their way into the repository)")]);
    assert_eq!(look(repo.path(), None, None).status.unwrap_err(), asked);
    assert_eq!(stage(repo.path(), &entry).unwrap_err(), asked);
    assert!(!ran("FILTER-RAN") && !ran("HOOK-RAN"), "a planted program was started before anyone allowed it");

    // An answer for other settings is no answer for these.
    trust(repo.path(), "something else");
    assert_eq!(status(repo.path()).unwrap_err(), asked);

    // Allowed: git works as the repository says. Staging runs the file through the filter,
    // so what is stored is what the filter made of it, not the file as it lies on disk.
    trust(repo.path(), mark);
    assert_eq!(repo.group(Group::Changed), ["M a.txt"]);
    stage(repo.path(), &repo.entry("a.txt")).unwrap();
    assert!(ran("FILTER-RAN"));
    assert_eq!(repo.git(&["show", ":a.txt"]), format!("{FIVE_LINES}six\n").to_uppercase());
    // The hook is still not started: nothing here needs hooks, allowed or not.
    assert!(!ran("HOOK-RAN"));

    // The settings change (another program under the same name): it is asked again.
    let plain = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(repo.path()).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    plain(&["config", "filter.planted.clean", "cat"]);
    assert!(matches!(status(repo.path()), Err(Problem::Asks { mark: other, .. }) if other != *mark));

    // The same git without the guards starts the hook: the test would notice if it stopped
    // proving anything.
    repo.write("a.txt", "something new to stage\n");
    plain(&["add", "a.txt"]);
    assert!(ran("HOOK-RAN"), "git itself did not start the planted hook");
}

#[cfg(unix)]
#[test]
fn a_repository_that_says_its_missing_pieces_are_elsewhere_fetches_nothing() {
    let Some(repo) = Folder::repo("fetches") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    // What an unpacked archive can bring along: a piece of the history is not there, and the
    // settings say it is to be fetched from another place, with this program. git would start
    // the program the moment it needs the piece, which reading what changed in a file does.
    let piece = repo.git(&["rev-parse", "HEAD:a.txt"]).trim().to_string();
    fs::remove_file(repo.path().join(".git/objects").join(&piece[..2]).join(&piece[2..])).unwrap();
    repo.write("a.txt", &format!("{FIVE_LINES}six\n"));
    let entry = repo.entry("a.txt");
    repo.git(&["config", "core.repositoryformatversion", "1"]);
    repo.git(&["config", "extensions.partialClone", "origin"]);
    repo.git(&["config", "remote.origin.url", &repo.path().join("elsewhere").to_string_lossy()]);
    repo.git(&["config", "remote.origin.promisor", "true"]);
    repo.git(&["config", "remote.origin.uploadpack", &format!("touch \"{}/FETCH-RAN\"; false", repo.path().display())]);
    let ran = || repo.path().join("FETCH-RAN").exists();

    // Looking and reading what changed: the piece is missing, which may be said, but nothing
    // is fetched and no program is started.
    let _ = status(repo.path());
    let _ = diff(repo.path(), &entry, false);
    let _ = look(repo.path(), None, None);
    assert!(!ran(), "the program the folder names for fetching was started");

    // The same git without the guards starts it: the test would notice if it stopped
    // proving anything.
    let _ = std::process::Command::new("git").args(["diff", "--", "a.txt"]).current_dir(repo.path()).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(ran(), "git itself did not start the planted program");
}

#[test]
fn only_the_filters_a_folder_names_itself_are_asked_about() {
    // git's list, with where each setting comes from: the person's own filter (for all their
    // repositories) is theirs; the folder's are found, with the program each names.
    let scoped = b"global\0filter.lfs.clean\ngit-lfs clean -- %f\0global\0filter.lfs.process\ngit-lfs filter-process\0local\0filter.planted.clean\nsh evil.sh\0worktree\0filter.with a.dot and space.process\nsomething\0";
    assert_eq!(git::filters_of(scoped, true), [("filter.planted.clean".to_string(), "sh evil.sh".to_string()), ("filter.with a.dot and space.process".to_string(), "something".to_string())]);
    // The same name set by the folder too: the folder's program would win, so it is asked about.
    assert_eq!(git::filters_of(b"global\0filter.lfs.clean\ngit-lfs clean\0local\0filter.lfs.clean\nother\0", true), [("filter.lfs.clean".to_string(), "other".to_string())]);
    // A git that cannot say where a setting comes from: none is taken on trust.
    assert_eq!(git::filters_of(b"filter.lfs.clean\ngit-lfs clean\0filter.planted.clean\nx\0", false).len(), 2);
    // A setting that names no program starts none.
    assert!(git::filters_of(b"local\0filter.off.clean\n\0local\0filter.off.smudge\0", true).is_empty());
    assert!(git::filters_of(b"", true).is_empty());
}

#[test]
fn a_failed_command_reports_what_git_said() {
    let Some(repo) = Folder::repo("failure") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    let missing = Entry { path: "not there.txt".into(), was: None, staged: None, unstaged: Some(Change::New), ids: String::new() };
    let Err(Problem::Failed(why)) = stage(repo.path(), &missing) else { panic!("staging a file that is not there went through") };
    assert!(why.starts_with("git: ") && why.contains("not there.txt"), "{why}");
}

// ---- diff ----

#[test]
fn the_diff_of_a_changed_file_has_its_added_and_removed_lines_and_the_first_changed_line() {
    let Some(repo) = Folder::repo("diff") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("a.txt", "one\nTWO\nthree\nfour\nfive\nsix\n");
    let diff = repo.diff("a.txt", false);
    assert_eq!(of_kind(&diff, LineKind::Removed), ["two"]);
    assert_eq!(of_kind(&diff, LineKind::Added), ["TWO", "six"]);
    assert_eq!(of_kind(&diff, LineKind::Context), ["one", "three", "four", "five"]);
    assert_eq!(of_kind(&diff, LineKind::Hunk).len(), 1);
    assert_eq!(diff.first_change, Some(2));
    assert!(!diff.binary && diff.more == 0);
}

#[test]
fn what_is_staged_and_what_is_not_are_two_diffs() {
    let Some(repo) = Folder::repo("diff-staged") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("a.txt", "ONE\ntwo\nthree\nfour\nfive\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", "ONE\ntwo\nthree\nfour\nFIVE\n");

    let staged = repo.diff("a.txt", true);
    assert_eq!((of_kind(&staged, LineKind::Removed), of_kind(&staged, LineKind::Added)), (vec!["one"], vec!["ONE"]));
    assert_eq!(staged.first_change, Some(1));
    let unstaged = repo.diff("a.txt", false);
    assert_eq!((of_kind(&unstaged, LineKind::Removed), of_kind(&unstaged, LineKind::Added)), (vec!["five"], vec!["FIVE"]));
    assert_eq!(unstaged.first_change, Some(5));
}

#[test]
fn the_diff_of_a_new_file_is_all_added() {
    let Some(repo) = Folder::repo("diff-new") else { return };
    repo.write("new.txt", "alpha\nbeta\n\ngamma");
    let diff = repo.diff("new.txt", false);
    assert_eq!(diff.lines.iter().map(|line| (line.kind, line.text.as_str())).collect::<Vec<_>>(), [(LineKind::Added, "alpha"), (LineKind::Added, "beta"), (LineKind::Added, ""), (LineKind::Added, "gamma")]);
    assert_eq!(diff.first_change, Some(1));

    // Staged, git itself writes the diff: the same lines.
    stage(repo.path(), &repo.entry("new.txt")).unwrap();
    let staged = repo.diff("new.txt", true);
    assert_eq!(of_kind(&staged, LineKind::Added), ["alpha", "beta", "", "gamma"]);
    assert!(of_kind(&staged, LineKind::Removed).is_empty() && of_kind(&staged, LineKind::Context).is_empty());
    assert_eq!(staged.first_change, Some(1));
}

#[test]
fn the_diff_of_a_deleted_file_is_all_removed() {
    let Some(repo) = Folder::repo("diff-deleted") else { return };
    repo.write("gone.txt", "one\ntwo\n");
    repo.commit("first");
    fs::remove_file(repo.path().join("gone.txt")).unwrap();
    let diff = repo.diff("gone.txt", false);
    assert_eq!(of_kind(&diff, LineKind::Removed), ["one", "two"]);
    assert!(of_kind(&diff, LineKind::Added).is_empty());
}

#[test]
fn the_diff_of_a_renamed_file_shows_only_what_changed_in_it() {
    let Some(repo) = Folder::repo("diff-renamed") else { return };
    repo.write("old.txt", "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n");
    repo.commit("first");
    repo.git(&["mv", "old.txt", "new.txt"]);
    let entry = repo.entry("new.txt");
    let same = repo.diff("new.txt", true);
    assert!(same.lines.is_empty());
    assert_eq!(same.instead(&entry, Group::Staged), Some("Renamed; the text is the same"));

    repo.write("new.txt", "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven\n");
    repo.git(&["add", "new.txt"]);
    let changed = repo.diff("new.txt", true);
    assert_eq!(of_kind(&changed, LineKind::Added), ["eleven"]);
    assert!(of_kind(&changed, LineKind::Removed).is_empty());
    assert_eq!(changed.first_change, Some(11));
}

#[test]
fn a_binary_file_says_that_it_is_binary() {
    let Some(repo) = Folder::repo("diff-binary") else { return };
    fs::write(repo.path().join("tracked.bin"), [0u8, 1, 2, 3]).unwrap();
    repo.commit("first");
    fs::write(repo.path().join("tracked.bin"), [0u8, 9, 9, 9, 9]).unwrap();
    fs::write(repo.path().join("new.bin"), [7u8, 0, 7]).unwrap();
    for name in ["tracked.bin", "new.bin"] {
        let diff = repo.diff(name, false);
        assert!(diff.binary && diff.lines.is_empty(), "{name}: {diff:?}");
        assert_eq!(diff.instead(&repo.entry(name), Group::Changed), Some("Binary file"));
        assert_eq!(diff.first_change, None);
    }
}

#[test]
fn an_empty_new_file_has_no_lines_and_says_so() {
    let Some(repo) = Folder::repo("diff-empty") else { return };
    repo.write("empty.txt", "");
    let diff = repo.diff("empty.txt", false);
    assert!(diff.lines.is_empty() && !diff.binary);
    assert_eq!(diff.instead(&repo.entry("empty.txt"), Group::New), Some("An empty file"));
    assert_eq!(diff.first_change, None);
}

#[test]
fn a_huge_new_file_is_kept_only_in_part_and_the_rest_is_counted() {
    let Some(repo) = Folder::repo("diff-huge") else { return };
    let text: String = (0..KEEP_LINES + 1234).map(|number| format!("line {number}\n")).collect();
    repo.write("huge.txt", &text);
    let diff = repo.diff("huge.txt", false);
    assert_eq!((diff.lines.len(), diff.more), (KEEP_LINES, 1234));

    // The same when git writes the diff, where the header above the lines is one line more.
    repo.commit("first");
    repo.write("huge.txt", "");
    let diff = repo.diff("huge.txt", false);
    assert_eq!((diff.lines.len(), diff.more), (KEEP_LINES, 1235));
}

// ---- one look ----

#[test]
fn a_look_reads_the_diff_of_the_picked_row_and_reads_it_again_only_when_it_changed() {
    let Some(repo) = Folder::repo("look") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.write("b.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("a.txt", "one\n");
    repo.write("b.txt", "one\n");
    let pick = Pick { group: Group::Changed, path: "a.txt".into() };

    let Picked::Read { pick: found, mark, diff } = look(repo.path(), Some(&pick), None).picked else { panic!("the diff was not read") };
    assert_eq!(found, pick);
    assert_eq!(of_kind(&diff.unwrap(), LineKind::Removed), ["two", "three", "four", "five"]);

    // Nothing changed: the diff in hand still holds. Another file changing makes no difference.
    assert_eq!(look(repo.path(), Some(&pick), Some(&mark)).picked, Picked::Same);
    repo.write("b.txt", "one\ntwo\n");
    assert_eq!(look(repo.path(), Some(&pick), Some(&mark)).picked, Picked::Same);
    // Without a mark it is read in any case.
    assert!(matches!(look(repo.path(), Some(&pick), None).picked, Picked::Read { .. }));

    // The file changed: read again.
    repo.write("a.txt", "one\nand something much longer than before\n");
    let Picked::Read { diff, .. } = look(repo.path(), Some(&pick), Some(&mark)).picked else { panic!("the changed file was not read again") };
    assert_eq!(of_kind(&diff.unwrap(), LineKind::Added), ["and something much longer than before"]);
}

#[test]
fn a_picked_file_is_followed_when_it_moves_to_another_group() {
    let Some(repo) = Folder::repo("look-follow") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("a.txt", "one\n");
    let pick = Pick { group: Group::Changed, path: "a.txt".into() };
    let Picked::Read { mark, .. } = look(repo.path(), Some(&pick), None).picked else { panic!("the diff was not read") };

    stage(repo.path(), &repo.entry("a.txt")).unwrap();
    let Picked::Read { pick: moved, mark: staged_mark, diff } = look(repo.path(), Some(&pick), Some(&mark)).picked else { panic!("the staged file was not followed") };
    assert_eq!(moved, Pick { group: Group::Staged, path: "a.txt".into() });
    assert_eq!(of_kind(&diff.unwrap(), LineKind::Removed), ["two", "three", "four", "five"]);
    assert_eq!(look(repo.path(), Some(&moved), Some(&staged_mark)).picked, Picked::Same);

    // Staged again with other text: the row looks the same, and its diff is still read anew.
    repo.write("a.txt", "one\ntwo\n");
    repo.git(&["add", "a.txt"]);
    let Picked::Read { diff, .. } = look(repo.path(), Some(&moved), Some(&staged_mark)).picked else { panic!("the newly staged text was not read") };
    assert_eq!(of_kind(&diff.unwrap(), LineKind::Removed), ["three", "four", "five"]);
}

#[test]
fn a_picked_file_that_is_no_longer_changed_is_gone() {
    let Some(repo) = Folder::repo("look-gone") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("a.txt", "one\n");
    let pick = Pick { group: Group::Changed, path: "a.txt".into() };
    assert!(matches!(look(repo.path(), Some(&pick), None).picked, Picked::Read { .. }));
    repo.commit("second");
    let found = look(repo.path(), Some(&pick), None);
    assert_eq!(found.picked, Picked::Gone);
    assert!(found.status.unwrap().is_clean());
}

// ---- the past of a file ----

impl Folder {
    fn history(&self, name: &str) -> History {
        history(&self.0.join(name)).expect("the history could not be read")
    }

    /// The first lines of the messages in a file's history, newest first.
    fn subjects(&self, name: &str) -> Vec<String> {
        self.history(name).commits.into_iter().map(|commit| commit.subject).collect()
    }
}

#[test]
fn the_history_of_a_file_has_the_commits_that_changed_it_newest_first() {
    let Some(repo) = Folder::repo("history") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("Write a\n\nMore words about it.");
    repo.write("b.txt", FIVE_LINES);
    repo.commit("Write b");
    repo.write("a.txt", "one\nTWO\nthree\nfour\nfive\n");
    repo.commit("Shout");

    let found = repo.history("a.txt");
    assert_eq!(repo.subjects("a.txt"), ["Shout", "Write a"]);
    assert_eq!((found.top.as_path(), found.more, &found.uncommitted), (repo.path(), false, &None));
    let newest = &found.commits[0];
    assert_eq!(newest.id, repo.git(&["rev-parse", "HEAD"]).trim());
    assert!(newest.id.starts_with(&newest.short) && newest.short.len() >= 4);
    assert_eq!((newest.author.as_str(), newest.did, found.commits[1].did), ("Test Person", Did::Changed, Did::Added));
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() as i64;
    assert!((now - newest.when).abs() < 600, "{} is not now", newest.when);
    // "26 December 2026, 17:09"
    assert!(newest.date.contains(" 20") && newest.date.contains(", ") && newest.date.contains(':'), "{}", newest.date);

    let diff = commit_diff(&found.top, newest).unwrap();
    assert_eq!((of_kind(&diff, LineKind::Removed), of_kind(&diff, LineKind::Added)), (vec!["two"], vec!["TWO"]));
    // The very first commit: all of the file is added.
    let diff = commit_diff(&found.top, &found.commits[1]).unwrap();
    assert_eq!(of_kind(&diff, LineKind::Added), ["one", "two", "three", "four", "five"]);
}

#[test]
fn a_file_is_followed_back_through_its_renames() {
    let Some(repo) = Folder::repo("history-renamed") else { return };
    repo.write("old name.txt", FIVE_LINES);
    repo.commit("first");
    fs::create_dir_all(repo.path().join("ünï")).unwrap();
    repo.git(&["mv", "old name.txt", "ünï/new.txt"]);
    repo.commit("only renamed");
    repo.git(&["mv", "ünï/new.txt", "last.txt"]);
    repo.write("last.txt", &format!("{FIVE_LINES}six\n"));
    repo.commit("renamed and changed");
    repo.write("last.txt", &format!("{FIVE_LINES}six\nseven\n"));
    repo.commit("changed");

    let found = repo.history("last.txt");
    let steps: Vec<_> = found.commits.iter().map(|commit| (commit.subject.as_str(), commit.did, commit.path.to_str().unwrap(), commit.was.as_ref().and_then(|was| was.to_str()))).collect();
    assert_eq!(
        steps,
        [
            ("changed", Did::Changed, "last.txt", None),
            ("renamed and changed", Did::Renamed, "last.txt", Some("ünï/new.txt")),
            ("only renamed", Did::Renamed, "ünï/new.txt", Some("old name.txt")),
            ("first", Did::Added, "old name.txt", None)
        ]
    );
    // A rename shows what changed in the text, not the whole file as new.
    let diff = commit_diff(&found.top, &found.commits[1]).unwrap();
    assert_eq!((of_kind(&diff, LineKind::Added), of_kind(&diff, LineKind::Removed).len()), (vec!["six"], 0));
    let diff = commit_diff(&found.top, &found.commits[2]).unwrap();
    assert_eq!(instead_of_commit(&diff, &found.commits[2]), Some("Renamed; the text is the same"));
}

#[test]
fn a_file_renamed_but_not_committed_yet_keeps_its_history() {
    let Some(repo) = Folder::repo("history-renaming") else { return };
    repo.write("old.txt", FIVE_LINES);
    repo.commit("first");
    repo.git(&["mv", "old.txt", "new.txt"]);
    let found = repo.history("new.txt");
    assert_eq!(repo.subjects("new.txt"), ["first"]);
    let entry = found.uncommitted.expect("the rename is not committed");
    assert_eq!(entry.was.as_deref(), Some(Path::new("old.txt")));
    let diff = uncommitted_diff(&found.top, &entry).unwrap();
    assert_eq!(instead_of_uncommitted(&diff, &entry), Some("Renamed; the text is the same"));
}

#[test]
fn what_is_not_committed_is_shown_whole_whether_it_is_staged_or_not() {
    let Some(repo) = Folder::repo("history-uncommitted") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.write("b.txt", FIVE_LINES);
    repo.commit("first");
    repo.write("a.txt", "ONE\ntwo\nthree\nfour\nfive\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", "ONE\ntwo\nthree\nfour\nFIVE\n");
    let found = repo.history("a.txt");
    let diff = uncommitted_diff(&found.top, &found.uncommitted.unwrap()).unwrap();
    assert_eq!((of_kind(&diff, LineKind::Removed), of_kind(&diff, LineKind::Added)), (vec!["one", "five"], vec!["ONE", "FIVE"]));
    // The changes of another file are not this one's.
    assert_eq!(repo.history("b.txt").uncommitted, None);
}

#[test]
fn a_file_that_was_never_committed_has_no_commits() {
    let Some(repo) = Folder::repo("history-new") else { return };
    // In a repository without any commit, staged or not.
    repo.write("a.txt", FIVE_LINES);
    assert!(repo.history("a.txt").commits.is_empty());
    repo.git(&["add", "a.txt"]);
    assert!(repo.history("a.txt").commits.is_empty());
    repo.commit("first");
    // Next to commits of other files; and one that git is told to ignore.
    repo.write("new.txt", "something else entirely\n");
    repo.write("ignored.log", "x\n");
    repo.write(".gitignore", "*.log\n");
    assert!(repo.history("new.txt").commits.is_empty() && repo.history("ignored.log").commits.is_empty());
}

#[test]
fn a_file_in_a_folder_that_is_no_repository_has_no_history_and_says_so() {
    let Some(folder) = Folder::new("history-no-repository") else { return };
    folder.write("a.txt", FIVE_LINES);
    assert_eq!(history(&folder.path().join("a.txt")), Err(Problem::NotARepository));
}

#[test]
fn a_file_deep_inside_is_found_by_its_way_from_the_top() {
    let Some(repo) = Folder::repo("history-deep") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.write("deep/down/a.txt", "another\n");
    repo.commit("both");
    repo.write("deep/down/a.txt", "another\nline\n");
    repo.commit("the deep one");
    assert_eq!(repo.subjects("deep/down/a.txt"), ["the deep one", "both"]);
    assert_eq!(repo.subjects("a.txt"), ["both"]);
}

#[cfg(unix)]
#[test]
fn the_history_of_a_file_with_a_star_in_its_name_is_that_one_files() {
    let Some(repo) = Folder::repo("history-star") else { return };
    repo.write("*.txt", "star\n");
    repo.commit("the star");
    repo.write("plain.txt", "plain\n");
    repo.commit("the plain one");
    assert_eq!(repo.subjects("*.txt"), ["the star"]);
}

#[test]
fn only_so_many_commits_are_listed_and_it_says_that_there_are_more() {
    let Some(repo) = Folder::repo("history-long") else { return };
    // Written in one go: three hundred times `git commit` would take a while.
    let write = |count: usize| {
        let mut stream = String::new();
        for number in 1..=count {
            let text = format!("version {number}\n");
            let subject = format!("commit {number}");
            stream.push_str(&format!("commit refs/heads/main\ncommitter Test Person <test@example.invalid> {} +0000\ndata {}\n{subject}\n", 1_600_000_000 + number, subject.len()));
            stream.push_str(&format!("M 644 inline a.txt\ndata {}\n{text}\n", text.len()));
        }
        repo.write("stream", &stream);
        let input = fs::File::open(repo.path().join("stream")).unwrap();
        let done = std::process::Command::new("git").args(["fast-import", "--quiet", "--force"]).current_dir(repo.path()).stdin(input).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    };
    write(KEEP_COMMITS);
    let found = repo.history("a.txt");
    assert_eq!((found.commits.len(), found.more), (KEEP_COMMITS, false));
    write(KEEP_COMMITS + 1);
    let found = repo.history("a.txt");
    assert_eq!((found.commits.len(), found.more), (KEEP_COMMITS, true));
    assert_eq!(found.commits[0].subject, format!("commit {}", KEEP_COMMITS + 1));
}

#[test]
fn reading_the_history_does_not_write_to_the_repository() {
    let Some(repo) = Folder::repo("history-no-lock") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    let file = fs::File::options().write(true).open(repo.path().join("a.txt")).unwrap();
    file.set_modified(SystemTime::now() - std::time::Duration::from_secs(1000)).unwrap();
    drop(file);
    let index = repo.path().join(".git").join("index");
    let before = fs::read(&index).unwrap();
    let found = repo.history("a.txt");
    commit_diff(&found.top, &found.commits[0]).unwrap();
    assert_eq!(fs::read(&index).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn reading_the_history_starts_no_program_that_the_folder_names() {
    use std::os::unix::fs::PermissionsExt;
    let Some(repo) = Folder::repo("history-planted") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.write(".gitattributes", "*.txt diff=planted filter=planted\n");
    repo.commit("first");
    repo.write("a.txt", &format!("{FIVE_LINES}six\n"));
    repo.commit("second");
    // A commit that says it is signed: git checks a signature with a program the settings name.
    // It changes the file too, or it would not be in the file's history.
    let parent = repo.git(&["rev-parse", "HEAD"]);
    repo.write("a.txt", &format!("{FIVE_LINES}six\nseven\n"));
    repo.git(&["add", "a.txt"]);
    let tree = repo.git(&["write-tree"]);
    let person = "Test Person <test@example.invalid> 1700000000 +0000";
    repo.write("signed", &format!("tree {}\nparent {}\nauthor {person}\ncommitter {person}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n nothing\n -----END PGP SIGNATURE-----\n\nsigned\n", tree.trim(), parent.trim()));
    let signed = repo.git(&["hash-object", "-t", "commit", "-w", "signed"]);
    repo.git(&["update-ref", "refs/heads/main", signed.trim()]);
    fs::remove_file(repo.path().join("signed")).unwrap();
    // And a change that is not committed.
    repo.write("a.txt", &format!("{FIVE_LINES}six\nseven\neight\n"));

    // One program for everything git can be told to start; it notes down what it was started as.
    let plant = |name: &str| {
        let path = repo.path().join(".git").join(format!("planted-{name}"));
        fs::write(&path, format!("#!/bin/sh\ntouch \"{}/.git/RAN-{name}\"\ncat 2>/dev/null </dev/null\n", repo.path().display())).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.to_string_lossy().into_owned()
    };
    let ran = || {
        let mut ran: Vec<String> = fs::read_dir(repo.path().join(".git")).unwrap().filter_map(|file| file.unwrap().file_name().into_string().ok()?.strip_prefix("RAN-").map(String::from)).collect();
        ran.sort();
        ran
    };
    let hooks = repo.path().join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    for hook in ["post-index-change", "pre-commit", "post-checkout", "reference-transaction"] {
        fs::rename(plant(hook), hooks.join(hook)).unwrap();
    }
    for (setting, name) in [("core.pager", "pager"), ("pager.log", "pager"), ("core.editor", "editor"), ("core.fsmonitor", "fsmonitor"), ("gpg.program", "signature"), ("diff.external", "compare"), ("diff.planted.command", "compare-one"), ("diff.planted.textconv", "textconv")] {
        repo.git(&["config", setting, &plant(name)]);
    }
    repo.git(&["config", "log.showSignature", "true"]);

    // Everything the history asks, for the file as it is and for every commit.
    let read_all = || {
        let found = repo.history("a.txt");
        assert_eq!(found.commits.iter().map(|commit| commit.subject.as_str()).collect::<Vec<_>>(), ["signed", "second", "first"]);
        assert_eq!(of_kind(&uncommitted_diff(&found.top, found.uncommitted.as_ref().unwrap()).unwrap(), LineKind::Added), ["eight"]);
        for (commit, line) in found.commits.iter().zip(["seven", "six", "five"]) {
            assert_eq!(of_kind(&commit_diff(&found.top, commit).unwrap(), LineKind::Added).last(), Some(&line));
        }
        found
    };
    let found = read_all();
    assert_eq!(ran(), [""; 0], "a planted program was started");

    // A filter cannot be switched off, so it is asked about: until then git is asked nothing.
    repo.git(&["config", "filter.planted.clean", &plant("filter")]);
    let asked = history(&repo.path().join("a.txt")).unwrap_err();
    let Problem::Asks { top, mark, .. } = &asked else { panic!("git was asked without a question: {asked:?}") };
    assert_eq!(top, repo.path());
    assert_eq!(commit_diff(&found.top, &found.commits[0]).unwrap_err(), asked);
    assert_eq!(uncommitted_diff(&found.top, found.uncommitted.as_ref().unwrap()).unwrap_err(), asked);
    assert_eq!(ran(), [""; 0], "a planted program was started before anyone allowed it");

    // The answer that is given for the Changes block counts here too. The filter may run then,
    // and still nothing else does.
    assert!(!is_trusted(top, mark));
    trust(top, mark);
    assert!(is_trusted(top, mark) && !is_trusted(top, "something else"));
    let found = history(&repo.path().join("a.txt")).unwrap();
    uncommitted_diff(&found.top, found.uncommitted.as_ref().unwrap()).unwrap();
    commit_diff(&found.top, &found.commits[0]).unwrap();
    assert_eq!(ran(), ["filter"]);

    // The same git without the guards starts them: the test would notice if it stopped
    // proving anything.
    let plain = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(repo.path()).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    plain(&["log", "-p", "--", "a.txt"]);
    plain(&["log", "-p", "--ext-diff", "--", "a.txt"]);
    plain(&["add", "a.txt"]);
    let ran = ran();
    for name in ["signature", "textconv", "compare-one", "fsmonitor", "post-index-change"] {
        assert!(ran.iter().any(|ran| ran == name), "git itself did not start the planted {name}: {ran:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_history_with_missing_pieces_fetches_nothing() {
    let Some(repo) = Folder::repo("history-fetches") else { return };
    repo.write("a.txt", FIVE_LINES);
    repo.commit("first");
    let piece = repo.git(&["rev-parse", "HEAD:a.txt"]).trim().to_string();
    repo.write("a.txt", &format!("{FIVE_LINES}six\n"));
    repo.commit("second");
    let found = repo.history("a.txt");
    // The text of the first commit is gone, and the settings name a program to fetch it with.
    fs::remove_file(repo.path().join(".git/objects").join(&piece[..2]).join(&piece[2..])).unwrap();
    repo.git(&["config", "core.repositoryformatversion", "1"]);
    repo.git(&["config", "extensions.partialClone", "origin"]);
    repo.git(&["config", "remote.origin.url", &repo.path().join("elsewhere").to_string_lossy()]);
    repo.git(&["config", "remote.origin.promisor", "true"]);
    repo.git(&["config", "remote.origin.uploadpack", &format!("touch \"{}/FETCH-RAN\"; false", repo.path().display())]);
    let ran = || repo.path().join("FETCH-RAN").exists();
    let _ = history(&repo.path().join("a.txt"));
    // The piece is missing, and that is said; nothing is fetched.
    assert!(matches!(commit_diff(&found.top, &found.commits[0]), Err(Problem::Failed(_))));
    assert!(!ran(), "the program the folder names for fetching was started");

    let _ = std::process::Command::new("git").args(["log", "-p", "--", "a.txt"]).current_dir(repo.path()).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(ran(), "git itself did not start the planted program");
}
