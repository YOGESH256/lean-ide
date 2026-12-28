//! Connects the open files to their language servers and brings the findings back to the screen.
//! Which server a file needs comes from its pack; a language without a server gets none.
//!
//! The server's messages arrive on a background thread. They are put on a channel, and a small
//! task on the UI thread picks them up every 50 ms and emits them as `LanguageEvent`s. The same
//! task sends typed changes to the server, at most once per 150 ms per file.
//!
//! A server that can take it is sent only the part of the text that is new. Nobody has to write
//! down every edit for that: the text the server was last told is kept (as a `Snapshot`, which
//! costs next to nothing), and when it is time to send, the text of now is compared with it. So
//! what is sent always leads from the one to the other, whatever happened in between.
//!
//! Whoever asks a server something (Outline, Docs, the editor for its suggestions and for the
//! place where a name is defined) does it through one of the `ask_...` functions: they give a
//! number at once, and the answer comes later as an event with that number.

use crate::editor::Diagnostic;
use config::Packs;
use gpui::{Context, EventEmitter, Task};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use text::{Buffer, Snapshot};

/// How often the UI thread looks for news from the server.
const POLL: Duration = Duration::from_millis(50);
/// How long a file must be left alone before its new text is sent.
const DEBOUNCE: Duration = Duration::from_millis(150);

pub enum LanguageEvent {
    /// The complete, current list of problems for one file.
    Diagnostics { path: PathBuf, items: Vec<lsp::Diagnostic> },
    /// The answer to the question with this number (see `Language::ask_outline`).
    Outline { id: u64, symbols: Vec<lsp::Symbol> },
    /// The answer to the question with this number (see `Language::ask_help`).
    Help { id: u64, parts: Vec<lsp::Help> },
    /// The answer to the question with this number (see `Language::ask_suggestions`).
    Suggestions { id: u64, found: lsp::Suggestions },
    /// The answer to the question with this number (see `Language::ask_definition`).
    Definition { id: u64, targets: Vec<lsp::Target> },
    /// A server is gone, and these open files were on it. What it said about them will never be
    /// taken back by it.
    Stopped { files: Vec<PathBuf> },
}

/// How it stands with the server of one command line, once a file has asked for it.
enum Server {
    Running(lsp::Client),
    /// The program is not on this computer, or could not be started at all. A program that has
    /// run since may have installed it, so it is looked for again after each one.
    Missing,
    /// It ran and ended by itself. It would most likely end again, so it is not started again
    /// after every program that ends (a formatter runs on every save), but only when a file of
    /// its language is opened or the packs change.
    Stopped,
}

impl Server {
    /// The server, when it is running.
    fn client(&self) -> Option<&lsp::Client> {
        if let Server::Running(client) = self { Some(client) } else { None }
    }

    /// The same, for telling it something.
    fn client_mut(&mut self) -> Option<&mut lsp::Client> {
        if let Server::Running(client) = self { Some(client) } else { None }
    }
}

/// What became of a question to a file's server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// It was sent; the answer comes with this number.
    Question(u64),
    /// Whether the file has a server is not known yet. `Language` notifies once it is.
    NotYet,
    /// The file has no server, or its server is gone.
    NoHelper,
}

pub struct Language {
    /// The project folder; servers are started in it.
    root: PathBuf,
    /// Which pack covers which file, and which server each pack names.
    packs: Packs,
    /// One server per program, by its command line, started when the first file of a language
    /// that names it is opened. Packs that name the same program share it (JavaScript and
    /// TypeScript do). One that is missing or has stopped stays here as that, so that it is not
    /// tried again with every file.
    servers: HashMap<String, Server>,
    /// One line for the status bar, e.g. "pyright-langserver running". Empty until a file of a
    /// language with a server has been opened.
    status: String,
    /// Which server each open file was opened on, by the server's command line. A file stays
    /// with that server until it is closed there, also when the packs are read again and now
    /// name another: the other server was never told of the file.
    on_server: HashMap<PathBuf, String>,
    /// Files that were taken off a server because their pack now names another (or none),
    /// with that server. What it still says about such a file is not shown: it may have been
    /// on its way already, and nobody would ever take it back.
    left: HashSet<(PathBuf, String)>,
    /// Changed files whose new text has not been sent yet, with the time of the last edit.
    pending: HashMap<PathBuf, (Snapshot, Instant)>,
    /// The text of each open file as its server was last told it.
    told: HashMap<PathBuf, Snapshot>,
    /// Files opened before it was settled where programs are looked for (the user's shell is
    /// asked at the start, which takes a moment), with their text as it is now. A server that
    /// is "not found" in that moment may only be not found yet, and one that is found may not
    /// find its own helpers. So these files wait, and are opened for real once it is settled.
    waiting: HashMap<PathBuf, String>,
    /// Where every server's background thread puts what it reports, with the server's key.
    events: mpsc::Sender<(String, lsp::Event)>,
    /// The polling task; dropping it (with `Language`) stops it.
    _poll: Task<()>,
}

