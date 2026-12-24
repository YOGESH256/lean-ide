use super::*;

fn list(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

#[test]
fn spaces_separate_words_and_quotes_keep_them() {
    assert_eq!(words("python3 main.py").unwrap(), list(&["python3", "main.py"]));
    assert_eq!(words("  ruff   format\t x.py ").unwrap(), list(&["ruff", "format", "x.py"]));
    assert_eq!(words(r#"sh -c "echo hi there""#).unwrap(), list(&["sh", "-c", "echo hi there"]));
    assert_eq!(words("sh -c 'echo \"hi\"'").unwrap(), list(&["sh", "-c", "echo \"hi\""]));
    // Quoted and unquoted parts that touch are one word; an empty pair of quotes is a word.
    assert_eq!(words(r#"a"b c"d "" e"#).unwrap(), list(&["ab cd", "", "e"]));
    assert_eq!(words(r#""say \"hi\" \\ bye""#).unwrap(), list(&[r#"say "hi" \ bye"#]));
    assert_eq!(words("").unwrap(), Vec::<String>::new());
    assert_eq!(words("echo 'oops").unwrap_err(), "a ' is never closed");
    assert_eq!(words("echo \"oops").unwrap_err(), "a \" is never closed");
}

#[test]
fn places_are_filled_in_and_a_path_with_spaces_stays_one_argument() {
    let places = Places { file: Some(Path::new("/my files/a b.py")), project: Some(Path::new("/my files")) };
    assert_eq!(build("python3 {file}", &places).unwrap(), list(&["python3", "/my files/a b.py"]));
    assert_eq!(build("tool --in={file} --root {project} {dir}", &places).unwrap(), list(&["tool", "--in=/my files/a b.py", "--root", "/my files", "/my files"]));
    // Nothing in a path is ever read as a command: it is one argument, as it is.
    let odd = Places { file: Some(Path::new("/tmp/x; rm -rf ~ $(whoami).py")), project: None };
    assert_eq!(build("python3 {file}", &odd).unwrap(), list(&["python3", "/tmp/x; rm -rf ~ $(whoami).py"]));
}

#[test]
fn braces_that_are_not_places_are_left_alone() {
    let places = Places { file: Some(Path::new("/a.txt")), project: None };
    assert_eq!(build("awk '{print $1}' {file}", &places).unwrap(), list(&["awk", "{print $1}", "/a.txt"]));
    assert_eq!(build("echo {} {A} { {file}", &places).unwrap(), list(&["echo", "{}", "{A}", "{", "/a.txt"]));
}

#[test]
fn a_command_that_cannot_be_built_says_why() {
    let nothing = Places::default();
    assert_eq!(build("   ", &nothing).unwrap_err(), "the command is empty");
    assert!(build("python3 {file}", &nothing).unwrap_err().contains("not saved as a file yet"));
    assert!(build("ls {dir}", &nothing).unwrap_err().contains("not saved as a file yet"));
    assert!(build("ls {project}", &nothing).unwrap_err().contains("no folder is open"));
    assert_eq!(build("run {flie}", &nothing).unwrap_err(), "unknown place {flie}: a command can use {file}, {dir} and {project}");
}

#[test]
fn text_that_arrives_in_pieces_is_put_together() {
    let mut text = Utf8::default();
    // "é" is two bytes, "€" is three: cut in the middle of each.
    let bytes = "aé€b".as_bytes();
    assert_eq!(text.push(&bytes[..2]), "a");
    assert_eq!(text.push(&bytes[2..4]), "é");
    assert_eq!(text.push(&bytes[4..]), "€b");
    assert_eq!(text.finish(), "");
    // Bytes that are no text become one mark each, and what follows is kept.
    let mut text = Utf8::default();
    assert_eq!(text.push(b"ok\xff\xfeok"), "ok\u{FFFD}\u{FFFD}ok");
    // A letter that is never finished is still shown at the end.
    let mut text = Utf8::default();
    assert_eq!(text.push(&"é".as_bytes()[..1]), "");
    assert_eq!(text.finish(), "\u{FFFD}");
}

#[cfg(unix)]
mod running {
    use super::*;
    use std::time::Duration;

    /// Everything a command reported until it ended: (normal output, error output, the end).
    fn collect(events: Receiver<Event>, patience: Duration) -> (String, String, Option<Event>) {
        let (mut out, mut err, mut end) = (String::new(), String::new(), None);
        while let Ok(event) = events.recv_timeout(patience) {
            match event {
                Event::Output { text, is_error: false } => out.push_str(&text),
                Event::Output { text, is_error: true } => err.push_str(&text),
                done => {
                    end = Some(done);
                    break;
                }
            }
        }
        (out, err, end)
    }

    fn sh(script: &str) -> (Running, Receiver<Event>) {
        Running::start(&list(&["sh", "-c", script]), Path::new("/"), None).unwrap()
    }

    #[test]
    fn output_errors_and_the_exit_code_are_reported() {
        let (_running, events) = sh("printf 'one\\ntwo\\n'; printf 'bad\\n' >&2; exit 3");
        let (out, err, end) = collect(events, Duration::from_secs(10));
        assert_eq!(out, "one\ntwo\n");
        assert_eq!(err, "bad\n");
        assert_eq!(end, Some(Event::Done { code: Some(3), stopped: false }));
    }

    #[test]
    fn the_program_runs_in_the_folder_it_is_given() {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let (_running, events) = Running::start(&list(&["pwd"]), &dir, None).unwrap();
        let (out, _, end) = collect(events, Duration::from_secs(10));
        assert_eq!(Path::new(out.trim()).canonicalize().unwrap(), dir);
        assert_eq!(end, Some(Event::Done { code: Some(0), stopped: false }));
    }

    #[test]
    fn a_lot_of_output_arrives_whole_and_in_order() {
        let (_running, events) = sh("i=0; while [ $i -lt 20000 ]; do echo line $i; i=$((i+1)); done");
        let (out, _, end) = collect(events, Duration::from_secs(30));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 20000);
        assert_eq!(lines[0], "line 0");
        assert_eq!(lines[19999], "line 19999");
        assert_eq!(end, Some(Event::Done { code: Some(0), stopped: false }));
    }

    #[test]
    fn stop_ends_the_program_and_what_it_started() {
        // The shell starts a second program and waits for it; both must go.
        let (running, events) = sh("echo started; sleep 60 & wait");
        assert_eq!(events.recv_timeout(Duration::from_secs(10)), Ok(Event::Output { text: "started\n".into(), is_error: false }));
        let before = std::time::Instant::now();
        running.stop();
        let (_, _, end) = collect(events, Duration::from_secs(10));
        assert!(matches!(end, Some(Event::Done { stopped: true, .. })), "{end:?}");
        assert!(before.elapsed() < Duration::from_secs(5), "stopping took {:?}", before.elapsed());
        assert!(running.is_done());
    }

    #[test]
    fn a_program_that_ignores_the_polite_request_is_forced() {
        let (running, events) = sh("trap '' TERM; echo ready; sleep 60");
        assert_eq!(events.recv_timeout(Duration::from_secs(10)), Ok(Event::Output { text: "ready\n".into(), is_error: false }));
        running.stop();
        let (_, _, end) = collect(events, Duration::from_secs(10));
        assert!(matches!(end, Some(Event::Done { stopped: true, .. })), "{end:?}");
    }

    #[test]
    fn the_end_is_reported_even_when_something_keeps_the_output_open() {
        // The shell ends at once, but the program it left behind still holds the output.
        let (_running, events) = sh("sleep 5 & echo bye");
        let before = std::time::Instant::now();
        let (out, _, end) = collect(events, Duration::from_secs(10));
        assert_eq!(out, "bye\n");
        assert_eq!(end, Some(Event::Done { code: Some(0), stopped: false }));
        assert!(before.elapsed() < Duration::from_secs(3), "waited {:?} for the end", before.elapsed());
    }

    #[test]
    fn a_program_that_does_not_exist_is_named() {
        let err = Running::start(&list(&["no-such-program-anywhere"]), Path::new("/"), None).err().unwrap();
        assert_eq!(err, "no-such-program-anywhere was not found (looked in the project's own tools and in the PATH)");
    }

    #[test]
    fn dropping_the_handle_stops_the_program() {
        let marker = std::env::temp_dir().join(format!("lean-commands-test-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let (running, events) = sh(&format!("echo go; sleep 2; touch '{}'", marker.display()));
        assert_eq!(events.recv_timeout(Duration::from_secs(10)), Ok(Event::Output { text: "go\n".into(), is_error: false }));
        drop(running);
        std::thread::sleep(Duration::from_millis(2600));
        assert!(!marker.exists(), "the program went on after its handle was dropped");
    }
}
