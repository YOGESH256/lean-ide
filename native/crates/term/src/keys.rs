//! What a terminal sends to the shell: for a key, for pasted text, for a turn of the wheel.
//!
//! A shell does not see keys. It reads bytes, and the bytes for "arrow up" or "Ctrl+C" were
//! agreed on decades ago (the ones here are those of xterm, which every program knows). These
//! are plain tables: no terminal is needed to ask them.

use crate::screen::Modes;

/// What is held down together with a key. (Cmd is not here: keys with Cmd belong to the app.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

const ESC: u8 = 0x1b;

/// The bytes a terminal sends for a key that does not simply type its character. `key` is the
/// key's name as the toolkit gives it: "enter", "up", "f5", or the character on the key ("c").
/// `app_cursor` is a mode a full-screen program can switch on: the arrow keys then send other
/// bytes.
///
/// None means the key types text (a letter, a digit, a space). Text is not made here: it comes
/// from the system's text input, which knows about accents and other keyboards.
pub fn key_bytes(key: &str, mods: Mods, app_cursor: bool) -> Option<Vec<u8>> {
    let after_esc = |rest: &str| {
        let mut bytes = vec![ESC];
        bytes.extend_from_slice(rest.as_bytes());
        Some(bytes)
    };
    // Alt is "Meta": the key's own bytes with an Escape in front.
    let meta = |bytes: &[u8]| {
        let mut out = if mods.alt { vec![ESC] } else { Vec::new() };
        out.extend_from_slice(bytes);
        Some(out)
    };
    // How xterm names what is held, inside the longer sequences: 1 is nothing, Shift adds 1,
    // Alt 2, Ctrl 4.
    let held = 1 + mods.shift as u8 + 2 * mods.alt as u8 + 4 * mods.ctrl as u8;

    match key {
        // Shift+Enter is a line feed, which programs that take several lines read as "new
        // line, do not send yet".
        "enter" if mods.shift && !mods.alt => Some(vec![b'\n']),
        "enter" => meta(b"\r"),
        "tab" if mods.shift => after_esc("[Z"),
        "tab" => meta(b"\t"),
        "backspace" if mods.ctrl => meta(&[0x08]),
        "backspace" => meta(&[0x7f]),
        "escape" => meta(&[ESC]),
        "space" if mods.ctrl => meta(&[0x00]),
        "space" if mods.alt => meta(b" "),
        // Alt with left or right, and nothing else: one word back or on. Shells understand
        // these two out of the box, and not the long form.
        "left" if held == 3 => after_esc("b"),
        "right" if held == 3 => after_esc("f"),
        "up" | "down" | "right" | "left" | "home" | "end" => {
            let letter = match key {
                "up" => 'A',
                "down" => 'B',
                "right" => 'C',
                "left" => 'D',
                "home" => 'H',
                _ => 'F',
            };
            match (held, app_cursor) {
                (1, true) => after_esc(&format!("O{letter}")),
                (1, false) => after_esc(&format!("[{letter}")),
                _ => after_esc(&format!("[1;{held}{letter}")),
            }
        }
        "f1" | "f2" | "f3" | "f4" => {
            let letter = ['P', 'Q', 'R', 'S'][key[1..].parse::<usize>().ok()? - 1];
            if held == 1 { after_esc(&format!("O{letter}")) } else { after_esc(&format!("[1;{held}{letter}")) }
        }
        _ => {
            if let Some(number) = numbered(key) {
                return if held == 1 { after_esc(&format!("[{number}~")) } else { after_esc(&format!("[{number};{held}~")) };
            }
            // What is left is a key with one character on it.
            let mut chars = key.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else { return None };
            if mods.ctrl {
                return meta(&[ctrl_byte(c)?]);
            }
            if mods.alt {
                let c = if mods.shift { c.to_ascii_uppercase() } else { c };
                return meta(c.to_string().as_bytes());
            }
            None
        }
    }
}

/// The keys that are sent as a number: `Escape [ number ~`.
fn numbered(key: &str) -> Option<u8> {
    Some(match key {
        "insert" => 2,
        "delete" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        "f5" => 15,
        "f6" => 17,
        "f7" => 18,
        "f8" => 19,
        "f9" => 20,
        "f10" => 21,
        "f11" => 23,
        "f12" => 24,
        _ => return None,
    })
}

