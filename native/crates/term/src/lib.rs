//! A terminal: a shell running in a pseudo-terminal, and the screen it draws on.
//!
//! No screen code here. This crate starts the shell, passes on what is typed, and answers one
//! question: what is on the terminal's screen right now? Drawing the answer is the app's job.
//!
//! What programs write to a terminal is a language of its own: colours, cursor moves, a second
//! screen for full-screen programs such as vim. Understanding it is the work of a terminal
//! emulator. This crate does not contain one. It wraps `alacritty_terminal`, the emulator of
//! Alacritty, and shows nothing of it to the outside, so the rest of the program never depends
//! on it.
//!
//! The parts:
//!
//! - `Terminal` (this file): the running shell. Dropping it stops the shell and everything the
//!   shell started.
//! - `Events` (`mailbox`): what the terminal has to tell: the screen changed, the shell ended.
//! - `Snapshot` (`screen`): the screen at one moment, and how a row is cut up for drawing.
//! - `keys`: the bytes a terminal sends for a key, for pasted text, for a turn of the wheel.

mod keys;
mod mailbox;
mod screen;
#[cfg(unix)]
mod unix;

#[cfg(all(test, unix))]
mod tests;

pub use keys::{Mods, Press, Wheel, key_bytes, mouse_bytes, paste_bytes, wheel};
pub use mailbox::{Event, Events};
pub use screen::{Cell, Colour, Cursor, CursorShape, Fill, Look, Modes, Rgb, Run, Snapshot, fills, runs, selections};

use alacritty_terminal::event::{Event as Told, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Osc52, Term, viewport_to_point};
use alacritty_terminal::tty;
use mailbox::Mailbox;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// How many lines that scrolled off the top are kept to scroll back to.
const HISTORY: usize = 10_000;

/// How large a terminal is: so many columns and rows of cells, each cell so many pixels. (The
/// pixels are for the few programs that ask, to place pictures.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub columns: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Size {
    /// The terminal that fits into `width` by `height` pixels when one cell is `cell_width` by
    /// `cell_height`.
    ///
    /// None when not even the smallest terminal fits (two columns, one row). A block can be
    /// squeezed to nothing for a moment while a window is rearranged; a terminal that
    /// followed it there would break every line into pieces, so it keeps the size it has.
    pub fn fitting(width: f32, height: f32, cell_width: f32, cell_height: f32) -> Option<Size> {
        // No window is this many cells wide or high. The limit is there for sizes that make no
        // sense: every cell takes memory.
        const MOST: f32 = 2_000.0;
        let count = |space: f32, cell: f32| if cell > 0.0 && space.is_finite() { (space / cell).floor().clamp(0.0, MOST) as u16 } else { 0 };
        let pixels = |cell: f32| cell.round().clamp(1.0, 10_000.0) as u16;
        let size = Size { columns: count(width, cell_width), rows: count(height, cell_height), cell_width: pixels(cell_width), cell_height: pixels(cell_height) };
        (size == size.usable()).then_some(size)
    }

    /// At least two columns and one row: the emulator needs two columns to hold a wide
    /// character.
    fn usable(self) -> Size {
        Size { columns: self.columns.max(2), rows: self.rows.max(1), ..self }
    }

    fn for_the_emulator(self) -> WindowSize {
        WindowSize { num_lines: self.rows, num_cols: self.columns, cell_width: self.cell_width, cell_height: self.cell_height }
    }
}

/// The emulator asks for a size in its own words.
struct Grid(Size);

impl Dimensions for Grid {
    fn total_lines(&self) -> usize {
        self.0.rows as usize
    }
    fn screen_lines(&self) -> usize {
        self.0.rows as usize
    }
    fn columns(&self) -> usize {
        self.0.columns as usize
    }
}

/// What to run in a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    /// The folder to start in. None, or a folder that is not there: the folder this program
    /// itself runs in.
    pub dir: Option<PathBuf>,
    /// Variables to set for the program, on top of this program's own.
    pub env: Vec<(String, String)>,
}

