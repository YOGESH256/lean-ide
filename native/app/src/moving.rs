//! What moves over the whole window: stars, rain, snow and the like.
//!
//! No screen code here. Given what moves, how large the window is and how many seconds have
//! passed, this says where every little thing is at that moment. Nothing is remembered from
//! one moment to the next: where a raindrop is follows from its number and the time alone, so
//! the same moment always gives the same picture (which is what makes it testable), and a
//! window that was not drawn for a while simply picks up where the time now is.

use config::{Motion, MotionKind};

/// One thing to paint at one moment: where, how large, how strongly (0 to 1, on top of the
/// motion's own strength), and whether it is round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub opacity: f32,
    pub round: bool,
}

/// The most things one moment is drawn with. More could not be told apart, and the window
/// must not slow down for its background.
pub const MOST_SPOTS: usize = 6000;

/// The window size that "amount" is meant for. A larger window gets more of everything, so
/// that it looks as full; a smaller one less.
const USUAL_AREA: f32 = 1100.0 * 720.0;

/// A number from 0 up to (not including) 1 that looks random but is always the same for the
/// same two numbers. `index` is which thing (the 17th raindrop) and `what` which of its
/// properties (its place, its speed).
pub fn chance(index: u32, what: u32) -> f32 {
    // A well-known way to stir the bits of a number thoroughly (from the "wang hash" family).
    let mut n = index.wrapping_mul(0x9E37_79B1) ^ what.wrapping_mul(0x85EB_CA6B).wrapping_add(0x27D4_EB2F);
    n = (n ^ 61) ^ (n >> 16);
    n = n.wrapping_mul(9);
    n ^= n >> 4;
    n = n.wrapping_mul(0x27D4_EB2D);
    n ^= n >> 15;
    (n >> 8) as f32 / (1u32 << 24) as f32
}

/// How many things there are: between `few` and `many` as `amount` goes from 0 to 1, more in
/// a larger window, and never more than can be drawn.
fn count(motion: &Motion, few: f32, many: f32, width: f32, height: f32) -> usize {
    let for_size = (width * height / USUAL_AREA).clamp(0.3, 4.0);
    (((few + (many - few) * motion.amount) * for_size).round() as usize).min(MOST_SPOTS)
}

/// Where `at` lies when what runs off one end comes back in at the other: always from 0 up
/// to `length`. `at` may be a very large number (a speed times days of time).
fn wrapped(at: f64, length: f32) -> f32 {
    if length <= 0.0 { 0.0 } else { at.rem_euclid(length as f64) as f32 }
}

/// The sine and the cosine of a number that may be very large, as short numbers.
fn sin(angle: f64) -> f32 {
    angle.sin() as f32
}

fn cos(angle: f64) -> f32 {
    angle.cos() as f32
}

/// Everything that is to be painted at `seconds` in a window of that size.
///
/// The time is kept as a number with many more digits than a place on screen needs (`f64`).
/// An app can stay open for days: with the short kind, after a few hours a raindrop's place
/// (its speed times the time) could only be told to a couple of pixels, and it would jerk.
/// Each thing's place is worked out with the long kind and only then made short.
pub fn spots(motion: &Motion, width: f32, height: f32, seconds: f64) -> Vec<Spot> {
    if width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let time = seconds * motion.speed as f64;
    let mut spots = match motion.kind {
        MotionKind::Stars => stars(motion, width, height, time),
        MotionKind::Rain => rain(motion, width, height, time),
        MotionKind::Snow => snow(motion, width, height, time),
        MotionKind::Matrix => matrix(motion, width, height, time),
        MotionKind::Blobs => blobs(motion, width, height, time),
        MotionKind::Fireflies => fireflies(motion, width, height, time),
    };
    spots.truncate(MOST_SPOTS);
    spots
}

/// Points of light that stay where they are. Each flickers at its own pace; one in ten is a
/// larger one.
fn stars(motion: &Motion, width: f32, height: f32, time: f64) -> Vec<Spot> {
    (0..count(motion, 40.0, 420.0, width, height) as u32)
        .map(|star| {
            let size = if chance(star, 3) > 0.9 { 2.5 } else { 1.0 + chance(star, 4) };
            let pace = 0.6 + 2.0 * chance(star, 5);
            let flicker = 0.5 + 0.5 * sin(time * pace as f64 + (chance(star, 6) * std::f32::consts::TAU) as f64);
            Spot { x: chance(star, 1) * width, y: chance(star, 2) * height, width: size, height: size, opacity: 0.3 + 0.7 * flicker, round: true }
        })
        .collect()
}

