//! What moves in the editor: a trail behind the cursor, and sparks while typing.
//!
//! Kept in a file of its own so that several things can be built at the same time without
//! all of them changing `editor.rs`. The text view holds one `Moving` and tells it two things:
//! that a letter was typed, and (while painting) where the cursor is right now. `Moving`
//! answers with the dots to paint at this moment and whether anything is still moving, in
//! which case the view asks to be painted again for the next moment.

use std::time::{Duration, Instant};

/// How long a place the cursor has been at stays visible as part of its trail.
const TRAIL_LASTS: Duration = Duration::from_millis(220);
/// How strongly the newest part of the trail shows (the cursor itself is 1).
const TRAIL_STRENGTH: f32 = 0.45;
/// The cursor has to move at least this far, in pixels, for the place it left to count.
const TRAIL_STEP: f32 = 1.0;

/// How many sparks one typed letter throws, and the most there are at once (typing fast must
/// not fill the window with them).
const SPARKS_A_LETTER: usize = 6;
const MOST_SPARKS: usize = 150;
/// How fast a spark falls faster, in pixels per second per second.
const GRAVITY: f32 = 520.0;
/// How large a spark is, in pixels.
const SPARK_SIZE: f32 = 2.5;

/// One thing to paint: where (in the same measure the cursor's place is given in), how
/// large, and how strongly it shows (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub opacity: f32,
}

/// One spark: where it started, how it was thrown, and when.
#[derive(Clone, Copy, Debug)]
struct Spark {
    x: f32,
    y: f32,
    speed_x: f32,
    speed_y: f32,
    born: Instant,
    lasts: f32,
}

/// What the text view remembers of what moves in it.
#[derive(Default)]
pub struct Moving {
    /// Where the cursor has been lately, oldest first, and when it was there.
    trail: Vec<(f32, f32, Instant)>,
    sparks: Vec<Spark>,
    /// Letters typed since the last painting: their sparks start where the cursor is then.
    typed: usize,
    /// Counts the sparks ever thrown, so that each gets a direction of its own.
    thrown: u32,
}

impl Moving {
    /// A letter was typed.
    pub fn typed(&mut self) {
        self.typed += 1;
    }