impl Launch {
    /// The user's own shell, in `dir` (in the home folder when there is none).
    ///
    /// It is started as a login shell. A program started from the Finder or the Dock has
    /// almost nothing in its environment; a login shell reads the user's start files, so the
    /// PATH and the prompt are what the user has in any other terminal.
    pub fn user_shell(dir: Option<&Path>) -> Launch {
        let named = std::env::var("SHELL").ok();
        let program = shell_program(named.as_deref(), |path| Path::new(path).is_file());
        let dir = dir.map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(PathBuf::from));
        let env = locale_to_set(|name| std::env::var(name).ok()).map(|locale| ("LANG".to_string(), locale.to_string())).into_iter().collect();
        Launch { program, args: vec!["-l".to_string()], dir, env }
    }

    /// One program in place of a shell: a tool that lives in a terminal. `path` is where it
    /// looks for the programs it starts in turn (a git client starts git); the app's own list
    /// can be a short one when the app was started from the Dock.
    pub fn program(program: String, args: Vec<String>, dir: Option<&Path>, path: Option<String>) -> Launch {
        let dir = dir.map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(PathBuf::from));
        let mut env: Vec<(String, String)> = locale_to_set(|name| std::env::var(name).ok()).map(|locale| ("LANG".to_string(), locale.to_string())).into_iter().collect();
        env.extend(path.map(|path| ("PATH".to_string(), path)));
        Launch { program, args, dir, env }
    }
}

/// Which shell to start: the one the user has chosen (`named`, what `$SHELL` says) when it is
/// there, else zsh, else the shell every system has.
fn shell_program(named: Option<&str>, is_there: impl Fn(&str) -> bool) -> String {
    match named {
        Some(named) if !named.is_empty() && is_there(named) => named.to_string(),
        _ if is_there("/bin/zsh") => "/bin/zsh".to_string(),
        _ => "/bin/sh".to_string(),
    }
}

/// The language setting to give the shell when the environment has none (as for a program
/// started from the Finder). Without one a shell takes every letter beyond plain English for
/// several unknown bytes: typing "é" shows as a code, and the cursor ends up in the wrong
/// place. What is set here says nothing but "text is UTF-8". None when the user has a setting.
fn locale_to_set(var: impl Fn(&str) -> Option<String>) -> Option<&'static str> {
    let has_one = ["LC_ALL", "LC_CTYPE", "LANG"].iter().any(|name| var(name).is_some_and(|value| !value.is_empty()));
    // The name every Mac knows, and the one every Linux knows.
    (!has_one).then_some(if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" })
}

/// The colours the terminal is drawn with. Programs can ask for them, and some pick a set of
/// colours for a light or a dark background by the answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    pub text: Rgb,
    pub back: Rgb,
    pub cursor: Rgb,
    /// The sixteen named colours, in the order of `Colour::Named`.
    pub named: [Rgb; 16],
}

impl Palette {
    /// The colour with this number, as the emulator counts them: the named ones, the fixed
    /// ones, then the text, the background and the cursor.
    fn colour(&self, index: usize) -> Option<Rgb> {
        match index {
            0..=15 => Some(self.named[index]),
            16..=255 => Some(screen::fixed_colour(index as u8)),
            256 => Some(self.text),
            257 => Some(self.back),
            258 => Some(self.cursor),
            _ => None,
        }
    }
}

/// How much of the text is marked when the mouse is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marking {
    /// From character to character.
    Characters,
    /// Whole words (a double click).
    Words,
    /// Whole lines (a triple click).
    Lines,
}

/// What the terminal's own threads share with its handle.
struct Shared {
    mailbox: Arc<Mailbox>,
    /// The way to write to the shell. It exists only once the reading thread does.
    to_shell: OnceLock<EventLoopSender>,
    size: Mutex<Size>,
    palette: Mutex<Palette>,
}

