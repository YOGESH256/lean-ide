//! How long the text buffer takes for what an editor does with it, on files of several sizes.
//!
//! It is not part of the tests, because it takes a minute and a few gigabytes of memory:
//!
//! ```text
//! cargo run --release -p text --example measure            all sizes
//! cargo run --release -p text --example measure 100000     only this many lines
//! cargo run --release -p text --example measure one-line   only the single line of 5 MB
//! ```
//!
//! Every size is measured in a process of its own (the program starts itself again), so that
//! the memory one size used does not count for the next. The result is a table in Markdown,
//! one row per thing done and one column per size.

use std::hint::black_box;
use std::process::Command;
use std::time::{Duration, Instant};
use text::find::{Query, find_all};
use text::{Buffer, Pos};

/// The files that are measured: so many lines of about 80 letters, or one line of 5 MB.
const FILES: [&str; 5] = ["1000", "100000", "1000000", "5000000", "one-line"];

/// Set in the processes that measure one size each.
const ONE_SIZE: &str = "MEASURE_ONE_SIZE";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if std::env::var_os(ONE_SIZE).is_some() {
        return measure(&args[0]);
    }
    let files: Vec<String> = if args.is_empty() { FILES.map(String::from).to_vec() } else { args };
    let columns: Vec<Vec<(String, String)>> = files.iter().map(|file| in_own_process(file)).collect();
    println!("| | {} |", files.iter().map(|file| title(file)).collect::<Vec<_>>().join(" | "));
    println!("|---{}|", "|---:".repeat(files.len()));
    for row in 0..columns[0].len() {
        let cells: Vec<&str> = columns.iter().map(|column| column[row].1.as_str()).collect();
        println!("| {} | {} |", columns[0][row].0, cells.join(" | "));
    }
}

fn title(file: &str) -> String {
    file.parse().map_or("one line of 5 MB".to_string(), |lines| format!("{} lines", text::find::grouped(lines)))
}

/// Measures one file in a new process and reads the rows it prints.
fn in_own_process(file: &str) -> Vec<(String, String)> {
    let program = std::env::current_exe().expect("this program has a path");
    let output = Command::new(program).arg(file).env(ONE_SIZE, "1").output().expect("this program can be started");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let printed = String::from_utf8(output.stdout).expect("the rows are text");
    printed.lines().filter_map(|row| row.split_once('\t')).map(|(what, took)| (what.to_string(), took.to_string())).collect()
}

/// The text of a file: lines like those of a program, each about 80 letters long.
fn text_of(file: &str) -> String {
    match file.parse::<usize>() {
        Ok(lines) => (0..lines).map(|i| format!("    let value_{i:07} = compute(input, {i:07}) + offset; // a note about this line\n")).collect(),
        Err(_) => "function(a,b){return a+b};".repeat(5_000_000 / 26),
    }
}

/// What this process has in memory, in MB, as the system counts it.
fn memory_mb() -> f64 {
    let output = Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().expect("ps is there");
    String::from_utf8_lossy(&output.stdout).trim().parse::<f64>().unwrap_or(0.0) / 1024.0
}

/// A time in the unit that reads best.
fn written(time: Duration) -> String {
    let us = time.as_secs_f64() * 1e6;
    match us {
        us if us < 10.0 => format!("{us:.1} µs"),
        us if us < 1000.0 => format!("{us:.0} µs"),
        us if us < 100_000.0 => format!("{:.1} ms", us / 1000.0),
        us => format!("{:.0} ms", us / 1000.0),
    }
}

/// Does something once and prints how long it took.
fn once<T>(what: &str, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = black_box(work());
    println!("{what}\t{}", written(start.elapsed()));
    result
}

/// Does something 50 times and prints how long one took: the middle one, so that one slow
/// moment of the computer does not count.
fn each(what: &str, buffer: &mut Buffer, work: impl Fn(&mut Buffer)) {
    let mut times: Vec<Duration> = (0..50)
        .map(|_| {
            let start = Instant::now();
            work(buffer);
            let took = start.elapsed();
            // Taken back outside the clock, so that every turn finds the same text.
            buffer.break_undo_group();
            if buffer.is_modified() {
                buffer.undo();
            }
            took
        })
        .collect();
    times.sort();
    println!("{what}\t{}", written(times[times.len() / 2]));
}

/// Places all over the text, always the same ones: (line, column).
fn scattered(count: usize, buffer: &Buffer) -> Vec<Pos> {
    let mut seed: u64 = 42;
    let mut next = |below: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below.max(1)
    };
    (0..count).map(|_| buffer.clamp(Pos::new(next(buffer.line_count()), next(if buffer.line_count() == 1 { 5_000_000 } else { 60 })))).collect()
}

fn measure(file: &str) {
    let text = text_of(file);
    let before = memory_mb();
    let mut buffer = once("open: build from the text", || Buffer::new(&text));
    println!("memory for the text\t{:.0} MB (text: {:.0} MB)", memory_mb() - before, text.len() as f64 / 1e6);
    let one_line = buffer.line_count() == 1;
    let middle = if one_line { Pos::new(0, 2_500_000) } else { Pos::new(buffer.line_count() / 2, 10) };

    each("type a letter at the top", &mut buffer, |buffer| { buffer.insert(Pos::new(0, 0), "x"); });
    each("type a letter in the middle", &mut buffer, |buffer| { buffer.insert(middle, "x"); });
    each("type a letter at the end", &mut buffer, |buffer| { buffer.insert(Pos::new(usize::MAX, usize::MAX), "x"); });
    each("Enter at the top", &mut buffer, |buffer| { buffer.insert(Pos::new(0, 4), "\n"); });
    // (Of the one long line, as many letters as a line has.)
    each("delete a line at the top", &mut buffer, |buffer| { buffer.delete(Pos::new(0, 0)..if one_line { Pos::new(0, 80) } else { Pos::new(1, 0) }); });

    let pasted = text_of("10000");
    once("paste 10,000 lines in the middle", || buffer.insert(middle, &pasted));
    once("undo the paste", || buffer.undo());

    let places = scattered(1000, &buffer);
    buffer.mark_saved();
    once("1,000 small edits all over", || {
        for (i, at) in places.iter().enumerate() {
            match i % 4 {
                0 => { buffer.insert(*at, "word"); }
                // (The one long line stays one line.)
                1 => { buffer.insert(*at, if one_line { ";" } else { "\n" }); }
                _ => { buffer.delete(*at..Pos::new(at.line, at.col + 3)); }
            }
            buffer.break_undo_group();
        }
    });
    once("undo all of them", || while buffer.is_modified() { buffer.undo(); });
    once("redo all of them", || while buffer.redo().is_some() {});

    each("read 50 lines in the middle (a repaint)", &mut buffer, |buffer| {
        for line in middle.line..(middle.line + 50).min(buffer.line_count()) {
            black_box(buffer.line(line).to_string());
        }
    });
    let name = Query { text: "value_0000999 ".into(), exact_case: true, whole_word: false };
    once("find a word that is there once", || find_all(&buffer, &name));
    once("glue the whole text", || buffer.text());
}
