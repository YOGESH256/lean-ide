//! What is behind the blocks, and the pieces the blocks lie on.
//!
//! A window is painted in layers, from the back: its own colour (or the blurred desktop, for
//! glass), a gradient, a picture, a pattern of lines or dots; then the bars and the groups of
//! blocks, each on a coat of its own (`Theme::surface`); and last, when the template says so,
//! the pattern again in front of everything. The main window and a block's own window paint
//! the same layers, so they are made here once.

use crate::films;
use crate::moving;
use crate::theme::Theme;
use config::{Motion, Pattern, PatternKind, Pet};
use gpui::{AnyElement, App, BoxShadow, Div, Global, Hsla, ObjectFit, SharedString, canvas, div, fill, img, linear_color_stop, linear_gradient, point, prelude::*, px, size};
use std::time::Instant;

/// The most lines or dots one pattern is drawn with. A pattern that would need more (dots two
/// pixels apart on a large screen) is drawn wider apart instead: nobody could tell them apart
/// anyway, and the window must not slow down for a background.
const MOST_MARKS: usize = 12_000;

/// When the program started, for everything that moves: how many seconds have passed since
/// then says where each moving thing is (see `moving.rs`). One clock for every window, so
/// that a block in a window of its own shows the same moment as the main window.
pub struct Clock(pub Instant);

impl Global for Clock {}

/// The seconds that have passed on the clock; 0 before it was started.
/// (A number with many digits, `f64`: the app may be open for days, and what moves is still
/// placed to a fraction of a pixel. See `moving.rs`.)
pub fn seconds(cx: &App) -> f64 {
    cx.try_global::<Clock>().map_or(0.0, |clock| clock.0.elapsed().as_secs_f64())
}

/// The picture that one block has behind it, when the template gives it one. It fills the
/// element it is put into, which must be `relative`, is cropped to fill it, and has corners
/// as round as `radius`. A picture that moves (a GIF, an animated WebP) plays by itself,
/// without sound, and so does a film (see `films.rs`).
pub fn block_picture(theme: &Theme, block: &str, radius: f32) -> Option<AnyElement> {
    let (path, strength) = theme.block_pictures.get(block)?;
    if config::is_film(path) {
        let coat = theme.under_block().opacity(1.0 - strength);
        return Some(films::layer(path.clone(), radius, coat.into()));
    }
    // The name is what lets the toolkit remember which frame of a moving picture is showing:
    // a picture without one stays on its first frame.
    let name = SharedString::from(format!("block-picture-{block}"));
    Some(img(path.clone()).id(name).absolute().inset_0().size_full().rounded(px(radius)).object_fit(ObjectFit::Cover).opacity(*strength).into_any_element())
}

/// The layers behind the bars and blocks, in the order they are painted. They fill the
/// element they are put into, which must be `relative`. `seconds` is the moment to show of
/// what moves.
pub fn behind(theme: &Theme, seconds: f64) -> Vec<AnyElement> {
    let mut layers = Vec::new();
    if let Some((from, to, angle)) = theme.gradient {
        let gradient = linear_gradient(angle, linear_color_stop(from, 0.0), linear_color_stop(to, 1.0));
        layers.push(div().absolute().inset_0().size_full().bg(gradient).into_any_element());
    }
    // The picture is cropped to fill the window.
    if let Some(path) = theme.image.clone().filter(|path| config::is_film(path)) {
        // What is under a film cannot be seen through it, so it is laid over it, thinned out.
        let rest = 1.0 - theme.image_opacity;
        let coat = match theme.gradient {
            Some((from, to, angle)) => linear_gradient(angle, linear_color_stop(from.opacity(rest), 0.0), linear_color_stop(to.opacity(rest), 1.0)),
            None => theme.under_window_picture().opacity(rest).into(),
        };
        layers.push(films::layer(path, 0.0, coat));
    } else if let Some(path) = theme.image.clone() {
        // Named, so that a picture that moves is played and not held on its first frame.
        layers.push(img(path).id("window-picture").absolute().inset_0().size_full().object_fit(ObjectFit::Cover).opacity(theme.image_opacity).into_any_element());
    }
    if let Some((pattern, colour)) = theme.pattern.clone().filter(|(pattern, _)| !pattern.front) {
        layers.push(draw_pattern(pattern, colour));
    }
    if let Some((motion, colour)) = theme.motion.clone().filter(|(motion, _)| !motion.front) {
        layers.push(draw_motion(motion, colour, seconds));
    }
    layers
}

