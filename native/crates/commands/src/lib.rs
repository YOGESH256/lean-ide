//! Commands: named actions that start a program, such as a pack's `"run": "python3 {file}"`.
//!
//! Two jobs, and no screen code:
//!
//! 1. `build` turns the text of a command into a program and its arguments, filling in the
//!    places `{file}`, `{dir}` and `{project}`.
//! 2. `Running::start` starts that program and reports what it prints, while it prints it.
//!
//! No shell is involved: the program is started directly with its arguments. A path with spaces
//! or odd characters is therefore always one argument and can never be read as something else,
//! and the same command works on every system. Whoever wants a pipe starts a shell and hands
//! it the file as an argument of its own, which keeps that promise:
//! `sh -c 'python3 "$1" | sort' sh {file}`.

mod log;

pub use log::{Line, Log};

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::ffi::OsString;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// What the places in a command stand for.
#[derive(Clone, Copy, Debug, Default)]
pub struct Places<'a> {
    /// The file in front, when it is saved somewhere. `{file}` is this; `{dir}` is its folder.
    pub file: Option<&'a Path>,
    /// The project folder, when the window has one: `{project}`.
    pub project: Option<&'a Path>,
}

/// Turns the text of a command into the program and its arguments, with the places filled in.
///
/// The text is split into words first and the places are filled in afterwards, word by word.
/// That is what keeps `/my files/a.py` one argument.
pub fn build(command: &str, places: &Places) -> Result<Vec<String>, String> {
    let words = words(command)?;
    if words.is_empty() {
        return Err("the command is empty".into());
    }
    words.iter().map(|word| fill(word, places)).collect()
}

/// Splits a command into words the way a shell does in the simple cases: spaces separate words,
/// and single or double quotes keep spaces inside one word. Inside double quotes, `\"` and `\\`
/// stand for a quote and a backslash. Nothing else is special: no `$`, no `*`, no `|`.
pub fn words(command: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    // A word has started, even if it is empty so far (`""` is an empty argument).
    let mut in_word = false;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err("a ' is never closed".into()),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') if matches!(chars.peek(), Some('"' | '\\')) => word.push(chars.next().unwrap()),
                        Some(c) => word.push(c),
                        None => return Err("a \" is never closed".into()),
                    }
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    Ok(words)
}

/// Fills in the places of one word: `{file}`, `{dir}` and `{project}`. Braces around anything
/// else (`{print $1}`, `${name}`, `{}`) are ordinary text and stay as they are.
fn fill(word: &str, places: &Places) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = word;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let name = after.find('}').map(|close| &after[..close]).filter(|name| ["file", "dir", "project"].contains(name));
        let Some(name) = name else {
            out.push('{');
            rest = after;
            continue;
        };
        let path: PathBuf = match name {
            "file" => places.file.ok_or("this command needs {file}, and the text in front is not saved as a file yet")?.to_path_buf(),
            "dir" => {
                let file = places.file.ok_or("this command needs {dir}, and the text in front is not saved as a file yet")?;
                file.parent().unwrap_or(Path::new(".")).to_path_buf()
            }
            _ => places.project.ok_or("this command needs {project}, and no folder is open")?.to_path_buf(),
        };
        out.push_str(&path.to_string_lossy());
        rest = &after[name.len() + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Finds a program by name: first in the project's own tool folders (`.venv/bin`,
/// `node_modules/.bin`), then in every folder of the PATH. None when it is nowhere. A name with
/// a folder in it (`./tool`, `/usr/bin/env`) is taken as written, from `root`.
pub fn find_program(name: &str, root: &Path) -> Option<PathBuf> {
    if Path::new(name).components().count() > 1 {
        let path = root.join(name);
        return path.is_file().then_some(path);
    }
    let local = [root.join(".venv").join("bin"), root.join(".venv").join("Scripts"), root.join("node_modules").join(".bin")];
    let on_path = search_path().map(|path| std::env::split_paths(&path).collect::<Vec<_>>()).unwrap_or_default();
    local.into_iter().chain(on_path).map(|dir| dir.join(name)).find(|p| p.is_file())
}

/// Finds a program by its name where the user's shell would find it, and nowhere else: not in
/// the tools a project brings along. For a program that was allowed by name ("lazygit") to run
/// in whatever folder is open, the folder must not be able to put another program in its place.
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let on_path = search_path().map(|path| std::env::split_paths(&path).collect::<Vec<_>>()).unwrap_or_default();
    on_path.into_iter().filter(|dir| dir.is_absolute()).map(|dir| dir.join(name)).find(|path| path.is_file())
}

