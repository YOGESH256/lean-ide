//! What the tests of the Notion kit need: a stand-in for Notion on this machine, and a
//! conversation with the real plugin that is told to ask there.

use crate::common;
use plugin::{FromPlugin, Id, Manifest, Shape, ToPlugin};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// Made up for the tests. It must never be found in anything the plugin writes.
pub const TOKEN: &str = "ntn_made_up_for_the_tests_0000";
pub const DATABASE: &str = "0123456789abcdef0123456789abcdef";
pub const SOURCE: &str = "aaaaaaaa-0000-4000-8000-000000000001";

/// One request as the stand-in heard it.
#[derive(Clone, Debug)]
pub struct Asked {
    pub method: String,
    pub path: String,
    /// The lines of the head, in small letters but for the token.
    pub head: String,
    pub body: Value,
}

/// What the stand-in answers.
pub struct Reply {
    pub status: u16,
    pub head: String,
    pub body: Value,
    /// How long it thinks before it answers.
    pub after: Duration,
}

pub fn yes(body: Value) -> Reply {
    Reply { status: 200, head: String::new(), body, after: Duration::ZERO }
}

/// A refusal in the form Notion documents.
pub fn no(status: u16, code: &str, message: &str) -> Reply {
    Reply { status, head: String::new(), body: json!({ "object": "error", "status": status, "code": code, "message": message }), after: Duration::ZERO }
}

/// A server that plays Notion. Each request is answered on a thread of its own, so that a slow
/// answer does not hold up the next one.
pub struct StandIn {
    pub address: String,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl StandIn {
    pub fn start(answer: impl Fn(&Asked) -> Reply + Send + Sync + 'static) -> StandIn {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (heard, answer) = (asked.clone(), Arc::new(answer));
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (heard, answer) = (heard.clone(), answer.clone());
                std::thread::spawn(move || {
                    let Some(request) = read(&stream) else { return };
                    heard.lock().unwrap().push(request.clone());
                    let reply = answer(&request);
                    std::thread::sleep(reply.after);
                    let body = reply.body.to_string();
                    // The plugin may have hung up by now; that is its good right.
                    let _ = (&stream).write_all(format!("HTTP/1.1 {} Said\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", reply.status, reply.head, body.len()).as_bytes());
                });
            }
        });
        StandIn { address, asked }
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
}

/// Reads one request: the head up to its empty line, then as many bytes as it says.
fn read(stream: &TcpStream) -> Option<Asked> {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        if reader.read_line(&mut head).ok()? == 0 {
            return None;
        }
    }
    let (first, rest) = head.split_once("\r\n")?;
    let mut words = first.split(' ');
    let (method, path) = (words.next()?.to_string(), words.next()?.to_string());
    let length = rest.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").and_then(|n| n.trim().parse().ok())).unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let head = rest.lines().map(|line| line.split_once(':').map_or(String::new(), |(name, value)| format!("{}:{value}\n", name.to_ascii_lowercase()))).collect();
    Some(Asked { method, path, head, body: serde_json::from_slice(&body).unwrap_or(Value::Null) })
}

/// The database as Notion describes it: a box that holds one data source.
pub fn database() -> Value {
    json!({ "object": "database", "id": DATABASE, "title": [{ "type": "text", "plain_text": "Our " }, { "type": "text", "plain_text": "tasks" }], "data_sources": [{ "id": SOURCE, "name": "Our tasks" }], "in_trash": false })
}

/// The data source, with the properties its rows have.
pub fn source() -> Value {
    json!({ "object": "data_source", "id": SOURCE, "properties": {
        "Name": { "id": "title", "name": "Name", "type": "title", "title": {} },
        "Done": { "id": "a%3Ab", "name": "Done", "type": "checkbox", "checkbox": {} },
        "Stage & more": { "id": "stat", "name": "Stage & more", "type": "status", "status": { "options": [], "groups": [] } },
        "Due": { "id": "dueD", "name": "Due", "type": "date", "date": {} },
        "Notes": { "id": "note", "name": "Notes", "type": "rich_text", "rich_text": {} }
    } })
}

pub fn page_id(number: usize) -> String {
    format!("bbbbbbbb-0000-4000-8000-{number:012}")
}

