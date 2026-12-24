//! The API tester's plugin, run for real: the messages the shell would send go into the
//! program, a small server on this computer plays the API, and every line the plugin writes
//! back must be a message the shell understands.
//!
//! The plugin is a Node program. Where there is no `node`, these tests say so and pass.

use plugin::{FromPlugin, Id, Manifest, Shape, ToPlugin};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

fn plugin_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kits/api-tester/plugins/api")
}

fn has_node() -> bool {
    let found = Command::new("node").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success());
    if !found {
        eprintln!("node was not found: the API tester's plugin is not tested here");
    }
    found
}

fn folder(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lean-api-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // The plugin names files by their real place (on a Mac, /tmp is another name for /private/tmp).
    dir.canonicalize().unwrap()
}

/// A conversation with the plugin, run as its `plugin.json` says, with both of its blocks on
/// screen.
struct Session {
    child: Child,
    input: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
    said: Vec<FromPlugin>,
}

impl Session {
    fn start(project: &Path, data: &Path) -> Session {
        let folder = plugin_folder();
        let manifest = Manifest::parse(&std::fs::read_to_string(folder.join("plugin.json")).unwrap()).unwrap();
        assert_eq!(manifest.blocks.iter().map(|block| block.id.as_str()).collect::<Vec<_>>(), ["requests", "reply"]);
        let mut child = Command::new(&manifest.start[0]).args(&manifest.start[1..]).current_dir(&folder).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let output = child.stdout.take().unwrap();
        let (found, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if found.send(line).is_err() {
                    break;
                }
            }
        });
        let mut session = Session { input: child.stdin.take(), child, lines, said: Vec::new() };
        for block in ["requests", "reply"] {
            session.tell(&ToPlugin::Start { block: block.into(), project: Some(project.to_string_lossy().into_owned()), data: Some(data.to_string_lossy().into_owned()) });
        }
        session
    }

    fn tell(&mut self, message: &ToPlugin) {
        writeln!(self.input.as_mut().unwrap(), "{}", message.to_line()).unwrap();
    }

    fn click(&mut self, id: &str) {
        self.tell(&ToPlugin::Click { id: Id::text(id), row: None, at: None, inputs: vec![] });
    }

    /// Every line the plugin writes must be a message the shell understands.
    fn hear(&mut self, line: &str) {
        self.said.push(FromPlugin::parse(line).unwrap_or_else(|why| panic!("the plugin wrote {line:?}, which is no message: {why}")));
    }

    /// Listens until what the plugin has said so far is `enough`.
    fn until(&mut self, what: &str, enough: impl Fn(&[FromPlugin]) -> bool) {
        while !enough(&self.said) {
            let line = self.lines.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("waited in vain for {what}"));
            self.hear(&line);
        }
    }

    /// Closes the conversation, which is how the plugin learns that it is over (it still waits
    /// for a reply that is on its way), and returns everything it said.
    fn finish(mut self) -> Vec<FromPlugin> {
        drop(self.input.take());
        assert!(self.child.wait().unwrap().success());
        while let Ok(line) = self.lines.recv_timeout(Duration::from_secs(5)) {
            self.hear(&line);
        }
        self.said
    }
}

/// Sends the plugin the messages in one go and returns what it said.
fn talk(project: &Path, data: &Path, messages: &[ToPlugin]) -> Vec<FromPlugin> {
    let mut session = Session::start(project, data);
    for message in messages {
        session.tell(message);
    }
    session.finish()
}

/// Every text, button label and item of what one block was last asked to show, in order.
fn shown(said: &[FromPlugin], block: &str) -> Vec<String> {
    fn collect(shapes: &[Shape], found: &mut Vec<String>) {
        for shape in shapes {
            match shape {
                Shape::Text { text, .. } | Shape::Item { text, .. } => found.push(text.clone()),
                Shape::Button { label, .. } => found.push(format!("[{label}]")),
                Shape::List { items } | Shape::Group { items, .. } => collect(items, found),
                _ => {}
            }
        }
    }
    let last = said.iter().rev().find_map(|message| match message {
        FromPlugin::Show { block: Some(named), shapes } if named == block => Some(shapes),
        _ => None,
    });
    let mut found = Vec::new();
    collect(last.unwrap_or_else(|| panic!("the plugin never said what the {block} block shows")), &mut found);
    found
}

fn opened(said: &[FromPlugin]) -> Vec<(String, Option<usize>)> {
    said.iter().filter_map(|message| if let FromPlugin::Open { file, line } = message { Some((file.clone(), *line)) } else { None }).collect()
}

