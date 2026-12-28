//! Demo mode: the app plays a script by itself.
//!
//! Started with `LEAN_DEMO=<file>` in its environment, the window reads a list of steps from
//! that file and carries them out with the timing the file gives: it types, presses keys,
//! moves a drawn pointer, clicks, drags, turns the wheel, chooses templates, opens files and
//! shows captions. It is for showing the app (a film of it can be made again whenever
//! something was added) and for trying by machine what otherwise only a hand can try.
//!
//! Every step goes the way a person's input goes: the window is handed a key or a mouse
//! event and does with it what it always does. Nothing is faked on screen except the pointer,
//! which is drawn, because the real one stays where the person left it.
//!
//! The file is a JSON list. Each step is an object with one thing to do:
//!
//! ```json
//! [
//!   { "title": "Lean", "sub": "Your editor is one file." },
//!   { "wait": 2 },
//!   { "title": "" },
//!   { "template": "matrix.json" },
//!   { "folder": "/Users/meera/other-project" },
//!   { "menu": "new_language" },
//!   { "open": "src/orders.py", "line": 12 },
//!   { "say": "Typing throws sparks" },
//!   { "type": "print(order)\n", "every": 0.05 },
//!   { "key": "cmd-f" },
//!   { "click": [120, 48] },
//!   { "click": [410, 220], "hold": "cmd" },
//!   { "drag": [240, 300, 340, 300], "in": 0.8 },
//!   { "scroll": [600, 300], "by": [0, -400], "in": 0.6 },
//!   { "move": [600, 300], "in": 0.5 },
//!   { "mark": "end of part one" },
//!   { "quit": true }
//! ]
//! ```
//!
//! A click or a move can have keys held down with it: `"hold": "cmd"`, or `"cmd-shift"`.
//!
//! Places are in pixels from the window's top left corner. Times are in seconds.

use crate::hub::{self, Note};
use crate::shell::Shell;
use crate::theme::Theme;
use gpui::{
    AnyElement, App, AsyncWindowContext, FillOptions, FillRule, FontWeight, Global, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, PathStyle,
    PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, Window, canvas, div, fill, point, prelude::*, px, size,
};
use serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// One thing a script can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Do nothing for so many seconds.
    Wait(f32),
    /// A line of words at the bottom of the window; an empty text takes it away.
    Say(String),
    /// Large words over the whole window, with smaller ones under them; an empty title takes
    /// them away.
    Title { title: String, sub: String },
    /// Choose a template, by its file name ("matrix.json") or a kit ("kits/todo").
    Template(String),
    /// Make another folder the project of the window (File, Open Folder… without the panel).
    Folder(String),
    /// Choose a line of the Template or the Language menu, by a short name: "edit_template",
    /// "new_template", "edit_language", "new_language", "get_helper", "new_window",
    /// "language:Python", or "add_kit:todo" (an "Add" line of the Kit menu).
    Menu(String),
    /// Open a file of the project, maybe at a line (counted from 1).
    Open { file: String, line: Option<usize> },
    /// Type a text, one letter every so many seconds. A line end is the Enter key, a tab the
    /// Tab key.
    Type { text: String, every: f32 },
    /// Press keys, one after the other: "cmd-f", "escape", "down".
    Keys { keys: Vec<String>, every: f32 },
    /// Glide the pointer to a place, taking so many seconds, with these keys held down.
    Move { to: (f32, f32), within: f32, held: Modifiers },
    /// Glide to a place and click there (twice, for `count` 2), with these keys held down.
    Click { at: (f32, f32), within: f32, count: usize, held: Modifiers },
    /// Glide to a place, press, glide to another with the button held, let go.
    Drag { from: (f32, f32), to: (f32, f32), within: f32 },
    /// Turn the wheel at a place by so many pixels, spread over so many seconds.
    Scroll { at: (f32, f32), by: (f32, f32), within: f32 },
    /// Show or hide the drawn pointer.
    Pointer(bool),
    /// Write the time and these words to the error stream: a place to find again in a film.
    Mark(String),
    /// Close the app.
    Quit,
}

