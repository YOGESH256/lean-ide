//! The way back: where jumps to a definition started.

use std::path::PathBuf;
use text::Pos;

/// How many jumps are remembered. The oldest is forgotten first.
const MOST: usize = 50;

/// A place a jump started from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub path: PathBuf,
    pub pos: Pos,
}

/// The places that jumps started from, the latest last.
#[derive(Debug, Default)]
pub struct Jumps {
    origins: Vec<Origin>,
}

impl Jumps {
    /// Remembers where a jump started.
    pub fn left(&mut self, origin: Origin) {
        self.origins.push(origin);
        if self.origins.len() > MOST {
            self.origins.remove(0);
        }
    }

    /// The place to go back to: where the latest jump started. It is forgotten with that, so
    /// asking again goes back one jump more.
    pub fn back(&mut self) -> Option<Origin> {
        self.origins.pop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(line: usize) -> Origin {
        Origin { path: "/p/a.py".into(), pos: Pos::new(line, 0) }
    }

    #[test]
    fn going_back_takes_the_jumps_in_reverse_and_then_ends() {
        let mut jumps = Jumps::default();
        assert_eq!(jumps.back(), None);
        jumps.left(origin(1));
        jumps.left(origin(2));
        assert_eq!(jumps.back(), Some(origin(2)));
        jumps.left(origin(3));
        assert_eq!((jumps.back(), jumps.back(), jumps.back()), (Some(origin(3)), Some(origin(1)), None));
    }

    #[test]
    fn only_the_latest_fifty_are_kept() {
        let mut jumps = Jumps::default();
        (0..60).for_each(|line| jumps.left(origin(line)));
        let lines: Vec<usize> = std::iter::from_fn(|| jumps.back()).map(|origin| origin.pos.line).collect();
        assert_eq!(lines, (10..60).rev().collect::<Vec<_>>());
    }
}