impl EventEmitter<LanguageEvent> for Language {}

impl Language {
    /// The packs were read again. A helper that is running keeps running; one that had stopped
    /// may be started once more. An open file whose
    /// pack now names another helper (or none) is closed on the one it was opened on, which
    /// would otherwise go on reporting about a file it is no longer told of. Returns those
    /// files; whoever holds their text opens them again (`wants_opening`, `opened`), which
    /// takes them to their new helper.
    pub fn set_packs(&mut self, packs: Packs) -> Vec<PathBuf> {
        self.packs = packs;
        self.servers.retain(|_, server| !matches!(server, Server::Stopped));
        let moved = moved(&self.on_server, |path| self.server_key(path));
        for path in &moved {
            // What the old server still says about the file from now on is not for the screen.
            if let Some(server) = self.on_server.get(path) {
                self.left.insert((path.clone(), server.clone()));
            }
            self.closed(path);
        }
        moved
    }

    /// Forgets which helpers were not there, so that they are looked for again the next time
    /// a file is opened. After a program has run that may have installed one. A helper that was
    /// there and stopped is not forgotten (see `Server::Stopped`).
    pub fn forget_missing(&mut self) {
        self.servers.retain(|_, server| !matches!(server, Server::Missing));
    }

    /// The person asked for the helper of `path` to be got (Language, Get the Helper). One
    /// that had stopped by itself counts as missing from now on: its install may have been
    /// broken, and after the command has run it is looked for and started again like one
    /// that was never there.
    pub fn helper_is_being_got(&mut self, path: &Path) {
        if let Some(key) = self.server_key(path)
            && matches!(self.servers.get(&key), Some(Server::Stopped))
        {
            self.servers.insert(key, Server::Missing);
        }
    }

    /// A server has ended by itself. The files that were open on it are on no server any more,
    /// so that they count as wanting to be opened: a new copy of the same program knows
    /// nothing of them until it is told. Returns those files.
    fn server_gone(&mut self, server: &str) -> Vec<PathBuf> {
        self.servers.insert(server.to_string(), Server::Stopped);
        self.status = format!("{} stopped", server.split(' ').next().unwrap_or(server));
        let files: Vec<PathBuf> = self.on_server.extract_if(|_, on| on == server).map(|(path, _)| path).collect();
        for path in &files {
            // Its unsent text is of no use: the whole text is sent when the file is opened.
            self.pending.remove(path);
            self.told.remove(path);
        }
        files
    }

    /// The command that gets the helper for `path` onto this computer, when its pack names
    /// a helper that is not running and says how to get it; with the helper's name.
    pub fn how_to_get_helper(&self, path: &Path) -> Option<(String, String)> {
        let pack = self.packs.for_path(path)?;
        let name = pack.server.as_ref()?.first()?.clone();
        (!self.has_helper(path)).then(|| pack.server_install.clone().map(|line| (name, line))).flatten()
    }

    /// Whether an open file should be handed to `opened` (again): its language names a helper
    /// and the file is on none. True after the packs changed for a file that was moved off its
    /// helper, and for one whose language only now has a helper.
    pub fn wants_opening(&self, path: &Path) -> bool {
        !self.on_server.contains_key(path) && !self.waiting.contains_key(path) && self.server_key(path).is_some()
    }

    /// The command line of the helper that the pack for `path` names now, if it names one.
    fn server_key(&self, path: &Path) -> Option<String> {
        Some(self.packs.for_path(path)?.server.as_ref()?.join(" "))
    }

