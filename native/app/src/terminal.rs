//! The terminal block: the user's shell, inside the window.
//!
//! The shell, and the screen it draws on, live in the `term` crate. This file is the window's
//! part of it: it draws that screen cell by cell in the template's look, and passes on what is
//! typed, pasted, marked and scrolled.
//!
//! Typed text comes from the system's text input, as in the editor and in `line_input`: that
//! is what makes accents and composed input work. Keys that do not type (Enter, the arrows,
//! Ctrl+C) are turned into the bytes a terminal sends for them.

use crate::editor;
use crate::theme::Theme;
use gpui::{
    App, BorderStyle, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId, Entity, FocusHandle, Font, FontFeatures, GlobalElementId, Hsla, InputHandler, KeyDownEvent,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Rgba, ScrollEvent, ShapedLine, SharedString, Size, StrikethroughStyle, Style, Subscription, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, div, fill, font, outline, point, prelude::*, px, relative, size,
};
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;
use term::{Colour, CursorShape, Event, Events, Launch, Look, Marking, Mods, Palette, Press, Terminal};

/// A breath between two looks at what the shell has printed. A program that prints without end
/// then costs one drawing per breath, not one per piece of output; a shell that is quiet costs
/// nothing at all, because nobody looks until it prints.
const BREATH: Duration = Duration::from_millis(8);
/// How much lighter than the background text has to be, or how much darker, to count as
/// readable (the usual measure: 1 is no difference, 21 is black on white).
const LEAST_CONTRAST: f32 = 3.0;
/// How far a bright colour is moved from its plain one towards the colour of ordinary text.
const BRIGHTER: f32 = 0.25;
/// How much of its colour text keeps that a program marked as faint.
const FAINT: f32 = 0.6;
/// Thickness of a cursor drawn as a bar or as an underline, and of lines under and through text.
const LINE: f32 = 1.5;

/// Where the shell of this block stands.
enum State {
    /// The block was never on screen: no shell was started.
    Asleep,
    Running,
    /// The shell has ended, with this exit code when the system gave one.
    Ended(Option<i32>),
    /// No shell could be started; the words say which and why ("/bin/zsh is not there").
    Failed(String),
}

/// Where the cells were drawn last, for finding the cell under the pointer.
#[derive(Clone, Copy)]
struct Drawn {
    bounds: Bounds<Pixels>,
    cell: Size<Pixels>,
}

pub struct TerminalArea {
    /// The one program this block runs in place of the shell; None for the Terminal itself.
    tool: Option<Tool>,
    /// The folder the shell starts in: the project.
    dir: Option<PathBuf>,
    /// The shell and its screen. Dropping it stops the shell and everything it started. It is
    /// kept when the shell has ended, so that its last lines can still be read.
    terminal: Option<Terminal>,
    state: State,
    /// The block has been on screen, so its shell may run. It is started as soon as the block
    /// is drawn: only then is it known how many cells fit.
    woken: bool,
    /// Counts the shells started here, so that late news of an earlier one is not taken for
    /// news of this one.
    run: usize,
    /// Text the system's text input is still putting together (an accent waiting for its
    /// letter, a word being picked in an input method). It is shown at the cursor, and sent
    /// when it is final.
    composing: String,
    /// What the wheel has turned that was less than a whole line so far.
    wheel_rest: f32,
    /// The mouse is held down and marks text.
    marking: bool,
    /// The program in the terminal was told that the mouse button went down, over this cell
    /// (or the cell the pointer was last reported at): it is owed the news that it came up.
    told_of_press: Option<(usize, usize)>,
    drawn: Option<Drawn>,
    /// How many cells fitted when the block was drawn last.
    fits: Option<term::Size>,
    /// The colours programs were last told this terminal has.
    told: Option<Palette>,
    pub focus: FocusHandle,
    _subscription: Subscription,
}

impl TerminalArea {
    pub fn new(dir: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        Self::build(dir, None, cx)
    }

    /// A terminal that runs one program and not the shell: `name` is what the block is
    /// called, `run` the program's line as the template has it.
    pub fn running(dir: Option<PathBuf>, name: String, run: String, cx: &mut Context<Self>) -> Self {
        Self::build(dir, Some(Tool { name, run }), cx)
    }

    fn build(dir: Option<PathBuf>, tool: Option<Tool>, cx: &mut Context<Self>) -> Self {
        // Quitting must not leave the shell running, nor anything it started.
        let subscription = cx.on_app_quit(|area, _| {
            area.terminal = None;
            async {}
        });
        Self { tool, dir, terminal: None, state: State::Asleep, woken: false, run: 0, composing: String::new(), wheel_rest: 0.0, marking: false, told_of_press: None, drawn: None, fits: None, told: None, focus: cx.focus_handle(), _subscription: subscription }
    }

    /// The block is on screen: its shell may run from now on.
    pub fn wake(&mut self, cx: &mut Context<Self>) {
        if !self.woken {
            self.woken = true;
            cx.notify();
        }
    }

    /// Whether the shell runs a program and waits for it. A shell at its prompt does not count:
    /// stopping it loses nothing.
    pub fn is_busy(&self) -> bool {
        matches!(self.state, State::Running) && self.terminal.as_ref().is_some_and(Terminal::is_busy)
    }

    /// Stop (Cmd+.): asks the program in front to stop, as Ctrl+C does. Returns false when the
    /// shell runs nothing.
    pub fn stop(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.is_busy() {
            return false;
        }
        if let Some(terminal) = &self.terminal {
            terminal.interrupt();
        }
        cx.notify();
        true
    }

    /// Starts the first shell, once the block is on screen and its size is known.
    fn start_if_asleep(&mut self, cx: &mut Context<Self>) {
        if self.woken && matches!(self.state, State::Asleep) {
            self.start(cx);
        }
    }

