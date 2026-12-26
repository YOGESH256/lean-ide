//! A film that is being played: the thread that takes the frames out of the file, and the
//! short queue between that thread and whoever draws.

use crate::pacing::{Queue, Reel};
use crate::patience::{PAUSES, Patience};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// One frame as it was taken out of a file.
pub struct Taken<F> {
    pub frame: F,
    /// When the file says it is shown, in seconds.
    pub at: f64,
    /// How long it is shown, in seconds, when the file says so.
    pub lasts: Option<f64>,
}

/// Where the frames come from. The real one reads a file (`mac.rs`); tests make frames up.
/// The errors are words for the person who wrote the template.
pub trait Source {
    type Frame;

    /// Goes to the beginning of the film. Called before the first frame and at every new start.
    fn rewind(&mut self) -> Result<(), String>;

    /// The next frame, or None at the end of the film.
    fn next(&mut self) -> Result<Option<Taken<Self::Frame>>, String>;
}

/// What the thread and the window share.
struct Shared<F> {
    state: Mutex<State<F>>,
    /// Wakes the thread: there is room in the queue again, or the film is closed.
    wake: Condvar,
}

struct State<F> {
    queue: Queue<F>,
    /// Why the film cannot be played, when it cannot.
    problem: Option<String>,
    /// Nobody wants the film any more: the thread ends.
    closed: bool,
}

impl<F> Shared<F> {
    /// The state, for a moment. (A thread that broke down while it held the state leaves
    /// nothing half done in it, so the state is used on.)
    fn state(&self) -> MutexGuard<'_, State<F>> {
        self.state.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    /// Lets a time pass, but no longer than until the film is closed. Returns whether it is.
    fn is_closed_within(&self, time: Duration) -> bool {
        let waited = self.wake.wait_timeout_while(self.state(), time, |state| !state.closed);
        waited.unwrap_or_else(|broken| broken.into_inner()).0.closed
    }
}

/// A film that is being played. Dropping it stops its thread and lets go of its frames.
pub struct Player<F> {
    shared: Arc<Shared<F>>,
    /// The film's thread; None when the system could not start one.
    thread: Option<JoinHandle<()>>,
}

impl<F: Clone + Send + 'static> Player<F> {
    /// Starts to play what `open` opens. Opening happens on the film's own thread, because it
    /// takes a moment and the window must not wait; a film that cannot be opened says so in
    /// `problem` afterwards. A film that fails after it has played is opened again.
    pub fn start<S: Source<Frame = F>>(open: impl Fn() -> Result<S, String> + Send + 'static) -> Self {
        Self::start_with(open, Patience::new(PAUSES))
    }

    /// The same with a patience of one's own: tests do not want to wait for seconds.
    fn start_with<S: Source<Frame = F>>(open: impl Fn() -> Result<S, String> + Send + 'static, patience: Patience) -> Self {
        let shared = Arc::new(Shared { state: Mutex::new(State { queue: Queue::default(), problem: None, closed: false }), wake: Condvar::new() });
        let thread_side = shared.clone();
        let thread = std::thread::Builder::new().name("film".into()).spawn(move || {
            if let Err(why) = run(open, &thread_side, patience) {
                thread_side.state().problem = Some(why);
            }
        });
        if thread.is_err() {
            shared.state().problem = Some("the system has no room for another thread".into());
        }
        Self { shared, thread: thread.ok() }
    }

    /// Plays the film up to `now` and returns the frame to show with its number, or None
    /// before the first one is there. The same number twice means the same frame. A film that
    /// is not `playing` stays on the frame it is at.
    pub fn look(&self, now: f64, playing: bool) -> Option<(u64, F)> {
        let mut state = self.shared.state();
        state.queue.play_to(now, playing);
        let showing = state.queue.showing().map(|(number, frame)| (number, frame.clone()));
        if state.queue.has_room() {
            self.shared.wake.notify_one();
        }
        showing
    }

    /// How many seconds after `now` the next frame is due, on the clock that `look` is given.
    /// None while the next frame is not decoded yet.
    pub fn next_in(&self, now: f64) -> Option<f64> {
        self.shared.state().queue.next_in(now)
    }

    /// Whether a frame can be shown now that the film has got one.
    pub fn has_picture(&self) -> bool {
        let state = self.shared.state();
        state.queue.showing().is_some() || state.queue.len() > 0
    }

    /// Whether another frame may still come. Not when the film's thread has ended (after the
    /// one frame of a still film, or because the film failed) and no frame is left waiting.
    pub fn has_more(&self) -> bool {
        // Asked in this order: a thread that has ended adds nothing to the queue afterwards.
        let has_ended = self.thread.as_ref().is_none_or(|thread| thread.is_finished());
        !has_ended || self.waiting() > 0
    }

    /// How many frames wait for their turn: never more than `MOST_WAITING`.
    pub fn waiting(&self) -> usize {
        self.shared.state().queue.len()
    }

    /// Why the film cannot be played, in words; None while nothing is wrong.
    pub fn problem(&self) -> Option<String> {
        self.shared.state().problem.clone()
    }
}

