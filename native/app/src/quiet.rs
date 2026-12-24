//! Commands that run on their own when something happens, such as "format" after every save.
//!
//! They run out of sight, one after the other. Nothing is shown when they go well; when one
//! fails, the rest for that file is dropped and the failure is reported. A program that is
//! running is allowed to finish: stopping a formatter half way could leave a file half written.
//! One that does not finish in time is stopped, so that it cannot hold up everything after it.
//!
//! While commands for a file are running or waiting, that file is "busy". Whoever saves files
//! looks at that: a file saved in the middle would be overwritten with the result of commands
//! that read its older text.

use crate::hub::{self, Note, RunRequest};
use commands::{Event, Log, Running};
use gpui::{App, Context, EventEmitter, Global};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// How often a running program is looked at.
const POLL: Duration = Duration::from_millis(40);
/// How much of a program's output is kept, for the report when it fails.
const KEEP: usize = 200;
/// How long a quiet command may take. They are meant to be short (a formatter, a check); one
/// that hangs, or one that was never going to end, must not block every later one for good.
const TIME_LIMIT: Duration = Duration::from_secs(30);

/// The files that quiet commands are running or waiting for, where every block can see them.
#[derive(Default)]
pub struct Busy(HashSet<PathBuf>);

impl Global for Busy {}

/// Whether quiet commands for this file are running or waiting.
pub fn is_busy(path: &Path, cx: &App) -> bool {
    cx.try_global::<Busy>().is_some_and(|busy| busy.0.contains(path))
}

/// A quiet command failed: which one, and the line that most likely says why.
pub struct QuietFailure {
    pub title: String,
    pub why: String,
}

/// A program that is running out of sight.
struct Job {
    running: Running,
    title: String,
    file: Option<PathBuf>,
    /// What it printed so far.
    log: Log,
    started: Instant,
    /// It took too long and was asked to stop.
    out_of_time: bool,
}

pub struct Quiet {
    /// What is still to run, in order.
    waiting: VecDeque<RunRequest>,
    job: Option<Job>,
    /// Counts the programs started, so a late report is not taken for the current one.
    run: usize,
}

impl EventEmitter<QuietFailure> for Quiet {}

impl Quiet {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // Quitting must not leave a program behind.
        cx.on_app_quit(|quiet, _| {
            quiet.waiting.clear();
            quiet.job = None;
            async {}
        })
        .detach();
        // A window that was just built has nothing running: whatever an earlier window noted
        // as busy (it may have been replaced in the middle of a command) no longer is.
        cx.set_global(Busy::default());
        Self { waiting: VecDeque::new(), job: None, run: 0 }
    }

    /// The command that is running now, as people should see it; None when none is.
    pub fn title(&self) -> Option<&str> {
        self.job.as_ref().map(|job| job.title.as_str())
    }

    /// Runs these commands one after the other, after those already waiting. Commands still
    /// waiting for the same files are dropped in their favour: they are about an older state
    /// of those files. Commands for other files keep their place.
    pub fn run(&mut self, requests: Vec<RunRequest>, cx: &mut Context<Self>) {
        let files: HashSet<&PathBuf> = requests.iter().filter_map(|request| request.file.as_ref()).collect();
        self.waiting.retain(|waiting| !waiting.file.as_ref().is_some_and(|file| files.contains(file)));
        self.waiting.extend(requests);
        if self.job.is_none() {
            self.next(cx);
        }
        self.publish(cx);
    }

    /// Stops what is running and drops what is waiting. Returns false when there was nothing.
    pub fn stop(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(job) = &self.job else { return false };
        job.running.stop();
        self.waiting.clear();
        self.publish(cx);
        true
    }

    /// Starts the next waiting command, if there is one.
    fn next(&mut self, cx: &mut Context<Self>) {
        while let Some(request) = self.waiting.pop_front() {
            match Running::start(&request.words, &request.dir, request.project.as_deref()) {
                Err(why) => self.failed(request.title, request.file, why, cx),
                Ok((running, events)) => {
                    self.run += 1;
                    let run = self.run;
                    self.job = Some(Job { running, title: request.title, file: request.file, log: Log::new(KEEP), started: Instant::now(), out_of_time: false });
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

    /// A command failed: say so, and drop what was to follow for the same file (a check after
    /// a formatter that failed would only add noise). Commands for other files go on.
    fn failed(&mut self, title: String, file: Option<PathBuf>, why: String, cx: &mut Context<Self>) {
        self.waiting.retain(|waiting| waiting.file != file);
        cx.emit(QuietFailure { title, why });
    }

    /// Takes what the running program reported since the last look. Returns false when there
    /// is nothing more to wait for from it.
    fn take_reports(&mut self, run: usize, events: &Receiver<Event>, cx: &mut Context<Self>) -> bool {
        if run != self.run {
            return false;
        }
        if let Some(job) = &mut self.job
            && !job.out_of_time
            && job.started.elapsed() > TIME_LIMIT
        {
            job.out_of_time = true;
            job.running.stop();
        }
        loop {
            match events.try_recv() {
                Ok(Event::Output { text, is_error }) => {
                    if let Some(job) = &mut self.job {
                        job.log.push(&text, is_error);
                    }
                }
                Ok(Event::Done { code, stopped }) => {
                    if let Some(job) = self.job.take() {
                        if job.out_of_time {
                            self.failed(job.title, job.file, format!("it took longer than {} seconds and was stopped", TIME_LIMIT.as_secs()), cx);
                        } else if code != Some(0) && !stopped {
                            let why = reason(&job.log, code);
                            self.failed(job.title, job.file, why, cx);
                        }
                    }
                    self.next(cx);
                    // First who is busy, then the news: whoever hears that a command has ended
                    // looks at who is still busy.
                    self.publish(cx);
                    hub::post(Note::CommandDone, cx);
                    return false;
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => {
                    self.job = None;
                    self.next(cx);
                    self.publish(cx);
                    hub::post(Note::CommandDone, cx);
                    return false;
                }
            }
        }
    }

    /// Makes known which files are busy now, and has the status bar drawn again.
    fn publish(&mut self, cx: &mut Context<Self>) {
        let files = self.job.iter().filter_map(|job| job.file.clone()).chain(self.waiting.iter().filter_map(|waiting| waiting.file.clone())).collect();
        cx.set_global(Busy(files));
        cx.notify();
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
