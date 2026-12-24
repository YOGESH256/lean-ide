//! Running a plugin's program and talking to it.
//!
//! One `PluginHost` per plugin. It starts the program in the plugin's own folder, writes the
//! shell's messages to it (one JSON line each), and reads its messages. What the plugin says
//! is passed on to the plugin's blocks, which draw it. A plugin that writes nonsense, hangs or
//! crashes costs nothing but its own blocks: it is a separate program.

use crate::hub::{self, Note};
use commands::{Event, Input, Log, Running};
use gpui::{Context, EventEmitter};
use plugin::{Found, FromPlugin, Lines, ToPlugin};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// How often a plugin's messages are picked up, and for how long at most in one go.
const POLL: Duration = Duration::from_millis(40);
const LOOK_TIME: Duration = Duration::from_millis(6);
/// How much of what a plugin writes to its error stream is kept, to say why it stopped.
const KEEP: usize = 200;

/// What a host tells the blocks of its plugin.
pub enum HostEvent {
    /// The plugin said something.
    Said(FromPlugin),
    /// The plugin's program was started or has stopped. What it showed before is not true any
    /// more: nothing is behind those buttons now.
    Restarted,
    /// Something about the plugin is to be said in its block (it wrote a line that was no
    /// message, or it stopped listening): draw again.
    Changed,
}

pub struct PluginHost {
    name: String,
    folder: PathBuf,
    start: Vec<String>,
    /// The ids of the plugin's blocks; the first is the one a message means when it names none.
    blocks: Vec<String>,
    project: Option<PathBuf>,
    /// A folder of the plugin's own, for what it wants to keep.
    data: Option<PathBuf>,
    /// The program while it runs, and the way to write to it.
    running: Option<(Running, Input)>,
    lines: Lines,
    /// What it wrote to its error stream.
    errors: Log,
    /// Why the plugin is not running, in words for its block; None while it runs.
    problem: Option<String>,
    /// The last thing it wrote that was no message, for its author.
    nonsense: Option<String>,
    /// The plugin runs, but has not read its input for so long that messages are no longer
    /// kept for it.
    not_listening: std::cell::Cell<bool>,
    /// Counts the starts, so a late report of an earlier run is not taken for this one.
    run: usize,
}

impl EventEmitter<HostEvent> for PluginHost {}

impl PluginHost {
    pub fn new(found: Found, project: Option<PathBuf>, data: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        // A plugin hears about saved files, whoever saved them.
        cx.subscribe(&hub::hub(cx), |host, _, note: &Note, _| {
            if let Note::FileSaved(path) = note {
                host.say(&ToPlugin::Save { file: path.to_string_lossy().into_owned() });
            }
        })
        .detach();
        // Quitting must not leave the program running.
        cx.on_app_quit(|host, _| {
            host.running = None;
            async {}
        })
        .detach();
        let blocks = found.manifest.blocks.iter().map(|block| block.id.clone()).collect();
        Self { name: found.manifest.name, folder: found.folder, start: found.manifest.start, blocks, project, data, running: None, lines: Lines::default(), errors: Log::new(KEEP), problem: None, nonsense: None, not_listening: std::cell::Cell::new(false), run: 0 }
    }