/// The layer in front of everything, when the template asks for one: the lines of an old
/// screen lie over the text too. It takes no clicks; they go to what is under it.
pub fn in_front(theme: &Theme, seconds: f64, pet_ground: Option<f32>) -> Vec<AnyElement> {
    let mut layers = Vec::new();
    // The pet lives in the main window only, on the line `pet_ground` pixels above the
    // window's bottom edge (the top of the status bar, when there is one).
    if let (Some((pet, colour)), Some(above_bottom)) = (theme.pet.clone(), pet_ground) {
        layers.push(draw_pet(pet, colour, above_bottom, seconds));
    }
    if let Some((motion, colour)) = theme.motion.clone().filter(|(motion, _)| motion.front) {
        layers.push(draw_motion(motion, colour, seconds));
    }
    if let Some((pattern, colour)) = theme.pattern.clone().filter(|(pattern, _)| pattern.front) {
        layers.push(draw_pattern(pattern, colour));
    }
    layers
}

/// A piece: what a group of blocks lies on. One coat of the blocks' background, as solid as
/// the template says; round corners, a line around it and a shadow under it when it asks for
/// them. Nothing here cuts what is inside to the round corners (the toolkit can only cut to
/// straight edges), so the piece keeps what it holds a little away from its edge instead: far
/// enough that a square thing inside never reaches past the curve.
pub fn piece(theme: &Theme) -> Div {
    let mut piece = div().bg(theme.surface);
    if theme.radius > 0.0 {
        piece = piece.rounded(px(theme.radius)).p(px(inset(theme.radius)));
    }
    if theme.border > 0.0 {
        piece = piece.border(px(theme.border)).border_color(theme.line);
    }
    // A shadow is painted under the whole piece, not only around it. Under a piece that is
    // see-through it would show as a grey cast on everything the piece holds, so only a solid
    // piece throws one.
    if theme.shadow && theme.surface.a >= 0.99 {
        piece = piece.shadow(shadow(theme.is_dark, theme.gap));
    }
    piece
}

/// How far from the edge of a piece with round corners a square thing must stay to lie inside
/// the curve: a corner of radius r cuts r × (1 − 1/√2), about three tenths of r, off the
/// square corner.
pub fn inset(radius: f32) -> f32 {
    (radius * (1.0 - std::f32::consts::FRAC_1_SQRT_2)).ceil()
}

/// A soft shadow in two parts, as a thing a little above a table throws: a tight dark one
/// right under it and a wide faint one around it. Darker on a dark window, where a faint
/// shadow would not be seen at all. The wide one never reaches further than the room between
/// two pieces: a shadow that fell on the next piece would be painted over its edge.
fn shadow(is_dark: bool, gap: f32) -> Vec<BoxShadow> {
    let black = gpui::black();
    let (near, far) = if is_dark { (0.5, 0.35) } else { (0.14, 0.1) };
    let (down, blur, spread) = far_shadow(gap);
    vec![
        BoxShadow { color: black.opacity(near), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false },
        BoxShadow { color: black.opacity(far), offset: point(px(0.), px(down)), blur_radius: px(blur), spread_radius: px(spread), inset: false },
    ]
}

/// The wide part of a piece's shadow for a given room between pieces: how far down it is
/// moved, how much it is blurred, and how much it is drawn in. With plenty of room it is 8
/// down and 24 blurred; with less it shrinks so that it ends before the next piece begins.
fn far_shadow(gap: f32) -> (f32, f32, f32) {
    let blur = (gap * 1.2).clamp(0.0, 24.0);
    let down = (gap * 0.4).clamp(0.0, 8.0);
    (down, blur, -blur / 6.0)
}

/// How far below a piece its wide shadow can still be seen: moved down, plus half the blur
/// (a blur spreads half its width to each side), less what it is drawn in.
#[cfg(test)]
fn shadow_reach(gap: f32) -> f32 {
    let (down, blur, spread) = far_shadow(gap);
    down + blur / 2.0 + spread
}

/// One line or dot of a pattern: where it is in the window, how large, and whether it is one
/// of the stronger ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub strong: bool,
}