    /// Nothing is started here: each language's server starts with its first opened file.
    pub fn new(root: PathBuf, packs: Packs, cx: &mut Context<Self>) -> Self {
        // The servers' events come in on background threads; hand them to the UI thread.
        let (events, rx) = mpsc::channel::<(String, lsp::Event)>();
        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let alive = this.update(cx, |this, cx| {
                while let Ok((server, event)) = rx.try_recv() {
                    match event {
                        // Findings count only from the server the file is on now (see `takes_findings`).
                        lsp::Event::Diagnostics { path, items } => {
                            if takes_findings(&this.on_server, &this.left, &path, &server) {
                                cx.emit(LanguageEvent::Diagnostics { path, items });
                            }
                        }
                        lsp::Event::Outline { id, symbols } => cx.emit(LanguageEvent::Outline { id, symbols }),
                        lsp::Event::Help { id, parts } => cx.emit(LanguageEvent::Help { id, parts }),
                        lsp::Event::Suggestions { id, found } => cx.emit(LanguageEvent::Suggestions { id, found }),
                        lsp::Event::Definition { id, targets } => cx.emit(LanguageEvent::Definition { id, targets }),
                        // A server that is gone is said to be gone, not "running", and is not
                        // sent anything any more.
                        lsp::Event::Stopped => {
                            if this.servers.get(&server).is_some_and(|server| server.client().is_some()) {
                                let files = this.server_gone(&server);
                                cx.emit(LanguageEvent::Stopped { files });
                                cx.notify();
                            }
                        }
                    }
                }
                // Now that it is known where programs are, the files that waited are opened.
                if !this.waiting.is_empty() && commands::path_is_settled() {
                    for (path, text) in std::mem::take(&mut this.waiting) {
                        this.open_again(&path, text.as_str());
                    }
                    cx.notify();
                }
                this.send_settled_changes();
            });
            // The entity is gone: stop.
            if alive.is_err() {
                break;
            }
        });
        Self { root, packs, servers: HashMap::new(), on_server: HashMap::new(), left: HashSet::new(), status: String::new(), pending: HashMap::new(), told: HashMap::new(), waiting: HashMap::new(), events, _poll: poll }
    }

    /// One short line for the status bar: "<server> running", "<server> not found", or
    /// "<server> failed to start: <reason>". Empty when no server has been needed yet.
    pub fn status(&self) -> &str {
        &self.status
    }

    /// A file was opened in a tab. Starts its language's server if that is not running yet, also
    /// when it had stopped. Other files may want to be opened on it then (`wants_opening`).
    pub fn opened(&mut self, path: &Path, text: impl Into<Snapshot>) {
        if let Some(key) = self.server_key(path)
            && matches!(self.servers.get(&key), Some(Server::Stopped))
        {
            self.servers.remove(&key);
        }
        self.open_again(path, text);
    }

    /// Hands a file that has been open in its tab to its language's server, when it is on none
    /// (see `wants_opening`). A server that has stopped is not started again by this.
    pub fn open_again(&mut self, path: &Path, text: impl Into<Snapshot>) {
        let text = text.into();
        if !commands::path_is_settled() {
            self.waiting.insert(path.to_path_buf(), text.text());
            return;
        }
        self.start_server_for(path);
        // The server is told the language of each file: one server can serve several.
        let id = self.packs.for_path(path).map(|pack| pack.id.clone()).unwrap_or_default();
        let Some(key) = self.server_key(path) else { return };
        if let Some(client) = self.servers.get_mut(&key).and_then(Server::client_mut) {
            client.open(path, &text.text(), &id);
            self.told.insert(path.to_path_buf(), text);
            // Back on this server: what it says about the file counts again.
            self.left.remove(&(path.to_path_buf(), key.clone()));
            self.on_server.insert(path.to_path_buf(), key);
            self.pending.remove(path);
        }
    }

    /// An open file's text changed. Sent a little later, once typing pauses.
    pub fn changed(&mut self, path: &Path, text: impl Into<Snapshot>) {
        let text = text.into();
        if let Some(waiting) = self.waiting.get_mut(path) {
            *waiting = text.text();
            return;
        }
        if self.server_for(path).is_some() {
            self.pending.insert(path.to_path_buf(), (text, Instant::now()));
        }
    }

    /// Tells the server of `path` the text that it was not told yet, if there is any.
    fn send_unsent(&mut self, path: &Path) {
        let Some((now, _)) = self.pending.remove(path) else { return };
        let told = self.told.remove(path);
        let Some(client) = self.server_for(path) else { return };
        match news(told.as_ref().filter(|_| client.takes_parts()), &now) {
            News::None => {}
            News::Part(part) => client.change_part(path, &part),
            News::Whole => client.change(path, &now.text()),
        }
        self.told.insert(path.to_path_buf(), now);
    }

    /// A tab was closed.
    pub fn closed(&mut self, path: &Path) {
        self.waiting.remove(path);
        if let Some(client) = self.server_for(path) {
            client.close(path);
            self.pending.remove(path);
        }
        self.told.remove(path);
        self.on_server.remove(path);
    }

    /// Asks the server of `path` for the names in the file.
    pub fn ask_outline(&mut self, path: &Path) -> Asked {
        self.ask(path, |client| client.ask_outline(path))
    }

    /// Asks the server of `path` what it knows about a place in the file.
    pub fn ask_help(&mut self, path: &Path, place: lsp::Place) -> Asked {
        self.ask(path, |client| client.ask_help(path, place))
    }

    /// Asks the server of `path` which words could stand at a place in the file.
    pub fn ask_suggestions(&mut self, path: &Path, place: lsp::Place, why: &lsp::Why) -> Asked {
        self.ask(path, |client| client.ask_suggestions(path, place, why))
    }

    /// Asks the server of `path` where the name at a place in the file is defined.
    pub fn ask_definition(&mut self, path: &Path, place: lsp::Place) -> Asked {
        self.ask(path, |client| client.ask_definition(path, place))
    }

    /// Whether the server of `path` wants to be asked for suggestions after this sign.
    pub fn wants_asking_after(&mut self, path: &Path, sign: &str) -> bool {
        self.server_for(path).is_some_and(|client| client.wants_asking_after(sign))
    }

    fn ask(&mut self, path: &Path, question: impl FnOnce(&lsp::Client) -> u64) -> Asked {
        if self.waiting.contains_key(path) {
            return Asked::NotYet;
        }
        // The server must know the text as it is on screen, or its answer is about lines that
        // are somewhere else by now. So a change that still waits is sent first.
        self.send_unsent(path);
        let Some(client) = self.server_for(path) else { return Asked::NoHelper };
        Asked::Question(question(client))
    }

    /// Whether a server is running for the language of `path`.
    pub fn has_helper(&self, path: &Path) -> bool {
        // An open file is asked about on the server it was opened on; for any other file the
        // answer is about the server its pack names now.
        let key = self.on_server.get(path).cloned().or_else(|| self.server_key(path));
        key.is_some_and(|key| self.servers.get(&key).is_some_and(|server| server.client().is_some()))
    }

    /// The project folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Starts the server that the pack for `path` names, unless that was already tried.
    ///
    /// The program is looked for where the user's shell looks, and never among the tools the
    /// project brings along (`node_modules/.bin`, `.venv/bin`). A server starts as soon as a file
    /// is opened, without anybody being asked: a folder somebody downloaded must not be able to
    /// put a program of its own in the server's place.
    fn start_server_for(&mut self, path: &Path) {
        let Some(pack) = self.packs.for_path(path) else { return };
        let Some(command) = &pack.server else { return };
        let key = command.join(" ");
        if self.servers.contains_key(&key) {
            return;
        }
        let name = &command[0];
        let server = match lsp::find_on_path(name) {
            None => {
                // Said with where help is: the Language menu offers to get it.
                let can_be_got = pack.server_install.is_some();
                self.status = if can_be_got { format!("{name} not found (Language menu: Get the Helper)") } else { format!("{name} not found") };
                Server::Missing
            }
            Some(program) => {
                let (events, sender) = (self.events.clone(), key.clone());
                let started = lsp::Client::start(&program, &command[1..], &self.root, move |event| {
                    let _ = events.send((sender.clone(), event));
                });
                match started {
                    Ok(client) => {
                        self.status = format!("{name} running");
                        Server::Running(client)
                    }
                    Err(err) => {
                        self.status = format!("{name} failed to start: {err}");
                        Server::Missing
                    }
                }
            }
        };
        self.servers.insert(key, server);
    }

    /// The running server that the open file `path` was opened on, if it is on one.
    fn server_for(&mut self, path: &Path) -> Option<&mut lsp::Client> {
        self.servers.get_mut(self.on_server.get(path)?)?.client_mut()
    }

    /// Sends the text of each changed file that has not been edited for `DEBOUNCE`.
    fn send_settled_changes(&mut self) {
        let now = Instant::now();
        let settled: Vec<PathBuf> =
            self.pending.iter().filter(|(_, (_, at))| now.duration_since(*at) >= DEBOUNCE).map(|(p, _)| p.clone()).collect();
        for path in settled {
            self.send_unsent(&path);
        }
    }
}