/// Thin streaks falling fast. A streak is three short pieces, each a pixel further left than
/// the one above it: that is as aslant as upright rectangles can be.
fn rain(motion: &Motion, width: f32, height: f32, time: f64) -> Vec<Spot> {
    let mut spots = Vec::new();
    for drop in 0..count(motion, 30.0, 360.0, width, height) as u32 {
        let length = 10.0 + 12.0 * chance(drop, 3);
        let falls = 500.0 + 500.0 * chance(drop, 4);
        // It falls through the window and a little beyond, then starts again at the top.
        let y = wrapped((chance(drop, 2) * (height + length)) as f64 + time * falls as f64, height + length) - length;
        let x = wrapped((chance(drop, 1) * width - y * 0.12) as f64, width);
        let opacity = 0.35 + 0.4 * chance(drop, 5);
        for piece in 0..3 {
            let piece = piece as f32;
            spots.push(Spot { x: x - piece, y: y + piece * length / 3.0, width: 1.0, height: length / 3.0, opacity, round: false });
        }
    }
    spots
}

/// Soft dots falling slowly, each swaying from side to side at its own pace.
fn snow(motion: &Motion, width: f32, height: f32, time: f64) -> Vec<Spot> {
    (0..count(motion, 25.0, 300.0, width, height) as u32)
        .map(|flake| {
            let size = 2.0 + 2.5 * chance(flake, 3);
            // Larger flakes are nearer, so they fall faster.
            let falls = 14.0 + 16.0 * size * (0.6 + 0.4 * chance(flake, 4));
            let sway = sin(time * (0.5 + chance(flake, 5)) as f64 + (chance(flake, 6) * std::f32::consts::TAU) as f64) * 14.0;
            Spot {
                x: wrapped((chance(flake, 1) * width + sway) as f64, width),
                y: wrapped((chance(flake, 2) * (height + size)) as f64 + time * falls as f64, height + size) - size,
                width: size,
                height: size,
                opacity: 0.45 + 0.55 * chance(flake, 7),
                round: true,
            }
        })
        .collect()
}

/// How far apart the columns and the marks of the falling-marks picture are, in pixels.
const MATRIX_STEP: f32 = 14.0;
/// How many marks long the tail behind a head is.
const MATRIX_TAIL: usize = 16;

/// Columns of marks running down. A column has a bright head and a tail that fades behind it;
/// the marks sit on a grid and change their width a few times a second, as changing letters
/// would. How many columns run is what `amount` says.
fn matrix(motion: &Motion, width: f32, height: f32, time: f64) -> Vec<Spot> {
    let mut spots = Vec::new();
    let tail = MATRIX_TAIL as f32 * MATRIX_STEP;
    // The marks change shape four times a second, all at the same beat.
    let beat = (time * 4.0).floor().rem_euclid(u32::MAX as f64) as u32;
    for column in 0..(width / MATRIX_STEP).ceil() as u32 {
        if chance(column, 1) > 0.25 + 0.75 * motion.amount {
            continue;
        }
        let falls = 70.0 + 170.0 * chance(column, 2);
        let head = wrapped((chance(column, 3) * (height + tail)) as f64 + time * falls as f64, height + tail);
        // The head is on the grid's row it has reached.
        let head_row = (head / MATRIX_STEP).floor();
        for behind in 0..MATRIX_TAIL {
            let row = head_row - behind as f32;
            let y = row * MATRIX_STEP;
            if y < -MATRIX_STEP || y > height {
                continue;
            }
            let wide = 4.0 + 6.0 * chance(column.wrapping_mul(977).wrapping_add(row as i32 as u32), beat);
            let fade = 1.0 - behind as f32 / MATRIX_TAIL as f32;
            spots.push(Spot { x: column as f32 * MATRIX_STEP + (MATRIX_STEP - wide) / 2.0, y, width: wide, height: MATRIX_STEP - 4.0, opacity: if behind == 0 { 1.0 } else { 0.75 * fade * fade }, round: false });
        }
    }
    spots
}