/// Every line or dot of a pattern in an area of the given size, from its top left corner.
pub fn marks(pattern: &Pattern, width: f32, height: f32) -> Vec<Mark> {
    if width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    // How many there would be at a given distance, and the distance at which it is few enough.
    let count = |step: f32| {
        let (across, down) = ((width / step).floor() as usize + 1, (height / step).floor() as usize + 1);
        match pattern.kind {
            PatternKind::Grid => across + down,
            PatternKind::Dots => across * down,
            PatternKind::Lines => down,
        }
    };
    let mut step = pattern.size.max(2.0);
    while count(step) > MOST_MARKS {
        step *= 2.0;
    }
    let is_strong = |index: usize| pattern.major > 1 && index % pattern.major as usize == 0;
    let places = |length: f32| (0..).map(move |index| (index, index as f32 * step)).take_while(move |(_, at)| *at < length);
    let mut marks = Vec::new();
    match pattern.kind {
        PatternKind::Grid | PatternKind::Lines => {
            for (index, y) in places(height) {
                marks.push(Mark { x: 0.0, y, width, height: 1.0, strong: is_strong(index) });
            }
            if pattern.kind == PatternKind::Grid {
                for (index, x) in places(width) {
                    marks.push(Mark { x, y: 0.0, width: 1.0, height, strong: is_strong(index) });
                }
            }
        }
        PatternKind::Dots => {
            for (row, y) in places(height) {
                for (column, x) in places(width) {
                    // A dot sits where two lines of a grid would cross; a strong one where two
                    // strong lines would.
                    let strong = is_strong(row) && is_strong(column);
                    let dot = if strong { 3.0 } else { 2.0 };
                    marks.push(Mark { x: x - dot / 2.0, y: y - dot / 2.0, width: dot, height: dot, strong });
                }
            }
        }
    }
    marks
}

