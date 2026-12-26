//! The output block: what the last command printed.
//!
//! It listens for `Note::RunCommand`, starts the program, and shows what it prints while it
//! runs. It knows nothing about languages or files: it is handed a program and its arguments.

use crate::blocks::OUTPUT;
use crate::hub::{self, Note, RunRequest};
use crate::theme::Theme;
use commands::{Event, Log, Running};
use gpui::{Context, FocusHandle, Subscription, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list};
use std::ops::Range;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// How often what a running program printed is picked up.
const POLL: Duration = Duration::from_millis(40);
/// How many lines are kept; older ones are dropped.
const KEEP: usize = 20_000;
/// How long one look at the reports may take; the rest waits for the next look. So a program
/// that prints without end cannot freeze the window: it is held back instead, as in a terminal.
const LOOK_TIME: Duration = Duration::from_millis(6);

/// Where the last command stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Nothing was run yet.
    Idle,
    Running,
    /// The program ended, with this exit code; `stopped` when it was stopped from here.
    Done { code: Option<i32>, stopped: bool },
    /// The program could not be started at all.
    Failed,
}

pub struct OutputArea {
    log: Log,
    /// The program that is running now, if one is. Dropping it stops the program.
    running: Option<Running>,
    /// The last command as shown above its output: "python3 shapes.py".
    title: String,
    state: State,
    /// Counts the runs, so that a late report of an earlier run is not taken for this one.
    run: usize,
    /// Stop was asked for. Until the program is gone, what it still prints is thrown away, so
    /// that the end is not kept waiting behind a pile of output.
    stopping: bool,
    scroll: UniformListScrollHandle,
    pub focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl OutputArea {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![
            // Someone asks for a program to be run.
            cx.subscribe(&hub::hub(cx), |area, _, note: &Note, cx| {
                if let Note::RunCommand(request) = note {
                    area.start(request, cx);
                }
            }),
            // Quitting must not leave the program running.
            cx.on_app_quit(|area, _| {
                area.running = None;
                async {}
            }),
        ];
        Self { log: Log::new(KEEP), running: None, title: String::new(), state: State::Idle, run: 0, stopping: false, scroll: UniformListScrollHandle::new(), focus: cx.focus_handle(), _subscriptions: subscriptions }
    }

    pub fn is_running(&self) -> bool {
        self.state == State::Running
    }

    /// The last command, for the status bar while it runs.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Starts a program in place of whatever ran before.
    fn start(&mut self, request: &RunRequest, cx: &mut Context<Self>) {
        // One program at a time: the one before is stopped.
        self.running = None;
        self.log.clear();
        self.run += 1;
        self.stopping = false;
        self.title = request.title.clone();
        match Running::start(&request.words, &request.dir, request.project.as_deref()) {
            Err(why) => {
                self.log.push(&why, true);
                self.state = State::Failed;
            }
            Ok((running, events)) => {
                self.running = Some(running);
                self.state = State::Running;
                let run = self.run;
                cx.spawn(async move |area, cx| {
                    loop {
                        cx.background_executor().timer(POLL).await;
                        // Ends with the program, with a newer run, or with the block itself.
                        if !matches!(area.update(cx, |area, cx| area.take_reports(run, &events, cx)), Ok(true)) {
                            break;
                        }
                    }
                })
                .detach();
            }
        }
        // In case this block sits behind another one as a tab.
        hub::post(Note::ShowBlock(OUTPUT), cx);
        cx.notify();
    }