/// Reads a script. A step that cannot be read is an error that says which one and why: a film
/// with a step silently left out would be a puzzle.
pub fn read(json: &str) -> Result<Vec<Step>, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| format!("the script is not valid JSON: {e}"))?;
    let Some(steps) = value.as_array() else { return Err("the script must be a list of steps: [ { \"wait\": 1 } ]".into()) };
    steps.iter().enumerate().map(|(index, step)| step_from(step).map_err(|why| format!("step {}: {why}", index + 1))).collect()
}

fn step_from(step: &Value) -> Result<Step, String> {
    let Some(fields) = step.as_object() else { return Err("a step must be an object: { \"wait\": 1 }".into()) };
    let number = |name: &str| fields.get(name).and_then(Value::as_f64).map(|n| n as f32);
    let text = |name: &str| fields.get(name).and_then(Value::as_str).map(str::to_string);
    // Two numbers, or four: a place, or two places.
    let numbers = |name: &str, count: usize| -> Option<Vec<f32>> {
        let list = fields.get(name)?.as_array()?;
        let list: Option<Vec<f32>> = list.iter().map(|n| n.as_f64().map(|n| n as f32)).collect();
        list.filter(|list| list.len() == count)
    };
    let seconds = |name: &str, usual: f32| match fields.get(name) {
        None => Ok(usual),
        Some(_) => number(name).filter(|n| (0.0..=600.0).contains(n)).ok_or(format!("\"{name}\" must be a number of seconds from 0 to 600")),
    };
    let place = |name: &str| numbers(name, 2).map(|at| (at[0], at[1])).ok_or(format!("\"{name}\" must be a place: [x, y]"));

    // The keys held down with a click or a move: none unless the step says so.
    let hold = || match fields.get("hold") {
        None => Ok(Modifiers::default()),
        Some(_) => text("hold").as_deref().and_then(held_keys).ok_or("\"hold\" must be keys that are held down, like \"cmd\" or \"cmd-shift\""),
    };

    if fields.contains_key("wait") {
        return Ok(Step::Wait(seconds("wait", 0.0)?));
    }
    if fields.contains_key("say") {
        return Ok(Step::Say(text("say").unwrap_or_default()));
    }
    if fields.contains_key("title") {
        return Ok(Step::Title { title: text("title").unwrap_or_default(), sub: text("sub").unwrap_or_default() });
    }
    if fields.contains_key("template") {
        return text("template").filter(|name| config::is_choice(name)).map(Step::Template).ok_or("\"template\" must name a template file (\"matrix.json\") or a kit (\"kits/todo\")".into());
    }
    if fields.contains_key("menu") {
        let named = |line: &String, kind: &str| line.strip_prefix(kind).is_some_and(|name| !name.is_empty());
        let known = |line: &String| MENU_LINES.contains(&line.as_str()) || named(line, "language:") || named(line, "add_kit:");
        return text("menu").filter(known).map(Step::Menu).ok_or(format!("\"menu\" must be one of {}, \"language:<name>\" or \"add_kit:<folder>\"", MENU_LINES.join(", ")));
    }
    if fields.contains_key("folder") {
        return text("folder").filter(|folder| !folder.is_empty()).map(Step::Folder).ok_or("\"folder\" must be a folder's path".into());
    }
    if fields.contains_key("open") {
        let file = text("open").filter(|file| !file.is_empty()).ok_or("\"open\" must be a file's name")?;
        let line = match fields.get("line") {
            None => None,
            Some(line) => Some(line.as_u64().filter(|line| *line >= 1).ok_or("\"line\" must be a whole number from 1")? as usize),
        };
        return Ok(Step::Open { file, line });
    }
    if fields.contains_key("type") {
        return Ok(Step::Type { text: text("type").ok_or("\"type\" must be text in quotes")?, every: seconds("every", 0.045)? });
    }
    if fields.contains_key("key") {
        let key = text("key").filter(|key| keystroke(key).is_some()).ok_or("\"key\" must be a key like \"cmd-f\", \"escape\" or \"down\"")?;
        return Ok(Step::Keys { keys: vec![key], every: 0.0 });
    }
    if fields.contains_key("keys") {
        let keys: Option<Vec<String>> = fields.get("keys").and_then(Value::as_array).map(|keys| keys.iter().filter_map(|key| key.as_str().map(str::to_string)).collect());
        let keys = keys.filter(|keys| !keys.is_empty() && keys.iter().all(|key| keystroke(key).is_some())).ok_or("\"keys\" must be a list of keys like [\"down\", \"down\", \"enter\"]")?;
        return Ok(Step::Keys { keys, every: seconds("every", 0.12)? });
    }
    if fields.contains_key("move") {
        return Ok(Step::Move { to: place("move")?, within: seconds("in", 0.5)?, held: hold()? });
    }
    if fields.contains_key("click") {
        let count = match fields.get("count") {
            None => 1,
            Some(count) => count.as_u64().filter(|count| (1..=3).contains(count)).ok_or("\"count\" must be 1, 2 or 3")? as usize,
        };
        return Ok(Step::Click { at: place("click")?, within: seconds("in", 0.5)?, count, held: hold()? });
    }
    if fields.contains_key("drag") {
        let ends = numbers("drag", 4).ok_or("\"drag\" must be two places: [x1, y1, x2, y2]")?;
        return Ok(Step::Drag { from: (ends[0], ends[1]), to: (ends[2], ends[3]), within: seconds("in", 0.8)? });
    }
    if fields.contains_key("scroll") {
        let by = numbers("by", 2).map(|by| (by[0], by[1])).ok_or("a \"scroll\" step needs \"by\": [across, down] in pixels")?;
        return Ok(Step::Scroll { at: place("scroll")?, by, within: seconds("in", 0.5)? });
    }
    if fields.contains_key("pointer") {
        return fields.get("pointer").and_then(Value::as_bool).map(Step::Pointer).ok_or("\"pointer\" must be true or false".into());
    }
    if fields.contains_key("mark") {
        return Ok(Step::Mark(text("mark").unwrap_or_default()));
    }
    if fields.contains_key("quit") {
        return Ok(Step::Quit);
    }
    Err(format!("it does none of the things a step can do ({})", fields.keys().cloned().collect::<Vec<_>>().join(", ")))
}

