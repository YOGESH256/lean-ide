//! Talks to a language server (pyright, for example) over its standard input and output.
//! No screen code here. Which server to start, and for which language, comes from a pack.
//!
//! One `Client` owns one server process. Calls from the app (`open`, `change`, `close`) become
//! notifications; a reader thread assembles the server's messages, answers its requests and turns
//! `textDocument/publishDiagnostics` into `Event::Diagnostics` for the app.
//!
//! The app can also ask something (`ask_outline`, `ask_help`, `ask_suggestions`,
//! `ask_definition`). Asking returns at once with a
//! number; the answer comes later as an event with the same number.

mod completion;
mod definition;
mod help;
mod outline;
mod problems;
pub use completion::{Suggestion, Suggestions, TextChange, Why, read_suggestions, strip_snippet};
pub use definition::{Target, read_definition};
pub use help::{Help, read_help};
pub use outline::{Kind, Place, Symbol, entry_at, outline_from_text, read_symbols};
pub use problems::{ProblemRow, Problems};

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

impl Severity {
    /// The protocol's number (1 error .. 4 hint). Missing or unknown counts as an error.
    pub fn from_lsp(n: Option<u64>) -> Self {
        match n {
            Some(2) => Severity::Warning,
            Some(3) => Severity::Info,
            Some(4) => Severity::Hint,
            _ => Severity::Error,
        }
    }
}

/// One problem in one file. Columns are counted the way the protocol counts them, in UTF-16
/// units; `utf16_to_byte` turns one into a byte offset inside its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub start_line: usize,
    pub start_utf16: usize,
    pub end_line: usize,
    pub end_utf16: usize,
    pub message: String,
    pub severity: Severity,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// The complete, current list of problems for one file (replaces the previous list).
    Diagnostics { path: PathBuf, items: Vec<Diagnostic> },
    /// The answer to `ask_outline`. Empty when the server knows no names in the file, and also
    /// when it could not answer: for the person looking, the two are the same.
    Outline { id: u64, symbols: Vec<Symbol> },
    /// The answer to `ask_help`. Empty when nothing is known about that place.
    Help { id: u64, parts: Vec<Help> },
    /// The answer to `ask_suggestions`. When the server could not answer (the text changed
    /// while it was thinking, say) it is empty and says that it is not complete.
    Suggestions { id: u64, found: Suggestions },
    /// The answer to `ask_definition`. Empty when the server found nothing.
    Definition { id: u64, targets: Vec<Target> },
    /// The server's output has ended: the server is gone (it was stopped, or it could not
    /// run at all, such as a script whose own interpreter is not found).
    Stopped,
}

/// The id of our `initialize` request; its reply means the server is ready.
const INIT_ID: u64 = 0;
const SHUTDOWN_ID: u64 = 1;
/// The number of the next question. It is shared by all servers, so an answer can never be
/// taken for the answer of another server, or of the one that ran before.
static NEXT_ID: AtomicU64 = AtomicU64::new(2);

/// What was asked under a number: it says how the answer is to be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Question {
    Outline,
    Help,
    Suggestions,
    Definition,
}

impl Question {
    fn method(self) -> &'static str {
        match self {
            Question::Outline => "textDocument/documentSymbol",
            Question::Help => "textDocument/hover",
            Question::Suggestions => "textDocument/completion",
            Question::Definition => "textDocument/definition",
        }
    }

    /// The event for the server's reply. A reply that is an error (the server does not know
    /// the question, or the text changed while it was thinking) has no `result`, which reads
    /// as an answer that says nothing.
    fn answer(self, id: u64, reply: &Value) -> Event {
        let result = reply.get("result").unwrap_or(&Value::Null);
        match self {
            Question::Outline => Event::Outline { id, symbols: read_symbols(result) },
            Question::Help => Event::Help { id, parts: read_help(result) },
            Question::Suggestions => {
                let mut found = read_suggestions(result);
                found.incomplete |= reply.get("error").is_some();
                Event::Suggestions { id, found }
            }
            Question::Definition => Event::Definition { id, targets: read_definition(result) },
        }
    }
}