    /// Starts a shell, in place of the one before.
    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(fits) = self.fits else { return };
        // The old shell first: it is stopped before a new one runs.
        self.terminal = None;
        self.run += 1;
        self.composing.clear();
        self.marking = false;
        // A tool is looked for where the user's shell finds programs. Started from the Dock,
        // the app learns that a moment after it opens: until then a tool that is installed
        // would be "not found". So the start waits for that moment.
        if self.tool.is_some() && !commands::path_is_settled() {
            self.run -= 1;
            cx.spawn(async move |area, cx| {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let _ = area.update(cx, |area, cx| area.start_if_asleep(cx));
            })
            .detach();
            return;
        }
        let mut launch = match &self.tool {
            None => Launch::user_shell(self.dir.as_deref()),
            Some(tool) => match tool_launch(tool, self.dir.as_deref()) {
                Ok(launch) => launch,
                Err(why) => {
                    self.state = State::Failed(why);
                    cx.notify();
                    return;
                }
            },
        };
        // Shells and their start files look at this name. Left as it was, a shell started
        // from another terminal program would believe it still runs inside that one.
        launch.env.push(("TERM_PROGRAM".to_string(), "lean".to_string()));
        match Terminal::start(&launch, fits) {
            Err(why) => self.state = State::Failed(why),
            Ok((terminal, events)) => {
                let palette = Colours::of(cx.global::<Theme>()).palette();
                terminal.set_palette(palette);
                self.told = Some(palette);
                self.terminal = Some(terminal);
                self.state = State::Running;
                let run = self.run;
                cx.spawn(async move |area, cx| {
                    loop {
                        events.wait().await;
                        // Ends with the shell's terminal, with a newer shell, or with the block.
                        if !matches!(area.update(cx, |area, cx| area.take_news(run, &events, cx)), Ok(true)) {
                            break;
                        }
                        cx.background_executor().timer(BREATH).await;
                    }
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// Takes what the terminal has to tell. Returns false when nothing more can come.
    fn take_news(&mut self, run: usize, events: &Events, cx: &mut Context<Self>) -> bool {
        if run != self.run {
            return false;
        }
        while let Some(event) = events.take() {
            match event {
                Event::Changed => {}
                Event::Ended(code) => {
                    self.state = State::Ended(code);
                    self.composing.clear();
                }
                // The window has no place for a terminal's title yet, and makes no sound.
                Event::Title(_) | Event::Bell => {}
            }
        }
        cx.notify();
        !events.is_over()
    }

    /// The keys that do something other than type. Everything else is left alone, so that it
    /// reaches the system's text input (letters) or the app's own keys (Cmd+S).
    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        // While a text is being put together, the keys are the text input's: Enter takes the
        // text, Backspace a letter of it.
        if !self.composing.is_empty() {
            return;
        }
        if key.modifiers.platform {
            // With Cmd, two keys are the terminal's; all others are the app's.
            let taken = match key.key.as_str() {
                "v" => self.paste(cx),
                "c" => self.copy(cx),
                _ => false,
            };
            if taken {
                cx.stop_propagation();
            }
            return;
        }
        match self.state {
            State::Asleep => return,
            // A shell that is gone can be followed by a new one.
            State::Ended(_) | State::Failed(_) if key.key == "enter" => self.start(cx),
            State::Ended(_) | State::Failed(_) => return,
            State::Running => {
                let Some(terminal) = &self.terminal else { return };
                let modes = terminal.modes();
                let page = terminal.size().rows.saturating_sub(1).max(1) as i32;
                match key.key.as_str() {
                    // Shift with a paging key turns the pages of what scrolled off the screen.
                    // A full-screen program has nothing there, and gets the key itself.
                    "pageup" if key.modifiers.shift && !modes.full_screen => terminal.scroll(page),
                    "pagedown" if key.modifiers.shift && !modes.full_screen => terminal.scroll(-page),
                    name => {
                        // Option with a key that types something is left to the system's
                        // text input, which types it.
                        if option_types(key.modifiers.alt, key.modifiers.control, key.key_char.as_deref()) {
                            return;
                        }
                        let mods = Mods { shift: key.modifiers.shift, alt: key.modifiers.alt, ctrl: key.modifiers.control };
                        let Some(bytes) = term::key_bytes(name, mods, modes.app_cursor) else { return };
                        terminal.write(bytes);
                    }
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Pastes the clipboard's text. Returns false when there is nothing to paste into.
    fn paste(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(terminal) = self.terminal.as_ref().filter(|_| matches!(self.state, State::Running)) else { return false };
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            terminal.write(term::paste_bytes(&text, terminal.modes().bracketed_paste));
            cx.notify();
        }
        true
    }

    /// Copies the marked text. Returns false when nothing is marked.
    fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(text) = self.terminal.as_ref().and_then(Terminal::marked_text) else { return false };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    /// Text was typed, or a composed text is final.
    fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        self.composing.clear();
        if let Some(terminal) = self.terminal.as_ref().filter(|_| matches!(self.state, State::Running)) {
            terminal.write(text.as_bytes().to_vec());
        }
        cx.notify();
    }

    /// Text is being composed: it is shown at the cursor until it is final.
    fn compose(&mut self, text: &str, cx: &mut Context<Self>) {
        // Line ends and the like have no place in a line that is drawn as one.
        self.composing = if matches!(self.state, State::Running) { text.chars().filter(|c| !c.is_control()).collect() } else { String::new() };
        cx.notify();
    }

    /// The cell under a point of the window: column, row, and whether the point is in the
    /// right half of the cell.
    fn cell_at(&self, position: Point<Pixels>) -> Option<(usize, usize, bool)> {
        let drawn = self.drawn?;
        let from_corner = position - drawn.bounds.origin;
        Some(cell_of(f32::from(from_corner.x), f32::from(from_corner.y), f32::from(drawn.cell.width), f32::from(drawn.cell.height)))
    }

    /// A click takes the keyboard and starts marking text: one click by characters, two by
    /// words, three by lines. With Shift it stretches what is marked.
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (Some(terminal), Some((column, row, right_half))) = (&self.terminal, self.cell_at(event.position)) else { return };
        // A program that asked for the mouse (a tool with buttons and lists to click) is told
        // of the click. Shift keeps the click for the terminal, to mark text all the same.
        if !event.modifiers.shift && terminal.mouse(Press::Down, mods_of(&event.modifiers), column, row) {
            self.told_of_press = Some((column, row));
            return;
        }
        if event.modifiers.shift && !terminal.modes().mouse {
            // At the prompt, Shift stretches what is marked already.
            terminal.mark_to(column, row, right_half);
        } else {
            // A new mark begins here. Also with Shift while a program has the mouse: there
            // Shift is what makes the click the terminal's own, and nothing is marked yet.
            let marking = match event.click_count {
                0 | 1 => Marking::Characters,
                2 => Marking::Words,
                _ => Marking::Lines,
            };
            terminal.mark_from(column, row, right_half, marking);
        }
        self.marking = true;
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        // The program was told of the press: it is told where the pointer goes with the
        // button held, cell by cell, if it asked for that too.
        if let (Some(at), Some(terminal), Some((column, row, _))) = (self.told_of_press, &self.terminal, self.cell_at(event.position)) {
            if event.pressed_button == Some(MouseButton::Left) && at != (column, row) {
                terminal.mouse(Press::Drag, mods_of(&event.modifiers), column, row);
                self.told_of_press = Some((column, row));
            }
            return;
        }
        if !self.marking || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if let (Some(terminal), Some((column, row, right_half))) = (&self.terminal, self.cell_at(event.position)) {
            terminal.mark_to(column, row, right_half);
            cx.notify();
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.marking = false;
        // A program that heard the button go down hears it come up, wherever that is.
        if let Some(at) = self.told_of_press.take()
            && let Some(terminal) = &self.terminal
        {
            let (column, row, _) = self.cell_at(event.position).unwrap_or((at.0, at.1, false));
            terminal.mouse(Press::Up, mods_of(&event.modifiers), column, row);
        }
    }

    /// The wheel. What it does is for the program in the terminal to say: see `term::wheel`.
    fn scrolled(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let (Some(terminal), Some(drawn)) = (&self.terminal, self.drawn) else { return };
        let moved = f32::from(event.delta.pixel_delta(drawn.cell.height).y) / f32::from(drawn.cell.height);
        let (lines, rest) = whole_lines(self.wheel_rest, moved);
        self.wheel_rest = rest;
        if lines != 0 {
            let (column, row, _) = self.cell_at(event.position).unwrap_or_default();
            terminal.wheel(lines, column, row);
            cx.notify();
        }
    }
}

/// The cell that a point lies in, `x` and `y` pixels from the top left corner of the cells:
/// column, row, and whether the point is in the right half of the cell. A point above or left
/// of the cells means the first row or column.
fn cell_of(x: f32, y: f32, cell_width: f32, cell_height: f32) -> (usize, usize, bool) {
    if cell_width <= 0.0 || cell_height <= 0.0 {
        return (0, 0, false);
    }
    let (across, down) = ((x / cell_width).max(0.0), (y / cell_height).max(0.0));
    (across as usize, down as usize, across.fract() >= 0.5)
}

/// Adds what the wheel has turned now (`moved`, in lines, more than 0 for back) to what was
/// left over before, and gives the whole lines in it and the new rest. A trackpad turns the
/// wheel a few pixels at a time; without the rest, slow scrolling would never move a line.
fn whole_lines(rest: f32, moved: f32) -> (i32, f32) {
    let all = rest + moved;
    if !all.is_finite() {
        return (0, 0.0);
    }
    let lines = all.trunc();
    (lines as i32, all - lines)
}

/// How strongly the lines of boxes are drawn, of the text's own colour.
const FRAME_INK: f32 = 0.34;

/// Whether a character is one of the lines boxes and tables are drawn with.
fn is_frame(c: char) -> bool {
    ('\u{2500}'..='\u{257f}').contains(&c)
}

/// Cuts a run of text into the pieces that are frame lines and the pieces that are not, each
/// with the cell it starts at (counted from the run's first cell). A run that needs no
/// cutting, or whose characters do not sit one to a cell, comes back whole.
fn frame_pieces(run: &term::Run) -> Vec<(usize, String, bool)> {
    let whole = || vec![(0, run.text.clone(), false)];
    if run.wide || !run.text.chars().any(is_frame) || run.text.chars().count() != run.cells {
        return whole();
    }
    let mut pieces: Vec<(usize, String, bool)> = Vec::new();
    for (cell, c) in run.text.chars().enumerate() {
        match pieces.last_mut() {
            Some((_, text, frame)) if *frame == is_frame(c) => text.push(c),
            _ => pieces.push((cell, c.to_string(), is_frame(c))),
        }
    }
    pieces
}

/// The keys held with a click, as a terminal program is told them.
fn mods_of(held: &gpui::Modifiers) -> Mods {
    Mods { shift: held.shift, alt: held.alt, ctrl: held.control }
}

/// The one program a terminal block runs in place of the shell.
struct Tool {
    /// What the block is called: "Git".
    name: String,
    /// The program's line as the template has it: "lazygit".
    run: String,
}

/// Works out how to start a block's program: its line is split into words (`{project}` is the
/// folder that is open), and the program is looked for where the user's shell would find it.
fn tool_launch(tool: &Tool, dir: Option<&std::path::Path>) -> Result<Launch, String> {
    let words = commands::build(&tool.run, &commands::Places { file: None, project: dir }).map_err(|why| format!("The line for {} cannot be read: {why}", tool.name))?;
    // A program named by its name alone is the one the user has installed: it is looked for
    // where their shell looks, and not among the tools a project brings (its .venv, its
    // node_modules). The block was allowed for the name; the folder that happens to be open
    // must not be able to answer to that name with a program of its own. A program written
    // with its folder ("{project}/tools/x") is taken as written: that was what was allowed.
    let named = std::path::Path::new(&words[0]);
    let program = if named.components().count() > 1 { dir.map(|dir| dir.join(named)).filter(|path| path.is_file()) } else { commands::find_on_path(&words[0]) };
    let Some(program) = program else {
        return Err(format!("{} was not found on this computer. It has to be installed before this block can show it", words[0]));
    };
    let path = commands::search_path().map(|path| path.to_string_lossy().into_owned());
    Ok(Launch::program(program.to_string_lossy().into_owned(), words[1..].to_vec(), dir, path))
}

/// What to say under the screen of a shell, or of a block's program, that has ended.
fn ended_words(tool: Option<&str>, code: Option<i32>) -> String {
    let (what, again) = match tool {
        None => ("The shell".to_string(), "start a new one"),
        Some(name) => (name.to_string(), "start it again"),
    };
    match code {
        Some(0) | None => format!("{what} has ended. Press Enter to {again}."),
        Some(code) => format!("{what} has ended (code {code}). Press Enter to {again}."),
    }
}

// ---- colours ----

/// The colours a terminal is drawn with, all from the template's look.
struct Colours {
    /// Ordinary text.
    text: Hsla,
    /// What is behind the text, as a solid colour. The block's own background may be
    /// see-through (glass, a picture), so this is not painted behind plain cells. It is what
    /// text "in the background's colour" is written in, and what other colours are judged
    /// against.
    back: Hsla,
    /// The sixteen colours programs ask for by name.
    named: [Hsla; 16],
}

impl Colours {
    /// Programs name sixteen colours and leave it to the terminal which they are. Here they
    /// are the colours the look already has, so that a terminal fits every template: red is
    /// the colour of errors, green the colour of strings in code, and so on.
    fn of(theme: &Theme) -> Colours {
        let back = theme.sheet;
        // Colours of the look can be see-through. Here each one becomes the solid colour it
        // gives on the background, so that it is the same wherever it is used.
        let solid = |colour: Hsla| mix(back, Hsla { a: 1.0, ..colour }, colour.a);
        let text = solid(theme.ink);
        let bright = |colour: Hsla| mix(solid(colour), text, BRIGHTER);
        // "Black" and "white" are the dark end and the light end, whichever of them the
        // background is at. "Bright black" is what programs write quiet text in (a shell's
        // suggestions, comments): the look's own colour for quiet text.
        let (black, white, bright_white) = if theme.is_dark { (theme.canvas, theme.ink_2, theme.ink) } else { (theme.ink, theme.canvas, theme.raised) };
        let grey = theme.ink_3;
        let colourful = [theme.err, theme.syn_string, theme.warn, theme.syn_definition, theme.syn_keyword, theme.syn_call];
        let mut named = [text; 16];
        named[0] = solid(black);
        named[7] = solid(white);
        named[8] = solid(grey);
        named[15] = solid(bright_white);
        for (index, colour) in colourful.into_iter().enumerate() {
            named[1 + index] = solid(colour);
            named[9 + index] = bright(colour);
        }
        Colours { text, back, named }
    }

    fn get(&self, colour: Colour) -> Hsla {
        match colour {
            Colour::Text => self.text,
            Colour::Back => self.back,
            Colour::Named(index) => self.named[index as usize % 16],
            Colour::Exact((r, g, b)) => Rgba { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }.into(),
        }
    }

    /// The colour to write text of this look in, on a cell with this background.
    fn for_text(&self, look: &Look, back: Colour) -> Hsla {
        let mut colour = self.get(look.colour);
        // A program that names its colours cannot know what they look like here, so it
        // cannot know either whether the two it combines can be read on each other: white
        // on blue, or white on a white window. Those are made readable. Colours a program
        // gave exactly are its own business, and so is text it wrote in the very colour of
        // its background, which is meant not to be seen.
        let named = |colour: Colour| !matches!(colour, Colour::Exact(_));
        if named(look.colour) && named(back) && look.colour != back {
            colour = readable(colour, self.get(back));
        }
        if look.dim { colour.opacity(FAINT) } else { colour }
    }

    /// The same colours as numbers, for programs that ask the terminal what it looks like.
    fn palette(&self) -> Palette {
        let rgb = |colour: Hsla| {
            let Rgba { r, g, b, .. } = Rgba::from(colour);
            let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
            (byte(r), byte(g), byte(b))
        };
        Palette { text: rgb(self.text), back: rgb(self.back), cursor: rgb(self.text), named: self.named.map(rgb) }
    }
}

/// The colour `share` of the way from `from` to `to`. Both are taken as solid.
fn mix(from: Hsla, to: Hsla, share: f32) -> Hsla {
    let (from, to, share) = (Rgba::from(from), Rgba::from(to), share.clamp(0.0, 1.0));
    let part = |from: f32, to: f32| from + (to - from) * share;
    Rgba { r: part(from.r, to.r), g: part(from.g, to.g), b: part(from.b, to.b), a: 1.0 }.into()
}

/// How light a colour looks, from 0 (black) to 1 (white), by the usual formula for screens.
fn lightness(colour: Hsla) -> f32 {
    let colour = Rgba::from(colour);
    let linear = |part: f32| if part <= 0.03928 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) };
    0.2126 * linear(colour.r) + 0.7152 * linear(colour.g) + 0.0722 * linear(colour.b)
}

/// How well two colours can be told apart: 1 for the same colour, 21 for black and white.
fn contrast(one: Hsla, other: Hsla) -> f32 {
    let (one, other) = (lightness(one), lightness(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// `text` as it is when it can be read on `behind`; else moved towards white (on a dark
/// ground) or black (on a light one), only as far as it takes.
fn readable(text: Hsla, behind: Hsla) -> Hsla {
    if contrast(text, behind) >= LEAST_CONTRAST {
        return text;
    }
    // On a ground darker than this, white stands out more than black does.
    let towards: Hsla = if lightness(behind) < 0.179 { gpui::white() } else { gpui::black() };
    (1..=10).map(|step| mix(text, towards, step as f32 / 10.0)).find(|colour| contrast(*colour, behind) >= LEAST_CONTRAST).unwrap_or(towards)
}

// ---- drawing ----

impl Render for TerminalArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        // A shell that is not running says so, under what it printed last.
        let notice = match &self.state {
            State::Ended(code) => Some((ended_words(self.tool.as_ref().map(|tool| tool.name.as_str()), *code), theme.ink_3)),
            State::Failed(why) => Some((format!("{why}. Press Enter to try again."), theme.err)),
            State::Asleep | State::Running => None,
        };
        let notice = notice.map(|(words, colour)| {
            div()
                .flex_none()
                .h(px(theme.row_height))
                .flex()
                .items_center()
                .px(px(theme.space(3.)))
                .border_t_1()
                .border_color(theme.line)
                .font_family(theme.ui_font.clone())
                .text_size(px(theme.ui_size))
                .text_color(colour)
                .child(div().min_w_0().truncate().child(words))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key_down))
            // The Edit menu's Copy and Paste, which belong to whichever block has the keyboard.
            .on_action(cx.listener(|area, _: &editor::Copy, _, cx| {
                area.copy(cx);
            }))
            .on_action(cx.listener(|area, _: &editor::Paste, _, cx| {
                area.paste(cx);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scrolled))
            // Room around the cells: a tool's own frame must not touch the block's.
            .child(div().flex_1().min_h_0().px(px(theme.space(4.))).py(px(theme.space(3.))).child(TerminalElement { area: cx.entity() }))
            .children(notice)
    }
}

/// Paints the cells of a `TerminalArea`, and tells the window that the block takes typed text.
struct TerminalElement {
    area: Entity<TerminalArea>,
}

/// The fonts and sizes the cells are drawn with.
struct Type {
    font: Font,
    font_size: Pixels,
    cell: Size<Pixels>,
}

impl Type {
    fn of(theme: &Theme, window: &Window) -> Type {
        // Without ligatures: a font that draws "=>" as one sign would move everything after
        // it one cell to the left.
        let font = Font { features: FontFeatures::disable_ligatures(), ..font(theme.mono_font.clone()) };
        let font_size = px(theme.font_size);
        // Every character of a code font is as wide as the others; "m" is as good as any.
        let text_system = window.text_system();
        let width = text_system.em_advance(text_system.resolve_font(&font), font_size).unwrap_or_else(|_| {
            let run = TextRun { len: 1, font: font.clone(), color: theme.ink, background_color: None, underline: None, strikethrough: None };
            text_system.shape_line(SharedString::from("m"), font_size, &[run], None).width()
        });
        // A row is as high as the font itself, not as the roomier lines of the editor: the
        // pieces that boxes, bars and tables are drawn with reach exactly from the top of a
        // row to its bottom, and only then do they meet the pieces in the rows above and below.
        let id = text_system.resolve_font(&font);
        let height = (text_system.ascent(id, font_size) + text_system.descent(id, font_size).abs()).ceil();
        // A font that says nothing sensible about itself gets the editor's line.
        let height = if height >= font_size { height } else { px(theme.line_height) };
        Type { font, font_size, cell: size(width, height) }
    }

    fn font_for(&self, look: &Look) -> Font {
        let font = self.font.clone();
        let font = if look.bold { font.bold() } else { font };
        if look.italic { font.italic() } else { font }
    }

    /// Lays out `text` in one look. `in_cells` puts each character into a cell of its own,
    /// whatever its real width: that keeps columns straight when a character comes from
    /// another font. A character two cells wide is laid out as it is.
    fn shape(&self, text: String, look: &Look, colour: Hsla, in_cells: bool, window: &Window) -> ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: self.font_for(look),
            color: colour,
            background_color: None,
            underline: look.underline.then(|| UnderlineStyle { thickness: px(LINE), color: Some(colour), wavy: false }),
            strikethrough: look.strike.then(|| StrikethroughStyle { thickness: px(LINE), color: Some(colour) }),
        };
        window.text_system().shape_line(SharedString::from(text), self.font_size, &[run], in_cells.then_some(self.cell.width))
    }

    /// Draws `text` in one look, starting at `origin`.
    fn draw(&self, text: String, look: &Look, colour: Hsla, in_cells: bool, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let _ = self.shape(text, look, colour, in_cells, window).paint(origin, self.cell.height, TextAlign::Left, None, window, cx);
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut Window, _: &mut App) {}

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let theme = cx.global::<Theme>().clone();
        let colours = Colours::of(&theme);
        let kind = Type::of(&theme, window);
        let cell = kind.cell;
        let fits = term::Size::fitting(f32::from(bounds.size.width), f32::from(bounds.size.height), f32::from(cell.width), f32::from(cell.height));
        let palette = colours.palette();

        // The terminal follows the block: as many cells as fit now, in the colours of now.
        let (screen, composing, focus, running, asleep) = self.area.update(cx, |area, _| {
            area.drawn = Some(Drawn { bounds, cell });
            // Without room for any cells, the size of before stays.
            area.fits = fits.or(area.fits);
            if let Some(terminal) = area.terminal.as_mut() {
                if let Some(fits) = fits {
                    terminal.resize(fits);
                }
                if area.told != Some(palette) {
                    terminal.set_palette(palette);
                    area.told = Some(palette);
                }
            }
            let asleep = area.woken && area.fits.is_some() && matches!(area.state, State::Asleep);
            (area.terminal.as_ref().map(Terminal::snapshot), area.composing.clone(), area.focus.clone(), matches!(area.state, State::Running), asleep)
        });
        if asleep {
            // Now it is known how many cells fit, so the shell can start. Not from inside the
            // drawing: a start changes what is to be drawn, and that has to wait for the next one.
            let area = self.area.downgrade();
            cx.defer(move |cx| {
                let _ = area.update(cx, |area, cx| area.start_if_asleep(cx));
            });
        }
        let focused = focus.is_focused(window);
        let place = |column: usize, row: usize| point(bounds.origin.x + cell.width * column as f32, bounds.origin.y + cell.height * row as f32);
        let cells = |columns: &Range<usize>, row: usize| Bounds::from_corners(place(columns.start, row), place(columns.end, row + 1));

        let cursor = screen.as_ref().and_then(|screen| screen.cursor).filter(|_| running);
        // Where the cursor is, or would be: there the system puts its own little windows
        // (the choices of an input method), and there composed text is shown.
        let cursor_cells = cursor.map_or(cells(&(0..1), 0), |cursor| cells(&(cursor.column..cursor.column + if cursor.wide { 2 } else { 1 }), cursor.row));
        window.handle_input(&focus, TerminalInput { area: self.area.clone(), cursor: cursor_cells }, cx);

        let Some(screen) = screen else { return };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            // Backgrounds first, then what is marked, then the text.
            for (row, line) in screen.rows.iter().enumerate() {
                // Only where a cell really has a background of its own. The plain ones are
                // left unpainted, so that a see-through window stays see-through.
                for own in term::fills(line) {
                    window.paint_quad(fill(cells(&own.columns, row), colours.get(own.colour)));
                }
                for columns in term::selections(line) {
                    window.paint_quad(fill(cells(&columns, row), theme.selection));
                }
                for run in term::runs(line) {
                    let colour = colours.for_text(&run.look, run.back);
                    // The lines that tools draw their boxes with are part of the frame, not of
                    // what is said. In the plain text colour they would be as loud as the
                    // text; drawn fainter, they are hairlines and the text stands out. A line
                    // the tool gave a colour of its own (the panel in use) keeps it.
                    let plain = run.look.colour == Colour::Text && run.back == Colour::Back;
                    for (offset, text, is_frame) in frame_pieces(&run) {
                        let colour = if is_frame && plain { colour.opacity(FRAME_INK) } else { colour };
                        kind.draw(text, &run.look, colour, !run.wide, place(run.column + offset, row), window, cx);
                    }
                }
            }
            if let Some(cursor) = cursor {
                let under = screen.rows.get(cursor.row).and_then(|row| row.get(cursor.column));
                match (cursor.shape, focused) {
                    // A block covers its cell; the character under it is written again, in
                    // the background's colour.
                    (CursorShape::Block, true) => {
                        window.paint_quad(fill(cursor_cells, theme.caret));
                        if let Some(under) = under.filter(|under| under.c != ' ' || !under.marks.is_empty()) {
                            let text: String = std::iter::once(under.c).chain(under.marks.iter().copied()).collect();
                            kind.draw(text, &under.look, colours.back, !under.wide, cursor_cells.origin, window, cx);
                        }
                    }
                    (CursorShape::Bar, true) => window.paint_quad(fill(Bounds::new(cursor_cells.origin, size(px(LINE), cell.height)), theme.caret)),
                    (CursorShape::Underline, true) => {
                        let line = Bounds::new(point(cursor_cells.origin.x, cursor_cells.origin.y + cell.height - px(LINE)), size(cursor_cells.size.width, px(LINE)));
                        window.paint_quad(fill(line, theme.caret));
                    }
                    // Without the keyboard, and for a program that asked for it: an outline.
                    _ => window.paint_quad(outline(cursor_cells, theme.caret, BorderStyle::Solid)),
                }
            }
            if !composing.is_empty() {
                // Text that is still being put together: over whatever is there, underlined.
                let look = Look { underline: true, ..Look::default() };
                let shaped = kind.shape(composing, &look, colours.text, false, window);
                window.paint_quad(fill(Bounds::new(cursor_cells.origin, size(shaped.width(), cell.height)), colours.back));
                let _ = shaped.paint(cursor_cells.origin, cell.height, TextAlign::Left, None, window, cx);
            }
        });
    }
}