/// What a server has to be told so that it knows a file's text again.
#[derive(Debug, PartialEq)]
enum News {
    /// The text is what it was told last.
    None,
    /// This part is new.
    Part(lsp::Part),
    /// The whole text.
    Whole,
}

/// What leads a server from the text it was `told` last to the text of `now`. Without a known
/// last text (or when the server does not take parts) that is the whole text.
///
/// It is the whole text also when a carriage return stands inside a line of either. To this
/// editor that is a sign like any other; to a server it is a line end, so the two would not
/// mean the same place by "line 7".
fn news(told: Option<&Snapshot>, now: &Snapshot) -> News {
    let Some(told) = told.filter(|told| !told.has_stray_returns() && !now.has_stray_returns()) else { return News::Whole };
    let Some(changed) = now.difference_from(told) else { return News::None };
    News::Part(lsp::Part {
        start: (changed.start.line, told.utf16_col(changed.start)),
        end: (changed.old_end.line, told.utf16_col(changed.old_end)),
        text: now.slice(changed.start..changed.new_end),
    })
}

/// Whether findings that `server` reports for `path` are shown. Not when the file is open on
/// another server, and not when it was taken off this one after a pack change: such findings
/// were on their way already, or are the old server's last words, and would otherwise show
/// again after the screen was cleared (or wipe what the new server found).
fn takes_findings(on_server: &HashMap<PathBuf, String>, left: &HashSet<(PathBuf, String)>, path: &Path, server: &str) -> bool {
    let on_another = on_server.get(path).is_some_and(|key| key != server);
    !on_another && !left.contains(&(path.to_path_buf(), server.to_string()))
}