/// A key as the toolkit wants it, from the way templates write keys: "cmd-shift-f", "escape".
/// None when it names no key.
pub fn keystroke(written: &str) -> Option<Keystroke> {
    // The minus sign joins the parts and is a key itself, written last: "ctrl--".
    let (held, key) = match written.strip_suffix("--") {
        Some(held) => (held, "-"),
        None => written.rsplit_once('-').unwrap_or(("", written)),
    };
    let is_held = ["cmd", "ctrl", "alt", "shift"].contains(&key);
    if key.is_empty() || is_held {
        return None;
    }
    let modifiers = if held.is_empty() { Modifiers::default() } else { held_keys(held)? };
    Some(Keystroke { modifiers, key: key.to_lowercase(), key_char: None })
}

/// Keys that are held down, joined by a minus sign: "cmd", "cmd-shift". None when one of them
/// is no such key.
fn held_keys(written: &str) -> Option<Modifiers> {
    let mut modifiers = Modifiers::default();
    for part in written.split('-') {
        match part {
            "cmd" => modifiers.platform = true,
            "ctrl" => modifiers.control = true,
            "alt" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            _ => return None,
        }
    }
    Some(modifiers)
}

/// The key that types one letter. A line end is Enter and a tab is Tab (keys, not letters),
/// so that they do what those keys do wherever the keyboard is.
pub fn letter(letter: char) -> Keystroke {
    let plain = |key: &str| Keystroke { modifiers: Modifiers::default(), key: key.to_string(), key_char: None };
    match letter {
        '\n' => plain("enter"),
        '\t' => plain("tab"),
        ' ' => Keystroke { key_char: Some(" ".to_string()), ..plain("space") },
        _ => Keystroke { modifiers: Modifiers { shift: letter.is_uppercase(), ..Modifiers::default() }, key: letter.to_lowercase().to_string(), key_char: Some(letter.to_string()) },
    }
}

