//! Connects the open files to the language server and brings its findings back to the screen.
//!
//! The server's messages arrive on a background thread. They are put on a channel, and a small
//! task on the UI thread picks them up every 50 ms and emits them as `LanguageEvent`s. The same
//! task sends typed changes to the server, at most once per 150 ms per file.

use crate::editor::Diagnostic;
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
    /// None when no server is installed or it failed to start.
    client: Option<lsp::Client>,
    /// One line for the status bar, e.g. "pyright running".
    status: String,
    /// Changed files whose new text has not been sent yet, with the time of the last edit.
    pending: HashMap<PathBuf, (String, Instant)>,
    /// The polling task; dropping it (with `Language`) stops it.
    _poll: Option<Task<()>>,
}

impl EventEmitter<LanguageEvent> for Language {}

impl Language {
    /// Starts the language server for the project at `root`, if one is installed.
    pub fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        let Some(program) = lsp::find_server(&root) else {
            return Self::without_server("pyright not found".into());
        };

        // The server's events come in on a background thread; hand them to the UI thread.
        let (tx, rx) = mpsc::channel::<lsp::Event>();
        let client = match lsp::Client::start(&program, &root, move |event| {
            let _ = tx.send(event);
        }) {
            Ok(client) => client,
            Err(err) => return Self::without_server(format!("pyright failed to start: {err}")),
        };

        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let alive = this.update(cx, |this, cx| {
                while let Ok(lsp::Event::Diagnostics { path, items }) = rx.try_recv() {
                    cx.emit(LanguageEvent::Diagnostics { path, items });
                }
                this.send_settled_changes();
            });
            // The entity is gone: stop.
            if alive.is_err() {
                break;
            }
        });

        Self { client: Some(client), status: "pyright running".into(), pending: HashMap::new(), _poll: Some(poll) }
    }

    fn without_server(status: String) -> Self {
        Self { client: None, status, pending: HashMap::new(), _poll: None }
    }

    /// One short line for the status bar: "pyright running", "pyright not found", or
    /// "pyright failed to start: <reason>".
    pub fn status(&self) -> &str {
        &self.status
    }

    /// A file was opened in a tab.
    pub fn opened(&mut self, path: &Path, text: &str) {
        if let Some(client) = self.client_for(path) {
            client.open(path, text);
            self.pending.remove(path);
        }
    }

    /// An open file's text changed. Sent a little later, once typing pauses.
    pub fn changed(&mut self, path: &Path, text: &str) {
        if self.client.is_some() && is_python(path) {
            self.pending.insert(path.to_path_buf(), (text.to_string(), Instant::now()));
        }
    }

    /// A tab was closed.
    pub fn closed(&mut self, path: &Path) {
        if let Some(client) = self.client_for(path) {
            client.close(path);
            self.pending.remove(path);
        }
    }

    /// The client, if there is one and `path` is a file the server understands.
    fn client_for(&mut self, path: &Path) -> Option<&mut lsp::Client> {
        if is_python(path) { self.client.as_mut() } else { None }
    }

    /// Sends the text of each changed file that has not been edited for `DEBOUNCE`.
    fn send_settled_changes(&mut self) {
        let Some(client) = self.client.as_mut() else { return };
        let now = Instant::now();
        let settled: Vec<PathBuf> =
            self.pending.iter().filter(|(_, (_, at))| now.duration_since(*at) >= DEBOUNCE).map(|(p, _)| p.clone()).collect();
        for path in settled {
            if let Some((text, _)) = self.pending.remove(&path) {
                client.change(&path, &text);
            }
        }
    }
}

fn is_python(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "py")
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