    /// Takes what the program reported since the last look. Returns false when there is
    /// nothing more to wait for.
    fn take_reports(&mut self, run: usize, events: &Receiver<Event>, cx: &mut Context<Self>) -> bool {
        if run != self.run {
            return false;
        }
        // New lines pull the view along only while it shows the end already: someone who
        // scrolled up to read is left in peace.
        let at_end = self.scroll.is_scrolled_to_end().unwrap_or(true);
        let (mut changed, mut go_on) = (false, true);
        let began = Instant::now();
        while began.elapsed() < LOOK_TIME {
            match events.try_recv() {
                Ok(Event::Output { .. }) if self.stopping => {}
                Ok(Event::Output { text, is_error }) => {
                    self.log.push(&text, is_error);
                    changed = true;
                }
                Ok(Event::Done { code, stopped }) => {
                    self.state = State::Done { code, stopped };
                    self.running = None;
                    hub::post(Note::CommandDone, cx);
                    (changed, go_on) = (true, false);
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    go_on = false;
                    break;
                }
            }
        }
        if changed {
            if at_end {
                self.scroll.scroll_to_bottom();
            }
            cx.notify();
        }
        go_on
    }

    /// Stops the running program. Returns false when none is running.
    pub fn stop(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(running) = &self.running else { return false };
        running.stop();
        self.stopping = true;
        cx.notify();
        true
    }

    /// What to say about the last command, and whether it is bad news.
    fn verdict(&self) -> (String, bool) {
        let (mut text, bad) = match self.state {
            State::Idle => (String::new(), false),
            State::Running if self.stopping => ("stopping…".to_string(), false),
            State::Running => ("running…".to_string(), false),
            State::Failed => ("could not start".to_string(), true),
            State::Done { stopped: true, .. } => ("stopped".to_string(), false),
            State::Done { code: Some(0), .. } => ("finished".to_string(), false),
            State::Done { code: Some(code), .. } => (format!("ended with code {code}"), true),
            State::Done { code: None, .. } => ("ended abnormally".to_string(), true),
        };
        if self.log.dropped() > 0 {
            text.push_str(&format!(" · first {} lines not kept", self.log.dropped()));
        }
        (text, bad)
    }
}

impl Render for OutputArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let (verdict, bad) = self.verdict();

        // One line above the output: the command, how it went, and Stop while it runs.
        let stop = div()
            .id("output-stop")
            .flex_none()
            .px(px(theme.space(2.)))
            .rounded(px(theme.control_radius))
            .text_color(theme.ink_2)
            .hover(|s| s.bg(theme.hover).text_color(theme.ink))
            .on_click(cx.listener(|area, _, _, cx| {
                area.stop(cx);
            }))
            .child("Stop");
        let header = div()
            .h(px(theme.tab_height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(theme.space(3.)))
            .px(px(theme.space(3.)))
            .bg(theme.panel)
            .border_b_1()
            .border_color(theme.line)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_2).child(self.title.clone()))
            .child(div().flex_none().text_color(if bad { theme.err } else { theme.ink_3 }).child(verdict))
            .when(self.is_running(), |row| row.child(stop));

        let hint = |text: &'static str| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .font_family(theme.ui_font.clone())
                .text_size(px(theme.ui_size))
                .text_color(theme.ink_3)
                .child(text)
                .into_any_element()
        };
        let body = match self.state {
            State::Idle => hint("Nothing has run yet. Cmd+R runs the file in front."),
            State::Done { .. } if self.log.is_empty() => hint("The program printed nothing."),
            _ => {
                // Only the lines in view are built, so twenty thousand lines cost no more than twenty.
                let lines = cx.processor(|area: &mut Self, range: Range<usize>, _window, cx| {
                    let theme = cx.global::<Theme>();
                    range
                        .filter_map(|index| area.log.line(index))
                        .map(|line| {
                            div()
                                .h(px(theme.line_height))
                                .px(px(theme.space(3.)))
                                .flex()
                                .items_center()
                                .whitespace_nowrap()
                                .font_family(theme.mono_font.clone())
                                .text_size(px(theme.font_size))
                                .text_color(if line.is_error { theme.err } else { theme.ink })
                                .child(line.text.clone())
                        })
                        .collect::<Vec<_>>()
                });
                uniform_list("output-lines", self.log.len(), lines).track_scroll(&self.scroll).flex_1().min_h_0().py(px(theme.space(1.))).into_any_element()
            }
        };

        div().size_full().flex().flex_col().bg(theme.bg).track_focus(&self.focus).child(header).child(body)
    }
}