/// How far along a glide is after a share of its time (both from 0 to 1): slowly away, quickly
/// across, slowly in, as a hand moves a pointer.
pub fn eased(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// What demo mode draws over the window: the pointer, a caption, a title.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    /// Where the drawn pointer is; None while it is hidden or has not been anywhere yet.
    pub pointer: Option<(f32, f32)>,
    pub pointer_shown: bool,
    /// The button is held down.
    pub pressed: bool,
    pub caption: String,
    pub title: String,
    pub sub: String,
}

impl Global for Stage {}

/// The lines of the Template and Language menus a script can choose.
const MENU_LINES: [&str; 6] = ["edit_template", "new_template", "edit_language", "new_language", "get_helper", "new_window"];

/// The script named in the environment, if there is one and it can be read. A script with a
/// mistake is said on the error stream and not played.
pub fn script_from_env() -> Option<Vec<Step>> {
    let file = PathBuf::from(std::env::var_os("LEAN_DEMO")?);
    let read = std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|json| read(&json));
    match read {
        Ok(steps) => Some(steps),
        Err(why) => {
            eprintln!("LEAN_DEMO {}: {why}", file.display());
            None
        }
    }
}

/// The size the window opens in, from `LEAN_WINDOW` ("1240x760"), when that is set and makes
/// sense. A film is cut to the window, so its maker chooses the window's size.
pub fn window_size_from_env() -> Option<(f32, f32)> {
    window_size(&std::env::var("LEAN_WINDOW").ok()?)
}

/// "1240x760" as a width and a height in points. None for anything written another way, and
/// for a window too small to use or larger than any screen.
pub fn window_size(written: &str) -> Option<(f32, f32)> {
    let (width, height) = written.trim().split_once('x')?;
    let (width, height) = (width.parse::<f32>().ok()?, height.parse::<f32>().ok()?);
    let fits = |length: f32| (400.0..=8000.0).contains(&length);
    (fits(width) && fits(height)).then_some((width, height))
}

/// How often the pointer is moved along while it glides: about sixty times a second.
const GLIDE_STEP: Duration = Duration::from_millis(16);

/// Starts the script named in the environment, once for the whole run of the app.
///
/// A shell calls this when it is made, and a window gets a new shell whenever a kit is chosen
/// (or a template with programs of its own). The script must not start again from the top
/// each time, with the first copy still typing: so the stage, which is put up when a script
/// starts, also says that one is playing already.
pub fn start_once(window: &mut Window, cx: &mut App) {
    if cx.has_global::<Stage>() {
        return;
    }
    let Some(steps) = script_from_env() else { return };
    cx.set_global(Stage { pointer_shown: true, ..Stage::default() });
    window.spawn(cx, async move |cx| play(steps, cx).await).detach();
}

/// Does something with the shell that is in the window right now. It is looked up every time:
/// choosing a kit swaps the window's shell for a new one, and the script goes on playing to
/// that one. Fails when the window is gone.
fn with_shell(cx: &mut AsyncWindowContext, act: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)) -> gpui::Result<()> {
    cx.update(|window, cx| {
        if let Some(shell) = window.root::<Shell>().flatten() {
            shell.update(cx, |shell, cx| act(shell, window, cx));
        }
    })
}

