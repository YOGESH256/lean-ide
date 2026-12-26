//! A small creature that lives at the bottom of the window.
//!
//! No screen code here. Like everything that moves (`moving.rs`), where the pet is and what it
//! does follows from the time alone: it walks to and fro for a while, then rests, then walks
//! on from where it stopped. It is made of a few rounded boxes: a body, two eyes, a shadow.

use config::{Pet, PetKind};

/// What a part of the pet is, which says what colour it gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Body,
    Eye,
    Shadow,
}

/// One rounded box of the pet at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// How round its corners are, in pixels (half its smaller side makes it a circle or pill).
    pub radius: f32,
    pub tone: Tone,
}

/// One "unit" of the pet at the usual size, in pixels. A blob is six units wide and five high.
const UNIT: f32 = 4.0;
/// How fast it gets along, in pixels a second at the usual size.
const PACE: f32 = 26.0;
/// It walks for this long, then rests for that long, and so on (seconds).
const WALKS: f32 = 14.0;
const RESTS: f32 = 6.0;
/// One hop takes this long (seconds).
const HOP: f32 = 0.55;
/// It blinks this often, for this long (seconds).
const BLINK_EVERY: f32 = 3.7;
const BLINK_LASTS: f32 = 0.13;
/// How near the edge of the window it turns round, in units.
const EDGE: f32 = 3.0;

/// How long it has walked in all at `seconds`, and whether it is resting right now. While it
/// rests the walked time stands still, which is what makes it go on from where it stopped.
fn walked(seconds: f64) -> (f64, bool) {
    let round = (WALKS + RESTS) as f64;
    let (rounds, into) = ((seconds / round).floor(), seconds.rem_euclid(round));
    (rounds * WALKS as f64 + into.min(WALKS as f64), into >= WALKS as f64)
}

/// The pet at `seconds`, in a window `width` wide, standing on the line `ground` pixels from
/// the top. Empty when the window is too narrow for it to go anywhere.
///
/// The time has many digits (`f64`), like everywhere that things move: the app may be open
/// for days. Everything that repeats is cut down to within one of its rounds first (one hop,
/// one walk to and fro, one blink) and is a short number from there on.
pub fn parts(pet: &Pet, width: f32, ground: f32, seconds: f64) -> Vec<Part> {
    let unit = UNIT * pet.size;
    let (body_w, body_h) = match pet.kind {
        PetKind::Blob => (6.0 * unit, 5.0 * unit),
        PetKind::Ghost => (6.0 * unit, 7.0 * unit),
    };
    let room = width - 2.0 * EDGE * unit - body_w;
    if room <= 0.0 {
        return Vec::new();
    }
    let (walked, resting) = walked(seconds);
    // To and fro: the way there, then the way back.
    let along = (walked * (PACE * pet.size) as f64).rem_euclid(2.0 * room as f64) as f32;
    let (at, heading_right) = if along <= room { (along, true) } else { (2.0 * room - along, false) };
    let left = EDGE * unit + at;
    // Eyes closed while resting, and for a moment every few seconds.
    let eyes_shut = resting || seconds.rem_euclid(BLINK_EVERY as f64) < BLINK_LASTS as f64;
    // How far into the hop it is, from 0 to 1, and the time within one slow round of the
    // things that sway (two pi seconds times a hundred is a whole number of every sway).
    let hop = (walked.rem_euclid(HOP as f64) / HOP as f64) as f32;
    let sway = seconds.rem_euclid(200.0 * std::f64::consts::PI) as f32;
    match pet.kind {
        PetKind::Blob => blob(left, ground, unit, body_w, body_h, hop, sway, resting, heading_right, eyes_shut),
        PetKind::Ghost => ghost(left, ground, unit, body_w, body_h, sway, resting, heading_right, eyes_shut),
    }
}

