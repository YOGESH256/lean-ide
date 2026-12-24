//! The API tester's plugin, run for real: the messages the shell would send go into the
//! program, a small server on this computer plays the API, and every line the plugin writes
//! back must be a message the shell understands.
//!
//! The plugin is a Node program. Where there is no `node`, these tests say so and pass.

use plugin::{FromPlugin, Id, Manifest, Shape, ToPlugin};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;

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

/// Runs the plugin as its `plugin.json` says, with both of its blocks on screen, sends it the
/// messages, and returns what it said.
fn talk(project: &Path, data: &Path, messages: &[ToPlugin]) -> Vec<FromPlugin> {
    let folder = plugin_folder();
    let manifest = Manifest::parse(&std::fs::read_to_string(folder.join("plugin.json")).unwrap()).unwrap();
    assert_eq!(manifest.blocks.iter().map(|block| block.id.as_str()).collect::<Vec<_>>(), ["requests", "reply"]);
    let mut child = Command::new(&manifest.start[0]).args(&manifest.start[1..]).current_dir(&folder).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let start = |block: &str| ToPlugin::Start { block: block.into(), project: Some(project.to_string_lossy().into_owned()), data: Some(data.to_string_lossy().into_owned()) };
    for message in [start("requests"), start("reply")].iter().chain(messages) {
        writeln!(input, "{}", message.to_line()).unwrap();
    }
    // Closing the input is how the plugin learns that it is over. It still waits for a reply
    // that is on its way.
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().lines().map(|line| FromPlugin::parse(line).unwrap_or_else(|why| panic!("the plugin wrote {line:?}, which is no message: {why}"))).collect()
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

/// A server for one request: answers it with `reply` (a whole HTTP answer) and hands back
/// what it was asked, as text. Returns its address.
fn serve_once(reply: String) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (asked, heard) = mpsc::channel();
    std::thread::spawn(move || {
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
        stream.write_all(reply.as_bytes()).unwrap();
        let _ = asked.send(String::from_utf8_lossy(&request).into_owned());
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
    let (address, heard) = serve_once(format!("HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nX-Made-By: the test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()));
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