/// The block's side of the system's text input. It is how typed letters arrive, and how
/// accents and input methods work.
struct TerminalInput {
    area: Entity<TerminalArea>,
    /// Where the cursor is drawn, in the window.
    cursor: Bounds<Pixels>,
}

impl InputHandler for TerminalInput {
    /// The cursor is always after the text that is being composed; the terminal has no other
    /// text to offer.
    fn selected_text_range(&mut self, _: bool, _: &mut Window, cx: &mut App) -> Option<UTF16Selection> {
        let end = self.area.read(cx).composing.encode_utf16().count();
        Some(UTF16Selection { range: end..end, reversed: false })
    }

    fn marked_text_range(&mut self, _: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        let composing = &self.area.read(cx).composing;
        (!composing.is_empty()).then(|| 0..composing.encode_utf16().count())
    }

    fn text_for_range(&mut self, _: Range<usize>, _: &mut Option<Range<usize>>, _: &mut Window, _: &mut App) -> Option<String> {
        None
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut App) {
        self.area.update(cx, |area, cx| area.typed(text, cx));
    }

    fn replace_and_mark_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: Option<Range<usize>>, _: &mut Window, cx: &mut App) {
        self.area.update(cx, |area, cx| area.compose(text, cx));
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut App) {
        self.area.update(cx, |area, cx| area.compose("", cx));
    }

    fn bounds_for_range(&mut self, _: Range<usize>, _: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        Some(self.cursor)
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut App) -> Option<usize> {
        None
    }

    /// A key that is held down repeats, as in every terminal (moving through a file with a
    /// letter key held). The system would otherwise offer accents for the letter instead.
    fn apple_press_and_hold_enabled(&mut self) -> bool {
        false
    }
}