/// The pattern as something to draw: it fills the element it is put into.
fn draw_pattern(pattern: Pattern, colour: Hsla) -> AnyElement {
    // The stronger lines show about twice as much, but never more than fully.
    let strong = Hsla { a: (colour.a * 2.2).min(1.0), ..colour };
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            for mark in marks(&pattern, f32::from(bounds.size.width), f32::from(bounds.size.height)) {
                let place = gpui::Bounds { origin: bounds.origin + point(px(mark.x), px(mark.y)), size: size(px(mark.width), px(mark.height)) };
                window.paint_quad(fill(place, if mark.strong { strong } else { colour }));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
    .into_any_element()
}

/// The pet at one moment, as something to draw: it fills the element it is put into and
/// stands `above_bottom` pixels above its bottom edge. What it is made of at that moment is
/// worked out in `pet.rs`.
fn draw_pet(pet: Pet, colour: Hsla, above_bottom: f32, seconds: f64) -> AnyElement {
    // Eyes that stand out from the body whatever its colour, and a faint shadow.
    let eye = if colour.l > 0.5 { gpui::black().opacity(0.82) } else { gpui::white().opacity(0.92) };
    let shadow = gpui::black().opacity(0.22);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let ground = f32::from(bounds.size.height) - above_bottom;
            for part in crate::pet::parts(&pet, f32::from(bounds.size.width), ground, seconds) {
                let place = gpui::Bounds { origin: bounds.origin + point(px(part.x), px(part.y)), size: size(px(part.width), px(part.height)) };
                let fill_with = match part.tone {
                    crate::pet::Tone::Body => colour,
                    crate::pet::Tone::Eye => eye,
                    crate::pet::Tone::Shadow => shadow,
                };
                window.paint_quad(fill(place, fill_with).corner_radii(px(part.radius)));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
    .into_any_element()
}

/// What moves, at one moment, as something to draw: it fills the element it is put into.
/// Where everything is at that moment is worked out in `moving.rs`.
fn draw_motion(motion: Motion, colour: Hsla, seconds: f64) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            for spot in moving::spots(&motion, f32::from(bounds.size.width), f32::from(bounds.size.height), seconds) {
                let place = gpui::Bounds { origin: bounds.origin + point(px(spot.x), px(spot.y)), size: size(px(spot.width), px(spot.height)) };
                let quad = fill(place, colour.opacity(spot.opacity));
                // A round thing is a square with corners as round as it is wide.
                window.paint_quad(if spot.round { quad.corner_radii(px(spot.width / 2.0)) } else { quad });
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(kind: PatternKind, size: f32, major: u32) -> Pattern {
        Pattern { kind, size, major, color: None, opacity: 0.1, front: false }
    }

    #[test]
    fn a_grid_has_lines_both_ways_and_every_few_are_stronger() {
        let lines = marks(&pattern(PatternKind::Grid, 10.0, 5), 100.0, 50.0);
        let across: Vec<&Mark> = lines.iter().filter(|line| line.height == 1.0).collect();
        let down: Vec<&Mark> = lines.iter().filter(|line| line.width == 1.0).collect();
        // Lines from left to right at 0, 10, 20, 30, 40; from top to bottom at 0, 10 … 90.
        assert_eq!(across.iter().map(|line| line.y).collect::<Vec<_>>(), [0.0, 10.0, 20.0, 30.0, 40.0]);
        assert_eq!(down.len(), 10);
        assert!(across.iter().all(|line| line.width == 100.0) && down.iter().all(|line| line.height == 50.0));
        // Every fifth is strong: the first, the sixth.
        assert_eq!(down.iter().map(|line| line.strong).collect::<Vec<_>>(), [true, false, false, false, false, true, false, false, false, false]);
        // Without "major" none is.
        assert!(marks(&pattern(PatternKind::Grid, 10.0, 0), 100.0, 50.0).iter().all(|line| !line.strong));
    }

    #[test]
    fn lines_run_from_left_to_right_only() {
        let lines = marks(&pattern(PatternKind::Lines, 3.0, 0), 200.0, 10.0);
        assert_eq!(lines.iter().map(|line| line.y).collect::<Vec<_>>(), [0.0, 3.0, 6.0, 9.0]);
        assert!(lines.iter().all(|line| line.x == 0.0 && line.width == 200.0 && line.height == 1.0));
    }

    #[test]
    fn a_dot_sits_where_the_lines_of_a_grid_would_cross() {
        let dots = marks(&pattern(PatternKind::Dots, 20.0, 2), 50.0, 50.0);
        // Three across and three down; the middle of each dot is on the crossing.
        assert_eq!(dots.len(), 9);
        assert!(dots.iter().all(|dot| (dot.x + dot.width / 2.0) % 20.0 == 0.0 && (dot.y + dot.height / 2.0) % 20.0 == 0.0));
        // Strong where two strong lines would cross: the four corners of the nine (rows and
        // columns 0 and 2).
        assert_eq!(dots.iter().filter(|dot| dot.strong).count(), 4);
    }

    #[test]
    fn a_pattern_too_fine_for_a_large_window_is_drawn_wider_apart() {
        // Dots two pixels apart on a large screen would be four million.
        let dots = marks(&pattern(PatternKind::Dots, 2.0, 0), 3840.0, 2160.0);
        assert!(dots.len() <= MOST_MARKS, "{}", dots.len());
        assert!(!dots.is_empty());
        // An area with no size has nothing in it.
        assert!(marks(&pattern(PatternKind::Grid, 10.0, 0), 0.0, 100.0).is_empty());
    }

    #[test]
    fn a_shadow_ends_before_the_next_piece_begins() {
        // With plenty of room: 8 down, 24 blurred.
        assert_eq!(far_shadow(26.0), (8.0, 24.0, -4.0));
        assert_eq!(far_shadow(40.0), (8.0, 24.0, -4.0));
        // With any room at all it stays inside that room, downwards (where it reaches
        // furthest) and so to the sides too.
        for gap in [1.0_f32, 4.0, 8.0, 12.0, 16.0, 20.0, 26.0, 40.0] {
            assert!(shadow_reach(gap) <= gap, "a gap of {gap} and a shadow that reaches {}", shadow_reach(gap));
        }
        // Without room there is no wide shadow at all.
        assert_eq!(far_shadow(0.0), (0.0, 0.0, 0.0));
    }

    #[test]
    fn what_a_round_piece_holds_stays_inside_its_corners() {
        assert_eq!(inset(0.0), 0.0);
        // Three tenths of the radius, rounded up to whole pixels.
        assert_eq!((inset(8.0), inset(12.0), inset(16.0)), (3.0, 4.0, 5.0));
    }
}
