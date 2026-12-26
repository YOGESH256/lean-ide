//! Asking git: the one place that starts the program.
//!
//! git is run as a program, the way a person would run it, and what it prints is read. Its
//! arguments are handed over as a list, never as one line for a shell to take apart: a file
//! name with a space, a quote or a `$` in it is one argument and nothing else.

use crate::Problem;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long git gets for one answer. A repository on a disk that has gone away, or one so
/// large that a look takes this long, must not hold up every later look for good.
const TIME_LIMIT: Duration = Duration::from_secs(30);
/// How much of what git says on its error stream is kept: enough for the line that says why.
const SAID_ROOM: usize = 16 * 1024;
/// The longest an error line is shown.
const SAID_LINE: usize = 300;

/// Settings of the surroundings that point git at one particular repository. They are set while
/// git itself runs something (a hook, say). An app started from there would otherwise look at
/// that repository, whatever folder its window shows.
const POINTERS: [&str; 7] = ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY", "GIT_NAMESPACE", "GIT_PREFIX"];

/// Runs git in `folder` with these arguments. What it prints is handed to `take` as it comes,
/// so that an answer of any length can be read without being held in memory.
pub(crate) fn ask(folder: &Path, args: &[&OsStr], take: &mut dyn FnMut(&[u8])) -> Result<(), Problem> {
    let guards = guards(folder)?;
    let mut words: Vec<&OsStr> = guards.iter().map(OsString::as_os_str).collect();
    words.extend_from_slice(args);
    run("git", folder, &words, TIME_LIMIT, take)
}

/// A place where no file is: what a setting is pointed at so that it finds nothing.
const NOWHERE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };
/// The settings that name a program for git to run a file's content through.
const FILTERS: &str = r"^filter\..*\.(clean|smudge|process)$";
/// How long the guards worked out for a folder are used again. A look asks git several things
/// in a row; the folder's settings are read once for all of them.
const GUARDS_KEPT: Duration = Duration::from_secs(2);
/// The repositories whose own programs the person has allowed: the top folder, and the mark
/// of the settings that were allowed (see `Problem::Asks`).
static TRUSTED: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());
/// What was last worked out for a folder: see `guards`.
type Stamp = Option<(u64, Option<std::time::SystemTime>)>;
static KEPT: Mutex<Option<(PathBuf, Stamp, Instant, Result<Vec<OsString>, Problem>)>> = Mutex::new(None);

/// Notes that the person allows the repository at `top` to run the programs its settings name,
/// as they are now (`mark`). When the settings change, the mark does, and it is asked again.
pub(crate) fn trust(top: &Path, mark: &str) {
    if let Ok(mut trusted) = TRUSTED.lock() {
        trusted.retain(|(folder, _)| folder != top);
        trusted.push((top.to_path_buf(), mark.to_string()));
    }
    // What was worked out before the answer counts for nothing now.
    if let Ok(mut kept) = KEPT.lock() {
        *kept = None;
    }
}

/// Whether these very settings of the repository at `top` were allowed (`trust`).
pub(crate) fn is_trusted(top: &Path, mark: &str) -> bool {
    TRUSTED.lock().is_ok_and(|trusted| trusted.iter().any(|(folder, allowed)| folder == top && allowed == mark))
}