/// A page as it comes in an answer.
pub fn page(number: usize, title: &str, done: bool, stage: Option<&str>, due: Option<&str>) -> Value {
    json!({ "object": "page", "id": page_id(number), "in_trash": false, "url": format!("https://www.notion.so/{}", page_id(number).replace('-', "")), "properties": {
        "Name": { "id": "title", "type": "title", "title": [{ "type": "text", "text": { "content": title }, "plain_text": title }] },
        "Done": { "id": "a%3Ab", "type": "checkbox", "checkbox": done },
        "Stage & more": { "id": "stat", "type": "status", "status": stage.map(|name| json!({ "id": "x", "name": name, "color": "blue" })) },
        "Due": { "id": "dueD", "type": "date", "date": due.map(|start| json!({ "start": start, "end": null, "time_zone": null })) }
    } })
}

pub fn list(pages: Vec<Value>, next: Option<&str>) -> Value {
    json!({ "object": "list", "type": "page_or_data_source", "results": pages, "next_cursor": next, "has_more": next.is_some() })
}

pub fn three_tasks() -> Value {
    list(vec![page(1, "Buy milk", false, Some("In progress"), Some("2026-12-30")), page(2, "Call Ravi", true, Some("Finished"), None), page(3, "Milk the cow", false, None, None)], None)
}

/// The answers to what comes before the rows; `rows` answers the rest.
pub fn notion(rows: impl Fn(&Asked) -> Reply + Send + Sync + 'static) -> StandIn {
    StandIn::start(move |asked| match (asked.method.as_str(), asked.path.as_str()) {
        ("GET", path) if path == format!("/v1/databases/{DATABASE}") => yes(database()),
        ("GET", path) if path == format!("/v1/data_sources/{SOURCE}") => yes(source()),
        _ => rows(asked),
    })
}

pub fn plugin_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kits/notion/plugins/notion")
}

/// A conversation with the plugin. (The shared `Session` cannot give a plugin settings of its
/// own through the environment, and does not listen to its error stream.)
pub struct Talk {
    child: Child,
    input: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
    errors: std::thread::JoinHandle<String>,
    pub said: Vec<FromPlugin>,
    raw: String,
    folder: PathBuf,
}

impl Talk {
    /// Starts the plugin with the token and the database in its environment.
    pub fn start(test: &str, api: &str) -> Talk {
        Talk::start_with(test, api, &[("NOTION_TOKEN", TOKEN), ("NOTION_DATABASE", DATABASE)], &[])
    }

