//! What a terminal has to tell, kept until it is picked up.
//!
//! This is not a queue. A shell can print thousands of pieces a second; if each of them became a
//! message of its own, a window that is slow to look would let them pile up without end. So
//! there is one place per kind of news, and news of the same kind runs together: "the screen
//! changed" is a mark that is set or not, the title is the newest title, the bell rang or did
//! not. However fast the shell prints and however slowly anyone looks, what waits stays small.

use std::future::poll_fn;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

/// One piece of news from a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The screen is not what it was: draw it again.
    Changed,
    /// The program gave the terminal a title; None when it took its title back.
    Title(Option<String>),
    /// The program rang the bell.
    Bell,
    /// The shell has ended, with this exit code (0 means all went well). None when the system
    /// gives no code, as for a shell that was killed.
    Ended(Option<i32>),
}

/// The news that waits.
#[derive(Default)]
pub(crate) struct Letters {
    pub(crate) changed: bool,
    pub(crate) title: Option<Option<String>>,
    pub(crate) bell: bool,
    /// Set once, when the shell has ended, and kept: others ask whether the shell is still there.
    pub(crate) ended: Option<Option<i32>>,
    /// The end was picked up already; it is told only once.
    end_told: bool,
    /// Nothing more will ever arrive: the terminal is gone.
    closed: bool,
    /// Whoever sleeps until something arrives.
    waker: Option<Waker>,
}

impl Letters {
    fn something_waits(&self) -> bool {
        self.changed || self.title.is_some() || self.bell || (self.ended.is_some() && !self.end_told)
    }

    /// Takes one piece of news. The end comes last, so that the shell's last lines are drawn
    /// before anyone says it is over.
    fn take(&mut self) -> Option<Event> {
        if std::mem::take(&mut self.changed) {
            return Some(Event::Changed);
        }
        if let Some(title) = self.title.take() {
            return Some(Event::Title(title));
        }
        if std::mem::take(&mut self.bell) {
            return Some(Event::Bell);
        }
        match self.ended {
            Some(code) if !self.end_told => {
                self.end_told = true;
                Some(Event::Ended(code))
            }
            _ => None,
        }
    }
}

/// Where the terminal leaves its news. The terminal's own threads write; `Events` reads.
#[derive(Default)]
pub(crate) struct Mailbox {
    letters: Mutex<Letters>,
    arrived: Condvar,
}