/// A stretch of a file that has another text now. Places are as the server counts them: line,
/// then column in UTF-16 units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// Where the stretch starts and ends in the text the server was last told.
    pub start: Place,
    pub end: Place,
    /// What stands there now.
    pub text: String,
}

/// Whether a server, by its answer to `initialize`, can be told of a change as the parts that
/// are new ("incremental sync", kind 2). It says so in one of two forms: the number alone, or an
/// object with the number as `change`. Whatever else it says, it gets the whole text.
fn takes_parts(answer: &Value) -> bool {
    let sync = &answer["capabilities"]["textDocumentSync"];
    sync.as_u64().or(sync["change"].as_u64()) == Some(2)
}

/// How long a dropped client waits for the server to leave on its own before killing it.
const EXIT_GRACE: Duration = Duration::from_millis(1500);

/// The one way bytes reach the server. Until the reply to `initialize` arrives, notifications
/// from the app wait in `queue`, in order.
struct Writer {
    /// Where framed messages go. A thread of its own writes them to the server, so a server
    /// that is slow to read (or hung) can never hold up the caller: not the window, and not
    /// the thread that reads the server's output. None once the client is shutting down.
    out: Option<Sender<Vec<u8>>>,
    ready: bool,
    queue: Vec<Value>,
    /// The questions that are not answered yet, by their number.
    asked: HashMap<u64, Question>,
    /// The signs after which the server wants to be asked for suggestions (a "." mostly). It
    /// names them when it starts; empty until then.
    signs: Vec<String>,
    /// The server can be told of a change as the part that is new (see `takes_parts`). False
    /// until it has said so.
    takes_parts: bool,
}

impl Writer {
    fn write(&mut self, msg: &Value) {
        if let Some(out) = &self.out {
            let body = msg.to_string();
            let framed = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
            // A server that is gone shows up as a closed channel; nothing useful to do about it.
            let _ = out.send(framed.into_bytes());
        }
    }

    /// Sends now if the server is ready, otherwise keeps the message for later.
    fn send_or_queue(&mut self, msg: Value) {
        if self.ready {
            self.write(&msg);
        } else {
            self.queue.push(msg);
        }
    }

    /// Asks the server something and returns the number of the question. Only the last question
    /// of each kind counts: the cursor has moved on, or the text has changed. So one of the
    /// same kind that is still open is taken back, and a slow server is not kept busy with
    /// answers nobody waits for.
    fn ask(&mut self, question: Question, params: Value) -> u64 {
        let old: Vec<u64> = self.asked.iter().filter(|(_, asked)| **asked == question).map(|(id, _)| *id).collect();
        for old in old {
            self.asked.remove(&old);
            if self.ready {
                self.write(&json!({ "jsonrpc": "2.0", "method": "$/cancelRequest", "params": { "id": old } }));
            } else {
                // Not even sent yet.
                self.queue.retain(|msg| msg.get("id").and_then(Value::as_u64) != Some(old));
            }
        }
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        self.asked.insert(id, question);
        self.send_or_queue(json!({ "jsonrpc": "2.0", "id": id, "method": question.method(), "params": params }));
        id
    }

    /// The server answered `initialize`: note what it says about itself, say `initialized`,
    /// then send what waited.
    fn become_ready(&mut self, answer: &Value) {
        let signs = answer["capabilities"]["completionProvider"]["triggerCharacters"].as_array();
        self.signs = signs.map(|signs| signs.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        self.takes_parts = takes_parts(answer);
        self.write(&json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }));
        // Editors follow up with their settings. We have none to give, but some servers (pyright
        // 1.1.401, for one) check nothing until this notice has come.
        self.write(&json!({ "jsonrpc": "2.0", "method": "workspace/didChangeConfiguration", "params": { "settings": {} } }));
        for msg in std::mem::take(&mut self.queue) {
            self.write(&msg);
        }
        self.ready = true;
    }
}

pub struct Client {
    writer: Arc<Mutex<Writer>>,
    child: Child,
    /// Document version per open file; bumped on every change.
    versions: HashMap<PathBuf, i64>,
}