    /// The moment `now`, with the cursor at `cursor` (None when there is no cursor to see):
    /// what to paint, and whether something is still moving. `line_h` is how high a line of
    /// text is. With both effects off, everything is forgotten.
    pub fn frame(&mut self, cursor: Option<(f32, f32)>, line_h: f32, now: Instant, trail: bool, sparks: bool) -> (Vec<Dot>, bool) {
        let mut dots = Vec::new();

        // The trail: every place the cursor left within the last moments, fainter the longer
        // ago. The place it is at now is not part of it (the cursor itself is drawn there).
        if !trail {
            self.trail.clear();
        }
        self.trail.retain(|(_, _, when)| now.duration_since(*when) < TRAIL_LASTS);
        if trail && let Some((x, y)) = cursor {
            let moved = self.trail.last().is_none_or(|(last_x, last_y, _)| (last_x - x).abs() >= TRAIL_STEP || (last_y - y).abs() >= TRAIL_STEP);
            if moved {
                self.trail.push((x, y, now));
            }
            for (at_x, at_y, when) in &self.trail[..self.trail.len().saturating_sub(1)] {
                let age = now.duration_since(*when).as_secs_f32() / TRAIL_LASTS.as_secs_f32();
                dots.push(Dot { x: *at_x, y: *at_y, width: 2.0, height: line_h, opacity: TRAIL_STRENGTH * (1.0 - age) });
            }
        }

        // Sparks: a few for every letter typed since the last painting, thrown up and to the
        // sides from the middle of the cursor.
        if !sparks {
            self.sparks.clear();
        }
        if sparks && let Some((x, y)) = cursor {
            for _ in 0..self.typed.min(4) * SPARKS_A_LETTER {
                if self.sparks.len() >= MOST_SPARKS {
                    break;
                }
                self.thrown = self.thrown.wrapping_add(1);
                let (turn, push, lasts) = (crate::moving::chance(self.thrown, 1), crate::moving::chance(self.thrown, 2), crate::moving::chance(self.thrown, 3));
                // Anywhere in the upper half-circle, a little more often straight up.
                let angle = std::f32::consts::PI * (0.15 + 0.7 * turn);
                let speed = 70.0 + 150.0 * push;
                self.sparks.push(Spark { x, y: y + line_h * 0.5, speed_x: angle.cos() * speed, speed_y: -angle.sin() * speed, born: now, lasts: 0.3 + 0.35 * lasts });
            }
        }
        self.typed = 0;
        self.sparks.retain(|spark| now.duration_since(spark.born).as_secs_f32() < spark.lasts);
        for spark in &self.sparks {
            let age = now.duration_since(spark.born).as_secs_f32();
            dots.push(Dot {
                x: spark.x + spark.speed_x * age,
                // Thrown upwards, then pulled down faster and faster.
                y: spark.y + spark.speed_y * age + 0.5 * GRAVITY * age * age,
                width: SPARK_SIZE,
                height: SPARK_SIZE,
                opacity: 1.0 - age / spark.lasts,
            });
        }

        // Still moving while a spark is in the air or the trail has not faded: its last place
        // is the cursor's own, which is why one place alone is nothing to wait for.
        let moving = !self.sparks.is_empty() || self.trail.len() > 1;
        (dots, moving)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn later(from: Instant, millis: u64) -> Instant {
        from + Duration::from_millis(millis)
    }

    #[test]
    fn a_cursor_that_moved_leaves_a_trail_that_fades_and_goes() {
        let (mut moving, start) = (Moving::default(), Instant::now());
        // Standing still: nothing to paint, nothing moving.
        assert_eq!(moving.frame(Some((10.0, 40.0)), 20.0, start, true, false), (Vec::new(), false));
        assert_eq!(moving.frame(Some((10.0, 40.0)), 20.0, later(start, 16), true, false), (Vec::new(), false));
        // It moves: the place it left is painted, as high as a line, and fainter than a cursor.
        let (dots, still) = moving.frame(Some((60.0, 40.0)), 20.0, later(start, 32), true, false);
        assert_eq!(dots.len(), 1);
        assert_eq!((dots[0].x, dots[0].y, dots[0].height), (10.0, 40.0, 20.0));
        assert!(dots[0].opacity > 0.0 && dots[0].opacity < TRAIL_STRENGTH);
        assert!(still);
        // A little later the same place is fainter.
        let (fainter, _) = moving.frame(Some((60.0, 40.0)), 20.0, later(start, 120), true, false);
        assert!(fainter[0].opacity < dots[0].opacity);
        // And after its time it is gone, and nothing moves any more.
        assert_eq!(moving.frame(Some((60.0, 40.0)), 20.0, later(start, 600), true, false), (Vec::new(), false));
    }

    #[test]
    fn a_typed_letter_throws_sparks_that_rise_fall_and_die() {
        let (mut moving, start) = (Moving::default(), Instant::now());
        moving.typed();
        let (dots, still) = moving.frame(Some((100.0, 200.0)), 20.0, start, false, true);
        assert_eq!(dots.len(), SPARKS_A_LETTER);
        assert!(still);
        // They start at the middle of the cursor.
        assert!(dots.iter().all(|dot| dot.x == 100.0 && dot.y == 210.0 && dot.opacity == 1.0));
        // A moment later they have gone up and apart, and are fainter.
        let (soon, _) = moving.frame(Some((100.0, 200.0)), 20.0, later(start, 80), false, true);
        assert!(soon.iter().all(|dot| dot.y < 210.0 && dot.opacity < 1.0));
        assert!(soon.iter().any(|dot| dot.x < 100.0) && soon.iter().any(|dot| dot.x > 100.0));
        // After a second all are gone.
        assert_eq!(moving.frame(Some((100.0, 200.0)), 20.0, later(start, 1000), false, true), (Vec::new(), false));
    }

    #[test]
    fn typing_fast_never_fills_the_window_with_sparks() {
        let (mut moving, start) = (Moving::default(), Instant::now());
        for step in 0..200 {
            for _ in 0..10 {
                moving.typed();
            }
            let (dots, _) = moving.frame(Some((0.0, 0.0)), 20.0, later(start, step), false, true);
            assert!(dots.len() <= MOST_SPARKS);
        }
    }

    #[test]
    fn with_both_switched_off_nothing_is_kept_or_painted() {
        let (mut moving, start) = (Moving::default(), Instant::now());
        moving.typed();
        moving.frame(Some((0.0, 0.0)), 20.0, start, true, true);
        moving.frame(Some((50.0, 0.0)), 20.0, later(start, 16), true, true);
        // Switched off (another template was chosen): gone at once.
        assert_eq!(moving.frame(Some((50.0, 0.0)), 20.0, later(start, 32), false, false), (Vec::new(), false));
        // A letter typed while it is off throws nothing later.
        moving.typed();
        moving.frame(Some((50.0, 0.0)), 20.0, later(start, 48), false, false);
        assert_eq!(moving.frame(Some((50.0, 0.0)), 20.0, later(start, 64), false, true).0, Vec::new());
    }

    #[test]
    fn without_a_cursor_to_see_nothing_new_starts() {
        let (mut moving, start) = (Moving::default(), Instant::now());
        moving.typed();
        assert_eq!(moving.frame(None, 20.0, start, true, true), (Vec::new(), false));
    }
}