    /// Starts the program if it was never started. A plugin's program runs only once one of
    /// its blocks is on screen: what is installed but not shown starts nothing.
    pub fn wake(&mut self, cx: &mut Context<Self>) {
        if self.run == 0 {
            self.start(cx);
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Why the plugin is not running; None while it runs.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// The last thing the plugin wrote that was no message.
    pub fn nonsense(&self) -> Option<&str> {
        self.nonsense.as_deref()
    }

    /// Whether the plugin has stopped reading what the shell tells it.
    pub fn not_listening(&self) -> bool {
        self.not_listening.get()
    }

    /// Whether `block`, as a message names it, is the block with this id. A message that names
    /// none means the plugin's first block.
    pub fn means(&self, named: Option<&str>, id: &str) -> bool {
        match named {
            Some(named) => named == id,
            None => self.blocks.first().is_some_and(|first| first == id),
        }
    }

    /// Starts the program (again), and tells it which blocks to fill.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.running = None;
        self.lines = Lines::default();
        self.errors.clear();
        self.problem = None;
        self.nonsense = None;
        self.not_listening.set(false);
        self.run += 1;
        // The program runs in the plugin's own folder, where its files are, and tools of its
        // own (a .venv, node_modules) are found there first.
        match Running::start_talking(&self.start, &self.folder, None) {
            Err(why) => self.problem = Some(why),
            Ok((running, events, input)) => {
                self.running = Some((running, input));
                let project = self.project.as_ref().map(|project| project.to_string_lossy().into_owned());
                // The plugin's own folder is made before it is named. If that fails, the plugin
                // is told of none, and decides for itself what to do without one.
                let data = self.data.as_ref().filter(|data| std::fs::create_dir_all(data).is_ok()).map(|data| data.to_string_lossy().into_owned());
                for block in self.blocks.clone() {
                    self.say(&ToPlugin::Start { block, project: project.clone(), data: data.clone() });
                }
                let run = self.run;
                cx.spawn(async move |host, cx| {
                    loop {
                        cx.background_executor().timer(POLL).await;
                        if !matches!(host.update(cx, |host, cx| host.take_reports(run, &events, cx)), Ok(true)) {
                            break;
                        }
                    }
                })
                .detach();
            }
        }
        cx.emit(HostEvent::Restarted);
    }

    /// Writes one message to the plugin. Nothing happens when it is not running. A plugin
    /// that does not take the message has stopped listening; its block says so.
    pub fn say(&self, message: &ToPlugin) {
        if let Some((_, input)) = &self.running
            && !input.say(&message.to_line())
        {
            self.not_listening.set(true);
        }
    }

    /// Takes what the program wrote since the last look. Returns false when it has ended.
    fn take_reports(&mut self, run: usize, events: &Receiver<Event>, cx: &mut Context<Self>) -> bool {
        if run != self.run {
            return false;
        }
        let began = Instant::now();
        while began.elapsed() < LOOK_TIME {
            match events.try_recv() {
                // Its output is the conversation: one message per line.
                Ok(Event::Output { text, is_error: false }) => {
                    for line in self.lines.push(&text) {
                        if line.trim().is_empty() {
                            continue;
                        }
                        match FromPlugin::parse(&line) {
                            Ok(FromPlugin::Open { file, line }) => {
                                // A name that is not a whole path is a file of the project.
                                let path = PathBuf::from(&file);
                                let path = if path.is_absolute() { Some(path) } else { self.project.as_ref().map(|project| project.join(path)) };
                                if let Some(path) = path {
                                    hub::post(Note::OpenFile(path, line), cx);
                                }
                            }
                            Ok(message) => cx.emit(HostEvent::Said(message)),
                            Err(why) => {
                                let shown: String = line.chars().take(80).collect();
                                self.nonsense = Some(format!("{why} (it wrote: {shown})"));
                                cx.emit(HostEvent::Changed);
                            }
                        }
                    }
                }
                // Its error stream is for its author: kept, to say why it stopped.
                Ok(Event::Output { text, is_error: true }) => self.errors.push(&text, true),
                Ok(Event::Done { code, .. }) => {
                    self.running = None;
                    let last = (0..self.errors.len()).rev().filter_map(|index| self.errors.line(index)).find(|line| !line.text.trim().is_empty());
                    self.problem = Some(match (last, code) {
                        (Some(line), _) => format!("The plugin stopped: {}", line.text.trim()),
                        (None, Some(0)) => "The plugin ended".to_string(),
                        (None, Some(code)) => format!("The plugin stopped with code {code}"),
                        (None, None) => "The plugin stopped".to_string(),
                    });
                    cx.emit(HostEvent::Restarted);
                    return false;
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => {
                    self.running = None;
                    self.problem = Some("The plugin stopped".to_string());
                    cx.emit(HostEvent::Restarted);
                    return false;
                }
            }
        }
        true
    }
}
