//! How long the things around the text buffer take on a big file: the colours, the minimap, the
//! outline read from the text, the message to a language helper, the search.
//!
//! Like `measure.rs` it is not part of the tests:
//!
//! ```text
//! cargo run --release -p text --example around
//! ```

use minimap::{FileBars, Fit, Picture};
use std::hint::black_box;
use std::path::Path;
use std::time::Instant;
use syntax::{LineState, LineStates, Rules};
use text::find::{Query, find_all};
use text::{Buffer, Pos};

/// So many lines of a Python program, about 40 letters each, with functions to be outlined.
fn program(lines: usize) -> String {
    let line = |i: usize| match i % 20 {
        0 => format!("def compute_{i}(order, rate=0.{i}):\n"),
        1 => "    \"\"\"Works out one order.\"\"\"\n".to_string(),
        19 => "\n".to_string(),
        _ => format!("    value_{i} = order.total * rate + {i}  # note\n"),
    };
    (0..lines).map(line).collect()
}

/// Does something five times and prints the middle time.
fn time<T>(what: &str, mut work: impl FnMut() -> T) {
    let mut times: Vec<f64> = (0..5)
        .map(|_| {
            let start = Instant::now();
            black_box(work());
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!("| {what} | {:.3} ms |", times[2]);
}

/// Reads the lines from `from` to `to` for their colours only, as the editor does to know
/// what state a line starts in.
fn colour(buffer: &Buffer, from: usize, to: usize, rules: &Rules) -> LineState {
    buffer.lines_from(from).take(to - from).fold(LineState::Normal, |state, line| syntax::highlight_line(&line, state, rules).1)
}

fn measure(lines: usize, rules: &Rules) {
    println!("\n{} lines\n\n| | |\n|---|---:|", text::find::grouped(lines));
    // (The empty line after the last line end counts as a line.)
    let mut buffer = Buffer::new(&program(lines - 1));
    let count = buffer.line_count();
    time("colours, from the first line to the last", || colour(&buffer, 0, count, rules));
    time("colours of the 60 lines in view", || colour(&buffer, count / 2, count / 2 + 60, rules));
    let (mut states, mut seen) = (LineStates::default(), buffer.snapshot());
    states.work_out(count, rules, |line| buffer.lines_from(line));
    time("colours after a letter was typed near the end, with the lines in view", || {
        buffer.insert(Pos::new(count - 60, 0), "x");
        states.forget_below(buffer.snapshot().difference_from(&seen).unwrap().start.line);
        seen = buffer.snapshot();
        states.work_out(count, rules, |line| buffer.lines_from(line))
    });
    time("the whole text as one string", || buffer.text());
    let text = buffer.text();
    time("that string as a message for the helper", || serde_json::to_string(&text).unwrap().into_bytes());
    let mut told = buffer.snapshot();
    time("only what is new since the last message, after a letter", || {
        buffer.insert(Pos::new(count / 2, 0), "x");
        let now = buffer.snapshot();
        let new = now.difference_from(&told).unwrap();
        let message = (told.utf16_col(new.start), told.utf16_col(new.old_end), now.slice(new.start..new.new_end));
        told = now;
        message
    });
    time("the outline read from the text", || lsp::outline_from_text(&text));
    time("searching, a word that is nowhere", || find_all(&buffer, &Query { text: "value_x".into(), ..Query::default() }));
    time("searching, a word on every line", || find_all(&buffer, &Query { text: "value".into(), ..Query::default() }));
    time("counting UTF-16 units up to the last line, letter by letter", || buffer.lines_from(0).map(|line| line.encode_utf16().count() + 1).sum::<usize>());
    time("asking the buffer for them", || buffer.utf16_before(Pos::new(count, 0)));
    time("the text as the file has it, written piece by piece", || buffer.snapshot().write_to(&mut std::io::sink()).unwrap());

    let fit = Fit::new(count, 800.0);
    if FileBars::has_colours_with(count, buffer.len()) {
        let mut bars = FileBars::default();
        bars.update(count, |i| buffer.line(i), Some(rules));
        let middle = count / 2;
        time("minimap: the bars after one letter, looking at the changed line", || {
            buffer.insert(Pos::new(middle, 0), "x");
            bars.work_out(count, middle, count - 1 - middle, buffer.lines_from(middle), Some(rules))
        });
        time("minimap: the bars after one letter, looking at every line", || {
            buffer.insert(Pos::new(count / 2, 0), "x");
            bars.update(count, |i| buffer.line(i), Some(rules))
        });
        time("minimap: the picture from the bars", || Picture::coloured(&bars, &fit));
    } else {
        time("minimap: the picture without colours", || Picture::plain(|i| buffer.line(i), &fit));
    }
}

/// A file packed into one line.
fn measure_one_line(rules: &Rules) {
    println!("\nOne line of 5 MB\n\n| | |\n|---|---:|");
    let mut buffer = Buffer::new(&"function(a,b){return a+b};".repeat(5_000_000 / 26));
    time("its colours", || colour(&buffer, 0, 1, rules));
    time("handing the line out after a letter was typed", || {
        buffer.insert(Pos::new(0, 2_500_000), "x");
        buffer.line(0).len()
    });
}

fn main() {
    let python = config::Packs::load_from(&[]).0.for_path(Path::new("a.py")).expect("Python is built in");
    measure(100_000, &python.rules);
    measure(1_000_000, &python.rules);
    measure_one_line(&python.rules);
}
