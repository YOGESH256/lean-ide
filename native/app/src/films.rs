//! Films behind the window and behind single blocks.
//!
//! The crate `film` takes the frames out of a file on a thread of its own and says which one
//! is due. This is the part between it and the window: which films are open, whether they
//! play right now, and how a frame is drawn.
//!
//! The toolkit can draw a decoded frame, but only as a solid rectangle: it cannot be faint
//! and has no round corners. So a film that should show faintly gets a coat of the colour
//! under it laid over it, and round corners are made of many low rectangles (`rows`).

use crate::backdrop;
use film::{Frame, Player};
use gpui::{AnyElement, App, AsyncWindowContext, Background, Bounds, Global, Pixels, Window, WindowId, canvas, fill, point, prelude::*, px, size};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The films that are open. A film named in two places, or shown in two windows, is open once.
#[derive(Default)]
pub struct Films {
    open: HashMap<PathBuf, Film>,
    /// Whether films play now: one of the app's windows is being worked in, and the person
    /// did not ask for less motion. While they do not, nobody asks for a frame, so nothing is
    /// decoded either.
    playing: Cell<bool>,
    /// Whether one of the app's windows was being worked in at the last look.
    worked_in: Cell<bool>,
    /// The films that already wait for their next frame, and in which window. A window is
    /// drawn for many reasons; this keeps one wait from becoming many.
    waiting: RefCell<HashSet<(WindowId, PathBuf)>>,
}

impl Global for Films {}

struct Film {
    player: Player<Frame>,
    /// Whether the window was drawn since the first frame came.
    appeared: Cell<bool>,
    /// Whether the shell was told that the film cannot be played.
    told: Cell<bool>,
}

impl Films {
    /// Opens the films in `named` that are not open yet and closes all others.
    pub fn keep(&mut self, named: &HashSet<PathBuf>) {
        self.open.retain(|path, _| named.contains(path));
        for path in named {
            self.open.entry(path.clone()).or_insert_with(|| {
                let file = path.clone();
                Film { player: Player::start(move || film::open(&file)), appeared: Cell::new(false), told: Cell::new(false) }
            });
        }
    }

    /// Closes the films that were given up, so that `keep` opens them anew: a fresh try.
    /// Returns whether there was one. For the moments when a film that failed may well play
    /// again: the template was saved again, or the person came back to the app (a Mac that
    /// slept can fail a film for longer than its patience lasts).
    pub fn forget_given_up(&mut self) -> bool {
        let before = self.open.len();
        self.open.retain(|_, film| film.player.problem().is_none());
        self.open.len() != before
    }

    /// Closes one film, because its file has changed. `keep` opens it anew.
    pub fn close(&mut self, path: &Path) {
        self.open.remove(path);
    }

    /// Whether any film is open.
    pub fn any(&self) -> bool {
        !self.open.is_empty()
    }

    /// Lets the films play or stand still. Returns whether the windows must be drawn now:
    /// the films begin to play, or a film has got its first frame. (That one is shown also
    /// while films stand still.)
    pub fn set_playing(&self, playing: bool) -> bool {
        let played = self.playing.replace(playing);
        let mut appears = false;
        for film in self.open.values() {
            if !film.appeared.get() && film.player.has_picture() {
                film.appeared.set(true);
                appears = true;
            }
        }
        (playing && !played) || appears
    }

    /// Whether the person comes back to the app right now: a window is being `worked_in`, and
    /// none was at the last look. (Not the same as films that begin to play: with less motion
    /// asked for they never do, and every look would seem to be a coming back.)
    pub fn comes_back(&self, worked_in: bool) -> bool {
        let before = self.worked_in.replace(worked_in);
        worked_in && !before
    }

    /// Why a film cannot be played; None when it can, or when that is not known yet.
    pub fn problem(&self, path: &Path) -> Option<String> {
        self.open.get(path)?.player.problem()
    }