/// A whole HTTP answer with a JSON body.
fn json_reply(status: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nX-Made-By: the test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

/// A server for one request: answers it with `reply` (a whole HTTP answer) and hands back
/// what it was asked, as text. Returns its address.
fn serve_once(reply: String) -> (String, mpsc::Receiver<String>) {
    serve(vec![reply])
}

/// A server that answers one request after the other with the replies given.
fn serve(replies: Vec<String>) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (asked, heard) = mpsc::channel();
    std::thread::spawn(move || {
      for reply in replies {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut piece = [0u8; 4096];
        // The headers end at an empty line; then as many bytes follow as Content-Length says.
        loop {
            let n = stream.read(&mut piece).unwrap();
            request.extend_from_slice(&piece[..n]);
            let text = String::from_utf8_lossy(&request).into_owned();
            if let Some(end) = text.find("\r\n\r\n") {
                let length = text[..end].lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap())).unwrap_or(0);
                if request.len() >= end + 4 + length {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        // A plugin that has read enough may hang up before all of it is written.
        let _ = stream.write_all(reply.as_bytes());
        let _ = asked.send(String::from_utf8_lossy(&request).into_owned());
      }
    });
    (address, heard)
}

#[test]
fn the_request_format_is_read_as_people_write_it() {
    if !has_node() {
        return;
    }
    // The parts that need no editor and no network have tests of their own, in JavaScript.
    let tests = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/api_tester/parse.test.cjs");
    let output = Command::new("node").arg("--test").arg(&tests).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
}

#[test]
fn a_request_is_picked_sent_and_its_reply_shown() {
    if !has_node() {
        return;
    }
    let body = r#"{"id":7,"name":"Ravi"}"#;
    let (address, heard) = serve_once(json_reply("201 Created", body));
    let (project, data) = (folder("send"), folder("send-data"));
    let file = project.join("users.http");
    std::fs::write(&file, format!("@host = {address}\n\n### List the users\nGET {{{{host}}}}/users\n\n### Make a user\nPOST {{{{host}}}}/users?team={{{{team}}}}\nContent-Type: application/json\nAuthorization: Bearer {{{{TOKEN}}}}\n\n{{ \"name\": \"Ravi\" }}\n")).unwrap();
    // Keys are kept next to the requests, not in them.
    std::fs::write(project.join(".env"), "TOKEN=secret-123\nteam=blue\n").unwrap();

    // The second request in the list is clicked, then Send.
    let said = talk(&project, &data, &[ToPlugin::Click { id: Id::number(1), row: None, at: None, inputs: vec![] }, ToPlugin::Click { id: Id::text("send"), row: None, at: None, inputs: vec![] }]);

    // The server was asked what the file says, with every name filled in.
    let asked = heard.recv_timeout(std::time::Duration::from_secs(20)).expect("the server was never asked");
    assert!(asked.starts_with("POST /users?team=blue HTTP/1.1\r\n"), "{asked}");
    let lower = asked.to_ascii_lowercase();
    assert!(lower.contains("\r\ncontent-type: application/json\r\n") && lower.contains("\r\nauthorization: bearer secret-123\r\n"), "{asked}");
    assert!(asked.ends_with("\r\n\r\n{ \"name\": \"Ravi\" }"), "{asked}");

    // Clicking the request opened its file at the line of the request.
    assert_eq!(opened(&said), [(file.to_string_lossy().into_owned(), Some(7))]);
    // The list names the file and both requests.
    let requests = shown(&said, "requests");
    assert_eq!(&requests[..4], ["[New]", "users.http", "GET  List the users", "POST  Make a user"]);
    // The reply: what was asked, the status line, and the body laid out one field per line.
    let reply = shown(&said, "reply");
    assert_eq!(reply[0], "[Send]");
    assert_eq!(reply[1], "POST {{host}}/users?team={{team}}");
    assert!(reply[2].starts_with("201 Created  ·  ") && reply[2].ends_with(&format!("  ·  {} B  ·  application/json", body.len())), "{}", reply[2]);
    assert_eq!(&reply[3..], ["[Show the headers (4)]", "[Open in the editor]", "{", "  \"id\": 7,", "  \"name\": \"Ravi\"", "}"]);
    assert!(said.iter().any(|message| matches!(message, FromPlugin::Status(text) if text == "2 requests")));
}

#[test]
fn a_new_request_is_a_new_file_and_trouble_is_said_plainly() {
    if !has_node() {
        return;
    }
    let (project, data) = (folder("new"), folder("new-data"));
    let click = |id: &str| ToPlugin::Click { id: Id::text(id), row: None, at: None, inputs: vec![] };

    // Enter in the input makes a file and opens it; the same name again only opens it.
    let said = talk(&project, &data, &[ToPlugin::Input { id: Id::text("new"), text: "Get the news".into() }, ToPlugin::Input { id: Id::text("new"), text: "Get the news".into() }]);
    let file = project.join("Get-the-news.http");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "### Get the news\nGET https://example.com\n");
    assert_eq!(opened(&said), [(file.to_string_lossy().into_owned(), Some(2)), (file.to_string_lossy().into_owned(), Some(2))]);
    assert_eq!(&shown(&said, "requests")[..3], ["[New]", "Get-the-news.http", "GET  Get the news"]);
    assert_eq!(shown(&said, "reply"), ["[Send]", "GET https://example.com", "Not sent yet. Save the file, then press Send."]);

    // A name without a value, and an address where nothing answers: both said in the block.
    std::fs::write(&file, "GET {{host}}/news\n").unwrap();
    let said = talk(&project, &data, &[click("send")]);
    assert_eq!(shown(&said, "reply")[2], "{{host}} has no value. Add a line like \"@host = ...\" at the top of the file.");
    // A port that was open a moment ago and is closed now: nothing answers there.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::write(&file, format!("GET http://127.0.0.1:{port}/news\n")).unwrap();
    let said = talk(&project, &data, &[click("send")]);
    assert!(shown(&said, "reply")[2].starts_with("Nothing answers at that address"), "{:?}", shown(&said, "reply"));

    // Saving another request file makes its first request the one Send sends.
    let other = project.join("other.http");
    std::fs::write(&other, "DELETE example.com/old\n").unwrap();
    let said = talk(&project, &data, &[ToPlugin::Save { file: other.to_string_lossy().into_owned() }]);
    assert_eq!(shown(&said, "reply")[1], "DELETE example.com/old");
    // Nothing was sent by any of that: only Send sends.
    assert!(!shown(&said, "reply").iter().any(|line| line.contains(" ms ")));
}