/// The folders the user's own shell searches for programs, once they have been read.
static SHELL_PATH: OnceLock<OsString> = OnceLock::new();
/// Whether it has been settled where programs are looked for (see `adopt_shell_path`).
static PATH_IS_SETTLED: AtomicBool = AtomicBool::new(false);

/// Where programs are looked for: the list of the user's shell when it was read (see
/// `adopt_shell_path`), else the list this app was started with. Programs that are started get
/// the same list, so that what they start in turn is found too.
pub fn search_path() -> Option<OsString> {
    SHELL_PATH.get().cloned().or_else(|| std::env::var_os("PATH"))
}

/// Whether `adopt_shell_path` has finished, whatever came of it. Until then a program that is
/// "not found" may only be not found yet: whoever would give up on it for good should wait.
pub fn path_is_settled() -> bool {
    PATH_IS_SETTLED.load(Ordering::SeqCst)
}

/// Settles where programs are looked for. Call it once at the start, from a thread of its own.
///
/// An app started from the Dock or the Finder is given a short list of folders
/// (`/usr/bin:/bin`...), not the one the user's shell builds in its start-up files. Without
/// more, `node`, `ruff` or a language server installed there "is not found" although it works
/// in the terminal. So in that case the shell is asked for its list, which takes a moment (it
/// runs its start-up files), and that list is used from then on.
///
/// An app started from a terminal already has the user's list, with whatever was switched on
/// in that terminal (a Python environment, another version of Node). That list is the right
/// one and is left alone; the shell is not even asked.
///
/// Returns whether the shell's list was taken.
pub fn adopt_shell_path() -> bool {
    let own = std::env::var("PATH").unwrap_or_default();
    let adopted = is_bare(&own) && {
        let shell = std::env::var("SHELL").ok().filter(|shell| !shell.is_empty()).unwrap_or_else(|| "/bin/sh".to_string());
        shell_path(&shell, Duration::from_secs(5)).is_some_and(|path| SHELL_PATH.set(path.into()).is_ok())
    };
    PATH_IS_SETTLED.store(true, Ordering::SeqCst);
    adopted
}

/// Whether a list of folders is only what the system itself gives an app: nothing a person or
/// their shell added.
fn is_bare(path: &str) -> bool {
    const SYSTEM: &[&str] = &["/usr/bin", "/bin", "/usr/sbin", "/sbin", "/usr/local/bin", "/usr/local/sbin"];
    const SYSTEM_PARTS: &[&str] = &["/System/Cryptexes/", "/var/run/com.apple.security.cryptexd/", "/Library/Apple/"];
    path.split(':').filter(|dir| !dir.is_empty()).all(|dir| SYSTEM.contains(&dir) || SYSTEM_PARTS.iter().any(|part| dir.starts_with(part)))
}

/// What marks the list in the shell's answer: start-up files may print anything around it.
const MARK: &str = "__LEAN_PATH__";