    /// Whether a film was found not to be playable since this was asked last.
    pub fn new_problem(&self) -> bool {
        let mut is_new = false;
        for film in self.open.values() {
            if !film.told.get() && film.player.problem().is_some() {
                film.told.set(true);
                is_new = true;
            }
        }
        is_new
    }

    /// Whether another frame may still come from a film; never from one that is not open.
    fn has_more(&self, path: &Path) -> bool {
        self.open.get(path).is_some_and(|film| film.player.has_more())
    }

    /// What is to be done about a film whose frame `drawn` is on screen and whose frame `due`
    /// is the one to show at the moment `now`.
    fn what_next(&self, path: &Path, drawn: Option<u64>, due: Option<u64>, now: f64) -> Next {
        let next_in = self.open.get(path).and_then(|film| film.player.next_in(now));
        what_next(self.playing.get(), self.has_more(path), drawn, due, next_in)
    }

    /// The frame of a film to show at a moment of the clock, and its number.
    fn look(&self, path: &Path, seconds: f64) -> Option<(u64, Frame)> {
        self.open.get(path)?.player.look(seconds, self.playing.get())
    }
}

/// Whether the Mac is set to reduce motion (System Settings, Accessibility, Display). The
/// toolkit has a switch for this but does not ask the system itself.
#[cfg(target_os = "macos")]
pub fn wants_less_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Other systems are not asked yet.
#[cfg(not(target_os = "macos"))]
pub fn wants_less_motion() -> bool {
    false
}

/// A film as something to draw. It fills the element it is put into, which must be
/// `relative`, is cropped to fill it, and has corners as round as `radius`. `coat` is laid
/// over it: the colour that is under the film, as strong as the film is to be faint.
pub fn layer(path: PathBuf, radius: f32, coat: Background) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let shown = cx.global::<Films>().look(&path, backdrop::seconds(cx));
            let number = shown.as_ref().map(|(number, _)| *number);
            if let Some((_, frame)) = shown {
                draw_frame(&frame, bounds, radius, window);
                window.paint_quad(fill(bounds, coat).corner_radii(px(radius)));
            }
            draw_again_when_due(path, number, window, cx);
        },
    )
    .absolute()
    .inset_0()
    .size_full()
    .into_any_element()
}

/// What is to be done about a film that a window shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    /// Another frame is due than the one that was drawn: draw the window.
    Draw,
    /// Another frame will come: look again after this time.
    Wait(Duration),
    /// Nothing will change by itself, so there is no need to look again. Whatever changes it
    /// (films begin to play, a film is opened) draws the window, and that begins anew.
    Stop,
}

/// How long to wait when a frame is on its way and nobody can say when it comes: the film is
/// being opened, or the decoder is behind.
const LOOK_AGAIN: Duration = Duration::from_millis(20);

/// From this long before a frame is due the film is looked at with every picture the display
/// shows: about as long as an ordinary display shows one. Shorter than `LOOK_AGAIN`, so that
/// a decoder that is behind is waited for asleep.
const NEARLY_DUE: Duration = Duration::from_millis(17);

/// The shortest wait. Never none at all: between two looks everything else has its turn.
const SHORTEST_WAIT: Duration = Duration::from_millis(1);

/// The longest wait, for a film whose frames are far apart. A film that is not looked at for
/// longer than `film::LONGEST_STEP` is taken to have been standing still, and would play too
/// slowly.
const LONGEST_WAIT: Duration = Duration::from_millis(150);

/// Decides it from the number of the frame that was `drawn` last, the number that is `due`
/// now (each None while there is no frame), whether the film has more frames to come, and in
/// how many seconds the next one is due (None when that is not known).
fn what_next(playing: bool, has_more: bool, drawn: Option<u64>, due: Option<u64>, next_in: Option<f64>) -> Next {
    if !playing {
        Next::Stop
    } else if due != drawn {
        Next::Draw
    } else if has_more {
        let longest = LONGEST_WAIT.as_secs_f64();
        let known = next_in.and_then(|seconds| Duration::try_from_secs_f64(seconds.min(longest)).ok());
        Next::Wait(known.unwrap_or(LOOK_AGAIN).max(SHORTEST_WAIT))
    } else {
        Next::Stop
    }
}