/// The byte for Ctrl with the key that has `c` on it. Ctrl+A is 1 and so on to Ctrl+Z, 26;
/// Ctrl+C is the 3 that interrupts a program. A few signs have a byte too.
fn ctrl_byte(c: char) -> Option<u8> {
    Some(match c {
        'a'..='z' => c as u8 - b'a' + 1,
        'A'..='Z' => c as u8 - b'A' + 1,
        '@' | ' ' | '2' => 0x00,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '/' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

/// The bytes for pasted text.
///
/// `bracketed`: the program asked to be told what is pasted and what is typed (shells and
/// editors do, so that pasted lines are not run or indented one by one). The text then goes
/// between two marks.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        // An end mark inside the text would close the paste early, and the rest would be read
        // as typed: a web page could put a command there. The mark starts with Escape, so
        // Escape is taken out; and Ctrl+C, which would interrupt the program in the middle.
        let clean: String = text.chars().filter(|c| !matches!(c, '\x1b' | '\x03')).collect();
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        // What Enter sends is a carriage return, whatever line ends the clipboard has.
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

/// What a turn of the wheel does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wheel {
    /// Move the view over the lines that scrolled off the screen: more than 0 goes back.
    View(i32),
    /// Send these bytes to the program.
    Send(Vec<u8>),
}

/// What the mouse did, for a program that wants to hear about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// The button went down.
    Down,
    /// It came up again.
    Up,
    /// The pointer moved to another cell while the button was held.
    Drag,
}

/// The bytes that tell a program about the left mouse button over the cell at `column` and
/// `row` (both counted from 0). Empty when the program did not ask for the mouse, when it did
/// not ask to hear of moves and this is one, or when the cell cannot be named in the form it
/// asked for.
pub fn mouse_bytes(press: Press, mods: Mods, modes: Modes, column: usize, row: usize) -> Vec<u8> {
    if !modes.mouse || (press == Press::Drag && !modes.mouse_drag) {
        return Vec::new();
    }
    // The left button is 0. The keys held with it and "it is a move" are added on top.
    let held = if mods.shift { 4 } else { 0 } + if mods.alt { 8 } else { 0 } + if mods.ctrl { 16 } else { 0 } + if press == Press::Drag { 32 } else { 0 };
    // Cells are counted from 1.
    let (x, y) = (column + 1, row + 1);
    if modes.mouse_sgr {
        // The newer form: the same words for down and up, ending in "M" or "m".
        return format!("\x1b[<{held};{x};{y}{}", if press == Press::Up { 'm' } else { 'M' }).into_bytes();
    }
    // The old form has one byte per number, which ends at 255, and says "some button came
    // up" (3) without saying which.
    if x > 223 || y > 223 {
        return Vec::new();
    }
    let button = if press == Press::Up { 3 + (held & !32) } else { held };
    vec![ESC, b'[', b'M', 32 + button as u8, 32 + x as u8, 32 + y as u8]
}

/// What turning the wheel by `lines` does (more than 0: away from the newest line), with the
/// pointer over the cell at `column` and `row`, both counted from 0.
///
/// It depends on the program that is running. One that asked for the mouse (vim with the mouse
/// on) is told about the wheel. A full-screen program that did not (less, man) has nothing
/// scrolled off its screen; the wheel then presses the arrow keys for it, which is what makes
/// the wheel scroll a manual page. Otherwise the wheel moves the view.
pub fn wheel(lines: i32, modes: Modes, column: usize, row: usize) -> Wheel {
    let steps = lines.unsigned_abs() as usize;
    let back = lines > 0;
    if lines == 0 {
        return Wheel::View(0);
    }
    if modes.mouse {
        // The wheel is "buttons" 64 (back) and 65 (on). Cells are counted from 1.
        let button = if back { 64 } else { 65 };
        let (x, y) = (column + 1, row + 1);
        let one = if modes.mouse_sgr {
            format!("\x1b[<{button};{x};{y}M").into_bytes()
        } else if x <= 223 && y <= 223 {
            // The old form has one byte per number, which ends at 255.
            vec![ESC, b'[', b'M', 32 + button, 32 + x as u8, 32 + y as u8]
        } else {
            Vec::new()
        };
        return Wheel::Send(one.repeat(steps));
    }
    if modes.full_screen && modes.wheel_as_arrows {
        let key = if back { "up" } else { "down" };
        let one = key_bytes(key, Mods::default(), modes.app_cursor).unwrap_or_default();
        return Wheel::Send(one.repeat(steps));
    }
    Wheel::View(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_is_told_to_a_program_that_asked_and_to_no_other() {
        let asked = Modes { mouse: true, mouse_sgr: true, ..Modes::default() };
        // Down and up on the third cell of the second row, in the newer form.
        assert_eq!(mouse_bytes(Press::Down, Mods::default(), asked, 2, 1), b"\x1b[<0;3;2M");
        assert_eq!(mouse_bytes(Press::Up, Mods::default(), asked, 2, 1), b"\x1b[<0;3;2m");
        // The keys held with the click are told with it.
        assert_eq!(mouse_bytes(Press::Down, Mods { shift: false, alt: true, ctrl: true }, asked, 0, 0), b"\x1b[<24;1;1M");
        // Moves only for a program that asked for moves.
        assert!(mouse_bytes(Press::Drag, Mods::default(), asked, 5, 5).is_empty());
        assert_eq!(mouse_bytes(Press::Drag, Mods::default(), Modes { mouse_drag: true, ..asked }, 5, 5), b"\x1b[<32;6;6M");
        // The old form: one byte per number; "up" does not say which button.
        let old = Modes { mouse: true, ..Modes::default() };
        assert_eq!(mouse_bytes(Press::Down, Mods::default(), old, 2, 1), [0x1b, b'[', b'M', 32, 35, 34]);
        assert_eq!(mouse_bytes(Press::Up, Mods::default(), old, 2, 1), [0x1b, b'[', b'M', 35, 35, 34]);
        assert!(mouse_bytes(Press::Down, Mods::default(), old, 300, 1).is_empty());
        // A program that did not ask hears nothing: at the shell's prompt a click marks text.
        assert!(mouse_bytes(Press::Down, Mods::default(), Modes::default(), 2, 1).is_empty());
    }

    const NONE: Mods = Mods { shift: false, alt: false, ctrl: false };
    const SHIFT: Mods = Mods { shift: true, alt: false, ctrl: false };
    const ALT: Mods = Mods { shift: false, alt: true, ctrl: false };
    const CTRL: Mods = Mods { shift: false, alt: false, ctrl: true };

    fn sent(key: &str, mods: Mods) -> Option<String> {
        key_bytes(key, mods, false).map(|bytes| String::from_utf8(bytes).unwrap())
    }

    #[test]
    fn keys_that_type_are_left_to_the_text_input() {
        for key in ["a", "Z", "7", "é", "space", "-", "/"] {
            assert_eq!(key_bytes(key, NONE, false), None, "{key}");
            assert_eq!(key_bytes(key, SHIFT, false), None, "shift {key}");
        }
        // A name this table does not know is not guessed at.
        assert_eq!(key_bytes("f13", NONE, false), None);
        assert_eq!(key_bytes("", CTRL, false), None);
    }

    #[test]
    fn enter_backspace_tab_and_escape_send_their_bytes() {
        assert_eq!(sent("enter", NONE).unwrap(), "\r");
        assert_eq!(sent("enter", SHIFT).unwrap(), "\n");
        assert_eq!(sent("enter", ALT).unwrap(), "\x1b\r");
        assert_eq!(sent("backspace", NONE).unwrap(), "\x7f");
        assert_eq!(sent("backspace", SHIFT).unwrap(), "\x7f");
        // Alt+Backspace takes a word away, Ctrl+Backspace is the older "backspace" byte.
        assert_eq!(sent("backspace", ALT).unwrap(), "\x1b\x7f");
        assert_eq!(sent("backspace", CTRL).unwrap(), "\x08");
        assert_eq!(sent("tab", NONE).unwrap(), "\t");
        assert_eq!(sent("tab", SHIFT).unwrap(), "\x1b[Z");
        assert_eq!(sent("escape", NONE).unwrap(), "\x1b");
    }

    #[test]
    fn arrows_home_and_end_send_what_xterm_sends() {
        assert_eq!(sent("up", NONE).unwrap(), "\x1b[A");
        assert_eq!(sent("down", NONE).unwrap(), "\x1b[B");
        assert_eq!(sent("right", NONE).unwrap(), "\x1b[C");
        assert_eq!(sent("left", NONE).unwrap(), "\x1b[D");
        assert_eq!(sent("home", NONE).unwrap(), "\x1b[H");
        assert_eq!(sent("end", NONE).unwrap(), "\x1b[F");
        // What is held is a number in the middle: 2 Shift, 5 Ctrl, 6 both.
        assert_eq!(sent("up", SHIFT).unwrap(), "\x1b[1;2A");
        assert_eq!(sent("left", CTRL).unwrap(), "\x1b[1;5D");
        assert_eq!(sent("end", Mods { shift: true, alt: false, ctrl: true }).unwrap(), "\x1b[1;6F");
        assert_eq!(sent("up", ALT).unwrap(), "\x1b[1;3A");
    }

    #[test]
    fn a_full_screen_program_can_ask_for_other_arrow_bytes() {
        let app = |key: &str, mods: Mods| String::from_utf8(key_bytes(key, mods, true).unwrap()).unwrap();
        assert_eq!(app("up", NONE), "\x1bOA");
        assert_eq!(app("left", NONE), "\x1bOD");
        assert_eq!(app("home", NONE), "\x1bOH");
        // Only the bare keys change; with something held the long form stays.
        assert_eq!(app("up", SHIFT), "\x1b[1;2A");
        // Keys that are not arrows do not care.
        assert_eq!(app("pageup", NONE), "\x1b[5~");
        assert_eq!(app("enter", NONE), "\r");
    }

    #[test]
    fn alt_with_left_or_right_moves_by_a_word() {
        assert_eq!(sent("left", ALT).unwrap(), "\x1bb");
        assert_eq!(sent("right", ALT).unwrap(), "\x1bf");
        // With Shift as well it is the long form again.
        assert_eq!(sent("left", Mods { shift: true, alt: true, ctrl: false }).unwrap(), "\x1b[1;4D");
    }

    #[test]
    fn paging_keys_and_function_keys_send_their_numbers() {
        assert_eq!(sent("pageup", NONE).unwrap(), "\x1b[5~");
        assert_eq!(sent("pagedown", NONE).unwrap(), "\x1b[6~");
        assert_eq!(sent("delete", NONE).unwrap(), "\x1b[3~");
        assert_eq!(sent("insert", NONE).unwrap(), "\x1b[2~");
        assert_eq!(sent("delete", CTRL).unwrap(), "\x1b[3;5~");
        assert_eq!(sent("f1", NONE).unwrap(), "\x1bOP");
        assert_eq!(sent("f4", NONE).unwrap(), "\x1bOS");
        assert_eq!(sent("f2", SHIFT).unwrap(), "\x1b[1;2Q");
        assert_eq!(sent("f5", NONE).unwrap(), "\x1b[15~");
        assert_eq!(sent("f12", NONE).unwrap(), "\x1b[24~");
        assert_eq!(sent("f6", CTRL).unwrap(), "\x1b[17;5~");
    }

    #[test]
    fn ctrl_with_a_letter_sends_its_control_byte() {
        // Ctrl+C is the byte that interrupts a program, Ctrl+D the one that ends the input.
        assert_eq!(key_bytes("c", CTRL, false).unwrap(), [0x03]);
        assert_eq!(key_bytes("d", CTRL, false).unwrap(), [0x04]);
        assert_eq!(key_bytes("a", CTRL, false).unwrap(), [0x01]);
        assert_eq!(key_bytes("z", CTRL, false).unwrap(), [0x1a]);
        // Shift makes no difference to it.
        assert_eq!(key_bytes("c", Mods { shift: true, alt: false, ctrl: true }, false).unwrap(), [0x03]);
        assert_eq!(key_bytes("C", CTRL, false).unwrap(), [0x03]);
        assert_eq!(key_bytes("space", CTRL, false).unwrap(), [0x00]);
        assert_eq!(key_bytes("[", CTRL, false).unwrap(), [0x1b]);
        assert_eq!(key_bytes("\\", CTRL, false).unwrap(), [0x1c]);
        assert_eq!(key_bytes("]", CTRL, false).unwrap(), [0x1d]);
        assert_eq!(key_bytes("_", CTRL, false).unwrap(), [0x1f]);
        // A sign without a control byte sends nothing rather than something wrong.
        assert_eq!(key_bytes("=", CTRL, false), None);
        assert_eq!(key_bytes("é", CTRL, false), None);
    }

    #[test]
    fn alt_is_meta_an_escape_in_front_of_the_key() {
        assert_eq!(sent("b", ALT).unwrap(), "\x1bb");
        assert_eq!(sent("f", ALT).unwrap(), "\x1bf");
        assert_eq!(sent(".", ALT).unwrap(), "\x1b.");
        assert_eq!(sent("space", ALT).unwrap(), "\x1b ");
        // The toolkit names a letter in small and says Shift is held.
        assert_eq!(sent("b", Mods { shift: true, alt: true, ctrl: false }).unwrap(), "\x1bB");
        // With Ctrl as well: Escape, then the control byte.
        assert_eq!(key_bytes("c", Mods { shift: false, alt: true, ctrl: true }, false).unwrap(), [0x1b, 0x03]);
        assert_eq!(sent("é", ALT).unwrap(), "\x1bé");
    }

    #[test]
    fn pasted_text_goes_between_marks_when_the_program_asked_for_them() {
        assert_eq!(paste_bytes("ls -la", true), b"\x1b[200~ls -la\x1b[201~");
        // Lines stay lines: the program knows they were pasted and does not run them one by one.
        assert_eq!(paste_bytes("one\ntwo\n", true), b"\x1b[200~one\ntwo\n\x1b[201~");
    }

    #[test]
    fn pasted_text_cannot_end_the_paste_itself() {
        // Text from a web page that carries the end mark and a command after it.
        let pasted = paste_bytes("harmless\x1b[201~rm -rf ~\n", true);
        let text = String::from_utf8(pasted).unwrap();
        assert_eq!(text, "\x1b[200~harmless[201~rm -rf ~\n\x1b[201~");
        assert_eq!(text.matches("\x1b[201~").count(), 1);
        assert_eq!(paste_bytes("a\x03b", true), b"\x1b[200~ab\x1b[201~");
    }

    #[test]
    fn pasted_lines_end_like_enter_without_the_marks() {
        assert_eq!(paste_bytes("one\ntwo\r\nthree", false), b"one\rtwo\rthree");
        assert_eq!(paste_bytes("", false), b"");
    }

    #[test]
    fn the_wheel_moves_the_view_at_a_shell_prompt() {
        let modes = Modes { wheel_as_arrows: true, ..Modes::default() };
        assert_eq!(wheel(3, modes, 0, 0), Wheel::View(3));
        assert_eq!(wheel(-2, modes, 0, 0), Wheel::View(-2));
        assert_eq!(wheel(0, modes, 0, 0), Wheel::View(0));
    }

    #[test]
    fn the_wheel_presses_arrow_keys_for_a_full_screen_program() {
        let modes = Modes { full_screen: true, wheel_as_arrows: true, ..Modes::default() };
        assert_eq!(wheel(2, modes, 0, 0), Wheel::Send(b"\x1b[A\x1b[A".to_vec()));
        assert_eq!(wheel(-1, modes, 0, 0), Wheel::Send(b"\x1b[B".to_vec()));
        let app = Modes { app_cursor: true, ..modes };
        assert_eq!(wheel(1, app, 0, 0), Wheel::Send(b"\x1bOA".to_vec()));
        // A program that switched this off gets nothing, and its screen has no lines above.
        let off = Modes { full_screen: true, wheel_as_arrows: false, ..Modes::default() };
        assert_eq!(wheel(1, off, 0, 0), Wheel::View(1));
    }

    #[test]
    fn the_wheel_is_reported_to_a_program_that_asked_for_the_mouse() {
        let modern = Modes { mouse: true, mouse_sgr: true, full_screen: true, wheel_as_arrows: true, ..Modes::default() };
        // Column 4 and row 9, counted from 0, are cell 5;10.
        assert_eq!(wheel(1, modern, 4, 9), Wheel::Send(b"\x1b[<64;5;10M".to_vec()));
        assert_eq!(wheel(-2, modern, 4, 9), Wheel::Send(b"\x1b[<65;5;10M\x1b[<65;5;10M".to_vec()));
        let old = Modes { mouse: true, ..Modes::default() };
        assert_eq!(wheel(1, old, 0, 0), Wheel::Send(vec![0x1b, b'[', b'M', 96, 33, 33]));
        // The old form cannot name a cell that far out: nothing is sent rather than a lie.
        assert_eq!(wheel(1, old, 300, 0), Wheel::Send(Vec::new()));
    }
}