impl Client {
    /// Starts the server `program` with `args` for the project at `root`. `on_event` is called
    /// on a background thread each time the server reports something.
    pub fn start(program: &Path, args: &[String], root: &Path, on_event: impl Fn(Event) + Send + 'static) -> io::Result<Self> {
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // The server starts helpers of its own (node, python): they are looked for where the
        // user's shell would look, also when this app was started from the Dock.
        if let Some(path) = commands::search_path() {
            command.env("PATH", path);
        }
        // Its own process group, so a forced stop also reaches helpers it starts (the pip
        // `pyright-langserver` is a Python script that runs node as a child).
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn()?;
        // The only place that touches the server's input: it writes what arrives on the
        // channel and ends (closing the input) when the channel is closed or the server is gone.
        let (out, messages) = std::sync::mpsc::channel::<Vec<u8>>();
        if let Some(mut stdin) = child.stdin.take() {
            std::thread::spawn(move || {
                for bytes in messages {
                    if stdin.write_all(&bytes).and_then(|_| stdin.flush()).is_err() {
                        break;
                    }
                }
            });
        }
        let stdout = child.stdout.take().expect("stdout is piped");

        let writer = Arc::new(Mutex::new(Writer { out: Some(out), ready: false, queue: Vec::new(), asked: HashMap::new(), signs: Vec::new(), takes_parts: false }));
        let root_uri = path_to_uri(root);
        let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        writer.lock().unwrap().write(&json!({
            "jsonrpc": "2.0",
            "id": INIT_ID,
            "method": "initialize",
            "params": {
                "processId": std::process::id(),
                "rootUri": root_uri,
                "workspaceFolders": [{ "uri": root_uri, "name": name }],
                "capabilities": {
                    "textDocument": {
                        "synchronization": { "dynamicRegistration": false, "didSave": false },
                        "publishDiagnostics": { "relatedInformation": false },
                        "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                        "hover": { "contentFormat": ["markdown", "plaintext"] },
                        // Suggestions as plain text: this editor has no places to tab through.
                        "completion": {
                            "contextSupport": true,
                            "completionItem": { "snippetSupport": false, "insertReplaceSupport": true, "labelDetailsSupport": true },
                        },
                        "definition": { "linkSupport": true },
                    },
                    "workspace": { "configuration": true, "workspaceFolders": true },
                },
            },
        }));

        let reader_writer = writer.clone();
        std::thread::spawn(move || read_loop(stdout, reader_writer, on_event));
        Ok(Self { writer, child, versions: HashMap::new() })
    }