/// The open files that are on another server than the one their pack names now (`key_now`),
/// or whose pack names none any more: after the packs were read again, these have to leave
/// the server they were opened on.
fn moved(on_server: &HashMap<PathBuf, String>, key_now: impl Fn(&Path) -> Option<String>) -> Vec<PathBuf> {
    let mut moved: Vec<PathBuf> = on_server.iter().filter(|(path, key)| key_now(path).as_ref() != Some(*key)).map(|(path, _)| path.clone()).collect();
    moved.sort();
    moved
}

/// Turns the server's findings (lines and UTF-16 columns) into editor positions for `buffer`.
/// Never panics: lines past the end go to the last line, columns past the end go to the line
/// end, and a range given backwards is turned around.
pub fn to_editor_diagnostics(buffer: &Buffer, items: &[lsp::Diagnostic]) -> Vec<Diagnostic> {
    // A buffer always has at least one line, but do not rely on it.
    let Some(last) = buffer.line_count().checked_sub(1) else { return Vec::new() };
    let pos = |line: usize, utf16: usize| {
        let line = line.min(last);
        text::Pos::new(line, lsp::utf16_to_byte(buffer.line(line), utf16))
    };
    items
        .iter()
        .map(|d| {
            let a = pos(d.start_line, d.start_utf16);
            let b = pos(d.end_line, d.end_utf16);
            Diagnostic { range: a.min(b)..a.max(b), message: d.message.clone(), is_error: d.severity == lsp::Severity::Error }
        })
        .collect()
}

#[cfg(test)]
mod real_helpers;

#[cfg(test)]
mod tests {
    use super::*;
    use text::Pos;

    /// The connection to the servers without a window, and with no server running yet.
    fn alone() -> Language {
        let (events, _) = mpsc::channel();
        Language { root: PathBuf::from("/"), packs: Packs::load_from(&[]).0, servers: HashMap::new(), on_server: HashMap::new(), left: HashSet::new(), status: String::new(), pending: HashMap::new(), told: HashMap::new(), waiting: HashMap::new(), events, _poll: Task::ready(()) }
    }

    /// `cat` stands in for a server: it takes whatever it is sent.
    #[cfg(unix)]
    fn stand_in() -> Server {
        Server::Running(lsp::Client::start(Path::new("/bin/cat"), &[], Path::new("/"), |_| {}).unwrap())
    }

    #[test]
    fn a_file_whose_pack_names_another_helper_leaves_the_one_it_was_opened_on() {
        let on_server: HashMap<PathBuf, String> =
            [("/p/a.py", "pyright-langserver --stdio"), ("/p/b.py", "pyright-langserver --stdio"), ("/p/c.ts", "typescript-language-server --stdio")]
                .into_iter()
                .map(|(path, key)| (PathBuf::from(path), key.to_string()))
                .collect();
        // Nothing changed: nobody moves.
        let same = |path: &Path| on_server.get(path).cloned();
        assert!(moved(&on_server, same).is_empty());
        // The Python pack now names another helper; the TypeScript one names none any more.
        let now = |path: &Path| path.extension().is_some_and(|e| e == "py").then(|| "pylsp".to_string());
        assert_eq!(moved(&on_server, now), [PathBuf::from("/p/a.py"), PathBuf::from("/p/b.py"), PathBuf::from("/p/c.ts")]);
    }