/// Plays a script in the window, step by step.
async fn play(steps: Vec<Step>, cx: &mut AsyncWindowContext) {
    let started = Instant::now();
    for step in steps {
        let alive = match step {
            Step::Wait(seconds) => {
                wait(seconds, cx).await;
                Ok(())
            }
            Step::Say(caption) => stage(cx, |stage| stage.caption = caption),
            Step::Title { title, sub } => stage(cx, |stage| (stage.title, stage.sub) = (title, sub)),
            Step::Pointer(shown) => stage(cx, |stage| stage.pointer_shown = shown),
            Step::Mark(words) => {
                eprintln!("DEMO {:.2} {words}", started.elapsed().as_secs_f32());
                Ok(())
            }
            Step::Template(choice) => with_shell(cx, |shell, window, cx| shell.use_template(&choice, window, cx)),
            Step::Menu(line) => with_shell(cx, |shell, window, cx| match line.as_str() {
                "edit_template" => shell.edit_template(cx),
                "new_template" => shell.new_template(window, cx),
                "edit_language" => shell.edit_language(cx),
                "new_language" => shell.new_language(cx),
                "get_helper" => shell.get_helper(cx),
                "new_window" => shell.new_window(cx),
                other => match other.strip_prefix("add_kit:") {
                    Some(folder) => shell.add_kit(folder, window, cx),
                    None => {
                        let name = other.strip_prefix("language:").unwrap_or(other).to_string();
                        shell.send(crate::blocks::Command::Language(name), window, cx);
                    }
                },
            }),
            Step::Folder(folder) => with_shell(cx, |shell, window, cx| {
                shell.open_folder(PathBuf::from(folder), window, cx);
            }),
            Step::Open { file, line } => with_shell(cx, |shell, _, cx| {
                let path = shell.project().map(|root| root.join(&file)).unwrap_or_else(|| PathBuf::from(&file));
                hub::post(Note::OpenFile(path, line), cx);
            }),
            Step::Type { text, every } => {
                let mut alive = Ok(());
                for letter_typed in text.chars() {
                    alive = cx.update(|window, cx| {
                        window.dispatch_keystroke(letter(letter_typed), cx);
                    });
                    if alive.is_err() {
                        break;
                    }
                    wait(every, cx).await;
                }
                alive
            }
            Step::Keys { keys, every } => {
                let mut alive = Ok(());
                for key in keys.iter().filter_map(|key| keystroke(key)) {
                    alive = cx.update(|window, cx| {
                        window.dispatch_keystroke(key, cx);
                    });
                    if alive.is_err() {
                        break;
                    }
                    wait(every, cx).await;
                }
                alive
            }
            Step::Move { to, within, held } => glide(to, within, false, held, cx).await,
            Step::Click { at, within, count, held } => {
                let mut alive = glide(at, within, false, held, cx).await;
                for click in 1..=count {
                    if alive.is_err() {
                        break;
                    }
                    alive = press(at, click, true, held, cx);
                    wait(0.07, cx).await;
                    alive = alive.and(press(at, click, false, held, cx));
                    wait(0.09, cx).await;
                }
                alive
            }
            Step::Drag { from, to, within } => {
                let mut alive = glide(from, 0.45, false, Modifiers::default(), cx).await;
                alive = alive.and(press(from, 1, true, Modifiers::default(), cx));
                wait(0.12, cx).await;
                alive = alive.and(glide(to, within, true, Modifiers::default(), cx).await);
                wait(0.12, cx).await;
                alive.and(press(to, 1, false, Modifiers::default(), cx))
            }
            Step::Scroll { at, by, within } => {
                let mut alive = glide(at, 0.4, false, Modifiers::default(), cx).await;
                let turns = ((within / GLIDE_STEP.as_secs_f32()).ceil() as usize).max(1);
                for _ in 0..turns {
                    if alive.is_err() {
                        break;
                    }
                    let part = point(px(by.0 / turns as f32), px(by.1 / turns as f32));
                    alive = cx.update(|window, cx| {
                        let event = ScrollEvent { position: point(px(at.0), px(at.1)), delta: ScrollDelta::Pixels(part), modifiers: Modifiers::default(), touch_phase: TouchPhase::Moved, source: ScrollSource::Pointer };
                        window.dispatch_event(PlatformInput::Scroll(event), cx);
                    });
                    cx.background_executor().timer(GLIDE_STEP).await;
                }
                alive
            }
            Step::Quit => {
                // What still waits to be written (sizes that were dragged a moment ago, where
                // the floating windows are) goes to disk first, as on Cmd+Q. Unsaved text is
                // not asked about: a script ends the app when it says so.
                let _ = with_shell(cx, |shell, _, cx| shell.save_before_leaving(cx));
                let _ = cx.update(|_, cx| cx.quit());
                return;
            }
        };
        // The window is gone: nothing left to play to.
        if alive.is_err() {
            return;
        }
        let _ = cx.update(|window, _| window.refresh());
    }
}

async fn wait(seconds: f32, cx: &mut AsyncWindowContext) {
    if seconds > 0.0 {
        cx.background_executor().timer(Duration::from_secs_f32(seconds)).await;
    }
}

