//! Tests with a real pseudo-terminal and real programs in it.

use super::*;
use rustix::process::{Pid, test_kill_process};
use std::time::{Duration, Instant};

/// How long a test waits for something to show before it gives up. Generous: nothing waits
/// this long unless it is broken, and a busy machine must not fail a test.
const PATIENCE: Duration = Duration::from_secs(30);

fn size(columns: u16, rows: u16) -> Size {
    Size { columns, rows, cell_width: 8, cell_height: 16 }
}

/// A script for the plain shell every system has. Nobody's start files are read.
fn sh(script: &str) -> Launch {
    Launch { program: "/bin/sh".into(), args: vec!["-c".into(), script.into()], dir: None, env: Vec::new() }
}

/// That shell to type into, as a person would have it, with a prompt the tests can wait for.
fn shell_to_type_into() -> Launch {
    Launch { program: "/bin/sh".into(), args: Vec::new(), dir: None, env: vec![("PS1".into(), "ready> ".into()), ("ENV".into(), String::new())] }
}

/// A line as typed: the text, then Enter.
fn typed(line: &str) -> Vec<u8> {
    format!("{line}\r").into_bytes()
}

/// Looks at the screen again and again until `found` is content with it.
fn until(terminal: &Terminal, what: &str, found: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let began = Instant::now();
    loop {
        let screen = terminal.snapshot();
        if found(&screen) {
            return screen;
        }
        assert!(began.elapsed() < PATIENCE, "never saw {what}. The screen shows:\n{}", screen.text().join("\n"));
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Asks again and again until `holds` does.
fn wait_until(what: &str, holds: impl Fn() -> bool) {
    let began = Instant::now();
    while !holds() {
        assert!(began.elapsed() < PATIENCE, "{what} never came true");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether a process with this number exists.
fn is_alive(pid: i32) -> bool {
    test_kill_process(Pid::from_raw(pid).unwrap()).is_ok()
}

/// The number that a row of the screen gives after `label`: "one 4711" gives 4711 for "one".
/// (The line that was typed also holds the label, but no number after it.)
fn number_after(screen: &Snapshot, label: &str) -> Option<i32> {
    screen.text().iter().find_map(|row| row.strip_prefix(label)?.trim().parse().ok())
}

#[test]
fn text_a_program_prints_shows_up_on_the_screen() {
    let (terminal, _events) = Terminal::start(&sh("printf 'hello from the shell\\n'; sleep 600"), size(80, 24)).unwrap();
    let screen = until(&terminal, "the greeting", |screen| screen.shows("hello from the shell"));
    assert_eq!(screen.text()[0], "hello from the shell");
    assert_eq!((screen.columns, screen.rows.len()), (80, 24));
    assert!(screen.rows.iter().all(|row| row.len() == 80));
    // The cursor waits at the start of the next line.
    let screen = until(&terminal, "the cursor on the second row", |screen| screen.cursor.is_some_and(|cursor| cursor.row == 1));
    assert_eq!(screen.cursor, Some(Cursor { row: 1, column: 0, shape: CursorShape::Block, wide: false }));
    assert_eq!((screen.scrolled_back, screen.history), (0, 0));
}

#[test]
fn colours_and_looks_are_kept_cell_by_cell() {
    // Bold red, then plain; white on blue; underlined; an exact colour; inverse.
    let script = "printf '\\033[1;31mred\\033[0m plain\\n\\033[37;44mbar\\033[0m\\n\\033[4munder\\033[0m\\n\\033[38;2;1;2;3mexact\\033[0m\\n\\033[7minv\\033[0m\\n'; sleep 600";
    let (terminal, _events) = Terminal::start(&sh(script), size(80, 24)).unwrap();
    let screen = until(&terminal, "all five lines", |screen| screen.shows("inv"));

    let red = screen.rows[0][0].look;
    assert_eq!((red.colour, red.bold), (Colour::Named(1), true));
    assert_eq!(screen.rows[0][4].look, Look::default());
    assert_eq!(screen.rows[0][4].back, Colour::Back);
    assert_eq!((screen.rows[1][0].look.colour, screen.rows[1][0].back), (Colour::Named(7), Colour::Named(4)));
    assert!(screen.rows[2][0].look.underline && !screen.rows[2][0].look.bold);
    assert_eq!(screen.rows[3][0].look.colour, Colour::Exact((1, 2, 3)));
    // Inverse: the text takes the background's colour and the other way round.
    assert_eq!((screen.rows[4][0].look.colour, screen.rows[4][0].back), (Colour::Back, Colour::Text));

    // And the rows come apart into the pieces a window draws.
    let first = runs(&screen.rows[0]);
    assert_eq!(first.iter().map(|run| (run.column, run.text.as_str())).collect::<Vec<_>>(), [(0, "red"), (4, "plain")]);
    assert_eq!(fills(&screen.rows[1]), [Fill { columns: 0..3, colour: Colour::Named(4) }]);
    assert_eq!(fills(&screen.rows[0]), []);
}

#[test]
fn a_character_two_cells_wide_takes_two_cells() {
    let (terminal, _events) = Terminal::start(&sh("printf '日本 ok\\n'; sleep 600"), size(80, 24)).unwrap();
    let screen = until(&terminal, "the line", |screen| screen.shows("ok"));
    let row = &screen.rows[0];
    assert!(row[0].wide && row[1].spacer && row[2].wide && row[3].spacer);
    assert_eq!((row[0].c, row[2].c, row[5].c), ('日', '本', 'o'));
    assert_eq!(screen.text()[0], "日本 ok");
}

#[test]
fn a_tab_is_the_space_it_looks_like() {
    let (terminal, _events) = Terminal::start(&sh("printf 'a\\tb\\n'; sleep 600"), size(80, 24)).unwrap();
    let screen = until(&terminal, "the line", |screen| screen.shows("b"));
    // Tabs stop every eight columns.
    assert_eq!(screen.text()[0], "a       b");
    assert!(screen.rows[0].iter().all(|cell| !cell.c.is_control()));
}

#[test]
fn what_is_typed_reaches_the_program() {
    let cat = Launch { program: "/bin/cat".into(), args: Vec::new(), dir: None, env: Vec::new() };
    let (terminal, _events) = Terminal::start(&cat, size(80, 24)).unwrap();
    terminal.write(typed("ping"));
    // Once as the terminal shows what is typed, and once more because cat says it back.
    let screen = until(&terminal, "the line twice", |screen| screen.text().iter().filter(|row| *row == "ping").count() == 2);
    assert_eq!(screen.text()[..2], ["ping", "ping"]);
}

#[test]
fn the_shell_starts_in_the_folder_it_was_given() {
    let folder = std::env::temp_dir().canonicalize().unwrap();
    let launch = Launch { dir: Some(folder.clone()), ..sh("printf 'in %s\\n' \"$PWD\"; printf 'term %s %s\\n' \"$TERM\" \"$COLORTERM\"; sleep 600") };
    // Wide enough that a long folder name is not broken over two rows.
    let (terminal, _events) = Terminal::start(&launch, size(400, 24)).unwrap();
    let screen = until(&terminal, "the folder", |screen| screen.shows("term "));
    assert_eq!(screen.text()[0], format!("in {}", folder.display()));
    // Programs are told what kind of terminal this is.
    assert_eq!(screen.text()[1], "term xterm-256color truecolor");
}

#[test]
fn a_folder_that_is_gone_does_not_keep_the_shell_from_starting() {
    // The project's folder was deleted or moved while the app was open.
    let gone = std::env::temp_dir().join(format!("lean-term-gone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&gone);
    let mut launch = sh("printf 'in %s\\n' \"$PWD\"; pwd");
    launch.dir = Some(gone.clone());
    let (terminal, _events) = Terminal::start(&launch, size(100, 10)).expect("the shell did not start");
    // It runs, somewhere that exists: not in the folder that is gone.
    let screen = until(&terminal, "where the shell is", |screen| screen.text().iter().any(|row| row.starts_with('/')));
    assert!(!screen.text().iter().any(|row| row.contains("lean-term-gone")), "{:?}", screen.text());
}

#[test]
fn one_program_can_take_the_place_of_the_shell() {
    // A tool that lives in a terminal is started by itself, with its words as they are and
    // with the list of folders it is given to look for programs in.
    let launch = Launch::program("/bin/sh".into(), vec!["-c".into(), "printf 'said %s\\n' \"$1\"; printf 'looks in %s\\n' \"$PATH\"".into(), "tool".into(), "two words".into()], None, Some("/somewhere/bin:/bin".into()));
    let (terminal, _events) = Terminal::start(&launch, size(100, 10)).unwrap();
    let screen = until(&terminal, "what the program printed", |screen| screen.shows("looks in "));
    assert_eq!(&screen.text()[..2], ["said two words", "looks in /somewhere/bin:/bin"]);
}

#[test]
fn a_new_size_is_seen_by_the_program() {
    let (mut terminal, _events) = Terminal::start(&sh("while true; do stty size; sleep 0.1; done"), size(80, 24)).unwrap();
    until(&terminal, "the first size", |screen| screen.shows("24 80"));
    terminal.resize(size(97, 31));
    let screen = until(&terminal, "the new size", |screen| screen.shows("31 97"));
    assert_eq!((screen.columns, screen.rows.len()), (97, 31));
    assert_eq!(terminal.size(), size(97, 31));
    // A space too small for any terminal still gives one that works.
    terminal.resize(size(0, 0));
    let screen = until(&terminal, "the smallest size", |screen| screen.columns == 2);
    assert_eq!(screen.rows.len(), 1);
}

#[test]
fn the_end_of_the_shell_is_told_with_its_code_after_its_last_words() {
    let (terminal, events) = Terminal::start(&sh("printf 'bye\\n'; exit 3"), size(80, 24)).unwrap();
    let mut told = Vec::new();
    while let Some(event) = events.take_within(PATIENCE) {
        told.push(event.clone());
        if matches!(event, Event::Ended(_)) {
            break;
        }
    }
    assert_eq!(told.last(), Some(&Event::Ended(Some(3))));
    // What it printed last is on the screen by the time its end is told.
    assert!(terminal.snapshot().shows("bye"));
    assert!(!terminal.is_busy());
    // Typing into a terminal whose shell is gone does no harm.
    terminal.write(typed("anyone there?"));
    terminal.interrupt();
}

#[test]
fn reading_that_stops_without_a_word_is_an_end_too() {
    let mailbox = Arc::new(Mailbox::default());
    let events = Events { mailbox: mailbox.clone() };
    drop(ReadingEnds(mailbox.clone()));
    assert_eq!(events.take(), Some(Event::Ended(None)));
    assert_eq!(events.take(), None);

    // An end that was told with its code is not told a second time, nor is its code lost.
    let mailbox = Arc::new(Mailbox::default());
    let events = Events { mailbox: mailbox.clone() };
    mailbox.post(|letters| letters.ended = Some(Some(3)));
    drop(ReadingEnds(mailbox.clone()));
    assert_eq!(events.take(), Some(Event::Ended(Some(3))));
    assert_eq!(events.take(), None);
}

#[test]
fn a_shell_that_cannot_be_started_says_why() {
    let nothing = Launch { program: "/no/such/shell".into(), args: Vec::new(), dir: None, env: Vec::new() };
    let Err(why) = Terminal::start(&nothing, size(80, 24)) else { panic!("a shell that is not there was started") };
    assert_eq!(why, "/no/such/shell is not there");

    // A file that is there, but is no program.
    let file = std::env::temp_dir().join(format!("term-test-no-program-{}", std::process::id()));
    std::fs::write(&file, "just text").unwrap();
    let no_program = Launch { program: file.to_string_lossy().into_owned(), args: Vec::new(), dir: None, env: Vec::new() };
    let started = Terminal::start(&no_program, size(80, 24));
    let _ = std::fs::remove_file(&file);
    let Err(why) = started else { panic!("a text file was started as a shell") };
    assert_eq!(why, format!("{} could not be started: it is not allowed to run", file.display()));
}

#[test]
fn dropping_the_terminal_leaves_no_process_behind() {
    let (terminal, _events) = Terminal::start(&shell_to_type_into(), size(100, 24)).unwrap();
    until(&terminal, "the prompt", |screen| screen.shows("ready>"));
    // One program in the background, one in the background that does not listen when told to
    // leave, and one in front.
    terminal.write(typed("sleep 601 & echo one $!"));
    terminal.write(typed("(trap '' HUP; exec sleep 602) & echo two $!"));
    terminal.write(typed("echo shell $$"));
    terminal.write(typed("sh -c 'echo front $$; exec sleep 603'"));
    let screen = until(&terminal, "the four process numbers", |screen| ["one ", "two ", "shell ", "front "].iter().all(|label| number_after(screen, label).is_some()));
    let pids: Vec<i32> = ["one ", "two ", "shell ", "front "].iter().map(|label| number_after(&screen, label).unwrap()).collect();
    wait_until("the program in front is in front", || terminal.is_busy());
    assert!(pids.iter().all(|pid| is_alive(*pid)), "not all of {pids:?} run");

    drop(terminal);
    for pid in pids {
        wait_until(&format!("process {pid} is gone"), || !is_alive(pid));
    }
}

#[test]
fn a_script_and_what_it_started_are_gone_when_the_terminal_is_dropped() {
    // A shell that was only given a script does not put what it starts into groups of their own.
    let (terminal, _events) = Terminal::start(&sh("sleep 611 & echo one $!; echo shell $$; sleep 612"), size(80, 24)).unwrap();
    let screen = until(&terminal, "the two process numbers", |screen| number_after(screen, "one ").is_some() && number_after(screen, "shell ").is_some());
    let pids = [number_after(&screen, "one ").unwrap(), number_after(&screen, "shell ").unwrap()];
    assert!(pids.iter().all(|pid| is_alive(*pid)));
    drop(terminal);
    for pid in pids {
        wait_until(&format!("process {pid} is gone"), || !is_alive(pid));
    }
}

#[test]
fn a_program_in_front_is_told_apart_from_the_waiting_shell_and_ctrl_c_stops_it() {
    let (terminal, _events) = Terminal::start(&shell_to_type_into(), size(80, 24)).unwrap();
    until(&terminal, "the prompt", |screen| screen.shows("ready>"));
    assert!(!terminal.is_busy());
    terminal.write(typed("sleep 604"));
    wait_until("the program is in front", || terminal.is_busy());
    terminal.interrupt();
    wait_until("the shell is back at its prompt", || !terminal.is_busy());
    // The shell itself is still there and takes the next line.
    terminal.write(typed("echo still $((40 + 2))"));
    until(&terminal, "the shell's answer", |screen| screen.shows("still 42"));
}

#[test]
fn lines_that_scroll_off_the_top_can_be_scrolled_back_to() {
    let go = std::env::temp_dir().join(format!("term-test-go-{}", std::process::id()));
    let _ = std::fs::remove_file(&go);
    // 200 lines at once; 20 more as soon as the file appears.
    let script = format!("i=1; while [ $i -le 200 ]; do echo line $i; i=$((i+1)); done; while [ ! -e '{0}' ]; do sleep 0.05; done; i=1; while [ $i -le 20 ]; do echo more $i; i=$((i+1)); done; sleep 600", go.display());
    let (terminal, _events) = Terminal::start(&sh(&script), size(40, 10)).unwrap();
    // Nine lines and the empty one the cursor is on.
    let screen = until(&terminal, "the last line", |screen| screen.shows("line 200") && screen.cursor.is_some_and(|cursor| cursor.row == 9));
    assert_eq!((screen.text()[0].as_str(), screen.scrolled_back, screen.history), ("line 192", 0, 191));

    terminal.scroll(5);
    let screen = terminal.snapshot();
    assert_eq!((screen.text()[0].as_str(), screen.scrolled_back), ("line 187", 5));
    // The cursor is on the newest line, which is out of view now.
    assert_eq!(screen.cursor, None);

    // New lines arrive. The view stays on the lines it shows.
    std::fs::write(&go, "").unwrap();
    let screen = until(&terminal, "twenty more lines", |screen| screen.history == 211);
    let _ = std::fs::remove_file(&go);
    assert_eq!((screen.text()[0].as_str(), screen.scrolled_back), ("line 187", 25));

    // Either end stops the view.
    terminal.scroll(100_000);
    let screen = terminal.snapshot();
    assert_eq!((screen.text()[0].as_str(), screen.scrolled_back), ("line 1", 211));
    terminal.scroll(-100_000);
    let screen = terminal.snapshot();
    assert_eq!((screen.text()[8].as_str(), screen.scrolled_back), ("more 20", 0));

    // The wheel moves the view too, wherever the pointer is said to be.
    terminal.wheel(2, 10_000, 10_000);
    assert_eq!(terminal.snapshot().scrolled_back, 2);
    terminal.wheel(-2, 0, 0);
    assert_eq!(terminal.snapshot().scrolled_back, 0);

    // Typing brings the newest line back into view.
    terminal.scroll(7);
    assert_eq!(terminal.snapshot().scrolled_back, 7);
    terminal.write(typed("x"));
    assert_eq!(terminal.snapshot().scrolled_back, 0);
}

#[test]
fn a_click_reaches_a_program_that_asked_for_the_mouse() {
    // A program that asks to hear about the mouse, reads the nine bytes of one click as they
    // come, and prints them as plain characters.
    let script = "stty raw -echo; printf '\\033[?1000h\\033[?1006h'; got=$(dd bs=1 count=9 2>/dev/null | od -An -c | tr -s ' \\n' ' '); stty sane; printf '\\033[?1000l'; echo \"got $got\"; sleep 600";
    let (terminal, _events) = Terminal::start(&sh(script), size(80, 24)).unwrap();
    until(&terminal, "the program's wish for the mouse", |screen| screen.modes.mouse && screen.modes.mouse_sgr);
    // The third cell of the fifth row.
    assert!(terminal.mouse(Press::Down, Mods::default(), 2, 4));
    let screen = until(&terminal, "what the program read", |screen| screen.shows("got "));
    assert!(screen.shows("033 [ < 0 ; 3 ; 5 M"), "the program read: {}", screen.text().join(" | "));
    // Afterwards it no longer wants the mouse: a click is the terminal's own again.
    until(&terminal, "the program letting go of the mouse", |screen| !screen.modes.mouse);
    assert!(!terminal.mouse(Press::Down, Mods::default(), 2, 4));
}

#[test]
fn the_wheel_presses_the_arrow_keys_for_a_full_screen_program() {
    // A program on the second screen that reads six bytes as they come and then, back on the
    // first screen, prints them as plain characters.
    let script = "stty raw -echo; printf '\\033[?1049h'; got=$(dd bs=1 count=6 2>/dev/null | od -An -c | tr -s ' \\n' ' '); stty sane; printf '\\033[?1049l'; echo \"got $got\"; sleep 600";
    let (terminal, _events) = Terminal::start(&sh(script), size(80, 24)).unwrap();
    until(&terminal, "the second screen", |screen| screen.modes.full_screen);
    // Two lines back: "arrow up", twice. The view itself has nowhere to go.
    terminal.wheel(2, 0, 0);
    let screen = until(&terminal, "what the program read", |screen| screen.shows("got "));
    assert!(screen.shows("033 [ A 033 [ A"), "the program read: {}", screen.text().join(" | "));
    assert_eq!(screen.scrolled_back, 0);
}

#[test]
fn what_a_full_screen_program_switches_on_is_seen() {
    // The second screen, pasted text between marks, the other arrow bytes.
    let (terminal, _events) = Terminal::start(&sh("printf 'before\\n\\033[?1049h\\033[?2004h\\033[?1hfull'; sleep 600"), size(80, 24)).unwrap();
    let screen = until(&terminal, "the second screen", |screen| screen.modes.full_screen && screen.shows("full"));
    assert!(screen.modes.bracketed_paste && screen.modes.app_cursor && screen.modes.wheel_as_arrows);
    assert!(!screen.modes.mouse);
    assert_eq!(terminal.modes(), screen.modes);
    // The second screen is empty but for what the program drew, and has nothing above it.
    assert!(!screen.shows("before"));
    assert_eq!(screen.history, 0);
}

#[test]
fn the_first_screen_is_back_when_a_full_screen_program_leaves() {
    let go = std::env::temp_dir().join(format!("term-test-leave-{}", std::process::id()));
    let _ = std::fs::remove_file(&go);
    let script = format!("printf 'before\\n\\033[?1049hfull'; while [ ! -e '{0}' ]; do sleep 0.05; done; printf '\\033[?1049lafter\\n'; sleep 600", go.display());
    let (terminal, _events) = Terminal::start(&sh(&script), size(80, 24)).unwrap();
    until(&terminal, "the second screen", |screen| screen.modes.full_screen && screen.shows("full"));
    std::fs::write(&go, "").unwrap();
    let screen = until(&terminal, "the first screen again", |screen| !screen.modes.full_screen && screen.shows("after"));
    let _ = std::fs::remove_file(&go);
    assert_eq!(screen.text()[..2], ["before", "after"]);
}

#[test]
fn a_title_and_the_bell_are_told() {
    let (_terminal, events) = Terminal::start(&sh("printf '\\033]0;my title\\007\\007'; sleep 600"), size(80, 24)).unwrap();
    let (mut title, mut bell) = (None, false);
    while title.is_none() || !bell {
        match events.take_within(PATIENCE).expect("the title and the bell never came") {
            Event::Title(told) => title = told,
            Event::Bell => bell = true,
            _ => {}
        }
    }
    assert_eq!(title.as_deref(), Some("my title"));
}

#[test]
fn a_program_that_asks_for_the_background_colour_gets_an_answer() {
    // The program asks, reads the 24 bytes of the answer without waiting for Enter, and
    // prints them as plain characters.
    let script = "sleep 0.5; stty raw -echo; printf '\\033]11;?\\007'; answer=$(dd bs=1 count=24 2>/dev/null | od -An -c | tr -s ' \\n' ' '); stty sane; echo \"got $answer\"; sleep 600";
    let (terminal, _events) = Terminal::start(&sh(script), size(100, 24)).unwrap();
    terminal.set_palette(Palette { back: (0x12, 0x34, 0x56), ..Palette::default() });
    let screen = until(&terminal, "the answer", |screen| screen.shows("got "));
    assert!(screen.shows("r g b : 1 2 1 2 / 3 4 3 4 / 5 6 5 6"), "the answer was: {}", screen.text().join(" | "));
}

#[test]
fn text_is_marked_by_characters_words_and_lines() {
    let (terminal, _events) = Terminal::start(&sh("printf 'hello brave world\\nsecond line\\n'; sleep 600"), size(80, 24)).unwrap();
    until(&terminal, "the two lines", |screen| screen.shows("second line"));
    assert_eq!(terminal.marked_text(), None);

    // From the left half of the first cell to the right half of the fifth.
    terminal.mark_from(0, 0, false, Marking::Characters);
    terminal.mark_to(4, 0, true);
    assert_eq!(terminal.marked_text().as_deref(), Some("hello"));
    assert_eq!(selections(&terminal.snapshot().rows[0]), [0..5]);
    assert!(selections(&terminal.snapshot().rows[1]).is_empty());

    // Over the line end.
    terminal.mark_to(5, 1, true);
    assert_eq!(terminal.marked_text().as_deref(), Some("hello brave world\nsecond"));

    terminal.mark_from(8, 0, false, Marking::Words);
    assert_eq!(terminal.marked_text().as_deref(), Some("brave"));
    terminal.mark_from(8, 0, false, Marking::Lines);
    assert_eq!(terminal.marked_text().as_deref(), Some("hello brave world\n"));

    // A cell far outside the screen means the nearest one that exists.
    terminal.mark_from(0, 1, false, Marking::Characters);
    terminal.mark_to(10_000, 10_000, true);
    assert!(terminal.marked_text().is_some_and(|text| text.starts_with("second line")));

    terminal.unmark();
    assert_eq!(terminal.marked_text(), None);
    // Typing ends a marking too.
    terminal.mark_from(0, 0, false, Marking::Lines);
    terminal.write(typed("x"));
    assert_eq!(terminal.marked_text(), None);
}

#[test]
fn the_space_decides_how_many_cells_fit() {
    assert_eq!(Size::fitting(800.0, 420.0, 8.0, 21.0), Some(Size { columns: 100, rows: 20, cell_width: 8, cell_height: 21 }));
    // Part of a cell is no cell.
    assert_eq!(Size::fitting(807.9, 440.9, 8.0, 21.0), Some(Size { columns: 100, rows: 20, cell_width: 8, cell_height: 21 }));
    assert_eq!(Size::fitting(783.0, 100.0, 7.83, 21.0).unwrap().columns, 100);
    // A space beyond any window gives a terminal that still fits into memory.
    assert_eq!(Size::fitting(1e9, 1e9, 8.0, 21.0).map(|size| (size.columns, size.rows)), Some((2000, 2000)));
    // The smallest terminal there is: two columns, one row.
    assert_eq!(Size::fitting(16.0, 21.0, 8.0, 21.0).map(|size| (size.columns, size.rows)), Some((2, 1)));
    // Less space than that, or nonsense: no size at all, so the terminal keeps the one it has.
    for (width, height, cell) in [(15.9, 400.0, 8.0), (800.0, 7.9, 8.0), (0.0, 0.0, 8.0), (-50.0, -50.0, 8.0), (800.0, 400.0, 0.0), (f32::NAN, f32::INFINITY, 8.0)] {
        assert_eq!(Size::fitting(width, height, cell, cell), None, "{width} by {height} with cells of {cell}");
    }
}

#[test]
fn the_users_shell_is_taken_when_it_is_there() {
    let all = |_: &str| true;
    assert_eq!(shell_program(Some("/opt/homebrew/bin/fish"), all), "/opt/homebrew/bin/fish");
    // No shell named, or one that is not there any more: zsh, and without zsh the plain shell.
    assert_eq!(shell_program(None, all), "/bin/zsh");
    assert_eq!(shell_program(Some(""), all), "/bin/zsh");
    assert_eq!(shell_program(Some("/gone/fish"), |path| path == "/bin/zsh"), "/bin/zsh");
    assert_eq!(shell_program(Some("/gone/fish"), |_| false), "/bin/sh");
    // The shell of the user who runs the tests is there, and is started as a login shell.
    let launch = Launch::user_shell(None);
    assert!(Path::new(&launch.program).is_file());
    assert_eq!(launch.args, ["-l"]);
    assert_eq!(Launch::user_shell(Some(Path::new("/project"))).dir.as_deref(), Some(Path::new("/project")));
}

#[test]
fn a_language_setting_is_given_only_when_there_is_none() {
    let none = |_: &str| None;
    assert!(locale_to_set(none).is_some_and(|locale| locale.ends_with("UTF-8")));
    assert_eq!(locale_to_set(|name| (name == "LANG").then(|| "de_DE.UTF-8".to_string())), None);
    assert_eq!(locale_to_set(|name| (name == "LC_ALL").then(|| "C".to_string())), None);
    // Set but empty counts as not set.
    assert!(locale_to_set(|name| (name == "LANG").then(String::new)).is_some());
}

#[test]
fn the_palette_knows_every_colour_a_program_can_ask_for() {
    let mut palette = Palette { text: (1, 1, 1), back: (2, 2, 2), cursor: (3, 3, 3), ..Palette::default() };
    palette.named[4] = (0, 0, 200);
    assert_eq!(palette.colour(4), Some((0, 0, 200)));
    assert_eq!(palette.colour(196), Some((255, 0, 0)));
    assert_eq!(palette.colour(256), Some((1, 1, 1)));
    assert_eq!(palette.colour(257), Some((2, 2, 2)));
    assert_eq!(palette.colour(258), Some((3, 3, 3)));
    assert_eq!(palette.colour(259), None);
}