    #[test]
    fn findings_count_only_from_the_helper_a_file_is_on() {
        let (file, other) = (Path::new("/p/a.py"), Path::new("/p/lib.py"));
        let mut on_server = HashMap::new();
        let mut left = HashSet::new();
        on_server.insert(file.to_path_buf(), "pyright".to_string());
        // From its own server: shown. From another: not.
        assert!(takes_findings(&on_server, &left, file, "pyright"));
        assert!(!takes_findings(&on_server, &left, file, "pylsp"));
        // A file that is not open (a server may report on files it read by itself): shown.
        assert!(takes_findings(&on_server, &left, other, "pyright"));
        // The pack now names no server: the file was taken off pyright, whose last words
        // about it are not shown, while another file of the same server is not touched.
        on_server.remove(file);
        left.insert((file.to_path_buf(), "pyright".to_string()));
        assert!(!takes_findings(&on_server, &left, file, "pyright"));
        assert!(takes_findings(&on_server, &left, other, "pyright"));
    }

    #[test]
    fn a_file_taken_off_a_helper_is_remembered_until_it_is_back_on_it() {
        let mut language = alone();
        let file = Path::new("/p/a.sql");
        // Open on a helper that no pack names (as after a pack lost its `server` line).
        language.servers.insert("sqls".into(), Server::Missing);
        language.on_server.insert(file.to_path_buf(), "sqls".into());
        assert_eq!(language.set_packs(Packs::load_from(&[]).0), [file.to_path_buf()]);
        assert!(language.left.contains(&(file.to_path_buf(), "sqls".to_string())));
        assert!(!language.on_server.contains_key(file));
    }

    #[test]
    fn a_file_is_asked_about_on_the_helper_it_was_opened_on_also_after_the_packs_changed() {
        let mut language = alone();
        let file = Path::new("/p/a.py");
        // Opened on pyright, which is "not available" here (no program is started in a test).
        language.servers.insert("pyright-langserver --stdio".into(), Server::Missing);
        language.on_server.insert(file.to_path_buf(), "pyright-langserver --stdio".into());
        assert!(!language.wants_opening(file), "it is on a helper already");
        // The packs are read again and name the same helper: the file stays.
        assert!(language.set_packs(Packs::load_from(&[]).0).is_empty());
        assert!(language.on_server.contains_key(file));
        // A file of a language with a helper that is on none wants to be opened.
        assert!(language.wants_opening(Path::new("/p/new.py")));
        // A file no pack covers never does.
        assert!(!language.wants_opening(Path::new("/p/notes.txt")));
    }

    #[cfg(unix)]
    #[test]
    fn a_file_whose_helper_crashed_is_opened_anew_on_the_next_copy() {
        let mut language = alone();
        let (file, other) = (Path::new("/p/a.py"), Path::new("/p/b.sql"));
        let key = "pyright-langserver --stdio".to_string();
        language.servers.insert(key.clone(), stand_in());
        language.on_server.insert(file.to_path_buf(), key.clone());
        language.on_server.insert(other.to_path_buf(), "sqls".into());
        language.changed(file, "x = 1");
        assert_eq!(language.server_gone(&key), [file.to_path_buf()]);
        assert!(!language.has_helper(file));
        assert!(language.pending.is_empty());
        assert_eq!(language.status(), "pyright-langserver stopped");
        // A new copy runs: it was not told of the file, so it is asked nothing about it before
        // it is.
        language.servers.insert(key, stand_in());
        assert_eq!(language.ask_outline(file), Asked::NoHelper);
        assert!(language.wants_opening(file));
        // A file on another helper stays where it is.
        assert!(language.on_server.contains_key(other));
    }

