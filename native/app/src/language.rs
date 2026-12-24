//! Connects the open files to their language servers and brings the findings back to the screen.
//! Which server a file needs comes from its pack; a language without a server gets none.
//!
//! The server's messages arrive on a background thread. They are put on a channel, and a small
//! task on the UI thread picks them up every 50 ms and emits them as `LanguageEvent`s. The same
//! task sends typed changes to the server, at most once per 150 ms per file.

use crate::editor::Diagnostic;
use config::Packs;
use gpui::{Context, EventEmitter, Task};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use text::Buffer;

/// How often the UI thread looks for news from the server.
const POLL: Duration = Duration::from_millis(50);
/// How long a file must be left alone before its new text is sent.
const DEBOUNCE: Duration = Duration::from_millis(150);

pub enum LanguageEvent {
    /// The complete, current list of problems for one file.
    Diagnostics { path: PathBuf, items: Vec<lsp::Diagnostic> },
}

pub struct Language {
    /// The project folder; servers are started in it.
    root: PathBuf,
    /// Which pack covers which file, and which server each pack names.
    packs: Packs,
    /// One server per program, by its command line, started when the first file of a language
    /// that names it is opened. Packs that name the same program share it (JavaScript and
    /// TypeScript do). `None` means it was tried and is not available, so it is not tried again.
    servers: HashMap<String, Option<lsp::Client>>,
    /// One line for the status bar, e.g. "pyright-langserver running". Empty until a file of a
    /// language with a server has been opened.
    status: String,
    /// Changed files whose new text has not been sent yet, with the time of the last edit.
    pending: HashMap<PathBuf, (String, Instant)>,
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
    /// Nothing is started here: each language's server starts with its first opened file.
    pub fn new(root: PathBuf, packs: Packs, cx: &mut Context<Self>) -> Self {
        // The servers' events come in on background threads; hand them to the UI thread.
        let (events, rx) = mpsc::channel::<(String, lsp::Event)>();
        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let alive = this.update(cx, |this, cx| {
                while let Ok((server, event)) = rx.try_recv() {
                    match event {
                        lsp::Event::Diagnostics { path, items } => cx.emit(LanguageEvent::Diagnostics { path, items }),
                        // A server that is gone is said to be gone, not "running", and is not
                        // sent anything any more.
                        lsp::Event::Stopped => {
                            if this.servers.get(&server).is_some_and(Option::is_some) {
                                this.servers.insert(server.clone(), None);
                                this.status = format!("{} stopped", server.split(' ').next().unwrap_or(&server));
                                cx.notify();
                            }
                        }
                    }
                }
                // Now that it is known where programs are, the files that waited are opened.
                if !this.waiting.is_empty() && commands::path_is_settled() {
                    for (path, text) in std::mem::take(&mut this.waiting) {
                        this.opened(&path, &text);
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
        Self { root, packs, servers: HashMap::new(), status: String::new(), pending: HashMap::new(), waiting: HashMap::new(), events, _poll: poll }
    }

    /// One short line for the status bar: "<server> running", "<server> not found", or
    /// "<server> failed to start: <reason>". Empty when no server has been needed yet.
    pub fn status(&self) -> &str {
        &self.status
    }

    /// A file was opened in a tab. Starts its language's server if that is not running yet.
    pub fn opened(&mut self, path: &Path, text: &str) {
        if !commands::path_is_settled() {
            self.waiting.insert(path.to_path_buf(), text.to_string());
            return;
        }
        self.start_server_for(path);
        // The server is told the language of each file: one server can serve several.
        let id = self.packs.for_path(path).map(|pack| pack.id.clone()).unwrap_or_default();
        if let Some(client) = self.server_for(path) {
            client.open(path, text, &id);
            self.pending.remove(path);
        }
    }

    /// An open file's text changed. Sent a little later, once typing pauses.
    pub fn changed(&mut self, path: &Path, text: &str) {
        if let Some(waiting) = self.waiting.get_mut(path) {
            *waiting = text.to_string();
            return;
        }
        if self.server_for(path).is_some() {
            self.pending.insert(path.to_path_buf(), (text.to_string(), Instant::now()));
        }
    }

    /// A tab was closed.
    pub fn closed(&mut self, path: &Path) {
        self.waiting.remove(path);
        if let Some(client) = self.server_for(path) {
            client.close(path);
            self.pending.remove(path);
        }
    }

    /// Starts the server that the pack for `path` names, unless that was already tried.
    fn start_server_for(&mut self, path: &Path) {
        let Some(pack) = self.packs.for_path(path) else { return };
        let Some(command) = &pack.server else { return };
        let key = command.join(" ");
        if self.servers.contains_key(&key) {
            return;
        }
        let name = &command[0];
        let client = match lsp::find_program(name, &self.root) {
            None => {
                self.status = format!("{name} not found");
                None
            }
            Some(program) => {
                let (events, server) = (self.events.clone(), key.clone());
                let started = lsp::Client::start(&program, &command[1..], &self.root, move |event| {
                    let _ = events.send((server.clone(), event));
                });
                match started {
                    Ok(client) => {
                        self.status = format!("{name} running");
                        Some(client)
                    }
                    Err(err) => {
                        self.status = format!("{name} failed to start: {err}");
                        None
                    }
                }
            }
        };
        self.servers.insert(key, client);
    }

    /// The running server for the language of `path`, if there is one.
    fn server_for(&mut self, path: &Path) -> Option<&mut lsp::Client> {
        let pack = self.packs.for_path(path)?;
        self.servers.get_mut(&pack.server.as_ref()?.join(" "))?.as_mut()
    }

    /// Sends the text of each changed file that has not been edited for `DEBOUNCE`.
    fn send_settled_changes(&mut self) {
        let now = Instant::now();
        let settled: Vec<PathBuf> =
            self.pending.iter().filter(|(_, (_, at))| now.duration_since(*at) >= DEBOUNCE).map(|(p, _)| p.clone()).collect();
        for path in settled {
            if let Some((text, _)) = self.pending.remove(&path) {
                if let Some(client) = self.server_for(&path) {
                    client.change(&path, &text);
                }
            }
        }
    }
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
mod tests {
    use super::*;
    use text::Pos;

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
