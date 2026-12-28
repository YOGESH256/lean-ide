use super::*;
use std::sync::mpsc::channel;

fn frame(body: &str) -> Vec<u8> {
    format!("Content-Length: {}\r\n\r\n{}", body.len(), body).into_bytes()
}

#[test]
fn two_messages_then_a_partial_one() {
    let (a, b, c) = (frame(r#"{"a":1}"#), frame(r#"{"b":"ü"}"#), frame(r#"{"c":3}"#));
    let all = [a, b, c.clone()].concat();
    let mut buf = all[..all.len() - 3].to_vec();
    assert_eq!(take_frames(&mut buf), vec![r#"{"a":1}"#, r#"{"b":"ü"}"#]);
    assert_eq!(buf.len(), c.len() - 3);
    buf.extend_from_slice(&all[all.len() - 3..]);
    assert_eq!(take_frames(&mut buf), vec![r#"{"c":3}"#]);
    assert!(buf.is_empty());
}

#[test]
fn a_header_split_across_reads_waits_for_the_rest() {
    let f = frame(r#"{"ok":true}"#);
    let mut buf = f[..9].to_vec(); // "Content-L"
    assert!(take_frames(&mut buf).is_empty());
    assert_eq!(buf.len(), 9);
    buf.extend_from_slice(&f[9..]);
    assert_eq!(take_frames(&mut buf), vec![r#"{"ok":true}"#]);
}

#[test]
fn length_counts_bytes_and_a_split_character_decodes_once_complete() {
    let body = r#"{"s":"日本語 héllo ✓"}"#;
    let f = frame(body);
    let mid = f.len() - 4;
    let mut buf = f[..mid].to_vec();
    assert!(take_frames(&mut buf).is_empty());
    buf.extend_from_slice(&f[mid..]);
    buf.extend_from_slice(&f);
    assert_eq!(take_frames(&mut buf), vec![body, body]);
}

#[test]
fn a_header_without_a_length_is_skipped() {
    let mut buf = b"Garbage: x\r\n\r\n".to_vec();
    buf.extend_from_slice(&frame(r#"{"event":"exited"}"#));
    assert_eq!(take_frames(&mut buf), vec![r#"{"event":"exited"}"#]);
}

#[test]
fn other_headers_and_letter_case_are_accepted() {
    let mut buf = b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\ncontent-length: 2\r\n\r\n{}".to_vec();
    assert_eq!(take_frames(&mut buf), vec!["{}"]);
}

#[test]
fn uris_round_trip_spaces_hash_and_hindi() {
    for p in ["/Users/me/my project/a b.py", "/tmp/issue#1/x.py", "/home/योगेश/नमस्ते.py", "/plain/file_1-2.~py"] {
        let uri = path_to_uri(Path::new(p));
        assert!(uri.starts_with("file:///"), "{uri}");
        assert!(!uri[7..].contains([' ', '#']), "{uri}");
        assert!(uri.is_ascii(), "{uri}");
        assert_eq!(uri_to_path(&uri).unwrap(), PathBuf::from(p));
    }
    assert_eq!(path_to_uri(Path::new("/a b/c#d")), "file:///a%20b/c%23d");
    // Servers may write lower-case escapes.
    assert_eq!(uri_to_path("file:///a%2fb%c3%a9").unwrap(), PathBuf::from("/a/bé"));
    assert_eq!(uri_to_path("untitled:Untitled-1"), None);
}

#[test]
fn utf16_columns_become_byte_offsets() {
    assert_eq!(utf16_to_byte("hello", 0), 0);
    assert_eq!(utf16_to_byte("hello", 3), 3);
    assert_eq!(utf16_to_byte("hello", 99), 5);
    // 'é' is one unit, two bytes.
    assert_eq!(utf16_to_byte("café x", 4), 5);
    assert_eq!(utf16_to_byte("café x", 5), 6);
    // Devanagari letters are one unit, three bytes each.
    assert_eq!(utf16_to_byte("नमस्ते", 2), 6);
    // An emoji is a surrogate pair: two units, four bytes.
    assert_eq!(utf16_to_byte("a😀b", 1), 1);
    assert_eq!(utf16_to_byte("a😀b", 3), 5);
    assert_eq!(utf16_to_byte("a😀b", 4), 6);
}

#[test]
fn severities_map_and_missing_means_error() {
    assert_eq!(Severity::from_lsp(Some(1)), Severity::Error);
    assert_eq!(Severity::from_lsp(Some(2)), Severity::Warning);
    assert_eq!(Severity::from_lsp(Some(3)), Severity::Info);
    assert_eq!(Severity::from_lsp(Some(4)), Severity::Hint);
    assert_eq!(Severity::from_lsp(None), Severity::Error);
}

#[test]
fn publish_diagnostics_becomes_an_event() {
    let msg: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{
            "uri":"file:///tmp/my%20proj/bad.py","version":1,"diagnostics":[
              {"range":{"start":{"line":0,"character":6},"end":{"line":0,"character":10}},
               "message":"\"totl\" is not defined","severity":1,"source":"Pyright"},
              {"range":{"start":{"line":2,"character":0},"end":{"line":3,"character":1}},
               "message":"no severity"},
              {"range":{"start":{"line":4,"character":0},"end":{"line":4,"character":1}},
               "message":"hint","severity":4}
            ]}}"#,
    )
    .unwrap();
    let Some(Event::Diagnostics { path, items }) = parse_diagnostics(&msg) else { panic!("no event") };
    assert_eq!(path, PathBuf::from("/tmp/my proj/bad.py"));
    assert_eq!(items.len(), 3);
    assert_eq!(
        items[0],
        Diagnostic {
            start_line: 0,
            start_utf16: 6,
            end_line: 0,
            end_utf16: 10,
            message: "\"totl\" is not defined".into(),
            severity: Severity::Error,
        }
    );
    assert_eq!((items[1].end_line, items[1].severity), (3, Severity::Error));
    assert_eq!(items[2].severity, Severity::Hint);

    let other = json!({"jsonrpc":"2.0","method":"window/logMessage","params":{"message":"hi"}});
    assert!(parse_diagnostics(&other).is_none());
}

/// The real server for the test below: the PYRIGHT_LANGSERVER variable if set, else whatever
/// `find_on_path` finds on the PATH. None means the test is skipped.
fn real_server() -> Option<PathBuf> {
    std::env::var_os("PYRIGHT_LANGSERVER").map(PathBuf::from).filter(|p| p.is_file()).or_else(|| find_on_path("pyright-langserver"))
}

/// Waits for a diagnostics event for `path` that `pred` accepts; None after the deadline.
fn wait_for(rx: &std::sync::mpsc::Receiver<Event>, path: &Path, pred: impl Fn(&[Diagnostic]) -> bool) -> Option<Vec<Diagnostic>> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(Event::Diagnostics { path: p, items }) = rx.recv_timeout(left) else { return None };
        if p == path && pred(&items) {
            return Some(items);
        }
    }
}

#[test]
fn real_pyright_reports_and_clears_an_error() {
    let Some(server) = real_server() else {
        println!("skipped: no pyright-langserver (set PYRIGHT_LANGSERVER or put it on the PATH)");
        return;
    };
    let server = server.as_path();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("lsp-test-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    let file = root.join("bad.py");
    std::fs::write(&file, "print(totl)\n").unwrap();

    let (tx, rx) = channel();
    let mut client = Client::start(server, &["--stdio".to_string()], &root, move |e| {
        let _ = tx.send(e);
    })
    .expect("server starts");
    client.open(&file, "print(totl)\n", "python");
    let reported = wait_for(&rx, &file, |items| items.iter().any(|d| d.message.contains("totl")));
    let cleared = reported.as_ref().and_then(|_| {
        client.change(&file, "total = 1\nprint(total)\n");
        wait_for(&rx, &file, |items| items.is_empty())
    });
    drop(client);
    let _ = std::fs::remove_dir_all(&root);

    let reported = reported.expect("an error about `totl` within 20 s");
    assert_eq!(reported[0].start_line, 0);
    assert!(cleared.is_some(), "an empty list after fixing the code within 20 s");
}

#[test]
fn byte_columns_become_utf16_columns() {
    for (line, byte, utf16) in [("hello", 3, 3), ("hello", 99, 5), ("café x", 5, 4), ("a😀b", 5, 3), ("", 0, 0)] {
        assert_eq!(byte_to_utf16(line, byte), utf16, "{line:?}");
    }
}

/// A writer without a server behind it, and what would have been sent to the server.
fn writer_alone(ready: bool) -> (Mutex<Writer>, std::sync::mpsc::Receiver<Vec<u8>>) {
    let (out, sent) = channel();
    (Mutex::new(Writer { out: Some(out), ready, queue: Vec::new(), asked: HashMap::new(), signs: Vec::new(), takes_parts: false }), sent)
}

/// The messages sent so far, each as its method and its id (of a question taken back: that one's).
fn sent_so_far(sent: &std::sync::mpsc::Receiver<Vec<u8>>) -> Vec<(String, Option<u64>)> {
    let mut bytes: Vec<u8> = sent.try_iter().flatten().collect();
    let read = |body: &String| {
        let msg: Value = serde_json::from_str(body).unwrap();
        (msg["method"].as_str().unwrap_or_default().to_string(), msg["id"].as_u64().or(msg["params"]["id"].as_u64()))
    };
    take_frames(&mut bytes).iter().map(read).collect()
}

/// What the app hears when the server says `msg`.
fn heard(writer: &Mutex<Writer>, msg: Value) -> Vec<Event> {
    let events = std::cell::RefCell::new(Vec::new());
    handle(&msg, writer, &|event| events.borrow_mut().push(event));
    events.into_inner()
}

#[test]
fn an_answer_goes_to_the_question_with_its_number() {
    let (writer, _sent) = writer_alone(true);
    let outline = writer.lock().unwrap().ask(Question::Outline, json!({}));
    let help = writer.lock().unwrap().ask(Question::Help, json!({}));
    // The answers come in the other order.
    let events = heard(&writer, json!({ "jsonrpc": "2.0", "id": help, "result": { "contents": "words" } }));
    assert!(matches!(&events[..], [Event::Help { id, parts }] if *id == help && parts.len() == 1));
    let events = heard(&writer, json!({ "jsonrpc": "2.0", "id": outline, "result": [{ "name": "f", "kind": 12 }] }));
    assert!(matches!(&events[..], [Event::Outline { id, symbols }] if *id == outline && symbols.len() == 1));
    // The same answer once more, and an answer to nothing.
    assert!(heard(&writer, json!({ "jsonrpc": "2.0", "id": outline, "result": [] })).is_empty());
    assert!(heard(&writer, json!({ "jsonrpc": "2.0", "id": null, "error": {} })).is_empty());
}

#[test]
fn a_server_that_does_not_know_the_question_gives_an_empty_answer() {
    let (writer, _sent) = writer_alone(true);
    let help = writer.lock().unwrap().ask(Question::Help, json!({}));
    let events = heard(&writer, json!({ "jsonrpc": "2.0", "id": help, "error": { "code": -32601, "message": "Unhandled method" } }));
    assert!(matches!(&events[..], [Event::Help { id, parts }] if *id == help && parts.is_empty()));
}

#[test]
fn a_new_question_takes_back_the_open_one_of_its_kind() {
    let (writer, sent) = writer_alone(true);
    let outline = writer.lock().unwrap().ask(Question::Outline, json!({}));
    let first = writer.lock().unwrap().ask(Question::Help, json!({}));
    let second = writer.lock().unwrap().ask(Question::Help, json!({}));
    let expected = [("textDocument/documentSymbol", outline), ("textDocument/hover", first), ("$/cancelRequest", first), ("textDocument/hover", second)];
    assert_eq!(sent_so_far(&sent), expected.map(|(method, id)| (method.to_string(), Some(id))));
    assert!(heard(&writer, json!({ "jsonrpc": "2.0", "id": first, "result": { "contents": "late" } })).is_empty());
    assert_eq!(heard(&writer, json!({ "jsonrpc": "2.0", "id": second, "result": null })).len(), 1);
}

#[test]
fn of_the_questions_asked_before_the_server_is_ready_only_the_last_is_sent() {
    let (writer, sent) = writer_alone(false);
    writer.lock().unwrap().ask(Question::Help, json!({}));
    writer.lock().unwrap().send_or_queue(json!({ "method": "textDocument/didOpen" }));
    let last = writer.lock().unwrap().ask(Question::Help, json!({}));
    assert!(sent_so_far(&sent).is_empty());
    heard(&writer, json!({ "jsonrpc": "2.0", "id": INIT_ID, "result": {} }));
    assert_eq!(sent_so_far(&sent)[2..], [("textDocument/didOpen".to_string(), None), ("textDocument/hover".to_string(), Some(last))]);
}

#[test]
fn real_pyright_answers_questions_about_a_file() {
    let Some(server) = real_server() else {
        println!("skipped: no pyright-langserver (set PYRIGHT_LANGSERVER or put it on the PATH)");
        return;
    };
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("lsp-ask-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    let file = root.join("shape.py");
    let text = "class Shape:\n    \"\"\"A shape.\"\"\"\n    def area(self, unit):\n        return 0\n";
    std::fs::write(&file, text).unwrap();
    let (tx, rx) = channel();
    let mut client = Client::start(&server, &["--stdio".to_string()], &root, move |event| {
        let _ = tx.send(event);
    })
    .expect("server starts");
    client.open(&file, text, "python");
    // Asked at once, before the server is ready: the questions wait for it.
    let (outline, help) = (client.ask_outline(&file), client.ask_help(&file, (0, 7)));
    let (mut names, mut parts) = (None, None);
    let deadline = Instant::now() + Duration::from_secs(20);
    while names.is_none() || parts.is_none() {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Event::Outline { id, symbols }) if id == outline => names = Some(symbols),
            Ok(Event::Help { id, parts: found }) if id == help => parts = Some(found),
            Ok(Event::Stopped) | Err(_) => break,
            Ok(_) => {}
        }
    }
    drop(client);
    let _ = std::fs::remove_dir_all(&root);
    let names: Vec<(String, usize)> = names.expect("an outline within 20 s").into_iter().map(|symbol| (symbol.name, symbol.depth)).collect();
    assert_eq!(names, [("Shape".to_string(), 0), ("area".to_string(), 1)]);
    assert_eq!(parts.expect("help within 20 s"), [Help::Code("(class) Shape".into()), Help::Text("A shape.".into())]);
}

#[test]
fn answers_about_suggestions_and_definitions_come_as_their_own_events() {
    let (writer, _sent) = writer_alone(true);
    let words = writer.lock().unwrap().ask(Question::Suggestions, json!({}));
    let place = writer.lock().unwrap().ask(Question::Definition, json!({}));
    let events = heard(&writer, json!({ "id": words, "result": [{ "label": "total" }] }));
    assert!(matches!(&events[..], [Event::Suggestions { id, found }] if *id == words && found.items.len() == 1 && !found.incomplete));
    let events = heard(&writer, json!({ "id": place, "result": null }));
    assert!(matches!(&events[..], [Event::Definition { id, targets }] if *id == place && targets.is_empty()));
    // An error is not "there is nothing": it is worth asking again once more was typed.
    let words = writer.lock().unwrap().ask(Question::Suggestions, json!({}));
    let events = heard(&writer, json!({ "id": words, "error": { "code": -32801, "message": "content modified" } }));
    assert!(matches!(&events[..], [Event::Suggestions { found, .. }] if found.items.is_empty() && found.incomplete));
}

#[test]
fn the_signs_to_ask_after_are_the_ones_the_server_names_when_it_starts() {
    let (writer, _sent) = writer_alone(false);
    heard(&writer, json!({ "id": INIT_ID, "result": { "capabilities": { "completionProvider": { "triggerCharacters": [".", "["] } } } }));
    assert_eq!(writer.lock().unwrap().signs, [".", "["]);
    // A server that suggests nothing names none.
    let (writer, _sent) = writer_alone(false);
    heard(&writer, json!({ "id": INIT_ID, "result": { "capabilities": {} } }));
    assert!(writer.lock().unwrap().signs.is_empty());
}

#[test]
fn real_pyright_suggests_names_and_finds_a_definition() {
    let Some(server) = real_server() else {
        println!("skipped: no pyright-langserver (set PYRIGHT_LANGSERVER or put it on the PATH)");
        return;
    };
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("lsp-names-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    std::fs::write(root.join("shop.py"), "class Order:\n    def subtotal(self):\n        return 1\n").unwrap();
    let file = root.join("main.py");
    let text = "from shop import Order\norder = Order()\norder.subtotal()\norder.sub\n";
    std::fs::write(&file, text).unwrap();
    let (tx, rx) = channel();
    let mut client = Client::start(&server, &["--stdio".to_string()], &root, move |event| {
        let _ = tx.send(event);
    })
    .expect("server starts");
    client.open(&file, text, "python");
    let (words, place) = (client.ask_suggestions(&file, (3, 9), &Why::Asked), client.ask_definition(&file, (2, 8)));
    let (mut found, mut targets) = (None, None);
    let deadline = Instant::now() + Duration::from_secs(20);
    while found.is_none() || targets.is_none() {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Event::Suggestions { id, found: answer }) if id == words => found = Some(answer),
            Ok(Event::Definition { id, targets: answer }) if id == place => targets = Some(answer),
            Ok(Event::Stopped) | Err(_) => break,
            Ok(_) => {}
        }
    }
    let after_dot = client.wants_asking_after(".");
    drop(client);
    let _ = std::fs::remove_dir_all(&root);
    assert!(found.expect("suggestions within 20 s").items.iter().any(|item| item.text == "subtotal" && item.kind == "method"));
    assert_eq!(targets.expect("a definition within 20 s"), [Target { path: root.join("shop.py"), place: (1, 8) }]);
    assert!(after_dot);
}

#[test]
fn only_a_server_that_says_so_is_told_of_parts() {
    let says = |sync: Value| takes_parts(&json!({ "capabilities": { "textDocumentSync": sync } }));
    // The two ways to say it.
    assert!(says(json!(2)));
    assert!(says(json!({ "openClose": true, "change": 2, "save": true })));
    // The whole text, nothing at all, and things that make no sense.
    for sync in [json!(1), json!(0), json!({ "change": 1 }), json!({ "openClose": true }), json!(null), json!("2"), json!([2])] {
        assert!(!says(sync.clone()), "{sync}");
    }
    assert!(!takes_parts(&json!(null)));
    // Until it has answered, it is not known.
    let (writer, _sent) = writer_alone(false);
    assert!(!writer.lock().unwrap().takes_parts);
    heard(&writer, json!({ "jsonrpc": "2.0", "id": INIT_ID, "result": { "capabilities": { "textDocumentSync": 2 } } }));
    assert!(writer.lock().unwrap().takes_parts);
}