/// How many rings a soft patch is painted with: each a little smaller and on top of the last,
/// so that the patch is strongest in its middle and fades towards its edge.
const BLOB_RINGS: usize = 32;

/// A few large soft patches drifting about, each on a slow looping path of its own.
fn blobs(motion: &Motion, width: f32, height: f32, time: f64) -> Vec<Spot> {
    let mut spots = Vec::new();
    for blob in 0..(3.0 + motion.amount * 5.0).round() as u32 {
        let x = width * (0.5 + 0.42 * sin(time * (0.05 * (1.0 + chance(blob, 1))) as f64 + (chance(blob, 2) * std::f32::consts::TAU) as f64));
        let y = height * (0.5 + 0.42 * cos(time * (0.04 * (1.0 + chance(blob, 3))) as f64 + (chance(blob, 4) * std::f32::consts::TAU) as f64));
        let radius = width.min(height) * (0.2 + 0.16 * chance(blob, 5));
        for ring in 0..BLOB_RINGS {
            let r = radius * (1.0 - ring as f32 / BLOB_RINGS as f32);
            // Many faint rings, so that no single edge can be seen.
            spots.push(Spot { x: x - r, y: y - r, width: 2.0 * r, height: 2.0 * r, opacity: 0.024, round: true });
        }
    }
    spots
}