/// Has the window drawn again as soon as the film has another frame than the one that was
/// `drawn`. Nothing happens for a film that stands still or has no more frames.
///
/// The wait has two parts. First a task sleeps until shortly before the frame is due; then
/// the film is looked at with each picture the display shows, so that its frame appears with
/// the first one after it is due.
///
/// The sleep comes first after EVERY drawing, and that matters. macOS runs what is asked for
/// a display picture before everything else. When drawing the window takes longer than a frame
/// of the film, the next frame is due as soon as one is drawn; asked for with the display's
/// pictures alone, the window would be drawn without a pause, and no task, timer or script of
/// the app would have its turn any more. A task waits in line like all others: on a slow
/// machine the film loses pictures and the app goes on working.
fn draw_again_when_due(path: PathBuf, drawn: Option<u64>, window: &Window, cx: &App) {
    let films = cx.global::<Films>();
    let place = (window.window_handle().window_id(), path);
    let next = films.what_next(&place.1, drawn, drawn, backdrop::seconds(cx));
    if let Next::Wait(pause) = next
        && films.waiting.borrow_mut().insert(place.clone())
    {
        sleep_until_nearly_due(place, drawn, pause, window, cx);
    }
}

/// The first part of a wait: lets a task sleep until shortly before the frame is due.
fn sleep_until_nearly_due(place: (WindowId, PathBuf), drawn: Option<u64>, pause: Duration, window: &Window, cx: &App) {
    let sleep = pause.saturating_sub(NEARLY_DUE).max(SHORTEST_WAIT);
    let waiting = async move |cx: &mut AsyncWindowContext| {
        cx.background_executor().timer(sleep).await;
        // An error here means that the window is gone: nothing left to draw.
        let _ = cx.update(|window, _| look_with_the_display(place, drawn, window));
    };
    window.spawn(cx, waiting).detach();
}

/// The second part of a wait: looks at the film when the display shows its next picture, and
/// has the window drawn when another frame is due.
///
/// The window as a whole is drawn then, not the part the film was drawn in: when another kit
/// takes the window in the meantime, that part is gone, and the new one shows the film. A
/// window that cannot be seen gets no pictures of the display; the wait then simply lasts
/// until it can be seen again, and nothing runs until then.
fn look_with_the_display(place: (WindowId, PathBuf), drawn: Option<u64>, window: &Window) {
    window.on_next_frame(move |window, cx| {
        let (films, now) = (cx.global::<Films>(), backdrop::seconds(cx));
        let due = films.look(&place.1, now).map(|(number, _)| number);
        match films.what_next(&place.1, drawn, due, now) {
            Next::Wait(pause) if pause <= NEARLY_DUE => look_with_the_display(place, drawn, window),
            Next::Wait(pause) => sleep_until_nearly_due(place, drawn, pause, window, cx),
            Next::Draw => {
                films.waiting.borrow_mut().remove(&place);
                window.refresh();
            }
            Next::Stop => {
                films.waiting.borrow_mut().remove(&place);
            }
        }
    });
}

/// Draws one frame, cropped to fill `bounds`.
#[cfg(target_os = "macos")]
fn draw_frame(frame: &Frame, bounds: Bounds<Pixels>, radius: f32, window: &mut Window) {
    use gpui::{ContentMask, DevicePixels, ObjectFit};
    use objc2_core_video::{CVPixelBufferGetHeight, CVPixelBufferGetWidth};

    if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
        return;
    }
    let side = |pixels: usize| DevicePixels(pixels as i32);
    let of_film = size(side(CVPixelBufferGetWidth(&frame.0)), side(CVPixelBufferGetHeight(&frame.0)));
    let place = ObjectFit::Cover.get_bounds(bounds, of_film);
    // The toolkit cuts a frame to a rectangle. Every row is the whole frame cut to that row.
    // They begin on a whole pixel of the screen, or each would be cut a little too large.
    let scale = window.scale_factor();
    let whole = |length: Pixels| px((f32::from(length) * scale).round() / scale);
    let corner = point(whole(bounds.origin.x), whole(bounds.origin.y));
    for row in rows(f32::from(bounds.size.width), f32::from(bounds.size.height), radius, scale) {
        let cut = Bounds { origin: corner + point(px(row.x), px(row.y)), size: size(px(row.width), px(row.height)) };
        window.with_content_mask(Some(ContentMask { bounds: cut }), |window| window.paint_surface(place, frame.0.clone()));
    }
}

