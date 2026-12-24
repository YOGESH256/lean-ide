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
/// `find_program` finds on the PATH. None means the test is skipped.
fn real_server() -> Option<PathBuf> {
    std::env::var_os("PYRIGHT_LANGSERVER").map(PathBuf::from).filter(|p| p.is_file()).or_else(|| find_program("pyright-langserver", Path::new("/nonexistent")))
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