/// A few small lights wandering in slow loops. Each glows and dims at its own pace, and has a
/// faint halo.
fn fireflies(motion: &Motion, width: f32, height: f32, time: f64) -> Vec<Spot> {
    let mut spots = Vec::new();
    for fly in 0..count(motion, 6.0, 46.0, width, height) as u32 {
        let loops = sin(time * (0.3 + 0.5 * chance(fly, 3)) as f64 + (chance(fly, 4) * 6.0) as f64) * 46.0;
        let x = wrapped((chance(fly, 1) * width + loops) as f64 + time * (4.0 * (chance(fly, 5) - 0.5)) as f64, width);
        let y = wrapped((chance(fly, 2) * height + cos(time * (0.25 + 0.5 * chance(fly, 6)) as f64 + (chance(fly, 7) * 6.0) as f64) * 34.0) as f64, height);
        let glow = (0.5 + 0.5 * sin(time * (0.8 + chance(fly, 8)) as f64 + (chance(fly, 9) * std::f32::consts::TAU) as f64)).powi(2);
        for (size, strength) in [(14.0, 0.06), (7.0, 0.18), (2.5, 1.0)] {
            spots.push(Spot { x: x - size / 2.0, y: y - size / 2.0, width: size, height: size, opacity: strength * (0.15 + 0.85 * glow), round: true });
        }
    }
    spots
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motion(kind: MotionKind) -> Motion {
        Motion { kind, amount: 0.5, speed: 1.0, color: None, opacity: 0.6, front: false }
    }

    const ALL: [MotionKind; 6] = [MotionKind::Stars, MotionKind::Rain, MotionKind::Snow, MotionKind::Matrix, MotionKind::Blobs, MotionKind::Fireflies];

    #[test]
    fn chance_is_always_the_same_for_the_same_numbers_and_spread_out() {
        assert_eq!(chance(17, 3), chance(17, 3));
        assert_ne!(chance(17, 3), chance(18, 3));
        assert_ne!(chance(17, 3), chance(17, 4));
        let values: Vec<f32> = (0..2000).map(|i| chance(i, 1)).collect();
        assert!(values.iter().all(|v| (0.0..1.0).contains(v)));
        // Spread over the whole range: about a quarter in each quarter.
        for quarter in 0..4 {
            let (from, to) = (quarter as f32 * 0.25, quarter as f32 * 0.25 + 0.25);
            let inside = values.iter().filter(|v| **v >= from && **v < to).count();
            assert!((400..600).contains(&inside), "{inside} of 2000 between {from} and {to}");
        }
    }

    #[test]
    fn the_same_moment_always_gives_the_same_picture_and_another_moment_another() {
        for kind in ALL {
            let now = spots(&motion(kind), 1100.0, 720.0, 12.5);
            assert!(!now.is_empty(), "{kind:?} shows nothing");
            assert_eq!(now, spots(&motion(kind), 1100.0, 720.0, 12.5), "{kind:?}");
            assert_ne!(now, spots(&motion(kind), 1100.0, 720.0, 13.5), "{kind:?} does not move");
        }
    }

    #[test]
    fn everything_is_inside_the_window_or_just_coming_into_it() {
        for kind in ALL {
            for seconds in [0.0, 3.3, 77.0, 4000.0] {
                // "Just coming into it": a raindrop starts its fall a streak's length above
                // the window, so that it does not pop up whole at the top edge.
                let outside = 25.0;
                for spot in spots(&motion(kind), 1100.0, 720.0, seconds) {
                    assert!(spot.x + spot.width >= -outside && spot.x <= 1100.0 + outside, "{kind:?} at {seconds}: {spot:?}");
                    assert!(spot.y + spot.height >= -outside && spot.y <= 720.0 + outside, "{kind:?} at {seconds}: {spot:?}");
                    assert!(spot.opacity > 0.0 && spot.opacity <= 1.0, "{kind:?}: {spot:?}");
                    assert!(spot.width > 0.0 && spot.height > 0.0, "{kind:?}: {spot:?}");
                }
            }
        }
    }

    #[test]
    fn more_is_asked_for_more_is_shown_and_never_too_much() {
        for kind in ALL {
            let with = |amount: f32, width: f32, height: f32| spots(&Motion { amount, ..motion(kind) }, width, height, 5.0).len();
            assert!(with(1.0, 1100.0, 720.0) > with(0.0, 1100.0, 720.0), "{kind:?}");
            // The largest screen with everything turned up is still within what can be drawn.
            assert!(with(1.0, 5120.0, 2880.0) <= MOST_SPOTS, "{kind:?}: {}", with(1.0, 5120.0, 2880.0));
        }
        // A window with no size has nothing in it.
        assert!(spots(&motion(MotionKind::Rain), 0.0, 720.0, 1.0).is_empty());
    }

    #[test]
    fn stars_stay_where_they_are_and_rain_falls() {
        let at = |kind, seconds| spots(&motion(kind), 1100.0, 720.0, seconds);
        // A star only changes how strongly it shows.
        for (before, after) in at(MotionKind::Stars, 1.0).iter().zip(at(MotionKind::Stars, 1.3)) {
            assert_eq!((before.x, before.y), (after.x, after.y));
        }
        // A raindrop is lower a moment later (unless it just left at the bottom).
        let (before, after) = (at(MotionKind::Rain, 1.0), at(MotionKind::Rain, 1.01));
        let lower = before.iter().zip(&after).filter(|(b, a)| a.y > b.y).count();
        assert!(lower * 10 >= before.len() * 9, "{lower} of {} fell", before.len());
    }

    #[test]
    fn after_days_of_running_things_still_move_smoothly() {
        // Eleven days in: from one picture to the next (a thirtieth of a second) a raindrop
        // falls as far as its speed says, not in jumps of several pixels.
        let days = 11.0 * 24.0 * 3600.0;
        let (before, after) = (spots(&motion(MotionKind::Rain), 1100.0, 720.0, days), spots(&motion(MotionKind::Rain), 1100.0, 720.0, days + 1.0 / 30.0));
        let falls: Vec<f32> = before.iter().zip(&after).map(|(b, a)| a.y - b.y).filter(|fall| *fall > 0.0).collect();
        assert!(falls.len() * 10 >= before.len() * 8);
        // Speeds are 500 to 1000 pixels a second: 16.7 to 33.3 pixels a picture.
        assert!(falls.iter().all(|fall| (16.0..=34.0).contains(fall)), "{:?}", &falls[..6]);
        // And a snowflake, which falls slowly, moves by a fraction of a pixel, not by none.
        let (before, after) = (spots(&motion(MotionKind::Snow), 1100.0, 720.0, days), spots(&motion(MotionKind::Snow), 1100.0, 720.0, days + 1.0 / 30.0));
        let moved = before.iter().zip(&after).filter(|(b, a)| a.y > b.y && a.y - b.y < 4.0).count();
        assert!(moved * 10 >= before.len() * 9, "{moved} of {}", before.len());
    }

    #[test]
    fn faster_means_the_same_picture_sooner() {
        let twice = Motion { speed: 2.0, ..motion(MotionKind::Snow) };
        assert_eq!(spots(&twice, 1100.0, 720.0, 5.0), spots(&motion(MotionKind::Snow), 1100.0, 720.0, 10.0));
    }
}
