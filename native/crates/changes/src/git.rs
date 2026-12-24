//! Asking git: the one place that starts the program.
//!
//! git is run as a program, the way a person would run it, and what it prints is read. Its
//! arguments are handed over as a list, never as one line for a shell to take apart: a file
//! name with a space, a quote or a `$` in it is one argument and nothing else.

use crate::Problem;
use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
    // A repository's settings can name a program for git to start whenever it looks for changed
    // files. Looking at a folder must not start a program that the folder names.
    let mut words = vec![OsStr::new("-c"), OsStr::new("core.fsmonitor=false")];
    words.extend_from_slice(args);
    run("git", folder, &words, TIME_LIMIT, take)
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