    /// Tells the server a file is open, with its text. `language_id` is what the server calls
    /// the file's language ("python", "typescriptreact"). It is said per file, because one
    /// server can serve several languages: the same program checks JavaScript and TypeScript.
    pub fn open(&mut self, path: &Path, text: &str, language_id: &str) {
        self.versions.insert(path.to_path_buf(), 1);
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": path_to_uri(path), "languageId": language_id, "version": 1, "text": text,
            }}),
        );
    }

    /// Tells the server the file's whole new text.
    pub fn change(&mut self, path: &Path, text: &str) {
        self.changed(path, json!({ "text": text }));
    }

    /// Whether the server can be told of a change with `change_part`. Not before it has said
    /// so, which is a moment after it was started.
    pub fn takes_parts(&self) -> bool {
        self.writer.lock().unwrap().takes_parts
    }

    /// Tells the server which part of the file has another text now. The part must be about
    /// exactly the text the server was last told, or it has a wrong text from then on; whoever
    /// is not sure uses `change`. Only for a server that `takes_parts`.
    pub fn change_part(&mut self, path: &Path, part: &Part) {
        let place = |(line, character): Place| json!({ "line": line, "character": character });
        self.changed(path, json!({ "range": { "start": place(part.start), "end": place(part.end) }, "text": part.text }));
    }

    /// Sends one change of a file, as the protocol writes it down.
    fn changed(&mut self, path: &Path, change: Value) {
        let version = self.versions.entry(path.to_path_buf()).or_insert(1);
        *version += 1;
        let version = *version;
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": path_to_uri(path), "version": version },
                "contentChanges": [change],
            }),
        );
    }

    /// Tells the server the file is closed.
    pub fn close(&mut self, path: &Path) {
        self.versions.remove(path);
        self.notify("textDocument/didClose", json!({ "textDocument": { "uri": path_to_uri(path) } }));
    }

    /// Asks for the names in an open file. The answer comes as `Event::Outline` with the number
    /// returned here. A second question of this kind takes the first one back.
    pub fn ask_outline(&self, path: &Path) -> u64 {
        self.writer.lock().unwrap().ask(Question::Outline, json!({ "textDocument": { "uri": path_to_uri(path) } }))
    }

    /// Asks what is known about a place in an open file. The answer comes as `Event::Help` with
    /// the number returned here. A second question of this kind takes the first one back.
    pub fn ask_help(&self, path: &Path, place: Place) -> u64 {
        self.writer.lock().unwrap().ask(Question::Help, at_place(path, place))
    }

    /// Asks which words could stand at a place in an open file. The answer comes as
    /// `Event::Suggestions` with the number returned here. A second question of this kind
    /// takes the first one back.
    pub fn ask_suggestions(&self, path: &Path, place: Place, why: &Why) -> u64 {
        let mut params = at_place(path, place);
        params["context"] = why.context();
        self.writer.lock().unwrap().ask(Question::Suggestions, params)
    }

    /// Asks where the name at a place in an open file is defined. The answer comes as
    /// `Event::Definition` with the number returned here. A second question of this kind takes
    /// the first one back.
    pub fn ask_definition(&self, path: &Path, place: Place) -> u64 {
        self.writer.lock().unwrap().ask(Question::Definition, at_place(path, place))
    }

    /// Whether the server wants to be asked for suggestions after this sign was typed.
    pub fn wants_asking_after(&self, sign: &str) -> bool {
        self.writer.lock().unwrap().signs.iter().any(|known| known == sign)
    }

    fn notify(&self, method: &str, params: Value) {
        let msg = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        self.writer.lock().unwrap().send_or_queue(msg);
    }
}

/// What a question about a place in a file is sent with.
fn at_place(path: &Path, (line, utf16): Place) -> Value {
    json!({ "textDocument": { "uri": path_to_uri(path) }, "position": { "line": line, "character": utf16 } })
}