/// Asks `shell`, started the way a terminal starts it, for its list of program folders. None
/// when it does not answer in time or answers nothing usable.
fn shell_path(shell: &str, patience: Duration) -> Option<String> {
    // A login, interactive shell: that is what reads the files in which people set their PATH.
    let mut command = Command::new(shell);
    command.args(["-l", "-i", "-c", &format!("printf '{MARK}%s{MARK}' \"$PATH\"")]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    // A group of its own: whatever its start-up files start can then be ended with it, and an
    // interactive shell does not take over a terminal that belongs to someone else.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().ok()?;
    let pid = child.id();
    let mut output = child.stdout.take()?;
    let (found, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // Read only until the list is there. Waiting for the end of the output could take
        // for ever: a program left running by a start-up file keeps the output open.
        let (mut text, mut utf8, mut bytes) = (String::new(), Utf8::default(), [0u8; 4096]);
        while let Ok(n) = output.read(&mut bytes) {
            if n == 0 {
                break;
            }
            text.push_str(&utf8.push(&bytes[..n]));
            if let Some(path) = path_between_marks(&text) {
                let _ = found.send(path);
                return;
            }
        }
        // The shell ended without the list: `found` is dropped, which says so at once.
    });
    let path = answer.recv_timeout(patience).ok();
    // The shell has answered, or is given up on. Either way it is not left behind, and
    // neither is anything its start-up files started.
    #[cfg(unix)]
    signal_group(pid, "-KILL");
    let _ = child.kill();
    let _ = child.wait();
    path
}

/// The list between two marks in what the shell printed; None when it is not there (yet). A
/// shell may also print the command it was given, which has the marks in it around `%s`: that
/// is not the answer. So the last marked piece that is a list is the one.
fn path_between_marks(printed: &str) -> Option<String> {
    let pieces: Vec<&str> = printed.split(MARK).collect();
    // Between marks: every second piece, and never the last one (nothing closes it).
    let marked = pieces.iter().enumerate().filter(|(index, _)| index % 2 == 1 && index + 1 < pieces.len()).map(|(_, piece)| piece.trim());
    // Any text is taken as written: a list may well begin with `~/bin` or `.`.
    marked.filter(|piece| !piece.is_empty() && *piece != "%s" && !piece.contains('\n')).last().map(String::from)
}

/// What a running command reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Something the program printed; `is_error` when it came on the error stream. The text
    /// arrives as it is printed, so one event can be half a line or many lines.
    Output { text: String, is_error: bool },
    /// The program ended. `code` is its exit code (0 means all went well); None when the system
    /// gives none. `stopped` says it ended because `stop` was called.
    Done { code: Option<i32>, stopped: bool },
}

/// How long a program gets to leave after a polite request to stop, before it is forced.
const STOP_GRACE: Duration = Duration::from_millis(1500);
/// How long output is still waited for after the program itself has ended, when none comes.
/// (Something it started may hold on to the output and keep it open for ever.)
const DRAIN_GRACE: Duration = Duration::from_millis(500);
/// How many reports may wait to be picked up. When that many wait, reading the program's output
/// pauses, and so, before long, does a program that prints faster than anyone takes it: as in a
/// terminal. Memory stays bounded.
const WAITING_ROOM: usize = 256;

/// How many lines may wait for a program that is not reading its input. More are not kept: a
/// program that has stopped listening must not make the memory grow.
const UNREAD_LINES: usize = 1024;

/// The way to write to a running program: one line at a time.
pub struct Input {
    lines: SyncSender<String>,
}

impl Input {
    /// Writes one line (the line end is added). It never waits. Returns false when the line
    /// could not be taken: the program is gone, or it has not read its input for so long that
    /// no more lines are kept for it.
    pub fn say(&self, line: &str) -> bool {
        self.lines.try_send(line.to_string()).is_ok()
    }
}

