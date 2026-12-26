//! Which frame of a film is shown at which moment. Times are in seconds.

use std::collections::VecDeque;

/// The most decoded frames that wait for their turn. Four are more than a tenth of a second of
/// an ordinary film: enough to open the file again at its end without a stop, and little
/// memory (a frame of 1920 by 1080 pixels takes 3 MB).
pub const MOST_WAITING: usize = 4;

/// When the film was last looked at longer ago than this, it stood still in between (its
/// window was not drawn). It goes on where it was instead of jumping ahead. So whoever plays
/// a film looks at it more often than this, also when its next frame is further away.
pub const LONGEST_STEP: f64 = 0.25;

/// How long a frame is taken to last when the file does not say and nothing else tells.
const USUAL_FRAME: f64 = 1.0 / 30.0;

/// Puts the frames of a film that is played over and over onto one line of time that never
/// goes back. A film of two seconds has its first frame at 0, then again at 2, at 4, and so on.
#[derive(Default)]
pub struct Reel {
    /// Where on the line this pass through the film begins.
    begins: f64,
    /// The time the file gives the first frame of this pass. It is not always 0.
    first: Option<f64>,
    /// Where on the line the last frame seen starts, and where it ends.
    last: f64,
    ends: f64,
    /// How many frames this pass has had.
    frames: usize,
}

impl Reel {
    /// Where on the line a frame belongs that the file has at the time `at`. `lasts` is how
    /// long the file says it is shown, when it says so.
    pub fn place(&mut self, at: f64, lasts: Option<f64>) -> f64 {
        let first = *self.first.get_or_insert(at);
        let placed = self.begins + (at - first).max(0.0);
        // A frame that does not say how long it lasts is taken to last as long as the one before.
        let guess = if self.frames > 0 && placed > self.last { placed - self.last } else { USUAL_FRAME };
        let lasts = lasts.filter(|lasts| *lasts > 0.0).unwrap_or(guess);
        self.last = placed;
        self.ends = placed + lasts;
        self.frames += 1;
        placed
    }

    /// The film has ended and starts again: the next frame follows on the last one. Returns
    /// how many frames there were in the pass that ended.
    pub fn start_again(&mut self) -> usize {
        self.begins = self.ends;
        self.first = None;
        std::mem::take(&mut self.frames)
    }
}

/// The frames that wait for their turn, and the one that is shown.
pub struct Queue<F> {
    waiting: VecDeque<(f64, F)>,
    showing: Option<F>,
    /// How many frames have been shown so far. Two looks that give the same number saw the
    /// same frame.
    number: u64,
    /// How far the film has been played, on the line of time that `Reel` makes.
    moment: f64,
    /// When the film was last looked at.
    looked: Option<f64>,
}

impl<F> Default for Queue<F> {
    fn default() -> Self {
        Self { waiting: VecDeque::new(), showing: None, number: 0, moment: 0.0, looked: None }
    }
}

impl<F> Queue<F> {
    /// Whether there is room for one more frame.
    pub fn has_room(&self) -> bool {
        self.waiting.len() < MOST_WAITING
    }

    /// How many frames wait.
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    /// Adds a frame that is due at `at`. Only when there is room: a frame too many is dropped.
    pub fn add(&mut self, at: f64, frame: F) {
        if self.has_room() {
            self.waiting.push_back((at, frame));
        }
    }

    /// Plays the film up to `now` (seconds on any clock that only goes forward), or leaves it
    /// where it is when it is not `playing`. The first frame is shown in both cases, so that a
    /// film that stands still is a picture and not a hole.
    pub fn play_to(&mut self, now: f64, playing: bool) {
        let passed = self.looked.map_or(0.0, |looked| (now - looked).clamp(0.0, LONGEST_STEP));
        self.looked = Some(now);
        if self.showing.is_none() {
            // Time begins with the first frame, however long it took to open the file.
            if let Some((at, frame)) = self.waiting.pop_front() {
                self.moment = at;
                self.show(frame);
            }
            return;
        }
        // With nothing waiting the decoder is behind. The film then waits for it: running on
        // would only mean a rush through many frames later.
        if !playing || self.waiting.is_empty() {
            return;
        }
        self.moment += passed;
        // Frames whose time has passed already are skipped: only the last one due is shown.
        while self.waiting.front().is_some_and(|(at, _)| *at <= self.moment) {
            if let Some((_, frame)) = self.waiting.pop_front() {
                self.show(frame);
            }
        }
    }

    /// How many seconds after `now` the next frame is due; 0 when it is due already. None when
    /// that cannot be said, because no frame waits: the decoder has not brought one yet.
    pub fn next_in(&self, now: f64) -> Option<f64> {
        let (at, _) = self.waiting.front()?;
        if self.showing.is_none() {
            return Some(0.0);
        }
        // The film has been played to `moment`, and that was when it was looked at last.
        let since = self.looked.map_or(0.0, |looked| now - looked);
        Some((at - self.moment - since).max(0.0))
    }

    fn show(&mut self, frame: F) {
        self.showing = Some(frame);
        self.number += 1;
    }