/// A round soft one. Walking, it hops: up and down once per hop, flat and wide as it lands,
/// tall and narrow at the top. Resting, it sits and breathes.
#[allow(clippy::too_many_arguments)]
fn blob(left: f32, ground: f32, unit: f32, body_w: f32, body_h: f32, hop: f32, seconds: f32, resting: bool, heading_right: bool, eyes_shut: bool) -> Vec<Part> {
    // How high it is in its hop, from 0 (on the ground) to 1 (at the top).
    let up = if resting { 0.0 } else { (std::f32::consts::PI * hop).sin().abs() };
    let breath = if resting { 0.04 * (seconds * 1.6).sin() } else { 0.0 };
    // Squashed on the ground, stretched in the air; what it loses in height it gains in width.
    let tall = 0.84 + 0.22 * up + breath;
    let wide = 1.16 - 0.2 * up - breath;
    let (w, h) = (body_w * wide, body_h * tall);
    let x = left + (body_w - w) / 2.0;
    let y = ground - h - up * 1.7 * unit;
    let mut parts = vec![
        // The shadow stays on the ground and gets smaller as the blob goes up.
        Part { x: left + body_w * 0.12 * (1.0 + up), y: ground - unit * 0.7, width: body_w * (0.76 - 0.24 * up), height: unit * 0.7, radius: unit * 0.35, tone: Tone::Shadow },
        Part { x, y, width: w, height: h, radius: w.min(h) / 2.0, tone: Tone::Body },
    ];
    parts.extend(eyes(x, y, w, h, unit, heading_right, eyes_shut));
    parts
}

/// A little ghost: round on top, three round lobes along its bottom edge, floating a hand
/// above the ground and bobbing. Resting, it bobs more slowly, lower down.
#[allow(clippy::too_many_arguments)]
fn ghost(left: f32, ground: f32, unit: f32, body_w: f32, body_h: f32, seconds: f32, resting: bool, heading_right: bool, eyes_shut: bool) -> Vec<Part> {
    let bob = if resting { (seconds * 1.1).sin() * 0.4 * unit + 1.2 * unit } else { (seconds * 2.6).sin() * 0.9 * unit + 3.0 * unit };
    let y = ground - body_h - bob;
    let lobe = body_w / 3.0;
    let mut parts = vec![
        Part { x: left + body_w * 0.15, y: ground - unit * 0.6, width: body_w * 0.7, height: unit * 0.6, radius: unit * 0.3, tone: Tone::Shadow },
        // The head and shoulders: a box whose corners are as round as it is wide.
        Part { x: left, y, width: body_w, height: body_h - lobe / 2.0, radius: body_w / 2.0, tone: Tone::Body },
        // Its lower half, square, so that the round box above does not end in a point.
        Part { x: left, y: y + body_h / 2.0 - lobe / 2.0, width: body_w, height: body_h / 2.0, radius: 0.0, tone: Tone::Body },
    ];
    // Three lobes hang below the square part: the wavy hem.
    for nth in 0..3 {
        parts.push(Part { x: left + nth as f32 * lobe, y: y + body_h - lobe, width: lobe, height: lobe, radius: lobe / 2.0, tone: Tone::Body });
    }
    parts.extend(eyes(left, y, body_w, body_h * 0.75, unit, heading_right, eyes_shut));
    parts
}