impl Shared {
    /// Answers a question the program asked the terminal (where is the cursor, what colour is
    /// the background). The answer is read by the program like something typed.
    fn answer(&self, text: String) {
        if let Some(to_shell) = self.to_shell.get().filter(|_| !text.is_empty()) {
            let _ = to_shell.send(Msg::Input(text.into_bytes().into()));
        }
    }
}

impl Drop for Shared {
    /// The handle and the threads are all gone: no news will come any more.
    fn drop(&mut self) {
        self.mailbox.close();
    }
}

/// What the emulator tells is taken here, on whichever thread it tells it.
struct Listener {
    shared: Arc<Shared>,
    /// Only the reading thread's listener has one: see `ReadingEnds`.
    _reading: Option<ReadingEnds>,
}

/// Held by the thread that reads what the shell prints, and dropped when that thread ends.
///
/// Normally the thread ends because the shell has ended, and has said so. Should it ever end
/// without a word (the system refusing to read, say), the shell can be neither read nor typed
/// to any more. That is an end too, and this tells it: a terminal must not sit there looking
/// alive.
struct ReadingEnds(Arc<Mailbox>);

impl Drop for ReadingEnds {
    fn drop(&mut self) {
        self.0.post(|letters| {
            letters.ended.get_or_insert(None);
        });
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Told) {
        let shared = &self.shared;
        match event {
            Told::Wakeup => shared.mailbox.post(|letters| letters.changed = true),
            Told::Title(title) => shared.mailbox.post(|letters| letters.title = Some(Some(title))),
            Told::ResetTitle => shared.mailbox.post(|letters| letters.title = Some(None)),
            Told::Bell => shared.mailbox.post(|letters| letters.bell = true),
            Told::ChildExit(status) => shared.mailbox.post(|letters| letters.ended = Some(status.code())),
            // The reading has stopped. The shell's end was normally told just before; if it
            // was not, this is the end all the same.
            Told::Exit => shared.mailbox.post(|letters| {
                letters.ended.get_or_insert(None);
            }),
            Told::PtyWrite(text) => shared.answer(text),
            Told::ColorRequest(index, format) => {
                let palette = *shared.palette.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some((r, g, b)) = palette.colour(index) {
                    shared.answer(format(alacritty_terminal::vte::ansi::Rgb { r, g, b }));
                }
            }
            Told::TextAreaSizeRequest(format) => {
                let size = *shared.size.lock().unwrap_or_else(PoisonError::into_inner);
                shared.answer(format(size.for_the_emulator()));
            }
            // A program in the terminal may neither read nor set the clipboard. The shape of
            // the mouse pointer and a blinking cursor are for the app to decide.
            Told::ClipboardStore(..) | Told::ClipboardLoad(..) | Told::MouseCursorDirty | Told::CursorBlinkingChange => {}
        }
    }
}

/// A shell running in a pseudo-terminal. Dropping it stops the shell and everything the shell
/// started.
pub struct Terminal {
    term: Arc<FairMutex<Term<Listener>>>,
    shared: Arc<Shared>,
    to_shell: EventLoopSender,
    size: Size,
    #[cfg(unix)]
    tty: unix::Tty,
}

