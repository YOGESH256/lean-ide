//! What to do when a film that was playing cannot be read any more: try again, or give up.

use std::time::Duration;

/// How long to wait before each new try. There are as many tries as there are pauses. A film
/// often fails for a reason that passes (the Mac slept, the system's decoder was started
/// anew), and the pauses grow to give it time to pass.
pub const PAUSES: &[Duration] = &[Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)];

/// Counts the tries. A film that never gave a frame is no film, and gets none.
///
/// The count begins anew when the film comes further than where it failed. So one that plays
/// for days may fail now and then, and one that is broken in the middle, and fails there each
/// time, is given up.
pub struct Patience {
    pauses: &'static [Duration],
    /// How many tries there were since the film last came further.
    tries: usize,
    /// How many frames there were since the film was started from its beginning.
    frames: usize,
    /// At which frame it failed last; None when it did not, or has come further since.
    failed_at: Option<usize>,
    /// Whether there ever was a frame.
    has_played: bool,
}

impl Patience {
    pub fn new(pauses: &'static [Duration]) -> Self {
        Self { pauses, tries: 0, frames: 0, failed_at: None, has_played: false }
    }

    /// The film gave a frame.
    pub fn frame_came(&mut self) {
        self.has_played = true;
        self.frames += 1;
        if self.failed_at.is_some_and(|failed_at| self.frames > failed_at) {
            self.forget();
        }
    }

    /// The film came to its end, and starts from its beginning.
    pub fn film_ended(&mut self) {
        self.frames = 0;
        self.forget();
    }

    /// The film failed. Returns how long to wait before it is started again from its
    /// beginning, or None when it is to be given up.
    pub fn film_failed(&mut self) -> Option<Duration> {
        if !self.has_played {
            return None;
        }
        // The furthest place counts: a try that fails earlier does not make the next one easier.
        self.failed_at = self.failed_at.max(Some(self.frames));
        self.frames = 0;
        let pause = self.pauses.get(self.tries).copied();
        self.tries += 1;
        pause
    }

    fn forget(&mut self) {
        self.tries = 0;
        self.failed_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A film that gives so many frames and then fails.
    fn plays_then_fails(patience: &mut Patience, frames: usize) -> Option<Duration> {
        for _ in 0..frames {
            patience.frame_came();
        }
        patience.film_failed()
    }

    #[test]
    fn a_file_that_never_gave_a_frame_is_given_up_at_once() {
        assert_eq!(Patience::new(PAUSES).film_failed(), None);
    }

    #[test]
    fn a_film_that_fails_again_and_again_is_tried_three_times() {
        let mut patience = Patience::new(PAUSES);
        // It played, and from then on does not open at all.
        assert_eq!(plays_then_fails(&mut patience, 100), Some(PAUSES[0]));
        assert_eq!(plays_then_fails(&mut patience, 0), Some(PAUSES[1]));
        assert_eq!(plays_then_fails(&mut patience, 0), Some(PAUSES[2]));
        assert_eq!(plays_then_fails(&mut patience, 0), None);
    }

    #[test]
    fn a_film_broken_in_the_middle_is_given_up() {
        let mut patience = Patience::new(PAUSES);
        let pauses: Vec<_> = (0..4).map(|_| plays_then_fails(&mut patience, 50)).collect();
        assert_eq!(pauses, [Some(PAUSES[0]), Some(PAUSES[1]), Some(PAUSES[2]), None]);
    }

    #[test]
    fn a_film_that_comes_further_has_all_its_tries_again() {
        let mut patience = Patience::new(PAUSES);
        // Every time a little further: it is never given up.
        for frames in 1..50 {
            assert_eq!(plays_then_fails(&mut patience, frames), Some(PAUSES[0]));
        }
        // An earlier failure does not count as coming further the next time.
        assert_eq!(plays_then_fails(&mut patience, 10), Some(PAUSES[1]));
        assert_eq!(plays_then_fails(&mut patience, 20), Some(PAUSES[2]));
    }

    #[test]
    fn a_film_that_reached_its_end_has_all_its_tries_again() {
        let mut patience = Patience::new(PAUSES);
        for _ in 0..10 {
            assert_eq!(plays_then_fails(&mut patience, 5), Some(PAUSES[0]));
            (0..5).for_each(|_| patience.frame_came());
            patience.film_ended();
        }
    }
}