/// On other systems there is never a frame to draw.
#[cfg(not(target_os = "macos"))]
fn draw_frame(frame: &Frame, _: Bounds<Pixels>, _: f32, _: &mut Window) {
    match *frame {}
}

/// One of the rectangles that together make an area with round corners.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

/// An area with round corners as rectangles from its top to its bottom. Where the corners
/// are, each is as high as one pixel of the screen (`scale` of them make one of ours) and as
/// wide as the curve is there; rows that would be equally wide are one. Between the corners
/// there is one large rectangle, and without round corners that is all.
fn rows(width: f32, height: f32, radius: f32, scale: f32) -> Vec<Row> {
    // From here on in pixels of the screen, whole ones.
    let (across, down) = ((width * scale).round(), (height * scale).round());
    let radius = (radius * scale).round().clamp(0.0, (across.min(down) / 2.0).floor());
    // How far the curve is from the side, `row` pixels below the top of the corner.
    let away = |row: f32| {
        let up = radius - (row + 0.5);
        (radius - (radius * radius - up * up).sqrt()).round()
    };
    // Each step of the corner as: how far in, where it begins, where it ends.
    let mut steps: Vec<(f32, f32, f32)> = Vec::new();
    for row in 0..radius as usize {
        let (row, inset) = (row as f32, away(row as f32));
        match steps.last_mut() {
            Some(step) if step.0 == inset => step.2 = row + 1.0,
            _ => steps.push((inset, row, row + 1.0)),
        }
    }
    let row = |inset: f32, from: f32, to: f32| Row { x: inset / scale, y: from / scale, width: (across - 2.0 * inset) / scale, height: (to - from) / scale };
    let top = steps.iter().map(|&(inset, from, to)| row(inset, from, to));
    let bottom = steps.iter().rev().map(|&(inset, from, to)| row(inset, down - to, down - from));
    top.chain([row(0.0, radius, down - radius)]).chain(bottom).filter(|row| row.width > 0.0 && row.height > 0.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn without_round_corners_a_film_is_one_rectangle() {
        assert_eq!(rows(300.0, 200.0, 0.0, 2.0), [Row { x: 0.0, y: 0.0, width: 300.0, height: 200.0 }]);
        assert!(rows(0.0, 200.0, 8.0, 2.0).is_empty());
        assert!(rows(300.0, 0.0, 8.0, 2.0).is_empty());
    }

    #[test]
    fn the_rows_of_round_corners_lie_one_under_the_other_without_a_gap() {
        for (width, height, radius, scale) in [(300.0, 200.0, 12.0, 2.0), (300.0, 200.0, 12.0, 1.0), (301.0, 77.0, 30.0, 2.0), (40.0, 20.0, 30.0, 2.0)] {
            let rows = rows(width, height, radius, scale);
            assert_eq!(rows[0].y, 0.0);
            for pair in rows.windows(2) {
                assert!((pair[0].y + pair[0].height - pair[1].y).abs() < 0.001, "{pair:?}");
            }
            let last = rows[rows.len() - 1];
            assert!((last.y + last.height - height).abs() < 0.001);
            // As far from the left side as from the right one.
            assert!(rows.iter().all(|row| (2.0 * row.x + row.width - width).abs() < 0.001));
        }
    }

    #[test]
    fn the_rows_follow_the_curve() {
        let (radius, scale) = (12.0_f32, 2.0);
        let rows = rows(300.0, 200.0, radius, scale);
        // Where a row is in a corner, its end is on the circle, give or take a pixel of the screen.
        for row in rows.iter().filter(|row| row.y + row.height <= radius) {
            let up = radius - (row.y + row.height / 2.0);
            let curve = radius - (radius * radius - up * up).sqrt();
            assert!((row.x - curve).abs() <= 1.0, "{row:?} and the curve at {curve}");
        }
        // Few enough to draw many times a second.
        assert!(rows.len() < 60, "{}", rows.len());
    }

    /// The small film the crate `film` is tested with.
    fn small_film() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/film/tests/films/steps.mp4")
    }

    /// Waits until something is true; fails the test when it does not become true in time.
    fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
        let start = Instant::now();
        while !is_so() {
            assert!(start.elapsed() < Duration::from_secs(10), "waited too long: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Looks at the small film every hundredth of a second, on a clock that begins at `from`,
    /// until its second frame is shown. Returns the moment that was.
    #[cfg(target_os = "macos")]
    fn play_until_another_frame(films: &Films, from: f64) -> f64 {
        let mut moment = from;
        wait_until("another frame", || {
            moment += 0.01;
            films.look(&small_film(), moment).is_some_and(|(number, _)| number > 1)
        });
        moment
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_film_is_drawn_when_it_appears_and_when_it_begins_to_play() {
        let mut films = Films::default();
        assert!(!films.any() && !films.set_playing(false));
        films.keep(&HashSet::from([small_film()]));
        assert!(films.any());
        // Its first frame is shown although films stand still, and is then the only one.
        wait_until("the first frame", || films.set_playing(false));
        let first = films.look(&small_film(), 10.0).map(|(number, _)| number);
        assert_eq!(first, Some(1));
        assert_eq!(films.look(&small_film(), 11.0).map(|(number, _)| number), first);
        assert!(!films.set_playing(false));
        // They begin to play: one drawing starts it all.
        assert!(films.set_playing(true));
        assert!(!films.set_playing(true));
        play_until_another_frame(&films, 11.0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_film_that_stays_in_the_look_plays_on_and_others_are_closed() {
        let mut films = Films::default();
        let named = HashSet::from([small_film()]);
        films.keep(&named);
        wait_until("the first frame", || films.set_playing(true));
        let moment = play_until_another_frame(&films, 0.0);
        // The same look again, as while a slider is dragged: not from the beginning.
        films.keep(&named);
        assert!(films.look(&small_film(), moment).is_some_and(|(number, _)| number > 1));
        // Its file has changed: from the beginning.
        films.close(&small_film());
        films.keep(&named);
        wait_until("the first frame", || films.look(&small_film(), moment).is_some());
        assert_eq!(films.look(&small_film(), moment).map(|(number, _)| number), Some(1));
        films.keep(&HashSet::new());
        assert!(!films.any() && films.look(&small_film(), moment).is_none());
    }

    #[test]
    fn a_window_waits_only_for_a_film_that_will_change() {
        let wait = |millis| Next::Wait(Duration::from_millis(millis));
        // An ordinary film: wait until its next frame is due, then draw.
        assert_eq!(what_next(true, true, Some(4), Some(4), Some(0.025)), wait(25));
        assert_eq!(what_next(true, true, Some(4), Some(5), Some(0.025)), Next::Draw);
        // One that is being opened, or whose decoder is behind: look again soon.
        assert_eq!(what_next(true, true, None, None, None), Next::Wait(LOOK_AGAIN));
        assert_eq!(what_next(true, true, None, Some(1), None), Next::Draw);
        // The last frame of a film that ended or failed is still drawn; then it is over.
        assert_eq!(what_next(true, false, Some(4), Some(5), None), Next::Draw);
        assert_eq!(what_next(true, false, Some(5), Some(5), None), Next::Stop);
        // One that cannot be played, or is not open any more.
        assert_eq!(what_next(true, false, None, None, None), Next::Stop);
        // It was opened anew (its file changed): the old frame is not left standing.
        assert_eq!(what_next(true, true, Some(5), None, None), Next::Draw);
        // Nothing plays.
        assert_eq!(what_next(false, true, Some(4), Some(5), Some(0.025)), Next::Stop);
    }

    #[test]
    fn between_two_looks_at_a_film_there_is_always_time_for_something_else() {
        // The next frame is late already, as on a machine that draws slowly.
        for next_in in [Some(0.0), Some(1e-9), Some(-1.0), Some(f64::NAN)] {
            let Next::Wait(pause) = what_next(true, true, Some(4), Some(4), next_in) else { panic!("{next_in:?}") };
            assert!(pause >= SHORTEST_WAIT, "{next_in:?}: {pause:?}");
        }
        // A frame that is far away: the film is looked at in between, or it would count as one
        // that stood still. With room for a timer that comes late.
        assert_eq!(what_next(true, true, Some(4), Some(4), Some(1e30)), Next::Wait(LONGEST_WAIT));
        assert!(LONGEST_WAIT.as_secs_f64() * 1.5 < film::LONGEST_STEP);
    }

    #[test]
    fn coming_back_to_the_app_happens_once() {
        let films = Films::default();
        films.comes_back(true);
        assert!(!films.comes_back(true) && !films.comes_back(false));
        assert!(films.comes_back(true));
        // Also when nothing plays because the person asked for less motion.
        films.set_playing(false);
        assert!(!films.comes_back(true));
    }

    /// Plays the small film the way a window does, with a look when `what_next` says so, until
    /// so many frames were drawn. Returns their numbers.
    #[cfg(target_os = "macos")]
    fn draw_frames(films: &Films, count: usize) -> Vec<u64> {
        let (start, mut drawn) = (Instant::now(), Vec::new());
        while drawn.len() < count {
            assert!(start.elapsed() < Duration::from_secs(10), "waited too long: only {drawn:?} was drawn");
            let now = start.elapsed().as_secs_f64();
            let due = films.look(&small_film(), now).map(|(number, _)| number);
            match films.what_next(&small_film(), drawn.last().copied(), due, now) {
                Next::Draw => drawn.extend(due),
                Next::Wait(pause) => std::thread::sleep(pause),
                Next::Stop => panic!("the film stopped after {drawn:?}"),
            }
        }
        drawn
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_film_that_was_closed_is_drawn_again_when_it_is_opened_again() {
        let mut films = Films::default();
        films.set_playing(true);
        for _ in 0..3 {
            films.keep(&HashSet::from([small_film()]));
            assert_eq!(draw_frames(&films, 3).first(), Some(&1));
            // A look without the film, and nothing is left to wait for.
            films.keep(&HashSet::new());
            assert_eq!(films.what_next(&small_film(), None, None, 0.0), Next::Stop);
        }
    }

    #[test]
    fn a_film_that_is_not_open_or_cannot_be_played_has_no_more_frames() {
        let mut films = Films::default();
        let words = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/films.rs");
        assert!(!films.has_more(&words));
        films.keep(&HashSet::from([words.clone()]));
        wait_until("the end of the film", || !films.has_more(&words));
        #[cfg(target_os = "macos")]
        {
            films.keep(&HashSet::from([small_film()]));
            assert!(films.has_more(&small_film()));
        }
    }

    #[test]
    fn a_film_that_cannot_be_played_is_told_once_and_remembered() {
        let mut films = Films::default();
        // A file that is there and is no film: this very source.
        let words = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/films.rs");
        films.keep(&HashSet::from([words.clone()]));
        wait_until("the problem", || films.new_problem());
        assert!(!films.new_problem());
        assert!(films.problem(&words).is_some());
        // The look is applied again to say it; the film is not tried again for that.
        films.keep(&HashSet::from([words.clone()]));
        assert!(films.problem(&words).is_some() && !films.new_problem());
    }
}