    /// Starts it with these settings and with these files in its data folder.
    pub fn start_with(test: &str, api: &str, settings: &[(&str, &str)], files: &[(&str, &str)]) -> Talk {
        let folder = common::folder("notion", test);
        let data = folder.join("data");
        std::fs::create_dir_all(&data).unwrap();
        for (name, text) in files {
            std::fs::write(data.join(name), text).unwrap();
        }
        let manifest = Manifest::parse(&std::fs::read_to_string(plugin_folder().join("plugin.json")).unwrap()).unwrap();
        let mut command = Command::new(&manifest.start[0]);
        command.args(&manifest.start[1..]).current_dir(plugin_folder());
        // Whoever runs the tests may have a real token in their environment. It is taken out,
        // and the address is always one on this machine.
        command.env_remove("NOTION_TOKEN").env_remove("NOTION_DATABASE").env("NOTION_API", api).envs(settings.iter().copied());
        command.env("PATH", browser(&folder));
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let (found, lines) = mpsc::channel();
        let output = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if found.send(line).is_err() {
                    break;
                }
            }
        });
        let mut stream = child.stderr.take().unwrap();
        let errors = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stream.read_to_string(&mut text);
            text
        });
        let input = child.stdin.take();
        let mut talk = Talk { child, input, lines, errors, said: Vec::new(), raw: String::new(), folder };
        let data = data.to_string_lossy().into_owned();
        talk.tell(&ToPlugin::Start { block: "notion".into(), project: None, data: Some(data) });
        talk
    }

    pub fn data(&self) -> PathBuf {
        self.folder.join("data")
    }

    pub fn tell(&mut self, message: &ToPlugin) {
        writeln!(self.input.as_mut().unwrap(), "{}", message.to_line()).unwrap();
    }

    pub fn click(&mut self, id: &str) {
        self.tell(&ToPlugin::Click { id: Id::text(id), row: None, at: None, inputs: vec![] });
    }

    pub fn filter(&mut self, text: &str) {
        self.tell(&ToPlugin::Input { id: Id::text("filter"), text: text.into() });
    }

    pub fn tick(&mut self, number: usize, done: bool) {
        self.tell(&ToPlugin::Check { id: Id::text(&format!("done-{}", page_id(number))), done });
    }

    fn hear(&mut self, line: &str) {
        self.raw.push_str(line);
        self.raw.push('\n');
        self.said.push(FromPlugin::parse(line).unwrap_or_else(|why| panic!("the plugin wrote {line:?}, which is no message: {why}")));
    }

    /// Listens until what the block shows is `enough`. Only what is shown from now on counts:
    /// the wait begins with the next message.
    pub fn until(&mut self, what: &str, enough: impl Fn(&[String]) -> bool) -> Vec<String> {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let line = self.lines.recv_timeout(left).unwrap_or_else(|_| panic!("waited in vain for {what}; the last messages: {:?}", self.said.iter().rev().take(2).collect::<Vec<_>>()));
            self.hear(&line);
            if matches!(self.said.last(), Some(FromPlugin::Show { .. })) {
                let now = seen(&self.said);
                if enough(&now) {
                    return now;
                }
            }
        }
    }

    pub fn until_shown(&mut self, text: &str) -> Vec<String> {
        self.until(&format!("{text:?}"), |lines| lines.iter().any(|line| line.contains(text)))
    }

    /// Ends the conversation. Every one of them ends here, so in every test the token is looked
    /// for in all that was written to the window and to the error stream.
    pub fn finish(mut self) -> Vec<FromPlugin> {
        drop(self.input.take());
        assert!(self.child.wait().unwrap().success());
        while let Ok(line) = self.lines.recv_timeout(Duration::from_secs(5)) {
            self.hear(&line);
        }
        let errors = self.errors.join().unwrap();
        assert!(!self.raw.contains(TOKEN), "the token was written to the window");
        assert!(!errors.contains(TOKEN), "the token was written to the error stream");
        assert_eq!(errors, "", "the plugin complained");
        self.said
    }
}

/// What the block was last asked to show, line by line. As `common::shown`, with checkboxes as
/// [x] and [ ].
fn seen(said: &[FromPlugin]) -> Vec<String> {
    fn collect(shapes: &[Shape], found: &mut Vec<String>) {
        for shape in shapes {
            match shape {
                Shape::Checkbox { done, .. } => found.push(if *done { "[x]" } else { "[ ]" }.into()),
                Shape::Text { text, .. } | Shape::Item { text, .. } => found.push(text.trim().into()),
                Shape::Button { label, .. } => found.push(format!("[{label}]")),
                Shape::List { items } | Shape::Group { items, .. } => collect(items, found),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    if let Some(FromPlugin::Show { shapes, .. }) = said.iter().rev().find(|message| matches!(message, FromPlugin::Show { .. })) {
        collect(shapes, &mut found);
    }
    found
}

/// Puts a stand-in for the system's `open` and `xdg-open` in front of the real ones: it writes
/// down what it was given, and whether it could see the token. Returns the PATH to use.
fn browser(folder: &Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    let programs = folder.join("programs");
    std::fs::create_dir_all(&programs).unwrap();
    for name in ["open", "xdg-open"] {
        let program = programs.join(name);
        // Written under another name first: a file that is there is then also whole.
        std::fs::write(&program, format!("#!/bin/sh\necho \"$# $1 ${{NOTION_TOKEN-no token}}\" > '{0}.part'\nmv '{0}.part' '{0}'\n", folder.join("opened").display())).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    format!("{}:{}", programs.display(), std::env::var("PATH").unwrap())
}

/// What the stand-in for the browser was given: how many words, the address, the token it saw.
pub fn opened(talk: &Talk) -> String {
    let note = talk.folder.join("opened");
    let end = Instant::now() + Duration::from_secs(20);
    while !note.exists() {
        assert!(Instant::now() < end, "nothing was opened");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::fs::read_to_string(note).unwrap().trim().to_string()
}