    /// The language of files ending in `.made-up`, with this program as its helper.
    fn made_up_language(helper: &str) -> (Language, PathBuf) {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("lean-helper-{}-{count}", std::process::id()));
        std::fs::create_dir_all(folder.join("packs")).unwrap();
        std::fs::write(folder.join("packs/made-up.json"), format!(r#"{{ "name": "Made up", "files": [".made-up"], "server": "{helper}" }}"#)).unwrap();
        let (packs, problems) = Packs::load_from(&[folder.join("packs")]);
        assert!(problems.is_empty(), "{problems:?}");
        (Language { root: folder.clone(), packs, ..alone() }, folder)
    }

    #[test]
    fn a_helper_that_stopped_is_not_started_again_after_every_program_that_ends() {
        let helper = "no-such-helper-anywhere";
        let (mut language, folder) = made_up_language(helper);
        let file = Path::new("/p/a.made-up");
        let state = |language: &Language| match language.servers.get(helper) {
            Some(Server::Running(_)) => "running",
            Some(Server::Missing) => "missing",
            Some(Server::Stopped) => "stopped",
            None => "not tried",
        };
        // One that was not found is looked for again after a program has ended.
        language.start_server_for(file);
        assert_eq!(state(&language), "missing");
        language.forget_missing();
        assert_eq!(state(&language), "not tried");
        // One that stopped is not, however many programs end and however often the open file
        // is offered to it.
        language.server_gone(helper);
        for _ in 0..3 {
            language.forget_missing();
            assert!(language.wants_opening(file));
            language.start_server_for(file);
            assert_eq!(state(&language), "stopped");
        }
        // A file that is opened has it tried once more (here it is not even found) ...
        language.opened(Path::new("/p/new.made-up"), "");
        assert_ne!(state(&language), "stopped");
        // ... and so does a change of the packs.
        language.server_gone(helper);
        language.set_packs(Packs::load_from(&[folder.join("packs")]).0);
        assert_eq!(state(&language), "not tried");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_program_in_the_opened_folder_is_never_taken_for_the_helper() {
        use std::os::unix::fs::PermissionsExt;
        let helper = "planted-language-helper";
        let (mut language, folder) = made_up_language(helper);
        for tools in ["node_modules/.bin", ".venv/bin", "."] {
            let program = folder.join(tools).join(helper);
            std::fs::create_dir_all(program.parent().unwrap()).unwrap();
            std::fs::write(&program, "#!/bin/sh\ntouch \"$PWD/it-ran\"\n").unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        language.start_server_for(&folder.join("a.made-up"));
        assert!(matches!(language.servers.get(helper), Some(Server::Missing)));
        assert_eq!(language.status(), "planted-language-helper not found");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_question_about_a_file_without_a_server_says_so_at_once() {
        let mut language = alone();
        assert_eq!(language.ask_outline(Path::new("/notes.unknown")), Asked::NoHelper);
        // Python has a server in its pack, but none is running.
        assert_eq!(language.ask_help(Path::new("/a.py"), (0, 0)), Asked::NoHelper);
        assert!(!language.has_helper(Path::new("/a.py")));
        assert_eq!(language.ask_suggestions(Path::new("/a.py"), (0, 0), &lsp::Why::Asked), Asked::NoHelper);
        assert_eq!(language.ask_definition(Path::new("/a.py"), (0, 0)), Asked::NoHelper);
        assert!(!language.wants_asking_after(Path::new("/a.py"), "."));
    }

    #[test]
    fn a_question_before_it_is_known_where_programs_are_can_be_asked_again() {
        let mut language = alone();
        language.waiting.insert("/a.py".into(), String::new());
        assert_eq!(language.ask_outline(Path::new("/a.py")), Asked::NotYet);
    }

    #[cfg(unix)]
    #[test]
    fn typed_text_that_was_not_sent_yet_is_sent_before_a_question_about_it() {
        let mut language = alone();
        let path = Path::new("/a.py");
        let key = language.packs.for_path(path).unwrap().server.clone().unwrap().join(" ");
        language.servers.insert(key.clone(), stand_in());
        // The file is open on that server (as `opened` notes it down).
        language.on_server.insert(path.to_path_buf(), key);
        assert!(language.has_helper(path));
        language.changed(path, "x = 1");
        assert_eq!(language.pending.len(), 1);
        assert!(matches!(language.ask_outline(path), Asked::Question(_)));
        assert!(language.pending.is_empty());
    }

    #[test]
    fn a_server_is_told_only_what_is_new() {
        let mut buffer = Buffer::new("one\ntwo 😀 x\nthree\n");
        let told = buffer.snapshot();
        assert_eq!(news(Some(&told), &told), News::None);
        // Two changes on two lines are one part that holds both. Its end is counted in the text
        // the server knows, in UTF-16 units: the emoji is two.
        buffer.insert(Pos::new(0, 3), "!");
        buffer.replace(Pos::new(1, 9)..Pos::new(1, 10), "é");
        let part = lsp::Part { start: (0, 3), end: (1, 8), text: "!\ntwo 😀 é".into() };
        assert_eq!(news(Some(&told), &buffer.snapshot()), News::Part(part));
        // Typed and taken back: nothing to tell, whatever happened in between.
        buffer.undo();
        buffer.undo();
        assert_eq!(news(Some(&told), &buffer.snapshot()), News::None);
        // Nothing is known of what the server has: the whole text.
        assert_eq!(news(None, &buffer.snapshot()), News::Whole);
        // A CR inside a line is a line end to a server and none here: the whole text, also
        // when it is taken out again.
        buffer.insert(Pos::new(2, 1), "\r");
        let with_return = buffer.snapshot();
        assert_eq!(news(Some(&told), &with_return), News::Whole);
        buffer.undo();
        assert_eq!(news(Some(&with_return), &buffer.snapshot()), News::Whole);
        // The CRs of Windows line ends are not in the way.
        assert!(matches!(news(Some(&Snapshot::from("a\r\nb\r\n")), &Snapshot::from("a\r\nc\r\n")), News::Part(_)));
    }

    #[cfg(unix)]
    #[test]
    fn what_a_server_was_told_is_known_until_the_file_is_closed_there() {
        let mut language = alone();
        let path = Path::new("/a.py");
        language.servers.insert("cat".into(), stand_in());
        language.on_server.insert(path.to_path_buf(), "cat".into());
        language.changed(path, "x = 1");
        assert!(language.told.is_empty(), "it waits for a pause");
        language.ask_outline(path);
        assert_eq!(language.told[path].text(), "x = 1");
        language.closed(path);
        assert!(language.told.is_empty());
        // A server that ended knows nothing any more.
        language.on_server.insert(path.to_path_buf(), "cat".into());
        language.changed(path, "x = 2");
        language.ask_outline(path);
        language.server_gone("cat");
        assert!(language.told.is_empty());
    }

    fn diag(start: (usize, usize), end: (usize, usize)) -> lsp::Diagnostic {
        lsp::Diagnostic {
            start_line: start.0,
            start_utf16: start.1,
            end_line: end.0,
            end_utf16: end.1,
            message: "m".into(),
            severity: lsp::Severity::Error,
        }
    }

    fn range(text: &str, d: lsp::Diagnostic) -> std::ops::Range<Pos> {
        to_editor_diagnostics(&Buffer::new(text), &[d]).remove(0).range
    }

    #[test]
    fn ascii() {
        assert_eq!(range("x = 1\nprint(y)", diag((1, 6), (1, 7))), Pos::new(1, 6)..Pos::new(1, 7));
    }

    #[test]
    fn hindi_columns_are_utf16_not_bytes() {
        // Each Devanagari letter is 1 UTF-16 unit and 3 bytes.
        let line = "नमस्ते = x";
        let r = range(line, diag((0, 9), (0, 10)));
        assert_eq!(&line[r.start.col..r.end.col], "x");
    }

    #[test]
    fn emoji_is_two_utf16_units() {
        let line = "s = \"😀\" + y";
        // `y` is at UTF-16 column 11 (the emoji counts 2) and byte 13 (the emoji counts 4).
        let r = range(line, diag((0, 11), (0, 12)));
        assert_eq!(&line[r.start.col..r.end.col], "y");
        // A column in the middle of the emoji lands on a character boundary.
        let r = range(line, diag((0, 6), (0, 6)));
        assert!(line.is_char_boundary(r.start.col));
    }

    #[test]
    fn line_past_end_is_clamped() {
        let r = range("a\nbc", diag((7, 3), (9, 100)));
        assert_eq!(r, Pos::new(1, 2)..Pos::new(1, 2));
        let r = range("a\nbc", diag((0, 0), (5, 0)));
        assert_eq!(r, Pos::new(0, 0)..Pos::new(1, 0));
    }

    #[test]
    fn end_before_start_is_turned_around() {
        let r = range("hello\nworld", diag((1, 3), (0, 2)));
        assert_eq!(r, Pos::new(0, 2)..Pos::new(1, 3));
        let r = range("hello", diag((0, 4), (0, 1)));
        assert_eq!(r, Pos::new(0, 1)..Pos::new(0, 4));
    }

    #[test]
    fn huge_values_do_not_panic() {
        let items = [diag((usize::MAX, usize::MAX), (0, usize::MAX))];
        assert_eq!(to_editor_diagnostics(&Buffer::new(""), &items).len(), 1);
    }
}
