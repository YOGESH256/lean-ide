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
    // A shell's own variables in braces, and any other name, are not ours to judge.
    assert_eq!(build("sh -c 'for f in *.py; do echo ${f}; done'", &places).unwrap(), list(&["sh", "-c", "for f in *.py; do echo ${f}; done"]));
    assert_eq!(build("awk '{print}' {file} {flie}", &places).unwrap(), list(&["awk", "{print}", "/a.txt", "{flie}"]));
}

#[test]
fn a_shell_can_be_handed_the_file_without_reading_its_name_as_a_command() {
    // The way to write a pipe: the file is an argument of its own, which the script names "$1".
    let odd = Places { file: Some(Path::new("/tmp/x; rm -rf ~.py")), project: None };
    assert_eq!(build(r#"sh -c 'python3 "$1" | sort' sh {file}"#, &odd).unwrap(), list(&["sh", "-c", "python3 \"$1\" | sort", "sh", "/tmp/x; rm -rf ~.py"]));
}

#[test]
fn a_command_that_cannot_be_built_says_why() {
    let nothing = Places::default();
    assert_eq!(build("   ", &nothing).unwrap_err(), "the command is empty");
    assert!(build("python3 {file}", &nothing).unwrap_err().contains("not saved as a file yet"));
    assert!(build("ls {dir}", &nothing).unwrap_err().contains("not saved as a file yet"));
    assert!(build("ls {project}", &nothing).unwrap_err().contains("no folder is open"));
}

#[test]
fn the_shells_list_of_folders_is_found_between_the_marks() {
    // Start-up files may print a greeting before and anything after.
    assert_eq!(path_between_marks("Welcome back!\n__LEAN_PATH__/opt/bin:/usr/bin__LEAN_PATH__\n"), Some("/opt/bin:/usr/bin".to_string()));
    assert_eq!(path_between_marks("__LEAN_PATH____LEAN_PATH__"), None);
    assert_eq!(path_between_marks("no marks at all"), None);
    assert_eq!(path_between_marks("__LEAN_PATH__/usr/bin and then it was cut off"), None);
    // A shell that prints the command it was given first: the command is not the answer.
    assert_eq!(path_between_marks("+ printf '__LEAN_PATH__%s__LEAN_PATH__' x\n__LEAN_PATH__/opt/bin:/bin__LEAN_PATH__"), Some("/opt/bin:/bin".to_string()));
    assert_eq!(path_between_marks("printf '__LEAN_PATH__%s__LEAN_PATH__' $PATH"), None);
    // A list is taken as the shell wrote it, also when its first entry is not a whole path.
    assert_eq!(path_between_marks("__LEAN_PATH__~/.local/bin:/opt/homebrew/bin__LEAN_PATH__"), Some("~/.local/bin:/opt/homebrew/bin".to_string()));
    assert_eq!(path_between_marks("__LEAN_PATH__.:/usr/bin__LEAN_PATH__"), Some(".:/usr/bin".to_string()));
    assert_eq!(path_between_marks("__LEAN_PATH__:/usr/bin__LEAN_PATH__"), Some(":/usr/bin".to_string()));
}

#[test]
fn only_a_list_that_nobody_added_to_is_replaced_by_the_shells() {
    // What the Dock gives an app.
    assert!(is_bare("/usr/bin:/bin:/usr/sbin:/sbin"));
    assert!(is_bare("/usr/local/bin:/System/Cryptexes/App/usr/bin:/usr/bin:/bin:/usr/sbin:/sbin:/var/run/com.apple.security.cryptexd/codex.system/bootstrap/usr/local/bin"));
    assert!(is_bare(""));
    // Started from a terminal: the list has what the person switched on there, and stays.
    assert!(!is_bare("/Users/me/miniconda3/envs/work/bin:/usr/bin:/bin"));
    assert!(!is_bare("/Users/me/.nvm/versions/node/v18.0.0/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin"));
    assert!(!is_bare("/opt/homebrew/bin:/usr/bin:/bin"));
}

#[cfg(unix)]
#[test]
fn a_shell_is_asked_for_its_list_and_one_that_hangs_is_not_waited_for() {
    let path = shell_path("/bin/sh", Duration::from_secs(10)).expect("the shell did not say where it looks for programs");
    assert!(std::env::split_paths(&path).any(|dir| dir == Path::new("/bin") || dir == Path::new("/usr/bin")), "{path}");
    // A shell whose start-up never ends is given up on, in time, and not left running.
    use std::os::unix::fs::PermissionsExt;
    let stuck = std::env::temp_dir().join(format!("lean-stuck-shell-{}", std::process::id()));
    std::fs::write(&stuck, "#!/bin/sh\nexec sleep 30\n").unwrap();
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755)).unwrap();
    let before = Instant::now();
    assert_eq!(shell_path(&stuck.to_string_lossy(), Duration::from_millis(300)), None);
    assert!(before.elapsed() < Duration::from_secs(3), "waited {:?}", before.elapsed());
    std::fs::remove_file(&stuck).unwrap();
    // One that answers without the list gives nothing, and at once, not after the full wait.
    let before = Instant::now();
    assert_eq!(shell_path("/bin/echo", Duration::from_secs(8)), None);
    assert!(before.elapsed() < Duration::from_secs(4), "waited {:?}", before.elapsed());
    assert_eq!(shell_path("/no/such/shell", Duration::from_secs(1)), None);

    // A start-up file that leaves a program running, which holds the output open: the list is
    // taken as soon as it is there, and that program is not left behind. The script notes the
    // program's number, so that exactly that program can be looked for afterwards.
    let leaves = std::env::temp_dir().join(format!("lean-leaving-shell-{}", std::process::id()));
    let number = std::env::temp_dir().join(format!("lean-left-program-{}", std::process::id()));
    std::fs::write(&leaves, format!("#!/bin/sh\nsleep 41 &\necho $! > '{}'\nprintf '__LEAN_PATH__/from/the/shell:/bin__LEAN_PATH__'\n", number.display())).unwrap();
    std::fs::set_permissions(&leaves, std::fs::Permissions::from_mode(0o755)).unwrap();
    let before = Instant::now();
    assert_eq!(shell_path(&leaves.to_string_lossy(), Duration::from_secs(8)), Some("/from/the/shell:/bin".to_string()));
    assert!(before.elapsed() < Duration::from_secs(4), "waited {:?}", before.elapsed());
    let left = std::fs::read_to_string(&number).unwrap().trim().to_string();
    assert!(left.parse::<u32>().is_ok(), "the script did not note its program: {left:?}");
    // Being ended takes a moment on a busy machine; being left running would last 41 seconds.
    let alive = || std::process::Command::new("kill").args(["-0", &left]).stderr(std::process::Stdio::null()).status().is_ok_and(|status| status.success());
    let gone = (0..30).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        !alive()
    });
    assert!(gone, "the program a start-up file started was left running");
    std::fs::remove_file(&number).unwrap();
    std::fs::remove_file(&leaves).unwrap();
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

    /// Whether any process of the group that `running` started is still there.
    fn group_is_alive(running: &Running) -> bool {
        std::process::Command::new("kill").args(["-0", &format!("-{}", running.pid)]).stderr(std::process::Stdio::null()).status().is_ok_and(|status| status.success())
    }

    #[test]
    fn stop_also_ends_a_child_that_ignores_the_polite_request() {
        // The program itself goes at the first request; the child it started does not listen.
        let (running, events) = sh("(trap '' TERM; echo ready; sleep 60) & wait");
        assert_eq!(events.recv_timeout(Duration::from_secs(10)), Ok(Event::Output { text: "ready\n".into(), is_error: false }));
        assert!(group_is_alive(&running));
        running.stop();
        let (_, _, end) = collect(events, Duration::from_secs(10));
        assert!(matches!(end, Some(Event::Done { stopped: true, .. })), "{end:?}");
        // The end has been reported: by now nothing of the group may be left.
        std::thread::sleep(Duration::from_millis(200));
        assert!(!group_is_alive(&running), "something the program started is still running after stop");
    }

    #[test]
    fn nothing_is_lost_or_out_of_order_when_output_is_picked_up_late() {
        // Six million letters, far more than may wait: the reading has to pause until someone
        // takes them. The program is long gone by then, and still the end comes last.
        let (_running, events) = sh("head -c 6000000 /dev/zero | tr '\\0' 'x'");
        std::thread::sleep(Duration::from_millis(1500));
        let (out, _, end) = collect(events, Duration::from_secs(30));
        assert_eq!(out.len(), 6_000_000);
        assert!(out.bytes().all(|b| b == b'x'));
        assert_eq!(end, Some(Event::Done { code: Some(0), stopped: false }));
    }

    #[test]
    fn a_program_that_prints_without_end_is_held_back_not_stored() {
        let (running, events) = sh("yes");
        // Nobody picks anything up for a while. The program must be made to wait: without a
        // limit, tens of thousands of reports would pile up in that time.
        std::thread::sleep(Duration::from_millis(700));
        running.stop();
        // All that was ever stored: what waited, plus the little that was still on its way.
        let mut stored = 0;
        let end = loop {
            match events.recv_timeout(Duration::from_secs(10)) {
                Ok(Event::Output { .. }) => stored += 1,
                Ok(done) => break Some(done),
                Err(_) => break None,
            }
        };
        assert!(matches!(end, Some(Event::Done { stopped: true, .. })), "{end:?}");
        assert!(stored <= WAITING_ROOM + 40, "{stored} reports were stored while nobody took them");
    }

    #[test]
    fn a_program_can_be_talked_to_line_by_line() {
        // `cat` writes back what it is told, and ends when its input is closed.
        let (_running, events, input) = Running::start_talking(&list(&["cat"]), Path::new("/"), None).unwrap();
        // Output is a stream: a line may arrive in one piece or in several. So the pieces are
        // put together until the whole line is there.
        let answer = |line: &str| {
            let mut heard = String::new();
            while heard.len() < line.len() {
                match events.recv_timeout(Duration::from_secs(20)) {
                    Ok(Event::Output { text, is_error: false }) => heard.push_str(&text),
                    other => panic!("waiting for {line:?}, heard {heard:?} and then {other:?}"),
                }
            }
            heard
        };
        assert!(input.say("hello"));
        assert_eq!(answer("hello\n"), "hello\n");
        assert!(input.say("{\"event\":\"click\",\"id\":1}"));
        assert_eq!(answer("{\"event\":\"click\",\"id\":1}\n"), "{\"event\":\"click\",\"id\":1}\n");
        drop(input);
        assert_eq!(events.recv_timeout(Duration::from_secs(20)), Ok(Event::Done { code: Some(0), stopped: false }));
    }

    #[test]
    fn talking_to_a_program_that_never_reads_does_not_block() {
        let (running, events, input) = Running::start_talking(&list(&["sleep", "30"]), Path::new("/"), None).unwrap();
        let before = std::time::Instant::now();
        // Far more than fits in the pipe to the program, and more than is kept for it.
        let taken = (0..5000).filter(|_| input.say(&"x".repeat(200))).count();
        assert!(before.elapsed() < Duration::from_secs(2), "writing waited {:?}", before.elapsed());
        // The rest was refused instead of stored: the caller learns the program is not listening.
        assert!(taken < 5000 && taken >= 1024, "{taken} lines were taken");
        assert!(!input.say("one more"));
        running.stop();
        let (_, _, end) = collect(events, Duration::from_secs(10));
        assert!(matches!(end, Some(Event::Done { stopped: true, .. })), "{end:?}");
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