/// A program that was started by a command. Dropping it stops the program.
pub struct Running {
    child: Arc<Mutex<Child>>,
    pid: u32,
    stopped: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl Running {
    /// Starts `words[0]` with the other words as arguments, in the folder `dir`. `project` is
    /// where project-local tools are looked for. What the program prints, and its end, arrive
    /// on the returned channel.
    pub fn start(words: &[String], dir: &Path, project: Option<&Path>) -> Result<(Running, Receiver<Event>), String> {
        let (running, events, _) = Self::begin(words, dir, project, false)?;
        Ok((running, events))
    }

    /// Like `start`, for a program that is also talked to: lines can be written to its input
    /// through the returned `Input`. Dropping the `Input` closes the program's input, which
    /// is how a program that reads until the end learns that it is over.
    pub fn start_talking(words: &[String], dir: &Path, project: Option<&Path>) -> Result<(Running, Receiver<Event>, Input), String> {
        let (running, events, input) = Self::begin(words, dir, project, true)?;
        Ok((running, events, input.expect("asked for an input")))
    }

    fn begin(words: &[String], dir: &Path, project: Option<&Path>, talking: bool) -> Result<(Running, Receiver<Event>, Option<Input>), String> {
        let name = words.first().ok_or("the command is empty")?;
        let program = find_program(name, project.unwrap_or(dir)).ok_or_else(|| format!("{name} was not found (looked in the project's own tools and in the PATH)"))?;
        let mut command = Command::new(&program);
        command.args(&words[1..]).current_dir(dir).stdin(if talking { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        // The program looks for the programs it starts itself where this one was found.
        if let Some(path) = SHELL_PATH.get() {
            command.env("PATH", path);
        }
        // Its own process group, so that stopping also reaches whatever the program started.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(|err| format!("{name} could not be started: {err}"))?;

        // The one place that writes to the program: a thread of its own, so that a program
        // which does not read can never make the caller wait. It ends, and closes the
        // program's input, when the `Input` is dropped or the program is gone.
        let input = child.stdin.take().map(|mut stdin| {
            let (lines, waiting) = sync_channel::<String>(UNREAD_LINES);
            std::thread::spawn(move || {
                for line in waiting {
                    if stdin.write_all(line.as_bytes()).and_then(|()| stdin.write_all(b"\n")).and_then(|()| stdin.flush()).is_err() {
                        break;
                    }
                }
            });
            Input { lines }
        });

        let (events, receiver) = sync_channel(WAITING_ROOM);
        let readers = Arc::new(Readers { reading: AtomicUsize::new(0), handing_over: AtomicUsize::new(0), started: Instant::now(), last_read: AtomicU64::new(0) });
        if let Some(stream) = child.stdout.take() {
            read_into(stream, false, events.clone(), readers.clone());
        }
        if let Some(stream) = child.stderr.take() {
            read_into(stream, true, events.clone(), readers.clone());
        }

        let pid = child.id();
        let child = Arc::new(Mutex::new(child));
        let stopped = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        // Waits for the end and reports it, after the last output.
        std::thread::spawn({
            let (child, stopped, done) = (child.clone(), stopped.clone(), done.clone());
            move || {
                let code = loop {
                    // The lock is held only for a look, so `stop` can get at the program.
                    match child.lock().map(|mut child| child.try_wait()) {
                        Ok(Ok(Some(status))) => break status.code(),
                        Ok(Ok(None)) => std::thread::sleep(Duration::from_millis(15)),
                        _ => break None,
                    }
                };
                done.store(true, Ordering::SeqCst);
                // A stop is for the whole group. The program itself is gone now; whatever it
                // started and that did not go with it is not asked a second time.
                #[cfg(unix)]
                if stopped.load(Ordering::SeqCst) {
                    signal_group(pid, "-KILL");
                }
                // The end is reported after the last output. Output that is only waiting to be
                // picked up is waited for without limit; output that might still come from
                // something holding the stream open is waited for a moment only.
                let ended = Instant::now();
                while readers.reading.load(Ordering::SeqCst) > 0 {
                    let quiet_since = ended.max(readers.started + Duration::from_millis(readers.last_read.load(Ordering::SeqCst)));
                    if readers.handing_over.load(Ordering::SeqCst) == 0 && quiet_since.elapsed() > DRAIN_GRACE {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                let _ = events.send(Event::Done { code, stopped: stopped.load(Ordering::SeqCst) });
            }
        });
        Ok((Running { child, pid, stopped, done }, receiver, input))
    }

    /// Asks the program to end, and forces it if it has not after a moment. The end is
    /// reported like any other, as `Event::Done` with `stopped` set.
    pub fn stop(&self) {
        if self.done.load(Ordering::SeqCst) || self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        #[cfg(unix)]
        {
            // The whole group: the program and anything it started. First politely. When the
            // program has gone, the thread that waits for it forces what is left of the group;
            // when it has not gone after a moment, it is forced here.
            signal_group(self.pid, "-TERM");
            let (done, pid) = (self.done.clone(), self.pid);
            std::thread::spawn(move || {
                let deadline = Instant::now() + STOP_GRACE;
                while Instant::now() < deadline {
                    if done.load(Ordering::SeqCst) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                signal_group(pid, "-KILL");
            });
        }
        #[cfg(not(unix))]
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }

    /// Whether the program has ended.
    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }
}

impl Drop for Running {
    /// A program nobody listens to any more is not left running.
    fn drop(&mut self) {
        if self.done.load(Ordering::SeqCst) {
            return;
        }
        self.stopped.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        signal_group(self.pid, "-KILL");
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }
}

/// Sends a signal to a whole process group.
#[cfg(unix)]
fn signal_group(pid: u32, signal: &str) {
    let _ = Command::new("kill").args([signal, &format!("-{pid}")]).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// What the threads that read a program's output tell the thread that waits for its end.
struct Readers {
    /// How many streams are still being read.
    reading: AtomicUsize,
    /// How many of them hold a piece of output that nobody has picked up yet.
    handing_over: AtomicUsize,
    started: Instant,
    /// When output last arrived, in milliseconds after `started`.
    last_read: AtomicU64,
}

/// Reads one output stream on its own thread and passes on what arrives, as text.
fn read_into(mut stream: impl Read + Send + 'static, is_error: bool, events: SyncSender<Event>, readers: Arc<Readers>) {
    readers.reading.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        // Waits when too much is waiting to be picked up; fails when nobody listens any more.
        let hand_over = |text: String| {
            readers.handing_over.fetch_add(1, Ordering::SeqCst);
            let taken = events.send(Event::Output { text, is_error }).is_ok();
            readers.handing_over.fetch_sub(1, Ordering::SeqCst);
            taken
        };
        let mut text = Utf8::default();
        let mut bytes = [0u8; 8192];
        loop {
            match stream.read(&mut bytes) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    readers.last_read.store(readers.started.elapsed().as_millis() as u64, Ordering::SeqCst);
                    let piece = text.push(&bytes[..n]);
                    if !piece.is_empty() && !hand_over(piece) {
                        break;
                    }
                }
            }
        }
        let rest = text.finish();
        if !rest.is_empty() {
            hand_over(rest);
        }
        readers.reading.fetch_sub(1, Ordering::SeqCst);
    });
}

/// Turns bytes that arrive in pieces into text. A letter can be several bytes long and a piece
/// can end in the middle of one: those bytes wait here for the rest.
#[derive(Default)]
struct Utf8 {
    waiting: Vec<u8>,
}

impl Utf8 {
    /// Adds a piece and gives back all the text that is complete so far.
    fn push(&mut self, bytes: &[u8]) -> String {
        self.waiting.extend_from_slice(bytes);
        let mut out = String::new();
        let mut from = 0;
        loop {
            match std::str::from_utf8(&self.waiting[from..]) {
                Ok(text) => {
                    out.push_str(text);
                    from = self.waiting.len();
                    break;
                }
                Err(err) => {
                    let good = from + err.valid_up_to();
                    out.push_str(std::str::from_utf8(&self.waiting[from..good]).unwrap_or_default());
                    match err.error_len() {
                        // Bytes that are no text at all: one replacement mark, and on.
                        Some(bad) => {
                            out.push('\u{FFFD}');
                            from = good + bad;
                        }
                        // The start of a letter whose rest has not arrived yet.
                        None => {
                            from = good;
                            break;
                        }
                    }
                }
            }
        }
        self.waiting.drain(..from);
        out
    }

    /// The stream ended: whatever still waits will never be completed.
    fn finish(&mut self) -> String {
        let rest = String::from_utf8_lossy(&self.waiting).into_owned();
        self.waiting.clear();
        rest
    }
}

#[cfg(test)]
mod tests;