impl Terminal {
    /// Starts `launch` in a new pseudo-terminal of the given size. The second value is where
    /// the terminal leaves its news.
    pub fn start(launch: &Launch, size: Size) -> Result<(Terminal, Events), String> {
        let size = size.usable();
        if !Path::new(&launch.program).is_file() {
            return Err(format!("{} is not there", launch.program));
        }
        let failed = |err: std::io::Error| {
            let why = match err.kind() {
                std::io::ErrorKind::NotFound => "it is not there".to_string(),
                std::io::ErrorKind::PermissionDenied => "it is not allowed to run".to_string(),
                _ => err.to_string(),
            };
            format!("{} could not be started: {why}", launch.program)
        };

        let mailbox = Arc::new(Mailbox::default());
        let shared = Arc::new(Shared { mailbox: mailbox.clone(), to_shell: OnceLock::new(), size: Mutex::new(size), palette: Mutex::new(Palette::default()) });

        let mut env: std::collections::HashMap<String, String> = launch.env.iter().cloned().collect();
        // What this terminal can do, in the words programs look up. "xterm-256color" is known
        // on every system; the emulator speaks it, with all the colours.
        env.entry("TERM".to_string()).or_insert_with(|| "xterm-256color".to_string());
        env.entry("COLORTERM".to_string()).or_insert_with(|| "truecolor".to_string());
        let options = tty::Options {
            shell: Some(tty::Shell::new(launch.program.clone(), launch.args.clone())),
            // A folder that is not there any more (the project was moved or deleted, its disk
            // taken out) must not keep the shell from starting: without one, the shell starts
            // in the person's home folder, or where the app itself is.
            working_directory: launch.dir.clone().filter(|dir| dir.is_dir()).or_else(|| std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_dir())),
            // What the shell printed last is still read after it has ended: its goodbye, or
            // the reason it could not start.
            drain_on_exit: true,
            env,
            ..Default::default()
        };
        // One at a time. Opening a pseudo-terminal asks the system for its name, and on some
        // systems that answer lives in one shared place: two threads opening at the same
        // moment could each be handed the other's terminal.
        static OPENING: Mutex<()> = Mutex::new(());
        let pty = {
            let _one_at_a_time = OPENING.lock().unwrap_or_else(PoisonError::into_inner);
            tty::new(&options, size.for_the_emulator(), 0).map_err(failed)?
        };
        #[cfg(unix)]
        let tty = unix::Tty::of(&pty).map_err(failed)?;