    /// The frame that is shown and its number; None before the first one is there.
    pub fn showing(&self) -> Option<(u64, &F)> {
        self.showing.as_ref().map(|frame| (self.number, frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A queue filled with frames named 0, 1, 2, 3, a tenth of a second apart, with frame 0
    /// shown at the moment 100.
    fn started() -> Queue<usize> {
        let mut queue = Queue::default();
        for index in 0..MOST_WAITING {
            queue.add(index as f64 * 0.1, index);
        }
        queue.play_to(100.0, true);
        queue
    }

    fn shown(queue: &Queue<usize>) -> Option<usize> {
        queue.showing().map(|(_, frame)| *frame)
    }

    #[test]
    fn each_frame_is_shown_when_it_is_due() {
        let mut queue = started();
        assert_eq!(shown(&queue), Some(0));
        queue.play_to(100.05, true);
        assert_eq!(shown(&queue), Some(0));
        queue.play_to(100.11, true);
        assert_eq!(shown(&queue), Some(1));
        // Two frames are due at once: the later one is shown.
        queue.play_to(100.32, true);
        assert_eq!(shown(&queue), Some(3));
    }

    #[test]
    fn the_number_says_whether_another_frame_is_shown() {
        let mut queue = started();
        let number = |queue: &Queue<usize>| queue.showing().map(|(number, _)| number);
        let first = number(&queue);
        queue.play_to(100.05, true);
        assert_eq!(number(&queue), first);
        queue.play_to(100.11, true);
        assert_ne!(number(&queue), first);
    }

    #[test]
    fn a_film_that_does_not_play_shows_its_first_frame_and_stays_there() {
        let mut queue = Queue::default();
        queue.play_to(5.0, false);
        assert_eq!(shown(&queue), None);
        queue.add(0.0, 0);
        queue.add(0.1, 1);
        queue.play_to(6.0, false);
        queue.play_to(7.0, false);
        assert_eq!(shown(&queue), Some(0));
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn after_a_pause_the_film_goes_on_where_it_was() {
        let mut queue = started();
        // Not playing for an hour, but still drawn now and then.
        queue.play_to(100.01, false);
        queue.play_to(3700.0, false);
        queue.play_to(3700.05, true);
        assert_eq!(shown(&queue), Some(0));
        // Not drawn at all for an hour: at most a quarter of a second passes.
        queue.play_to(7300.0, true);
        assert!((queue.moment - (0.05 + LONGEST_STEP)).abs() < 1e-9, "{}", queue.moment);
    }

    #[test]
    fn a_film_waits_for_a_decoder_that_is_behind() {
        let mut queue = started();
        queue.play_to(100.2, true);
        queue.play_to(100.4, true);
        assert_eq!((shown(&queue), queue.len()), (Some(3), 0));
        // Nothing comes for a while; then the next frames do. They are not rushed through.
        for step in 0..20 {
            queue.play_to(100.4 + step as f64 * 0.1, true);
        }
        queue.add(0.45, 4);
        queue.add(0.55, 5);
        queue.play_to(102.36, true);
        assert_eq!(shown(&queue), Some(4));
    }

    #[test]
    fn it_is_known_how_long_the_next_frame_is_away() {
        // Nothing decoded yet: nobody knows.
        let mut queue = Queue::default();
        assert_eq!(queue.next_in(100.0), None);
        // The first frame is due as soon as it is there.
        queue.add(0.0, 0);
        assert_eq!(queue.next_in(100.0), Some(0.0));
        let queue = started();
        let is_away = |now: f64, seconds: f64| (queue.next_in(now).unwrap() - seconds).abs() < 1e-9;
        assert!(is_away(100.0, 0.1) && is_away(100.04, 0.06));
        // Its time has passed: at once, not at some time in the past.
        assert_eq!(queue.next_in(100.5), Some(0.0));
    }

    #[test]
    fn a_film_looked_at_only_when_a_frame_is_due_shows_every_frame() {
        let mut queue = started();
        let (mut now, mut seen) = (100.0, vec![0]);
        while let Some(pause) = queue.next_in(now) {
            now += pause + 1e-6;
            queue.play_to(now, true);
            seen.extend(shown(&queue));
        }
        assert_eq!(seen, [0, 1, 2, 3]);
        assert!((now - 100.3).abs() < 0.001, "{now}");
    }

    #[test]
    fn the_queue_never_grows_past_its_limit() {
        let mut queue = Queue::default();
        for index in 0..100 {
            queue.add(index as f64, index);
            assert!(queue.len() <= MOST_WAITING);
        }
        assert!(!queue.has_room());
    }

    #[test]
    fn a_film_that_starts_again_follows_on_its_own_end() {
        let mut reel = Reel::default();
        // Three frames, a second and a half in all. The file's own times begin at 7.
        assert_eq!([reel.place(7.0, Some(0.5)), reel.place(7.5, Some(0.5)), reel.place(8.0, Some(0.5))], [0.0, 0.5, 1.0]);
        assert_eq!(reel.start_again(), 3);
        assert_eq!([reel.place(7.0, Some(0.5)), reel.place(7.5, Some(0.5))], [1.5, 2.0]);
        assert_eq!(reel.start_again(), 2);
        assert_eq!(reel.place(7.0, Some(0.5)), 2.5);
    }

    #[test]
    fn a_last_frame_without_a_length_lasts_as_long_as_the_one_before() {
        let mut reel = Reel::default();
        reel.place(0.0, None);
        reel.place(0.25, None);
        reel.start_again();
        assert_eq!(reel.place(0.0, None), 0.5);
        // Even a film of one frame without a length moves time forward.
        let mut single = Reel::default();
        single.place(0.0, None);
        single.start_again();
        assert!(single.place(0.0, None) > 0.0);
    }
}