impl<F> Drop for Player<F> {
    fn drop(&mut self) {
        self.shared.state().closed = true;
        self.shared.wake.notify_all();
    }
}

/// The work of a film's thread: opens the film and plays it until it is closed. A film that
/// fails after it has played is opened anew, a few times (see `patience.rs`); the error is the
/// reason of the last failure.
fn run<S: Source>(open: impl Fn() -> Result<S, String>, shared: &Shared<S::Frame>, mut patience: Patience) -> Result<(), String> {
    let mut reel = Reel::default();
    loop {
        let Err(why) = open().and_then(|source| fill(source, shared, &mut reel, &mut patience)) else {
            return Ok(());
        };
        let Some(pause) = patience.film_failed() else { return Err(why) };
        reel.start_again();
        if shared.is_closed_within(pause) {
            return Ok(());
        }
    }
}

/// Keeps the queue full, from the first frame of the film to the last and then from the first
/// again, until the film is closed or fails.
fn fill<S: Source>(mut source: S, shared: &Shared<S::Frame>, reel: &mut Reel, patience: &mut Patience) -> Result<(), String> {
    loop {
        source.rewind()?;
        while let Some(taken) = source.next()? {
            patience.frame_came();
            let at = reel.place(taken.at, taken.lasts);
            let mut state = shared.state();
            while !state.queue.has_room() && !state.closed {
                state = shared.wake.wait(state).unwrap_or_else(|broken| broken.into_inner());
            }
            if state.closed {
                return Ok(());
            }
            state.queue.add(at, taken.frame);
        }
        match reel.start_again() {
            0 => return Err("there is no picture in it".into()),
            // A film of a single frame is a picture. There is nothing to play again.
            1 => return Ok(()),
            _ => patience.film_ended(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    /// A made-up film: its frames are the numbers from 0, a tenth of a second apart. It counts
    /// the frames that were taken out of it.
    struct Numbers {
        frames: usize,
        next: usize,
        taken: Arc<AtomicUsize>,
    }

    impl Source for Numbers {
        type Frame = usize;

        fn rewind(&mut self) -> Result<(), String> {
            self.next = 0;
            Ok(())
        }

        fn next(&mut self) -> Result<Option<Taken<usize>>, String> {
            if self.next == self.frames {
                return Ok(None);
            }
            let frame = self.next;
            self.next += 1;
            self.taken.fetch_add(1, Ordering::SeqCst);
            Ok(Some(Taken { frame, at: frame as f64 * 0.1, lasts: Some(0.1) }))
        }
    }

    /// A player of a made-up film with so many frames, and the count of the frames taken.
    fn play_numbers(frames: usize) -> (Player<usize>, Arc<AtomicUsize>) {
        let taken = Arc::new(AtomicUsize::new(0));
        let count = taken.clone();
        (Player::start(move || Ok(Numbers { frames, next: 0, taken: count.clone() })), taken)
    }

    /// Waits until something is true; fails the test when it does not become true in time.
    fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
        let start = Instant::now();
        while !is_so() {
            assert!(start.elapsed() < Duration::from_secs(10), "waited too long: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Whether the thread has filled the queue again.
    fn is_full(player: &Player<usize>) -> bool {
        !player.shared.state().queue.has_room()
    }

    #[test]
    fn a_film_plays_over_and_over_without_a_gap() {
        let (player, _) = play_numbers(3);
        let mut seen = Vec::new();
        // A look every tenth of a second, a little after each frame is due.
        for step in 0..9 {
            wait_until("a full queue", || is_full(&player));
            seen.push(player.look(50.0 + step as f64 * 0.1001, true).unwrap().1);
        }
        assert_eq!(seen, [0, 1, 2, 0, 1, 2, 0, 1, 2]);
    }

    #[test]
    fn a_film_nobody_looks_at_is_not_decoded_further() {
        let (player, taken) = play_numbers(1000);
        wait_until("a full queue", || is_full(&player));
        std::thread::sleep(Duration::from_millis(50));
        // The queue, and the one frame the thread holds in its hand while it waits.
        assert_eq!(taken.load(Ordering::SeqCst), crate::MOST_WAITING + 1);
        // Looked at without playing, only the first frame leaves the queue.
        for step in 0..100 {
            assert_eq!(player.look(step as f64, false).unwrap().1, 0);
        }
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(taken.load(Ordering::SeqCst), crate::MOST_WAITING + 2);
    }

    #[test]
    fn a_film_of_one_frame_is_read_once() {
        let (player, taken) = play_numbers(1);
        wait_until("the frame", || player.has_picture());
        for step in 0..50 {
            assert_eq!(player.look(step as f64 * 0.1, true), Some((1, 0)));
        }
        wait_until("the end of the thread", || Arc::strong_count(&player.shared) == 1);
        assert_eq!(taken.load(Ordering::SeqCst), 1);
        assert_eq!(player.problem(), None);
    }

    #[test]
    fn a_film_that_cannot_be_opened_or_is_empty_says_why() {
        let broken = Player::<usize>::start(|| Err::<Numbers, _>("no such luck".into()));
        wait_until("the problem", || broken.problem().is_some());
        assert_eq!(broken.problem().unwrap(), "no such luck");
        assert!(!broken.has_picture() && broken.look(0.0, true).is_none());
        let (empty, _) = play_numbers(0);
        wait_until("the problem", || empty.problem().is_some());
    }

    /// Tries again at once: three times, like the real one.
    const AT_ONCE: &[Duration] = &[Duration::ZERO; 3];

    /// A made-up film of ten frames whose reading fails after `good` of them while there are
    /// `failures` left.
    struct Flaky {
        film: Numbers,
        good: usize,
        failures: Arc<AtomicUsize>,
    }

    impl Source for Flaky {
        type Frame = usize;

        fn rewind(&mut self) -> Result<(), String> {
            self.film.rewind()
        }

        fn next(&mut self) -> Result<Option<Taken<usize>>, String> {
            if self.film.next == self.good && self.failures.load(Ordering::SeqCst) > 0 {
                self.failures.fetch_sub(1, Ordering::SeqCst);
                return Err("interrupted".into());
            }
            self.film.next()
        }
    }

    /// Plays a flaky film until its thread ends or so many frames were shown; returns those.
    fn play_flaky(failures: usize, most: usize) -> (Vec<usize>, Option<String>) {
        let (left, taken) = (Arc::new(AtomicUsize::new(failures)), Arc::new(AtomicUsize::new(0)));
        let open = move || Ok(Flaky { film: Numbers { frames: 10, next: 0, taken: taken.clone() }, good: 3, failures: left.clone() });
        let player = Player::start_with(open, Patience::new(AT_ONCE));
        let (mut shown, mut last, mut now) = (Vec::new(), 0, 0.0);
        wait_until("the end", || {
            // Only a full queue, or one that nothing is added to any more, is played on.
            if is_full(&player) || player.problem().is_some() {
                now += 0.1001;
                if let Some((number, frame)) = player.look(now, true).filter(|(number, _)| *number != last) {
                    last = number;
                    shown.push(frame);
                }
            }
            shown.len() >= most || !player.has_more()
        });
        (shown, player.problem())
    }

    #[test]
    fn a_film_that_fails_for_a_moment_starts_again() {
        let (shown, problem) = play_flaky(2, 16);
        assert_eq!(shown, [0, 1, 2, 0, 1, 2, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(problem, None);
    }

    #[test]
    fn a_film_that_goes_on_failing_is_given_up() {
        let (shown, problem) = play_flaky(100, 1000);
        // The first time and three tries; what was decoded is still shown.
        assert_eq!(shown, [0, 1, 2].repeat(4));
        assert_eq!(problem.as_deref(), Some("interrupted"));
    }

    #[test]
    fn closing_a_film_does_not_wait_for_the_next_try() {
        const IN_AN_HOUR: &[Duration] = &[Duration::from_secs(3600)];
        let failures = Arc::new(AtomicUsize::new(100));
        let (left, taken) = (failures.clone(), Arc::new(AtomicUsize::new(0)));
        let open = move || Ok(Flaky { film: Numbers { frames: 10, next: 0, taken: taken.clone() }, good: 3, failures: left.clone() });
        let mut player = Player::start_with(open, Patience::new(IN_AN_HOUR));
        wait_until("the failure", || failures.load(Ordering::SeqCst) < 100);
        // Before the next try the film is still one that plays.
        assert!(player.problem().is_none() && player.has_more());
        let thread = player.thread.take().unwrap();
        drop(player);
        wait_until("the end of the thread", || thread.is_finished());
    }

    #[test]
    fn a_film_says_whether_more_is_to_come() {
        let (film, _) = play_numbers(10);
        assert!(film.has_more());
        // A single frame: more to come until it is shown.
        let (still, _) = play_numbers(1);
        wait_until("the end of the thread", || still.thread.as_ref().unwrap().is_finished());
        assert!(still.has_more());
        still.look(0.0, true);
        assert!(!still.has_more());
        // No film at all.
        let broken = Player::<usize>::start(|| Err::<Numbers, _>("no such luck".into()));
        wait_until("the end of the thread", || !broken.has_more());
    }

    #[test]
    fn dropping_a_film_ends_its_thread() {
        let (player, _) = play_numbers(1000);
        wait_until("a full queue", || is_full(&player));
        let shared = player.shared.clone();
        drop(player);
        // Only this test still holds what the thread shared with the player.
        wait_until("the end of the thread", || Arc::strong_count(&shared) == 1);
    }
}