/// Two eyes in the upper part of a body, a little towards the side it is heading for. Shut,
/// each is a thin line.
fn eyes(x: f32, y: f32, w: f32, h: f32, unit: f32, heading_right: bool, shut: bool) -> Vec<Part> {
    let look = if heading_right { 0.5 * unit } else { -0.5 * unit };
    let (eye_w, eye_h) = if shut { (1.3 * unit, 0.3 * unit) } else { (0.95 * unit, 1.25 * unit) };
    let top = y + h * 0.36 - eye_h / 2.0;
    [-1.0_f32, 1.0]
        .map(|side| Part { x: x + w / 2.0 + side * 1.15 * unit - eye_w / 2.0 + look, y: top, width: eye_w, height: eye_h, radius: eye_w.min(eye_h) / 2.0, tone: Tone::Eye })
        .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pet(kind: PetKind) -> Pet {
        Pet { kind, color: None, size: 1.0 }
    }

    fn body(parts: &[Part]) -> Part {
        *parts.iter().find(|part| part.tone == Tone::Body).unwrap()
    }

    #[test]
    fn it_has_a_body_two_eyes_and_a_shadow_and_stays_inside_the_window() {
        for kind in [PetKind::Blob, PetKind::Ghost] {
            for step in 0..400 {
                let seconds = step as f64 * 0.37;
                let parts = parts(&pet(kind), 900.0, 600.0, seconds);
                assert_eq!(parts.iter().filter(|part| part.tone == Tone::Eye).count(), 2, "{kind:?}");
                assert_eq!(parts.iter().filter(|part| part.tone == Tone::Shadow).count(), 1, "{kind:?}");
                for part in &parts {
                    assert!(part.x >= 0.0 && part.x + part.width <= 900.0, "{kind:?} at {seconds}: {part:?}");
                    // Never below the ground it stands on.
                    assert!(part.y + part.height <= 600.5 && part.y >= 0.0, "{kind:?} at {seconds}: {part:?}");
                    assert!(part.width > 0.0 && part.height > 0.0 && part.radius >= 0.0);
                }
            }
        }
    }

    #[test]
    fn it_walks_then_rests_then_walks_on_from_where_it_stopped() {
        let at = |seconds: f64| body(&parts(&pet(PetKind::Blob), 900.0, 600.0, seconds)).x + body(&parts(&pet(PetKind::Blob), 900.0, 600.0, seconds)).width / 2.0;
        // Walking: further along a second later.
        assert!(at(3.0) > at(2.0) + 10.0);
        // Resting (from 14 to 20 seconds): it stays put, and its eyes are shut.
        assert!((at(15.0) - at(18.0)).abs() < 1.0);
        let resting = parts(&pet(PetKind::Blob), 900.0, 600.0, 16.0);
        let eye = resting.iter().find(|part| part.tone == Tone::Eye).unwrap();
        assert!(eye.height < eye.width);
        // On its feet again: it goes on from there, not from somewhere else.
        assert!((at(20.2) - at(19.0)).abs() < 12.0);
        assert!(at(22.0) > at(20.2));
    }

    #[test]
    fn it_turns_round_at_the_edges_and_looks_where_it_goes() {
        let eyes_at = |seconds: f64| {
            let parts = parts(&pet(PetKind::Ghost), 300.0, 400.0, seconds);
            let middle = body(&parts).x + body(&parts).width / 2.0;
            let eyes: f32 = parts.iter().filter(|part| part.tone == Tone::Eye).map(|part| part.x + part.width / 2.0).sum::<f32>() / 2.0;
            (middle, eyes - middle)
        };
        // A narrow window: it gets to the far edge and comes back within its first walk.
        let (start, looks_first) = eyes_at(0.5);
        let positions: Vec<f32> = (0..130).map(|step| eyes_at(step as f64 * 0.1).0).collect();
        let furthest = positions.iter().cloned().fold(0.0, f32::max);
        assert!(furthest > start + 100.0);
        assert!(positions.last().unwrap() < &furthest);
        // Heading right its eyes are right of its middle; heading back, left of it.
        assert!(looks_first > 0.0);
        let turned = (0..130).map(|step| eyes_at(step as f64 * 0.1)).find(|(_, looks)| *looks < 0.0);
        assert!(turned.is_some());
    }

    #[test]
    fn a_blob_hops_and_is_flat_when_it_lands() {
        let blob = |seconds: f64| body(&parts(&pet(PetKind::Blob), 900.0, 600.0, seconds));
        // Over one hop it leaves the ground and comes back.
        let heights: Vec<f32> = (0..=22).map(|step| 600.0 - (blob(step as f64 * HOP as f64 / 22.0).y + blob(step as f64 * HOP as f64 / 22.0).height)).collect();
        assert!(heights[0] < 0.5 && heights[11] > 4.0 && heights[22] < 0.5, "{heights:?}");
        // On the ground it is wider and flatter than at the top of the hop.
        assert!(blob(0.0).width > blob(HOP as f64 / 2.0).width && blob(0.0).height < blob(HOP as f64 / 2.0).height);
    }

    #[test]
    fn after_days_of_running_it_still_hops_smoothly() {
        // Eleven days in, over one hop in steps of a sixtieth of a second: it rises and comes
        // down without standing still or jumping.
        let days = 11.0 * 24.0 * 3600.0;
        let heights: Vec<f32> = (0..40).map(|step| body(&parts(&pet(PetKind::Blob), 900.0, 600.0, days + step as f64 / 60.0)).y).collect();
        let steps: Vec<f32> = heights.windows(2).map(|pair| (pair[1] - pair[0]).abs()).collect();
        assert!(steps.iter().filter(|step| **step > 0.0).count() >= 34, "{steps:?}");
        assert!(steps.iter().all(|step| *step < 3.0), "{steps:?}");
    }

    #[test]
    fn a_larger_pet_is_larger_and_a_window_too_narrow_has_none() {
        let large = Pet { size: 2.0, ..pet(PetKind::Blob) };
        assert!(body(&parts(&large, 900.0, 600.0, 0.0)).width > 1.9 * body(&parts(&pet(PetKind::Blob), 900.0, 600.0, 0.0)).width);
        assert!(parts(&pet(PetKind::Blob), 40.0, 600.0, 0.0).is_empty());
        // The same moment is always the same picture.
        assert_eq!(parts(&pet(PetKind::Ghost), 900.0, 600.0, 7.7), parts(&pet(PetKind::Ghost), 900.0, 600.0, 7.7));
    }
}
