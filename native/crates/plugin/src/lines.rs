//! Text that arrives in pieces, cut into the lines it is made of.

/// The longest line a plugin may write, in bytes. A program that writes without ever ending
/// its line must not be able to fill the memory.
const LONGEST: usize = 4 * 1024 * 1024;

/// Collects pieces of text and hands out every line that is complete. A message from a plugin
/// is one line, and a piece can end anywhere, also in the middle of a line.
#[derive(Default)]
pub struct Lines {
    open: String,
    /// The line being collected grew too long: the rest of it is thrown away.
    skipping: bool,
    too_long: usize,
}

impl Lines {
    /// Adds a piece and returns the lines that are complete now, without their line ends.
    pub fn push(&mut self, piece: &str) -> Vec<String> {
        let mut lines = Vec::new();
        for part in piece.split_inclusive('\n') {
            let ended = part.ends_with('\n');
            if !self.skipping {
                self.open.push_str(part.trim_end_matches(['\n', '\r']));
                if self.open.len() > LONGEST {
                    self.open.clear();
                    self.skipping = true;
                    self.too_long += 1;
                }
            }
            if ended {
                if !self.skipping {
                    lines.push(std::mem::take(&mut self.open));
                }
                self.skipping = false;
            }
        }
        lines
    }

    /// How many lines were thrown away for being too long.
    pub fn too_long(&self) -> usize {
        self.too_long
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_become_whole_lines() {
        let mut lines = Lines::default();
        assert_eq!(lines.push("{\"status\":"), Vec::<String>::new());
        assert_eq!(lines.push("\"hi\"}\n{\"show\":[]}\n{\"st"), ["{\"status\":\"hi\"}", "{\"show\":[]}"]);
        assert_eq!(lines.push("atus\":\"\"}\r\n"), ["{\"status\":\"\"}"]);
        assert_eq!(lines.push("\n"), [""]);
    }

    #[test]
    fn a_line_without_end_is_thrown_away_and_the_next_one_is_read() {
        let mut lines = Lines::default();
        let piece = "x".repeat(1024 * 1024);
        for _ in 0..6 {
            assert!(lines.push(&piece).is_empty());
        }
        assert_eq!(lines.too_long(), 1);
        assert_eq!(lines.push("still the long one\n{\"status\":\"ok\"}\n"), ["{\"status\":\"ok\"}"]);
    }
}