/// The settings put in front of everything git is asked, so that looking at a folder never
/// starts a program that the folder itself names without the person having said yes.
///
/// A repository's own settings (`.git/config`, which comes along when a folder is unpacked from
/// an archive or copied from someone) can name programs that git starts by itself:
///
/// - one to ask which files changed (`core.fsmonitor`), and "hooks", run when git has written
///   its list of staged files. Nothing here needs either: both are always switched off.
/// - "filters" that every file of some kind is run through when git compares or stages it
///   (`filter.<name>.clean` and the like), which a plain `git status` does. These cannot simply
///   be switched off. People set them up on purpose: one such filter encrypts secret files on
///   their way into the repository, and staging without it would store them in the clear.
///
/// So a repository that names filters of its own is not asked anything until the person has
/// allowed them (`trust`): the answer is `Problem::Asks`, which says what would run. Once
/// allowed, git runs with them as the repository says. Filters the person has set up for
/// themselves, for all their repositories, are theirs and were never in question.
fn guards(folder: &Path) -> Result<Vec<OsString>, Problem> {
    // What the folder's settings file looks like now: when it changes, what was worked out
    // from it a moment ago counts for nothing.
    let stamp: Stamp = std::fs::metadata(folder.join(".git").join("config")).ok().map(|file| (file.len(), file.modified().ok()));
    if let Ok(kept) = KEPT.lock()
        && let Some((of, as_it_was, when, answer)) = kept.as_ref()
        && of == folder
        && *as_it_was == stamp
        && when.elapsed() < GUARDS_KEPT
    {
        return answer.clone();
    }
    let always: Vec<OsString> = ["core.fsmonitor=false".to_string(), format!("core.hooksPath={NOWHERE}")].into_iter().flat_map(|setting| [OsString::from("-c"), OsString::from(setting)]).collect();
    let own = own_filters(folder);
    let answer = if own.is_empty() {
        Ok(always)
    } else {
        // Which repository this is: its top folder. Asking for it starts no filter.
        let mut printed = Vec::new();
        let mut words: Vec<&OsStr> = always.iter().map(OsString::as_os_str).collect();
        words.extend(["rev-parse", "--show-toplevel"].map(OsStr::new));
        let top = match run("git", folder, &words, TIME_LIMIT, &mut |bytes| printed.extend_from_slice(bytes)) {
            Ok(()) => PathBuf::from(String::from_utf8_lossy(&printed).trim_end_matches(['\n', '\r']).to_string()),
            Err(_) => folder.to_path_buf(),
        };
        let mark = mark_of(&own);
        if TRUSTED.lock().is_ok_and(|trusted| trusted.iter().any(|(folder, allowed)| *folder == top && *allowed == mark)) {
            Ok(always)
        } else {
            Err(Problem::Asks { top, programs: own.iter().map(|(setting, program)| said_plainly(setting, program)).collect(), mark })
        }
    };
    if let Ok(mut kept) = KEPT.lock() {
        *kept = Some((folder.to_path_buf(), stamp, Instant::now(), answer.clone()));
    }
    answer
}

/// The filter settings that the folder's own settings give a program to: (setting, program).
/// Reading the settings starts nothing.
fn own_filters(folder: &Path) -> Vec<(String, String)> {
    let listing = |scoped: bool| -> Option<Vec<u8>> {
        let mut args = vec!["-c", "core.fsmonitor=false", "config", "-z"];
        if scoped {
            args.insert(3, "--show-scope");
        }
        args.extend(["--get-regexp", FILTERS]);
        let args: Vec<&OsStr> = args.into_iter().map(OsStr::new).collect();
        let mut printed = Vec::new();
        // git says "nothing found" by failing; that and any other failure give nothing.
        run("git", folder, &args, TIME_LIMIT, &mut |bytes| printed.extend_from_slice(bytes)).ok().map(|()| printed)
    };
    // Most folders name no filter anywhere: one question, and that is all.
    let Some(all) = listing(false) else { return Vec::new() };
    match listing(true) {
        Some(scoped) => filters_of(&scoped, true),
        // A git too old to say whose a setting is: then none of them is taken on trust.
        None => filters_of(&all, false),
    }
}

/// Reads git's list of filter settings and returns those that are not the person's own for all
/// repositories, with the program each names. An empty program is no program.
///
/// The list is in pieces parted by a zero byte. Each setting is its name, a line end, and its
/// value; with `scoped`, a piece saying where the setting comes from stands in front of it.
pub(crate) fn filters_of(listing: &[u8], scoped: bool) -> Vec<(String, String)> {
    let pieces: Vec<String> = listing.split(|byte| *byte == 0).filter(|piece| !piece.is_empty()).map(|piece| String::from_utf8_lossy(piece).into_owned()).collect();
    let settings: Vec<(&str, &str)> = if scoped { pieces.chunks_exact(2).map(|pair| (pair[0].as_str(), pair[1].as_str())).collect() } else { pieces.iter().map(|setting| ("", setting.as_str())).collect() };
    let mut found: Vec<(String, String)> = Vec::new();
    for (scope, setting) in settings {
        // "system" and "global" are the person's own settings, made outside of any folder.
        if scope == "system" || scope == "global" {
            continue;
        }
        let (name, program) = setting.split_once('\n').unwrap_or((setting, ""));
        if !program.trim().is_empty() {
            found.push((name.to_string(), program.to_string()));
        }
    }
    found.sort();
    found.dedup();
    found
}

/// What stands for a set of filter settings: the same settings give the same mark, and any
/// change to a name or a program gives another.
fn mark_of(settings: &[(String, String)]) -> String {
    settings.iter().map(|(setting, program)| format!("{}:{setting}={}:{program}", setting.len(), program.len())).collect::<Vec<_>>().join("\n")
}

