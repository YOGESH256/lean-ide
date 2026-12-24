//! Commands that run on their own when something happens, such as "format" after every save.
//!
//! They run out of sight, one after the other. Nothing is shown when they go well; when one
//! fails, the rest is dropped and the failure is reported. A program that is running is always
//! allowed to finish: stopping a formatter half way could leave a file half written.

use crate::hub::{self, Note, RunRequest};
use commands::{Event, Log, Running};
use gpui::{Context, EventEmitter};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

/// How often a running program is looked at.
const POLL: Duration = Duration::from_millis(40);
/// How much of a program's output is kept, for the report when it fails.
const KEEP: usize = 200;

/// A quiet command failed: which one, and the line that most likely says why.
pub struct QuietFailure {
    pub title: String,
    pub why: String,
}

pub struct Quiet {
    /// What is still to run, in order.
    waiting: VecDeque<RunRequest>,
    /// The program that is running now, with what it printed so far.
    running: Option<(Running, String, Log)>,
    /// Counts the programs started, so a late report is not taken for the current one.
    run: usize,
}

impl EventEmitter<QuietFailure> for Quiet {}

impl Quiet {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // Quitting must not leave a program behind.
        cx.on_app_quit(|quiet, _| {
            quiet.waiting.clear();
            quiet.running = None;
            async {}
        })
        .detach();
        Self { waiting: VecDeque::new(), running: None, run: 0 }
    }

    /// Runs these commands one after the other. Commands still waiting from before are dropped
    /// in their favour (they are about an older state of the file); one that is running
    /// finishes first.
    pub fn run(&mut self, requests: Vec<RunRequest>, cx: &mut Context<Self>) {
        self.waiting = requests.into();
        if self.running.is_none() {
            self.next(cx);
        }
    }

    /// Starts the next waiting command, if there is one.
    fn next(&mut self, cx: &mut Context<Self>) {
        while let Some(request) = self.waiting.pop_front() {
            match Running::start(&request.words, &request.dir, request.project.as_deref()) {
                Err(why) => {
                    self.waiting.clear();
                    cx.emit(QuietFailure { title: request.title, why });
                    return;
                }
                Ok((running, events)) => {
                    self.run += 1;
                    let run = self.run;
                    self.running = Some((running, request.title, Log::new(KEEP)));
                    cx.spawn(async move |quiet, cx| {
                        loop {
                            cx.background_executor().timer(POLL).await;
                            if !matches!(quiet.update(cx, |quiet, cx| quiet.take_reports(run, &events, cx)), Ok(true)) {
                                break;
                            }
                        }
                    })
                    .detach();
                    return;
                }
            }
        }
    }

    /// Takes what the running program reported since the last look. Returns false when there
    /// is nothing more to wait for from it.
    fn take_reports(&mut self, run: usize, events: &Receiver<Event>, cx: &mut Context<Self>) -> bool {
        if run != self.run {
            return false;
        }
        loop {
            match events.try_recv() {
                Ok(Event::Output { text, is_error }) => {
                    if let Some((_, _, log)) = &mut self.running {
                        log.push(&text, is_error);
                    }
                }
                Ok(Event::Done { code, .. }) => {
                    let finished = self.running.take();
                    // Whatever it did to files on disk, the blocks that show files should look.
                    hub::post(Note::CommandDone, cx);
                    if code == Some(0) {
                        self.next(cx);
                    } else if let Some((_, title, log)) = finished {
                        self.waiting.clear();
                        cx.emit(QuietFailure { title, why: reason(&log, code) });
                    }
                    return false;
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => {
                    self.running = None;
                    self.next(cx);
                    return false;
                }
            }
        }
    }
}

/// The line of a failed program's output that most likely says why: the last line it wrote to
/// the error stream, else its last line at all, else its exit code.
fn reason(log: &Log, code: Option<i32>) -> String {
    let lines = || (0..log.len()).rev().filter_map(|index| log.line(index)).filter(|line| !line.text.trim().is_empty());
    let line = lines().find(|line| line.is_error).or_else(|| lines().next());
    match (line, code) {
        (Some(line), _) => line.text.trim().to_string(),
        (None, Some(code)) => format!("it ended with code {code} and printed nothing"),
        (None, None) => "it ended abnormally and printed nothing".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_is_the_last_error_line_else_the_last_line() {
        let mut log = Log::new(KEEP);
        log.push("checking 3 files\n", false);
        log.push("error: bad syntax at line 4\n\n", true);
        log.push("1 file failed\n", false);
        assert_eq!(reason(&log, Some(1)), "error: bad syntax at line 4");
        let mut log = Log::new(KEEP);
        log.push("would reformat a.py\n  \n", false);
        assert_eq!(reason(&log, Some(1)), "would reformat a.py");
        assert_eq!(reason(&Log::new(KEEP), Some(2)), "it ended with code 2 and printed nothing");
        assert_eq!(reason(&Log::new(KEEP), None), "it ended abnormally and printed nothing");
    }
}