/// Changes what is drawn over the window, and has it drawn.
fn stage(cx: &mut AsyncWindowContext, change: impl FnOnce(&mut Stage)) -> gpui::Result<()> {
    cx.update(|window, cx| {
        change(cx.global_mut::<Stage>());
        window.refresh();
    })
}

/// Moves the pointer to `to` in `within` seconds, telling the window of every place on the way
/// (with the button held, for a drag, or with keys held), so that what lies under it reacts as to a real pointer.
async fn glide(to: (f32, f32), within: f32, button_held: bool, modifiers: Modifiers, cx: &mut AsyncWindowContext) -> gpui::Result<()> {
    let from = cx.update(|_, cx| cx.global::<Stage>().pointer)?.unwrap_or(to);
    let moves = ((within / GLIDE_STEP.as_secs_f32()).ceil() as usize).max(1);
    for step in 1..=moves {
        let share = eased(step as f32 / moves as f32);
        let at = (from.0 + (to.0 - from.0) * share, from.1 + (to.1 - from.1) * share);
        cx.update(|window, cx| {
            cx.global_mut::<Stage>().pointer = Some(at);
            let event = MouseMoveEvent { position: point(px(at.0), px(at.1)), pressed_button: button_held.then_some(MouseButton::Left), modifiers };
            window.dispatch_event(PlatformInput::MouseMove(event), cx);
            window.refresh();
        })?;
        if step < moves {
            cx.background_executor().timer(GLIDE_STEP).await;
        }
    }
    Ok(())
}

/// Presses the button at a place, or lets it go, with these keys held down.
fn press(at: (f32, f32), click: usize, down: bool, modifiers: Modifiers, cx: &mut AsyncWindowContext) -> gpui::Result<()> {
    cx.update(|window, cx| {
        cx.global_mut::<Stage>().pressed = down;
        let position = point(px(at.0), px(at.1));
        let event = if down {
            PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, modifiers, click_count: click, first_mouse: false })
        } else {
            PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, modifiers, click_count: click })
        };
        window.dispatch_event(event, cx);
        window.refresh();
    })
}

/// The outline of an arrow pointer with its tip at (0, 0), in pixels.
const ARROW: [[f32; 2]; 7] = [[0.0, 0.0], [0.0, 17.0], [4.6, 13.2], [7.8, 20.4], [10.6, 19.2], [7.5, 12.2], [13.0, 12.2]];