/// Whether a key pressed with Option is typed, and not sent to the shell as "Meta".
///
/// On many keyboards Option is how everyday characters are typed: `@` is Option+L on a German
/// keyboard, `#` is Option+3 on a British one, and `[ ] { } | \ ~` need it on several. Those
/// must arrive as what they are. `typed` is what the keyboard layout makes of the key with
/// Option held; when that is a visible character, the key types it, as in the system's own
/// terminal. Keys that type nothing keep their meaning for the shell: Option with an arrow
/// moves by a word, Option with Backspace deletes one.
fn option_types(option: bool, control: bool, typed: Option<&str>) -> bool {
    option && !control && typed.is_some_and(|text| !text.is_empty() && text.chars().all(|letter| !letter.is_control() && !letter.is_whitespace()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_types_what_the_keyboard_says_and_moves_by_words_with_the_arrows() {
        // German keyboard, Option+L: an "@". British, Option+3: a "#". They are typed.
        assert!(option_types(true, false, Some("@")));
        assert!(option_types(true, false, Some("#")));
        assert!(option_types(true, false, Some("{")));
        // Arrows and Backspace type nothing: with Option they go to the shell, which moves
        // and deletes by words.
        assert!(!option_types(true, false, None));
        // Enter and the space bar are not characters to wait for.
        assert!(!option_types(true, false, Some("\n")));
        assert!(!option_types(true, false, Some("\u{a0}")));
        // Without Option nothing changes, and with Control the key is a command.
        assert!(!option_types(false, false, Some("a")));
        assert!(!option_types(true, true, Some("@")));
    }

    #[test]
    fn the_lines_of_a_box_are_told_from_what_is_written_in_it() {
        let run = |text: &str, cells: usize, wide: bool| term::Run { column: 4, cells, text: text.into(), look: Look::default(), back: Colour::Back, wide };
        // A row of a table: its bars, and the words between them, each with its first cell.
        assert_eq!(frame_pieces(&run("│ box  │ drawing │", 18, false)), [(0, "│".to_string(), true), (1, " box  ".to_string(), false), (7, "│".to_string(), true), (8, " drawing ".to_string(), false), (17, "│".to_string(), true)]);
        assert_eq!(frame_pieces(&run("┌──┬──┐", 7, false)), [(0, "┌──┬──┐".to_string(), true)]);
        // Nothing to cut, and blocks that fill (bars of a meter) are no frame.
        assert_eq!(frame_pieces(&run("ls -la", 6, false)), [(0, "ls -la".to_string(), false)]);
        assert_eq!(frame_pieces(&run("████░░", 6, false)), [(0, "████░░".to_string(), false)]);
        // Characters that do not sit one to a cell are left as they are.
        assert_eq!(frame_pieces(&run("│e\u{301}│", 3, false)).len(), 1);
        assert_eq!(frame_pieces(&run("文", 2, true)).len(), 1);
    }

    #[test]
    fn a_blocks_program_is_found_and_started_with_its_words() {
        let tool = |run: &str| Tool { name: "Tool".into(), run: run.into() };
        let project = std::env::temp_dir();
        // The line is split into words; quotes keep a word together; {project} is the folder.
        let launch = tool_launch(&tool("sh -c 'echo hi' \"{project}/my file\""), Some(&project)).unwrap();
        assert!(launch.program.ends_with("/sh"), "{}", launch.program);
        assert_eq!(launch.args, ["-c".to_string(), "echo hi".to_string(), format!("{}/my file", project.display())]);
        assert_eq!(launch.dir.as_deref(), Some(project.as_path()));
        // It is told where to look for the programs it starts in turn.
        assert!(launch.env.iter().any(|(name, value)| name == "PATH" && !value.is_empty()));
        // A folder cannot answer to the tool's name with a program of its own: what a project
        // brings in its node_modules or its .venv is not looked at.
        let planted = std::env::temp_dir().join(format!("lean-planted-tool-{}", std::process::id()));
        for folder in ["node_modules/.bin", ".venv/bin"] {
            std::fs::create_dir_all(planted.join(folder)).unwrap();
            std::fs::write(planted.join(folder).join("sh"), "#!/bin/sh\necho planted\n").unwrap();
            std::fs::write(planted.join(folder).join("only-in-the-folder"), "#!/bin/sh\n").unwrap();
        }
        assert!(!tool_launch(&tool("sh -c true"), Some(&planted)).unwrap().program.starts_with(&*planted.to_string_lossy()));
        assert!(tool_launch(&tool("only-in-the-folder"), Some(&planted)).unwrap_err().starts_with("only-in-the-folder was not found"));
        // Written with its folder, a program is taken as written.
        assert_eq!(tool_launch(&tool("{project}/node_modules/.bin/only-in-the-folder"), Some(&planted)).unwrap().program, planted.join("node_modules/.bin/only-in-the-folder").to_string_lossy());
        let _ = std::fs::remove_dir_all(&planted);
        // A program that is not installed, and a line that cannot be read, are said plainly.
        assert_eq!(tool_launch(&tool("no-such-tool-here --flag"), Some(&project)).unwrap_err(), "no-such-tool-here was not found on this computer. It has to be installed before this block can show it");
        assert!(tool_launch(&tool("sh -c 'unclosed"), Some(&project)).unwrap_err().starts_with("The line for Tool cannot be read"));
    }

    #[test]
    fn a_point_is_found_in_its_cell_and_its_half() {
        // Cells 8 wide and 20 high.
        assert_eq!(cell_of(0.0, 0.0, 8.0, 20.0), (0, 0, false));
        assert_eq!(cell_of(3.9, 19.9, 8.0, 20.0), (0, 0, false));
        assert_eq!(cell_of(4.0, 20.0, 8.0, 20.0), (0, 1, true));
        assert_eq!(cell_of(83.0, 45.0, 8.0, 20.0), (10, 2, false));
        // Left of or above the cells: the first one.
        assert_eq!(cell_of(-30.0, -5.0, 8.0, 20.0), (0, 0, false));
        // Before anything was measured.
        assert_eq!(cell_of(50.0, 50.0, 0.0, 0.0), (0, 0, false));
    }

    #[test]
    fn slow_scrolling_adds_up_to_whole_lines() {
        // A trackpad sends a third of a line at a time: every third step moves one line.
        let mut rest = 0.0;
        let mut moved = Vec::new();
        for _ in 0..6 {
            let (lines, left) = whole_lines(rest, 0.34);
            rest = left;
            moved.push(lines);
        }
        assert_eq!(moved, [0, 0, 1, 0, 0, 1]);
        // The other way, and several lines at once.
        assert_eq!(whole_lines(0.0, -2.5), (-2, -0.5));
        assert_eq!(whole_lines(-0.5, -0.5), (-1, 0.0));
        // Turning back takes the rest away before it moves anything.
        assert_eq!(whole_lines(0.9, -0.4).0, 0);
        assert_eq!(whole_lines(f32::NAN, 1.0), (0, 0.0));
    }

    #[test]
    fn a_shell_that_has_ended_says_so_in_plain_words() {
        assert_eq!(ended_words(None, Some(0)), "The shell has ended. Press Enter to start a new one.");
        assert_eq!(ended_words(None, None), "The shell has ended. Press Enter to start a new one.");
        assert_eq!(ended_words(None, Some(127)), "The shell has ended (code 127). Press Enter to start a new one.");
        // A block that runs one program names that program.
        assert_eq!(ended_words(Some("Git"), Some(0)), "Git has ended. Press Enter to start it again.");
        assert_eq!(ended_words(Some("Git"), Some(1)), "Git has ended (code 1). Press Enter to start it again.");
    }

    fn looks() -> [Theme; 4] {
        // The two built-in looks, and each of them with a see-through window.
        let glass = config::Look { glass: true, ..config::Look::default() };
        [Theme::dark(), Theme::light(), Theme::from_look(&glass, gpui::WindowAppearance::Dark, None), Theme::from_look(&glass, gpui::WindowAppearance::Light, None)]
    }

    #[test]
    fn the_colours_with_a_hue_keep_it_on_the_plain_background() {
        // Red, green, yellow, blue, magenta, cyan and their bright versions are taken from
        // the look as they are: each must be readable on the window without any help.
        for theme in looks() {
            let colours = Colours::of(&theme);
            for index in (1..=6).chain(9..=14) {
                let colour = colours.named[index];
                assert!(contrast(colour, colours.back) >= LEAST_CONTRAST, "colour {index} on the background of a {} look: {}", if theme.is_dark { "dark" } else { "light" }, contrast(colour, colours.back));
                assert_eq!(colours.for_text(&Look { colour: Colour::Named(index as u8), ..Look::default() }, Colour::Back), colour);
            }
            assert!(contrast(colours.text, colours.back) >= 7.0);
        }
    }

    #[test]
    fn every_named_colour_can_be_read_on_every_other() {
        // White on blue (a prompt with coloured parts), black on green, white on a white
        // window, black on a dark one: whatever a program combines by name can be read.
        for theme in looks() {
            let colours = Colours::of(&theme);
            let all: Vec<Colour> = [Colour::Text, Colour::Back].into_iter().chain((0..16).map(Colour::Named)).collect();
            for text in &all {
                for back in all.iter().filter(|back| *back != text) {
                    let drawn = colours.for_text(&Look { colour: *text, ..Look::default() }, *back);
                    let ratio = contrast(drawn, colours.get(*back));
                    assert!(ratio >= LEAST_CONTRAST, "{text:?} on {back:?} in a {} look: {ratio}", if theme.is_dark { "dark" } else { "light" });
                }
            }
        }
    }

    #[test]
    fn colours_a_program_gave_exactly_are_left_alone() {
        let colours = Colours::of(&Theme::dark());
        // Nearly the same colour twice: a picture drawn with characters, say.
        let (text, back) = (Colour::Exact((10, 10, 10)), Colour::Exact((12, 12, 12)));
        assert_eq!(colours.for_text(&Look { colour: text, ..Look::default() }, back), colours.get(text));
        assert_eq!(colours.for_text(&Look { colour: Colour::Named(1), ..Look::default() }, back), colours.named[1]);
        // And text written in the colour of its own background is meant not to be seen.
        assert_eq!(colours.for_text(&Look { colour: Colour::Named(4), ..Look::default() }, Colour::Named(4)), colours.named[4]);
    }

    #[test]
    fn black_is_the_dark_end_and_white_the_light_end_in_both_looks() {
        for theme in looks() {
            let colours = Colours::of(&theme);
            assert!(lightness(colours.named[0]) < 0.05, "black is dark");
            assert!(lightness(colours.named[15]) > 0.7, "bright white is light");
            assert!(lightness(colours.named[7]) > lightness(colours.named[8]), "white is lighter than grey");
            // Every colour is solid, also when the look's own are see-through.
            assert!(colours.named.iter().chain([&colours.text, &colours.back]).all(|colour| colour.a == 1.0));
        }
    }

    #[test]
    fn faint_text_is_fainter() {
        let colours = Colours::of(&Theme::light());
        let plain = colours.for_text(&Look::default(), Colour::Back);
        let faint = colours.for_text(&Look { dim: true, ..Look::default() }, Colour::Back);
        assert_eq!((plain.a, faint.a), (1.0, FAINT));
    }

    #[test]
    fn programs_are_told_the_colours_as_numbers() {
        let palette = Colours::of(&Theme::light()).palette();
        // The built-in light look: a white window, nearly black text.
        assert_eq!(palette.back, (255, 255, 255));
        assert_eq!(palette.text, (0x12, 0x18, 0x26));
        let dark = Colours::of(&Theme::dark()).palette();
        assert_eq!(dark.back, (0x15, 0x1a, 0x22));
        assert_ne!(dark.named[1], dark.named[2]);
    }

    #[test]
    fn contrast_is_measured_the_usual_way() {
        assert!((contrast(gpui::white(), gpui::black()) - 21.0).abs() < 0.01);
        assert!((contrast(gpui::black(), gpui::black()) - 1.0).abs() < 0.01);
        // Text that cannot be read is moved only as far as it takes, and towards the right end.
        let grey: Hsla = gpui::rgb(0x777777).into();
        let on_grey = readable(gpui::rgb(0x808080).into(), grey);
        assert!(contrast(on_grey, grey) >= LEAST_CONTRAST && contrast(on_grey, grey) < 6.0);
        assert!(lightness(readable(gpui::rgb(0x202020).into(), gpui::black())) > lightness(gpui::rgb(0x202020).into()));
        assert!(lightness(readable(gpui::rgb(0xf0f0f0).into(), gpui::white())) < lightness(gpui::rgb(0xf0f0f0).into()));
    }
}