impl Mailbox {
    /// Leaves news, and wakes whoever waits for some.
    pub(crate) fn post(&self, write: impl FnOnce(&mut Letters)) {
        let waker = {
            let mut letters = self.lock();
            write(&mut letters);
            letters.waker.take()
        };
        self.arrived.notify_all();
        // Outside the lock: whoever is woken may want to look at once.
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// The terminal is gone: whoever waits is woken one last time.
    pub(crate) fn close(&self) {
        self.post(|letters| letters.closed = true);
    }

    pub(crate) fn has_ended(&self) -> bool {
        self.lock().ended.is_some()
    }

    /// A thread that panicked while it held the lock has left nothing half done here (every
    /// change is one assignment), so the news is still good.
    fn lock(&self) -> MutexGuard<'_, Letters> {
        self.letters.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The reading end: the news of one terminal.
pub struct Events {
    pub(crate) mailbox: Arc<Mailbox>,
}

impl Events {
    /// The next piece of news, if one waits. It never waits itself.
    pub fn take(&self) -> Option<Event> {
        self.mailbox.lock().take()
    }

    /// Sleeps until there is news to take, or until the terminal is gone. Nothing is taken.
    /// For a window: it costs nothing while the shell is quiet, and wakes at once when it prints.
    pub async fn wait(&self) {
        poll_fn(|cx| {
            let mut letters = self.mailbox.lock();
            if letters.something_waits() || letters.closed {
                Poll::Ready(())
            } else {
                letters.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        })
        .await
    }

    /// The next piece of news, waiting for it for at most `patience`. For code without a
    /// window (the tests): it holds up the thread it is called on.
    pub fn take_within(&self, patience: Duration) -> Option<Event> {
        let until = Instant::now() + patience;
        let mut letters = self.mailbox.lock();
        loop {
            if let Some(event) = letters.take() {
                return Some(event);
            }
            let left = until.saturating_duration_since(Instant::now());
            if letters.closed || left.is_zero() {
                return None;
            }
            letters = self.mailbox.arrived.wait_timeout(letters, left).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Whether the terminal is gone and all its news was taken: nothing will ever come again.
    pub fn is_over(&self) -> bool {
        let letters = self.mailbox.lock();
        letters.closed && !letters.something_waits()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Wake};

    fn pair() -> (Arc<Mailbox>, Events) {
        let mailbox = Arc::new(Mailbox::default());
        (mailbox.clone(), Events { mailbox })
    }

    /// Counts how often it was woken.
    #[derive(Default)]
    struct Counter(AtomicUsize);

    impl Wake for Counter {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn news_of_the_same_kind_runs_together() {
        let (mailbox, events) = pair();
        for number in 0..10_000 {
            mailbox.post(|letters| letters.changed = true);
            mailbox.post(|letters| letters.title = Some(Some(format!("title {number}"))));
            mailbox.post(|letters| letters.bell = true);
        }
        // Thirty thousand pieces of news were left; three wait, and the title is the newest.
        assert_eq!(events.take(), Some(Event::Changed));
        assert_eq!(events.take(), Some(Event::Title(Some("title 9999".to_string()))));
        assert_eq!(events.take(), Some(Event::Bell));
        assert_eq!(events.take(), None);
    }

    #[test]
    fn the_end_is_told_once_and_after_everything_else() {
        let (mailbox, events) = pair();
        mailbox.post(|letters| letters.ended = Some(Some(3)));
        mailbox.post(|letters| letters.changed = true);
        assert_eq!(events.take(), Some(Event::Changed));
        assert_eq!(events.take(), Some(Event::Ended(Some(3))));
        assert_eq!(events.take(), None);
        // It is not told again, but it stays known.
        assert!(mailbox.has_ended());
        mailbox.post(|letters| letters.changed = true);
        assert_eq!(events.take(), Some(Event::Changed));
        assert_eq!(events.take(), None);
    }

    #[test]
    fn a_sleeper_is_woken_when_news_arrives() {
        let (mailbox, events) = pair();
        let counter = Arc::new(Counter::default());
        let waker = Waker::from(counter.clone());
        let mut cx = Context::from_waker(&waker);

        let mut waiting = pin!(events.wait());
        assert!(waiting.as_mut().poll(&mut cx).is_pending());
        assert_eq!(counter.0.load(Ordering::SeqCst), 0);
        mailbox.post(|letters| letters.bell = true);
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);
        assert!(waiting.as_mut().poll(&mut cx).is_ready());
        // Waiting takes nothing: the news is still there to be taken.
        assert_eq!(events.take(), Some(Event::Bell));
    }

    #[test]
    fn a_sleeper_is_woken_when_the_terminal_is_gone() {
        let (mailbox, events) = pair();
        let counter = Arc::new(Counter::default());
        let waker = Waker::from(counter.clone());
        let mut cx = Context::from_waker(&waker);

        let mut waiting = pin!(events.wait());
        assert!(waiting.as_mut().poll(&mut cx).is_pending());
        assert!(!events.is_over());
        mailbox.close();
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);
        assert!(waiting.as_mut().poll(&mut cx).is_ready());
        assert!(events.is_over());
        // And nobody waits for news that cannot come.
        let began = Instant::now();
        assert_eq!(events.take_within(Duration::from_secs(30)), None);
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn waiting_with_patience_gets_news_that_arrives_later() {
        let (mailbox, events) = pair();
        assert_eq!(events.take_within(Duration::from_millis(20)), None);
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            mailbox.post(|letters| letters.ended = Some(None));
        });
        assert_eq!(events.take_within(Duration::from_secs(30)), Some(Event::Ended(None)));
        writer.join().unwrap();
    }
}