        // Programs may not put text on the clipboard behind the user's back.
        let config = Config { scrolling_history: HISTORY, osc52: Osc52::Disabled, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &Grid(size), Listener { shared: shared.clone(), _reading: None })));
        let for_reading = Listener { shared: shared.clone(), _reading: Some(ReadingEnds(mailbox.clone())) };
        let reading = EventLoop::new(term.clone(), for_reading, pty, options.drain_on_exit, false).map_err(failed)?;
        let to_shell = reading.channel();
        let _ = shared.to_shell.set(to_shell.clone());
        // A thread of its own reads what the shell prints and keeps the screen up to date. It
        // ends with the shell, or when this handle is dropped; nobody waits for it.
        drop(reading.spawn());

        Ok((
            Terminal {
                term,
                shared,
                to_shell,
                size,
                #[cfg(unix)]
                tty,
            },
            Events { mailbox },
        ))
    }

    /// Sends bytes to the shell, as if typed: what `key_bytes` and `paste_bytes` give, or
    /// text. Typing brings the newest line back into view and ends a marking, as in every
    /// terminal.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        // Nothing at all must not be sent: the reading thread would wait for it for ever.
        if bytes.is_empty() {
            return;
        }
        {
            let mut term = self.term.lock();
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
        }
        let _ = self.to_shell.send(Msg::Input(bytes));
    }

    /// Ctrl+C: asks the program in front to stop what it is doing.
    pub fn interrupt(&self) {
        self.write(vec![0x03]);
    }

    /// Gives the terminal a new size. The program in it is told, and draws itself anew.
    pub fn resize(&mut self, size: Size) {
        let size = size.usable();
        if size == self.size {
            return;
        }
        self.size = size;
        *self.shared.size.lock().unwrap_or_else(PoisonError::into_inner) = size;
        // The screen first, then the program: what it draws in answer finds the new size.
        self.term.lock().resize(Grid(size));
        let _ = self.to_shell.send(Msg::Resize(size.for_the_emulator()));
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// What is on the screen right now.
    pub fn snapshot(&self) -> Snapshot {
        screen::snapshot(&self.term.lock())
    }

    /// What the program in the terminal has switched on.
    pub fn modes(&self) -> Modes {
        Modes::of(*self.term.lock().mode())
    }

    /// Moves the view over the lines that scrolled off the screen: more than 0 goes back,
    /// less than 0 towards the newest line. It stops at either end. While the view shows the
    /// newest line, new output keeps it there; moved back, it stays on the lines it shows.
    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    /// The wheel was turned by `lines` (more than 0: back) over the cell at `column`, `row`.
    /// What that does depends on the program in the terminal: see `wheel`.
    pub fn wheel(&self, lines: i32, column: usize, row: usize) {
        // A pointer just outside the cells means the nearest cell: a program is never told
        // of a cell that does not exist.
        let (column, row) = (column.min(self.size.columns as usize - 1), row.min(self.size.rows as usize - 1));
        match wheel(lines, self.modes(), column, row) {
            Wheel::View(lines) => self.scroll(lines),
            // Not `write`: the wheel is no typing, and must not move the view to the end.
            Wheel::Send(bytes) if !bytes.is_empty() => {
                let _ = self.to_shell.send(Msg::Input(bytes.into()));
            }
            Wheel::Send(_) => {}
        }
    }

    /// The left mouse button over the cell at `column`, `row`, for a program that asked to
    /// hear about the mouse. Returns whether the program was told: when it was not, the click
    /// is the terminal's own (it marks text).
    pub fn mouse(&self, press: Press, mods: Mods, column: usize, row: usize) -> bool {
        let (column, row) = (column.min(self.size.columns as usize - 1), row.min(self.size.rows as usize - 1));
        let bytes = mouse_bytes(press, mods, self.modes(), column, row);
        if bytes.is_empty() {
            return false;
        }
        // Not `write`: a click is no typing, and must not move the view to the end.
        let _ = self.to_shell.send(Msg::Input(bytes.into()));
        true
    }

    /// Whether a program other than the shell itself is in front: the shell has started
    /// something and waits for it. False at the shell's prompt, and once the shell has ended.
    pub fn is_busy(&self) -> bool {
        #[cfg(unix)]
        return !self.shared.mailbox.has_ended() && !self.tty.shell_is_in_front();
        // On other systems it cannot be told cheaply; nothing is claimed.
        #[cfg(not(unix))]
        false
    }

    /// Tells the terminal which colours it is drawn with, for programs that ask.
    pub fn set_palette(&self, palette: Palette) {
        *self.shared.palette.lock().unwrap_or_else(PoisonError::into_inner) = palette;
    }

    /// Starts marking text at the cell at `column`, `row` (counted from 0, from the top of
    /// what is shown). `right_half` says the pointer is in the right half of that cell, which
    /// decides whether the cell itself is in or out.
    pub fn mark_from(&self, column: usize, row: usize, right_half: bool, marking: Marking) {
        let mut term = self.term.lock();
        let kind = match marking {
            Marking::Characters => SelectionType::Simple,
            Marking::Words => SelectionType::Semantic,
            Marking::Lines => SelectionType::Lines,
        };
        let (point, side) = place(&term, column, row, right_half);
        term.selection = Some(Selection::new(kind, point, side));
    }

    /// Stretches the marking to the cell at `column`, `row`.
    pub fn mark_to(&self, column: usize, row: usize, right_half: bool) {
        let mut term = self.term.lock();
        let (point, side) = place(&term, column, row, right_half);
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, side);
        }
    }

    /// The marked text; None when nothing is marked.
    pub fn marked_text(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|text| !text.is_empty())
    }

    pub fn unmark(&self) {
        self.term.lock().selection = None;
    }
}

/// A cell of what is shown, as the place the emulator knows it by.
fn place(term: &Term<Listener>, column: usize, row: usize, right_half: bool) -> (Point, Side) {
    let column = column.min(term.columns().saturating_sub(1));
    let row = row.min(term.screen_lines().saturating_sub(1));
    let point = viewport_to_point(term.grid().display_offset(), Point::new(row, Column(column)));
    (point, if right_half { Side::Right } else { Side::Left })
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // Nothing the shell started is left running.
        #[cfg(unix)]
        self.tty.clear(|| self.shared.mailbox.has_ended());
        // The reading thread ends, and lets go of the pseudo-terminal.
        let _ = self.to_shell.send(Msg::Shutdown);
    }
}