#[test]
fn opened_on_no_folder_in_particular_requests_are_kept_in_the_plugins_own_folder() {
    if !has_node() {
        return;
    }
    let data = folder("own-data");
    // Started from the Dock, the "project" is the whole disk: nothing is looked for or made there.
    let said = talk(Path::new("/"), &data, &[ToPlugin::Click { id: Id::text("create"), row: None, at: None, inputs: vec![(Id::text("new"), "first".into())] }]);
    assert!(data.join("first.http").is_file());
    assert_eq!(opened(&said), [(data.join("first.http").to_string_lossy().into_owned(), Some(2))]);
}

#[test]
fn every_reply_opens_as_a_file_of_its_own_with_the_servers_own_numbers() {
    if !has_node() {
        return;
    }
    // A number too large for JavaScript to hold: it must come through as the server wrote it.
    let (address, _heard) = serve(vec![json_reply("200 OK", r#"{"id":12345678901234567890,"price":1.0}"#), json_reply("200 OK", r#"{"id":2}"#)]);
    let (project, data) = (folder("keep"), folder("keep-data"));
    std::fs::write(project.join("one.http"), format!("GET {address}/thing\n")).unwrap();
    let body_shows = |line: &'static str| move |said: &[FromPlugin]| said.iter().any(|message| matches!(message, FromPlugin::Show { block: Some(block), .. } if block == "reply")) && shown(said, "reply").iter().any(|shown| shown == line);

    let mut session = Session::start(&project, &data);
    session.click("send");
    session.until("the first reply", body_shows("  \"id\": 12345678901234567890,"));
    assert!(shown(&session.said, "reply").contains(&"  \"price\": 1.0".to_string()));
    session.click("keep");
    session.until("the first reply to be opened", |said| opened(said).len() == 1);

    // The same request again, with another answer. Opening that one must not bring the first
    // file to the front again: the editor would go on showing the old reply.
    session.click("send");
    session.until("the second reply", body_shows("  \"id\": 2"));
    session.click("keep");
    session.until("the second reply to be opened", |said| opened(said).len() == 2);
    let said = session.finish();

    let files: Vec<PathBuf> = opened(&said).into_iter().map(|(file, _)| PathBuf::from(file)).collect();
    assert_ne!(files[0], files[1]);
    assert!(files.iter().all(|file| file.starts_with(&data) && file.extension().is_some_and(|ending| ending == "json")), "{files:?}");
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), "{\n  \"id\": 12345678901234567890,\n  \"price\": 1.0\n}");
    assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), "{\n  \"id\": 2\n}");
}