/// One filter setting in words: `filter.secrets.clean` naming `git-crypt clean` reads
/// "git-crypt clean (for files marked "secrets", on their way in)".
fn said_plainly(setting: &str, program: &str) -> String {
    let (name, part) = setting.split_once('.').and_then(|(_, rest)| rest.rsplit_once('.')).unwrap_or((setting, ""));
    let when = match part {
        "clean" => "on their way into the repository",
        "smudge" => "on their way out of it",
        _ => "both ways",
    };
    let program: String = program.chars().take(200).collect();
    format!("{program}   (for files marked \"{name}\", {when})")
}

/// `ask`, with the program's name and the time it gets left open (for the tests).
pub(crate) fn run(program: &str, folder: &Path, args: &[&OsStr], time_limit: Duration, take: &mut dyn FnMut(&[u8])) -> Result<(), Problem> {
    // Asked first: a folder that is gone and a program that is missing look the same once
    // starting has failed.
    if !folder.is_dir() {
        return Err(Problem::Failed(format!("The folder {} is not there", folder.display())));
    }
    let mut command = Command::new(program);
    command
        .current_dir(folder)
        // Looking must never get in the way of the user's own git commands. Without this,
        // `git status` locks the repository for a moment to note down what it found, and a
        // commit made in that moment fails.
        .env("GIT_OPTIONAL_LOCKS", "0")
        // A path is a path: a file called `*.txt` is that one file, not every text file.
        .env("GIT_LITERAL_PATHSPECS", "1")
        // Nobody is there to answer a question, so git must not wait for an answer.
        .env("GIT_TERMINAL_PROMPT", "0")
        // Nothing here ever needs another computer, or another repository. A repository's
        // settings can say that pieces it lacks are to be fetched from elsewhere, and name the
        // program to fetch them with; git then starts that program in the middle of a plain
        // look. So fetching what is missing is switched off, and, for a git too old to know
        // that switch, every way of reaching another repository is ("none" is the name of no
        // such way, and this setting outranks whatever the repository's settings say).
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "none")
        // Messages in English whatever the system's language: one of them is recognised.
        .env("LC_ALL", "C")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in POINTERS {
        command.env_remove(name);
    }
    // Tests must come out the same on every machine, whatever git settings the person running
    // them has, and must never find a repository above the folder they made.
    #[cfg(test)]
    command.env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" }).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CEILING_DIRECTORIES", std::env::temp_dir());
    // A group of its own, so that when time runs out, whatever git started goes with it.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    // No console window flashing up behind the app for every look.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);

    let mut child = command.spawn().map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => Problem::NoGit,
        _ => Problem::Failed(format!("git could not be started: {err}")),
    })?;
    let pid = child.id();
    let (printed, said) = (child.stdout.take(), child.stderr.take());

    // The error stream is read on a thread of its own. Reading one stream after the other
    // would wait for ever on a program that fills the second while the first is being read.
    let said = std::thread::spawn(move || {
        let mut kept = Vec::new();
        read_to_the_end(said, &mut |bytes| {
            let room = SAID_ROOM.saturating_sub(kept.len());
            kept.extend_from_slice(&bytes[..bytes.len().min(room)]);
        });
        kept
    });

    // The watch: when the time is up before the answer is complete, git is stopped. The watch
    // ends at once when `done` is dropped.
    let child = Arc::new(Mutex::new(child));
    let out_of_time = Arc::new(AtomicBool::new(false));
    let (done, waiting) = channel::<()>();
    std::thread::spawn({
        let (child, out_of_time) = (child.clone(), out_of_time.clone());
        move || {
            if waiting.recv_timeout(time_limit) == Err(RecvTimeoutError::Timeout) {
                out_of_time.store(true, Ordering::SeqCst);
                stop(&child, pid);
            }
        }
    });

    read_to_the_end(printed, take);
    // The lock is held only for a look at a time, so the watch can always get at the program.
    let ended = loop {
        match child.lock().map(|mut child| child.try_wait()) {
            Ok(Ok(Some(ended))) => break Some(ended),
            Ok(Ok(None)) => std::thread::sleep(Duration::from_millis(1)),
            _ => break None,
        }
    };
    let said = said.join().unwrap_or_default();
    drop(done);

    if out_of_time.load(Ordering::SeqCst) {
        return Err(Problem::Failed(format!("git did not answer within {} seconds", time_limit.as_secs())));
    }
    match ended {
        Some(ended) if ended.success() => Ok(()),
        ended => Err(problem_of(&String::from_utf8_lossy(&said), ended.and_then(|ended| ended.code()))),
    }
}