impl Drop for Client {
    /// Asks the server to leave (`shutdown`, `exit`), and kills it if it has not after a moment.
    fn drop(&mut self) {
        if let Ok(mut w) = self.writer.lock() {
            w.write(&json!({ "jsonrpc": "2.0", "id": SHUTDOWN_ID, "method": "shutdown" }));
            w.write(&json!({ "jsonrpc": "2.0", "method": "exit" }));
            w.out = None; // the writing thread ends and closes the input: a second hint to leave
        }
        let deadline = Instant::now() + EXIT_GRACE;
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        #[cfg(unix)]
        {
            // The whole group: the server and anything it started.
            let _ = Command::new("kill")
                .args(["-KILL", &format!("-{}", self.child.id())])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Runs on the reader thread until the server's output ends.
fn read_loop(mut stdout: impl Read, writer: Arc<Mutex<Writer>>, on_event: impl Fn(Event)) {
    let mut chunk = vec![0u8; 64 * 1024];
    let mut pending = Vec::new();
    loop {
        match stdout.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                pending.extend_from_slice(&chunk[..n]);
                for body in take_frames(&mut pending) {
                    if let Ok(msg) = serde_json::from_str::<Value>(&body) {
                        handle(&msg, &writer, &on_event);
                    }
                }
            }
        }
    }
    on_event(Event::Stopped);
}

/// Deals with one message from the server.
fn handle(msg: &Value, writer: &Mutex<Writer>, on_event: &impl Fn(Event)) {
    let id = msg.get("id");
    let method = msg.get("method").and_then(Value::as_str);
    match (id, method) {
        // A request: the server waits for our answer.
        (Some(id), Some(method)) => {
            let result = if method == "workspace/configuration" {
                let count = msg["params"]["items"].as_array().map_or(0, Vec::len);
                Value::Array(vec![Value::Null; count])
            } else {
                Value::Null
            };
            writer.lock().unwrap().write(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        }
        // A reply to one of ours.
        (Some(id), None) => {
            let Some(id) = id.as_u64() else { return };
            if id == INIT_ID {
                writer.lock().unwrap().become_ready(&msg["result"]);
                return;
            }
            // Taken out first, in a statement of its own, so that the lock is free again while
            // the answer is read: the window may be about to send something.
            let question = writer.lock().unwrap().asked.remove(&id);
            // Without a question the reply is to one that was taken back: nobody waits for it.
            if let Some(question) = question {
                on_event(question.answer(id, msg));
            }
        }
        (None, Some(_)) => {
            if let Some(event) = parse_diagnostics(msg) {
                on_event(event);
            }
        }
        (None, None) => {}
    }
}

/// Turns a `textDocument/publishDiagnostics` notification into an event; anything else is None.
pub fn parse_diagnostics(msg: &Value) -> Option<Event> {
    if msg.get("method")?.as_str()? != "textDocument/publishDiagnostics" {
        return None;
    }
    let params = msg.get("params")?;
    let path = uri_to_path(params.get("uri")?.as_str()?)?;
    let num = |v: &Value| v.as_u64().unwrap_or(0) as usize;
    let items = params
        .get("diagnostics")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|d| Diagnostic {
                    start_line: num(&d["range"]["start"]["line"]),
                    start_utf16: num(&d["range"]["start"]["character"]),
                    end_line: num(&d["range"]["end"]["line"]),
                    end_utf16: num(&d["range"]["end"]["character"]),
                    message: d["message"].as_str().unwrap_or_default().to_string(),
                    severity: Severity::from_lsp(d.get("severity").and_then(Value::as_u64)),
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Event::Diagnostics { path, items })
}

/// Takes every complete framed body out of `buf`; an unfinished message stays for the next read.
/// Lengths are bytes, as the protocol defines them.
pub fn take_frames(buf: &mut Vec<u8>) -> Vec<String> {
    const SEP: &[u8] = b"\r\n\r\n";
    let mut bodies = Vec::new();
    let mut pos = 0;
    while let Some(found) = buf[pos..].windows(SEP.len()).position(|w| w == SEP) {
        let header_end = pos + found;
        let body_start = header_end + SEP.len();
        let Some(len) = content_length(&buf[pos..header_end]) else {
            // A header block without a length: skip it, so one bad line cannot wedge the stream.
            pos = body_start;
            continue;
        };
        if buf.len() < body_start + len {
            break;
        }
        bodies.push(String::from_utf8_lossy(&buf[body_start..body_start + len]).into_owned());
        pos = body_start + len;
    }
    buf.drain(..pos);
    bodies
}

fn content_length(header: &[u8]) -> Option<usize> {
    let header = String::from_utf8_lossy(header);
    header.split("\r\n").find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}

/// `file://` URI for an absolute path. Every byte outside the unreserved set and '/' is
/// percent-encoded, so spaces, '#' and non-ASCII names survive.
pub fn path_to_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &b in path.to_string_lossy().as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// The path a `file://` URI names (percent escapes decoded), or None for other schemes.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8_lossy(&out).into_owned()))
}

/// Finds a language server by its name where the user's shell would find it. Never in the
/// project: a server starts without a question as soon as a file is opened, so the opened folder
/// must not decide which program that is.
pub use commands::find_on_path;

/// Byte offset inside `line` of the position `utf16` units in. Past the end gives the line length.
pub fn utf16_to_byte(line: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in line.char_indices() {
        if units >= utf16 {
            return byte;
        }
        units += ch.len_utf16();
    }
    line.len()
}

/// How many UTF-16 units the first `byte` bytes of `line` are: the way back of `utf16_to_byte`.
pub fn byte_to_utf16(line: &str, byte: usize) -> usize {
    line.char_indices().take_while(|(at, _)| *at < byte).map(|(_, ch)| ch.len_utf16()).sum()
}

#[cfg(test)]
mod tests;