#[test]
fn a_request_pasted_above_the_picked_one_is_not_sent_in_its_place() {
    if !has_node() {
        return;
    }
    let (address, heard) = serve_once(json_reply("200 OK", "[]"));
    let (project, data) = (folder("moved"), folder("moved-data"));
    let file = project.join("users.http");
    std::fs::write(&file, format!("### List the users\nGET {address}/users\n\n### Delete a user\nDELETE {address}/users/1\n")).unwrap();

    let mut session = Session::start(&project, &data);
    // "List the users" is picked (it is the first). Then another program puts a request above it.
    session.until("the list of requests", |said| said.iter().any(|message| matches!(message, FromPlugin::Status(text) if text == "2 requests")));
    // (Written beside the file and moved over it, so that the file is never seen half written.)
    let beside = project.join("users.http.new");
    std::fs::write(&beside, format!("### Wipe everything\nDELETE {address}/users/all\n\n### List the users\nGET {address}/users\n\n### Delete a user\nDELETE {address}/users/1\n")).unwrap();
    std::fs::rename(&beside, &file).unwrap();
    session.click("send");
    let said = session.finish();

    let asked = heard.recv_timeout(Duration::from_secs(20)).expect("the server was never asked");
    assert!(asked.starts_with("GET /users HTTP/1.1\r\n"), "{asked}");
    assert_eq!(shown(&said, "reply")[1], format!("GET {address}/users"));
}

#[test]
fn when_the_picked_request_cannot_be_found_again_nothing_is_sent() {
    if !has_node() {
        return;
    }
    // A server that must never be asked.
    let (address, heard) = serve_once(json_reply("200 OK", "[]"));
    let (project, data) = (folder("lost"), folder("lost-data"));
    let file = project.join("users.http");
    let save = ToPlugin::Save { file: file.to_string_lossy().into_owned() };
    std::fs::write(&file, format!("### List the users\nGET {address}/users\n\n### Delete a user\nDELETE {address}/users/1\n")).unwrap();

    let mut session = Session::start(&project, &data);
    session.until("the list of requests", |said| said.iter().any(|message| matches!(message, FromPlugin::Status(text) if text == "2 requests")));
    // The file is seen empty for a moment, as it is while a program writes it anew, and then
    // holds other requests. The first of them must not be sent only because it is the first.
    std::fs::write(&file, "").unwrap();
    session.tell(&save);
    session.until("the empty file to be noticed", |said| said.iter().filter(|message| matches!(message, FromPlugin::Status(text) if text.is_empty())).count() >= 1);
    std::fs::write(&file, format!("### Wipe everything\nDELETE {address}/users/all\n\n### Something else\nGET {address}/other\n\n### And more\nGET {address}/more\n")).unwrap();
    session.tell(&save);
    session.click("send");
    let said = session.finish();

    assert_eq!(shown(&said, "reply"), ["users.http has changed, and the request that was picked is not found in it. Pick the one to send."]);
    assert!(heard.recv_timeout(Duration::from_millis(300)).is_err(), "a request was sent that nobody picked");

    // A click picks one, and then Send sends that one.
    let said = talk(&project, &data, &[ToPlugin::Click { id: Id::number(1), row: None, at: None, inputs: vec![] }, ToPlugin::Click { id: Id::text("send"), row: None, at: None, inputs: vec![] }]);
    assert!(heard.recv_timeout(Duration::from_secs(20)).expect("the server was never asked").starts_with("GET /other HTTP/1.1\r\n"));
    assert_eq!(shown(&said, "reply")[1], format!("GET {address}/other"));
}

#[test]
fn a_reply_too_long_for_the_screen_is_shown_in_part_and_says_so() {
    if !has_node() {
        return;
    }
    // A thousand lines, each with letters that take three bytes and a face that takes four
    // right where a long line is cut.
    let line = format!("{}😀{}", "文".repeat(1999), "文".repeat(50));
    let body = vec![line; 1000].join("\n");
    let (address, _heard) = serve_once(format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()));
    let (project, data) = (folder("long"), folder("long-data"));
    std::fs::write(project.join("long.http"), format!("GET {address}/long\n")).unwrap();

    let said = talk(&project, &data, &[ToPlugin::Click { id: Id::text("send"), row: None, at: None, inputs: vec![] }]);
    // Every message was one the shell takes (the conversation checks that), and the last one
    // shows a part of the reply and says how much is left out.
    let reply = shown(&said, "reply");
    assert!(reply[2].starts_with("200 OK"), "{}", reply[2]);
    let lines = reply.iter().filter(|line| line.starts_with('文')).count();
    assert!(lines > 50 && lines < 1500, "{lines} lines shown");
    assert!(reply.iter().all(|line| line.chars().count() <= 2000));
    assert_eq!(reply.last().unwrap(), &format!("{} more lines are not shown. \"Open in the editor\" has all of them.", 1000 - lines));
    // No message was longer than the shell reads.
    assert!(said.iter().all(|message| !matches!(message, FromPlugin::Show { shapes, .. } if shapes.len() > 5000)));
}