/// Reads a stream until it ends and hands on what arrives. The stream is closed afterwards,
/// also when reading failed: a program that still writes then learns that nobody listens,
/// and ends, where it would otherwise wait for room that never comes.
fn read_to_the_end(stream: Option<impl Read>, take: &mut dyn FnMut(&[u8])) {
    let Some(mut stream) = stream else { return };
    let mut chunk = vec![0u8; 32 * 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => take(&chunk[..count]),
            // Not an end and not a failure: the system asks for the read to be made again.
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

/// Stops git and whatever it started.
fn stop(child: &Mutex<std::process::Child>, pid: u32) {
    #[cfg(unix)]
    let _ = Command::new("kill").args(["-KILL", &format!("-{pid}")]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    #[cfg(not(unix))]
    let _ = pid;
    if let Ok(mut child) = child.lock() {
        let _ = child.kill();
    }
}

/// What went wrong, from what git said on its error stream and the code it ended with.
pub(crate) fn problem_of(said: &str, code: Option<i32>) -> Problem {
    if said.contains("not a git repository") {
        return Problem::NotARepository;
    }
    // On a Mac without the developer tools, `git` is a stand-in that only offers to install
    // them.
    if said.contains("xcode-select:") && said.to_lowercase().contains("no developer tools") {
        return Problem::NoGit;
    }
    // git marks the line that says why; hints and warnings may come before and after it.
    let lines = || said.lines().map(str::trim).filter(|line| !line.is_empty());
    let why = lines().find_map(|line| line.strip_prefix("fatal: ").or_else(|| line.strip_prefix("error: "))).or_else(|| lines().next());
    Problem::Failed(match (why, code) {
        (Some(why), _) => format!("git: {}", why.chars().take(SAID_LINE).collect::<String>()),
        (None, Some(code)) => format!("git ended with code {code} and did not say why"),
        (None, None) => "git was stopped before it had answered".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_that_says_why_is_picked_from_what_git_said() {
        let said = "warning: something else\nhint: try this\nfatal: pathspec 'a.txt' did not match any files\nhint: more\n";
        assert_eq!(problem_of(said, Some(128)), Problem::Failed("git: pathspec 'a.txt' did not match any files".into()));
        assert_eq!(problem_of("error: the first\nerror: the second\n", Some(1)), Problem::Failed("git: the first".into()));
        // No marked line: the first line it said.
        assert_eq!(problem_of("\nsomething odd happened\nmore\n", Some(2)), Problem::Failed("git: something odd happened".into()));
        assert_eq!(problem_of("", Some(3)), Problem::Failed("git ended with code 3 and did not say why".into()));
    }

    #[test]
    fn a_folder_outside_any_repository_is_recognised_by_what_git_says() {
        assert_eq!(problem_of("fatal: not a git repository (or any of the parent directories): .git\n", Some(128)), Problem::NotARepository);
    }

    #[test]
    fn the_stand_in_for_git_on_a_mac_without_developer_tools_counts_as_no_git() {
        assert_eq!(problem_of("xcode-select: note: No developer tools were found, requesting install.\n", Some(1)), Problem::NoGit);
    }

    #[test]
    fn a_very_long_error_line_is_cut() {
        let Problem::Failed(line) = problem_of(&format!("fatal: {}", "x".repeat(5000)), Some(128)) else { panic!("not a failure") };
        assert_eq!(line.chars().count(), "git: ".len() + SAID_LINE);
    }

    #[test]
    fn a_program_that_is_not_installed_is_reported_as_missing() {
        let found = run("a-git-that-is-not-installed-anywhere", &std::env::temp_dir(), &[], TIME_LIMIT, &mut |_| {});
        assert_eq!(found, Err(Problem::NoGit));
    }

    #[test]
    fn a_folder_that_is_gone_is_not_mistaken_for_a_missing_program() {
        let gone = std::env::temp_dir().join(format!("lean-changes-test-{}-no-such-folder", std::process::id()));
        let found = run("git", &gone, &[], TIME_LIMIT, &mut |_| {});
        assert!(matches!(&found, Err(Problem::Failed(why)) if why.contains("is not there")), "{found:?}");
    }

    /// A program that takes longer than it is given is stopped, and the wait ends with it.
    #[cfg(unix)]
    #[test]
    fn a_program_that_does_not_answer_in_time_is_stopped() {
        let began = std::time::Instant::now();
        let found = run("sleep", &std::env::temp_dir(), &[OsStr::new("20")], Duration::from_millis(200), &mut |_| {});
        assert!(matches!(&found, Err(Problem::Failed(why)) if why.contains("did not answer")), "{found:?}");
        assert!(began.elapsed() < Duration::from_secs(10), "waited {:?}", began.elapsed());
    }
}