/// What demo mode draws over the window, in front of everything; nothing outside demo mode.
pub fn overlay(cx: &App) -> Vec<AnyElement> {
    let Some(stage) = cx.try_global::<Stage>().cloned() else { return Vec::new() };
    let theme = cx.global::<Theme>();
    let mut layers = Vec::new();

    // Large words over the whole window, on a coat that quiets what is behind them.
    if !stage.title.is_empty() {
        let card = div()
            .absolute()
            .inset_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .bg(gpui::black().opacity(0.72))
            .font_family(theme.ui_font.clone())
            .child(div().text_size(px(54.)).font_weight(FontWeight::BOLD).text_color(gpui::white()).child(stage.title.clone()))
            .when(!stage.sub.is_empty(), |card| card.child(div().text_size(px(22.)).text_color(gpui::white().opacity(0.82)).child(stage.sub.clone())));
        layers.push(card.into_any_element());
    }

    // A line of words near the bottom, on a dark rounded patch so that it reads on any look.
    if !stage.caption.is_empty() {
        let caption = div().absolute().left_0().right_0().bottom(px(theme.status_height + 18.)).flex().justify_center().child(
            div()
                .px(px(18.))
                .py(px(9.))
                .rounded(px(10.))
                .bg(gpui::black().opacity(0.78))
                .font_family(theme.ui_font.clone())
                .text_size(px(17.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(gpui::white())
                .child(stage.caption.clone()),
        );
        layers.push(caption.into_any_element());
    }

    // The pointer: an arrow with a dark edge, and a ring around its tip while the button is
    // held.
    if let (true, Some((x, y))) = (stage.pointer_shown, stage.pointer) {
        let pressed = stage.pressed;
        let pointer = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let tip = bounds.origin + point(px(x), px(y));
                if pressed {
                    let ring = gpui::Bounds { origin: tip - point(px(13.), px(13.)), size: size(px(26.), px(26.)) };
                    window.paint_quad(fill(ring, gpui::white().opacity(0.35)).corner_radii(px(13.)));
                }
                let outline = |grow: f32| {
                    let mut path = PathBuilder::default().with_style(PathStyle::Fill(FillOptions { fill_rule: FillRule::NonZero }));
                    // Grown outwards from its middle, the same shape makes the dark edge.
                    let (middle_x, middle_y) = (5.5, 11.0);
                    let at = |[px_x, px_y]: [f32; 2]| tip + point(px(middle_x + (px_x - middle_x) * grow), px(middle_y + (px_y - middle_y) * grow));
                    path.move_to(at(ARROW[0]));
                    for corner in &ARROW[1..] {
                        path.line_to(at(*corner));
                    }
                    path.close();
                    path.build().ok()
                };
                if let Some(edge) = outline(1.22) {
                    window.paint_path(edge, gpui::black().opacity(0.85));
                }
                if let Some(arrow) = outline(1.0) {
                    window.paint_path(arrow, gpui::white());
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        layers.push(pointer.into_any_element());
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_is_a_list_of_steps_each_doing_one_thing() {
        let json = r#"[
            { "title": "Lean", "sub": "Your editor is one file." },
            { "wait": 2 },
            { "title": "" },
            { "template": "matrix.json" },
            { "open": "src/orders.py", "line": 12 },
            { "say": "Typing throws sparks" },
            { "type": "ab\n", "every": 0.05 },
            { "key": "cmd-f" },
            { "keys": ["down", "enter"] },
            { "click": [120, 48] },
            { "click": [120, 48], "count": 2, "in": 0.2 },
            { "drag": [240, 300, 340, 300], "in": 0.8 },
            { "scroll": [600, 300], "by": [0, -400] },
            { "move": [600, 300] },
            { "pointer": false },
            { "mark": "end" },
            { "quit": true }
        ]"#;
        let steps = read(json).unwrap();
        assert_eq!(steps.len(), 17);
        assert_eq!(steps[0], Step::Title { title: "Lean".into(), sub: "Your editor is one file.".into() });
        assert_eq!(steps[1], Step::Wait(2.0));
        assert_eq!(steps[3], Step::Template("matrix.json".into()));
        assert_eq!(steps[4], Step::Open { file: "src/orders.py".into(), line: Some(12) });
        assert_eq!(steps[6], Step::Type { text: "ab\n".into(), every: 0.05 });
        assert_eq!(steps[7], Step::Keys { keys: vec!["cmd-f".into()], every: 0.0 });
        assert_eq!(steps[10], Step::Click { at: (120.0, 48.0), within: 0.2, count: 2, held: Modifiers::default() });
        assert_eq!(steps[11], Step::Drag { from: (240.0, 300.0), to: (340.0, 300.0), within: 0.8 });
        assert_eq!(steps[12], Step::Scroll { at: (600.0, 300.0), by: (0.0, -400.0), within: 0.5 });
        assert_eq!(steps[14], Step::Pointer(false));
        assert_eq!(steps[16], Step::Quit);
    }

    #[test]
    fn a_step_that_cannot_be_read_stops_the_whole_script_and_says_which_one() {
        for (json, problem) in [
            ("{}", "the script must be a list of steps"),
            ("[ 3 ]", "step 1: a step must be an object"),
            (r#"[ { "wait": 1 }, { "dance": true } ]"#, "step 2: it does none of the things a step can do (dance)"),
            (r#"[ { "wait": "long" } ]"#, "step 1: \"wait\" must be a number of seconds"),
            (r#"[ { "click": [1] } ]"#, "step 1: \"click\" must be a place: [x, y]"),
            (r#"[ { "drag": [1, 2, 3] } ]"#, "step 1: \"drag\" must be two places"),
            (r#"[ { "key": "cmd-" } ]"#, "step 1: \"key\" must be a key"),
            (r#"[ { "template": "../x.json" } ]"#, "step 1: \"template\" must name a template file"),
            (r#"[ { "open": "a.py", "line": 0 } ]"#, "step 1: \"line\" must be a whole number from 1"),
            (r#"[ { "scroll": [1, 2] } ]"#, "step 1: a \"scroll\" step needs \"by\""),
            (r#"[ { "click": [1, 2], "hold": "a" } ]"#, "step 1: \"hold\" must be keys"),
            ("[ {", "the script is not valid JSON"),
        ] {
            let said = read(json).unwrap_err();
            assert!(said.starts_with(problem), "{json} gave: {said}");
        }
    }

    #[test]
    fn a_click_and_a_move_can_have_keys_held_down() {
        let steps = read(r#"[ { "click": [4, 5], "hold": "cmd" }, { "move": [4, 5], "hold": "cmd-shift" } ]"#).unwrap();
        let cmd = Modifiers { platform: true, ..Modifiers::default() };
        assert_eq!(steps[0], Step::Click { at: (4.0, 5.0), within: 0.5, count: 1, held: cmd });
        assert_eq!(steps[1], Step::Move { to: (4.0, 5.0), within: 0.5, held: Modifiers { shift: true, ..cmd } });
    }

    #[test]
    fn keys_are_written_as_in_a_template() {
        let key = keystroke("cmd-shift-f").unwrap();
        assert!(key.modifiers.platform && key.modifiers.shift && !key.modifiers.alt && !key.modifiers.control);
        assert_eq!((key.key.as_str(), key.key_char), ("f", None));
        assert_eq!(keystroke("escape").unwrap().key, "escape");
        assert_eq!(keystroke("ctrl-alt-Down").unwrap().key, "down");
        // The minus key, with a key held (alone it is typed as a letter).
        assert_eq!(keystroke("-").map(|key| key.key), None);
        let minus = keystroke("ctrl--").unwrap();
        assert!(minus.modifiers.control && minus.key == "-");
        // No key at all, or two.
        for bad in ["", "cmd", "cmd-", "a-b", "a--"] {
            assert!(keystroke(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_letter_is_typed_by_its_key_and_a_line_end_by_enter() {
        assert_eq!((letter('a').key.as_str(), letter('a').key_char.as_deref(), letter('a').modifiers.shift), ("a", Some("a"), false));
        assert_eq!((letter('A').key.as_str(), letter('A').key_char.as_deref(), letter('A').modifiers.shift), ("a", Some("A"), true));
        assert_eq!((letter('(').key.as_str(), letter('(').key_char.as_deref()), ("(", Some("(")));
        assert_eq!((letter(' ').key.as_str(), letter(' ').key_char.as_deref()), ("space", Some(" ")));
        assert_eq!((letter('\n').key.as_str(), letter('\n').key_char), ("enter", None));
        assert_eq!((letter('\t').key.as_str(), letter('\t').key_char), ("tab", None));
        assert_eq!(letter('é').key_char.as_deref(), Some("é"));
    }

    #[test]
    fn a_glide_starts_and_ends_slowly_and_never_overshoots() {
        assert_eq!((eased(0.0), eased(1.0), eased(0.5)), (0.0, 1.0, 0.5));
        // Slow at both ends: the first tenth of the time covers far less than a tenth of the way.
        assert!(eased(0.1) < 0.05 && eased(0.9) > 0.95);
        // Always forwards, and inside the way.
        let places: Vec<f32> = (0..=100).map(|step| eased(step as f32 / 100.0)).collect();
        assert!(places.windows(2).all(|pair| pair[1] >= pair[0]));
        assert_eq!((eased(-3.0), eased(7.0)), (0.0, 1.0));
    }

    #[test]
    fn the_windows_size_for_a_film_is_read_from_words() {
        assert_eq!(window_size("1240x760"), Some((1240.0, 760.0)));
        assert_eq!(window_size(" 1280x800 "), Some((1280.0, 800.0)));
        // Written another way, too small to use, or larger than any screen: the usual size.
        for wrong in ["", "1240", "1240*760", "wide x tall", "1240x", "100x100", "1240x90000", "-1240x760", "NaNx760"] {
            assert_eq!(window_size(wrong), None, "{wrong}");
        }
    }
}
