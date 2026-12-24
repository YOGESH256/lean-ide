//! The drawing surface: a plugin's marks, painted natively.
//!
//! A drawing has a coordinate space of its own. Here it is scaled to the room its block gives
//! it and painted by one element, however many marks it has. Where the drawing sits on screen
//! is worked out by `Fit`, which knows nothing of windows; the same `Fit` takes a click back
//! into the drawing's coordinates.

use crate::theme::Theme;
use gpui::{App, BorderStyle, Bounds, Canvas, ContentMask, FillOptions, FillRule, Hsla, LineJoin, PathBuilder, PathStyle, SharedString, StrokeOptions, TextAlign, TextRun, Window, canvas, font, point, px, quad, rgb, size, transparent_black};
use plugin::{Align, Colour, Drawing, Mark, Stroke, Tone};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

/// The tallest a drawing is shown, in pixels. A drawing is as wide as its room and as tall as
/// its proportions then make it; in a wide block that would push everything under it off the
/// screen. From here on it is made smaller instead, and keeps its proportions.
pub const TALLEST: f32 = 480.;

/// Where a drawing sits on screen. It is scaled by one number in both directions, so it keeps
/// its proportions, and it sits in the middle of the room it was given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// Where the drawing's top left corner is on screen.
    left: f32,
    top: f32,
    /// How many pixels one unit of the drawing takes.
    scale: f32,
    /// The drawing's size, in its own units.
    width: f32,
    height: f32,
}

impl Fit {
    /// Fits a drawing of `width` by `height` into a room on screen, given as its left, top,
    /// width and height. None when there is no room to show anything in.
    pub fn new(width: f32, height: f32, room: [f32; 4]) -> Option<Fit> {
        let [left, top, wide, high] = room;
        if !(width > 0. && height > 0. && wide > 0. && high > 0.) {
            return None;
        }
        // As large as the room allows in both directions: the smaller of the two scales.
        let scale = (wide / width).min(high / height);
        if !(scale.is_finite() && scale > 0.) {
            return None;
        }
        // What is left of the room is shared between both sides, in whole pixels: a drawing
        // shown at its own size then keeps the sharp lines its whole numbers give it.
        let spare = |room: f32, used: f32| ((room - used) / 2.).round().max(0.);
        Some(Fit { left: left + spare(wide, width * scale), top: top + spare(high, height * scale), scale, width, height })
    }

    /// A place of the drawing, on screen.
    pub fn on_screen(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [self.left + x * self.scale, self.top + y * self.scale]
    }

    /// A length of the drawing, in pixels.
    pub fn long(&self, length: f32) -> f32 {
        length * self.scale
    }

    /// The part of the screen the drawing covers: left, top, width, height.
    pub fn area(&self) -> [f32; 4] {
        [self.left, self.top, self.width * self.scale, self.height * self.scale]
    }

    /// A place on screen, in the drawing's own coordinates. None when it is not on the
    /// drawing: the room around a drawing that was made smaller is not part of it.
    pub fn in_drawing(&self, [x, y]: [f32; 2]) -> Option<[f32; 2]> {
        let at = [(x - self.left) / self.scale, (y - self.top) / self.scale];
        ((0. ..=self.width).contains(&at[0]) && (0. ..=self.height).contains(&at[1])).then_some(at)
    }
}

/// The element that paints `drawing`. It takes whatever room it is given and fits the drawing
/// into it. `seen` is told where the drawing ended up, for whoever takes the clicks.
pub fn surface(drawing: Arc<Drawing>, seen: Rc<Cell<Option<Fit>>>) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let room = [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(f32::from);
            let fit = Fit::new(drawing.width, drawing.height, room);
            seen.set(fit);
            let Some(fit) = fit else { return };
            let theme = cx.global::<Theme>().clone();
            // Nothing is painted outside the drawing: a mark that reaches over its edge is cut
            // there, in a block of any size alike.
            let [left, top, wide, high] = fit.area();
            let mask = ContentMask { bounds: Bounds::new(point(px(left), px(top)), size(px(wide), px(high))) };
            window.with_content_mask(Some(mask), |window| {
                // In the order they were given: a later mark covers an earlier one.
                for mark in &drawing.marks {
                    paint(mark, &fit, &theme, window, cx);
                }
            });
        },
    )
}

fn paint(mark: &Mark, fit: &Fit, theme: &Theme, window: &mut Window, cx: &mut App) {
    match mark {
        Mark::Rect { x, y, width, height, radius, fill, stroke } => paint_box([*x, *y, *width, *height], *radius, *fill, *stroke, fit, theme, window),
        // A circle is a square whose corners are as round as they can be.
        Mark::Circle { centre: [x, y], radius, fill, stroke } => paint_box([x - radius, y - radius, 2. * radius, 2. * radius], *radius, *fill, *stroke, fit, theme, window),
        Mark::Line { from, to, stroke } => {
            let wide = fit.long(stroke.width);
            if wide <= 0. {
                return;
            }
            let (from, to) = (fit.on_screen(*from), fit.on_screen(*to));
            // A line along an axis is painted as a thin box. Boxes are set on the pixels of
            // the screen, so axes and the lines of a grid stay sharp and meet the bars exactly.
            // It is never thinner than one such pixel, or it could fall between two and vanish.
            match straight(from, to, wide.max(1. / window.scale_factor())) {
                Some([left, top, wide, high]) => window.paint_quad(gpui::fill(Bounds::new(point(px(left), px(top)), size(px(wide), px(high))), colour(stroke.colour, theme))),
                None => paint_outline(&[from, to], false, wide, colour(stroke.colour, theme), window),
            }
        }
        Mark::Path { points, closed, fill, stroke } => {
            let points: Vec<[f32; 2]> = points.iter().map(|point| fit.on_screen(*point)).collect();
            if let Some(fill) = fill {
                paint_filling(&points, colour(*fill, theme), window);
            }
            if let Some(stroke) = stroke {
                paint_outline(&points, *closed, fit.long(stroke.width), colour(stroke.colour, theme), window);
            }
        }
        Mark::Text { text, at, size, colour: ink, align } => {
            // No letter is taller than the surface itself, whatever a drawing asks for. And
            // letters smaller than a pixel cannot be read: no work is spent on them.
            let letters = fit.long(*size).min(TALLEST);
            if text.is_empty() || letters < 1. {
                return;
            }
            let run = TextRun { len: text.len(), font: font(theme.ui_font.clone()), color: colour(*ink, theme), background_color: None, underline: None, strikethrough: None };
            let shaped = window.text_system().shape_line(SharedString::from(text.clone()), px(letters), &[run], None);
            let [x, y] = fit.on_screen(*at);
            // The line is as high as the letters are said to be, with the letters in its
            // middle: a text of size 12 takes 12 of the drawing's height, from `at` down.
            let _ = shaped.paint(point(px(text_left(x, shaped.width().into(), *align)), px(y)), px(letters), TextAlign::Left, None, window, cx);
        }
    }
}

/// A rect or a circle: one box with round corners. Its outline is centred on its edge, half
/// inside and half outside, as the outline of a path is.
fn paint_box([x, y, width, height]: [f32; 4], radius: f32, fill: Option<Colour>, stroke: Option<Stroke>, fit: &Fit, theme: &Theme, window: &mut Window) {
    let stroke = stroke.filter(|stroke| stroke.width > 0.);
    let half = stroke.map_or(0., |stroke| stroke.width / 2.);
    let [left, top] = fit.on_screen([x - half, y - half]);
    let bounds = Bounds::new(point(px(left), px(top)), size(px(fit.long(width + 2. * half)), px(fit.long(height + 2. * half))));
    // No corner is rounder than half the box. Under an outline a round corner grows with it,
    // and a sharp one stays sharp.
    let radius = radius.min(width.min(height) / 2.);
    let radius = if radius > 0. { radius + half } else { 0. };
    let filling = fill.map_or(transparent_black(), |fill| colour(fill, theme));
    let (border, border_colour) = stroke.map_or((0., transparent_black()), |stroke| (fit.long(stroke.width), colour(stroke.colour, theme)));
    window.paint_quad(quad(bounds, px(fit.long(radius)), filling, px(border), border_colour, BorderStyle::Solid));
}

/// Lines from point to point, `wide` pixels wide; `closed` adds the one back to the start.
fn paint_outline(points: &[[f32; 2]], closed: bool, wide: f32, colour: Hsla, window: &mut Window) {
    if wide <= 0. {
        return;
    }
    // Corners are round. Where two lines meet at a sharp angle, as in a line chart, a pointed
    // corner would stick out far beyond the point it stands for.
    let outline = PathStyle::Stroke(StrokeOptions { line_width: wide, line_join: LineJoin::Round, ..StrokeOptions::default() });
    paint_path(points, closed, outline, colour, window);
}

/// Everything inside the points, also where their lines cross each other.
fn paint_filling(points: &[[f32; 2]], colour: Hsla, window: &mut Window) {
    paint_path(points, true, PathStyle::Fill(FillOptions { fill_rule: FillRule::NonZero }), colour, window);
}

fn paint_path(points: &[[f32; 2]], closed: bool, style: PathStyle, colour: Hsla, window: &mut Window) {
    if let Some(path) = path_through(points, closed, style) {
        window.paint_path(path, colour);
    }
}

/// The path through these points, to be filled or outlined as `style` says. None when there
/// is nothing in it that could be painted.
fn path_through(points: &[[f32; 2]], closed: bool, style: PathStyle) -> Option<gpui::Path> {
    let [first, rest @ ..] = points else { return None };
    let mut path = PathBuilder::default().with_style(style);
    path.move_to(point(px(first[0]), px(first[1])));
    for [x, y] in rest {
        path.line_to(point(px(*x), px(*y)));
    }
    if closed {
        path.close();
    }
    path.build().ok()
}

/// The box that a line along an axis is, `wide` thick: left, top, width, height. None for a
/// line that slants. Everything is in pixels of the screen.
fn straight(from: [f32; 2], to: [f32; 2], wide: f32) -> Option<[f32; 4]> {
    let (left, top) = (from[0].min(to[0]), from[1].min(to[1]));
    let (long, tall) = ((from[0] - to[0]).abs(), (from[1] - to[1]).abs());
    if tall == 0. {
        Some([left, top - wide / 2., long, wide])
    } else if long == 0. {
        Some([left - wide / 2., top, wide, tall])
    } else {
        None
    }
}

/// Where a text `wide` pixels wide begins, when the part `align` names is to sit at `at`.
fn text_left(at: f32, wide: f32, align: Align) -> f32 {
    match align {
        Align::Left => at,
        Align::Center => at - wide / 2.,
        Align::Right => at - wide,
    }
}

/// The colour a drawing asks for, in this look.
fn colour(colour: Colour, theme: &Theme) -> Hsla {
    let solid: Hsla = match colour.tone {
        Tone::Ink => theme.ink,
        Tone::Quiet => theme.ink_2,
        Tone::Faint => theme.ink_3,
        Tone::Accent => theme.accent,
        Tone::Line => theme.line,
        Tone::Error => theme.err,
        Tone::Warn => theme.warn,
        // The theme has no colour yet for "this went well". Until it has, these are the two
        // values of the web app's token for it (--ok), dark and light.
        Tone::Good => rgb(if theme.is_dark { 0x34d399 } else { 0x0f9d6a }).into(),
        // The colour the block is filled with, solid also where the window is see-through:
        // it is asked for to cover what was drawn before.
        Tone::Background => Hsla { a: 1., ..theme.window },
        Tone::Panel => theme.panel,
        Tone::Rgb(r, g, b) => rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)).into(),
    };
    solid.opacity(colour.opacity)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two numbers that are the same but for the last digits a sum on the way may cost.
    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    #[test]
    fn a_drawing_fills_the_width_it_is_given_and_keeps_its_proportions() {
        // A drawing of 400 by 200 in a room of 600 by 300: every unit takes a pixel and a half.
        let fit = Fit::new(400., 200., [10., 20., 600., 300.]).unwrap();
        assert_eq!(fit.area(), [10., 20., 600., 300.]);
        assert_eq!(fit.on_screen([0., 0.]), [10., 20.]);
        assert_eq!(fit.on_screen([400., 200.]), [610., 320.]);
        assert_eq!(fit.on_screen([100., 50.]), [160., 95.]);
        assert_eq!(fit.long(2.), 3.);
        // The same drawing in a narrow room: smaller, and still twice as wide as it is high.
        let narrow = Fit::new(400., 200., [0., 0., 200., 100.]).unwrap();
        assert_eq!(narrow.area(), [0., 0., 200., 100.]);
        assert_eq!(narrow.long(12.), 6.);
    }

    #[test]
    fn a_drawing_with_too_little_height_is_made_smaller_and_sits_in_the_middle() {
        // 600 wide would make it 300 high, but there are only 150: half the size, in the middle.
        let fit = Fit::new(400., 200., [10., 20., 600., 150.]).unwrap();
        assert_eq!(fit.area(), [160., 20., 300., 150.]);
        assert_eq!(fit.on_screen([200., 100.]), [310., 95.]);
        // Too little width works the same way, the other way round.
        let fit = Fit::new(400., 200., [0., 0., 200., 300.]).unwrap();
        assert_eq!(fit.area(), [0., 100., 200., 100.]);
        // The room on both sides is a whole number of pixels.
        let fit = Fit::new(400., 200., [0., 0., 601., 150.]).unwrap();
        assert_eq!(fit.area()[0], 151.);
    }

    #[test]
    fn a_click_is_found_in_the_drawings_own_coordinates() {
        let fit = Fit::new(400., 200., [10., 20., 600., 300.]).unwrap();
        assert_eq!(fit.in_drawing([10., 20.]), Some([0., 0.]));
        assert_eq!(fit.in_drawing([160., 95.]), Some([100., 50.]));
        assert_eq!(fit.in_drawing([610., 320.]), Some([400., 200.]));
        // There and back gives the place it started from, at any scale.
        for room in [[10., 20., 600., 300.], [0., 0., 333., 500.], [7., 9., 61., 20.]] {
            let fit = Fit::new(400., 200., room).unwrap();
            for place in [[0., 0.], [123.4, 56.7], [399., 1.], [400., 200.]] {
                let back = fit.in_drawing(fit.on_screen(place)).unwrap_or_else(|| panic!("{place:?} was lost in {room:?}"));
                assert!(close(back[0], place[0]) && close(back[1], place[1]), "{place:?} came back as {back:?}");
            }
        }
    }

    #[test]
    fn a_click_beside_the_drawing_is_not_a_click_on_it() {
        let fit = Fit::new(400., 200., [10., 20., 600., 300.]).unwrap();
        assert_eq!(fit.in_drawing([9., 100.]), None);
        assert_eq!(fit.in_drawing([100., 321.]), None);
        // A drawing that was made smaller leaves room on both sides that is not part of it.
        let small = Fit::new(400., 200., [10., 20., 600., 150.]).unwrap();
        assert_eq!(small.in_drawing([100., 60.]), None);
        assert_eq!(small.in_drawing([500., 60.]), None);
        assert!(small.in_drawing([300., 60.]).is_some());
    }

    #[test]
    fn without_room_there_is_nothing_to_fit() {
        assert_eq!(Fit::new(400., 200., [0., 0., 0., 300.]), None);
        assert_eq!(Fit::new(400., 200., [0., 0., 600., 0.]), None);
        assert_eq!(Fit::new(400., 200., [0., 0., -5., 300.]), None);
        assert_eq!(Fit::new(400., 200., [0., 0., f32::NAN, 300.]), None);
        // The reading of a drawing rules these out; the fitting does not rely on it.
        assert_eq!(Fit::new(0., 200., [0., 0., 600., 300.]), None);
        assert_eq!(Fit::new(400., f32::INFINITY, [0., 0., 600., 300.]), None);
    }

    #[test]
    fn the_longest_and_the_flattest_drawing_still_give_numbers_to_paint_with() {
        // The extremes a drawing may have: 1 by 100000, and the other way round.
        for (width, height) in [(1., 100_000.), (100_000., 1.), (1., 1.), (100_000., 100_000.)] {
            let fit = Fit::new(width, height, [0., 0., 600., TALLEST]).unwrap();
            let corners = [fit.on_screen([-100_000., -100_000.]), fit.on_screen([100_000., 100_000.])];
            assert!(corners.iter().flatten().chain(&fit.area()).all(|number| number.is_finite()), "{width} by {height} gave {corners:?}");
        }
    }

    #[test]
    fn a_line_along_an_axis_is_a_thin_box_and_a_slanted_one_is_not() {
        // Across: as long as the line, and half its thickness to either side.
        assert_eq!(straight([10., 50.], [110., 50.], 2.), Some([10., 49., 100., 2.]));
        assert_eq!(straight([110., 50.], [10., 50.], 2.), Some([10., 49., 100., 2.]));
        // Down.
        assert_eq!(straight([10., 20.], [10., 80.], 1.), Some([9.5, 20., 1., 60.]));
        assert_eq!(straight([10., 20.], [11., 80.], 1.), None);
        // A line from a point to itself has no length and paints nothing.
        assert_eq!(straight([10., 20.], [10., 20.], 4.), Some([10., 18., 0., 4.]));
    }

    #[test]
    fn the_outline_and_the_filling_of_a_path_can_be_built() {
        let outline = || PathStyle::Stroke(StrokeOptions { line_width: 2., line_join: LineJoin::Round, ..StrokeOptions::default() });
        let filling = || PathStyle::Fill(FillOptions { fill_rule: FillRule::NonZero });
        // A line chart with a sharp turn, a triangle, and a slanted line of two points.
        let chart = [[0., 100.], [50., 10.], [60., 190.], [400., 80.]];
        assert!(path_through(&chart, false, outline()).is_some());
        assert!(path_through(&[[0., 0.], [10., 0.], [5., 8.]], true, outline()).is_some());
        assert!(path_through(&[[0., 0.], [10., 0.], [5., 8.]], true, filling()).is_some());
        assert!(path_through(&[[0., 0.], [10., 7.]], false, outline()).is_some());
        // Points that give nothing to paint are no reason to stop: no points at all, the same
        // point twice, and the farthest places a drawing can reach on screen.
        assert!(path_through(&[], false, outline()).is_none());
        let _ = path_through(&[[5., 5.], [5., 5.]], false, outline());
        let _ = path_through(&[[5., 5.], [5., 5.]], true, filling());
        let _ = path_through(&[[-4.8e7, -4.8e7], [4.8e7, 4.8e7], [0., 4.8e7]], true, outline());
        let _ = path_through(&[[-4.8e7, -4.8e7], [4.8e7, 4.8e7], [0., 4.8e7]], true, filling());
    }

    #[test]
    fn a_text_starts_at_its_place_is_centred_on_it_or_ends_there() {
        assert_eq!(text_left(100., 40., Align::Left), 100.);
        assert_eq!(text_left(100., 40., Align::Center), 80.);
        assert_eq!(text_left(100., 40., Align::Right), 60.);
    }

    #[test]
    fn a_named_colour_follows_the_look_and_a_hex_value_stays_what_it_is() {
        let solid = |tone| Colour { tone, opacity: 1. };
        let (dark, light) = (Theme::dark(), Theme::light());
        for (tone, in_dark, in_light) in [
            (Tone::Ink, dark.ink, light.ink),
            (Tone::Quiet, dark.ink_2, light.ink_2),
            (Tone::Faint, dark.ink_3, light.ink_3),
            (Tone::Accent, dark.accent, light.accent),
            (Tone::Line, dark.line, light.line),
            (Tone::Error, dark.err, light.err),
            (Tone::Warn, dark.warn, light.warn),
            (Tone::Background, dark.bg, light.bg),
            (Tone::Panel, dark.panel, light.panel),
        ] {
            assert_eq!((colour(solid(tone), &dark), colour(solid(tone), &light)), (in_dark, in_light), "{tone:?}");
        }
        // Green in both, and not the same green: each is made for its background.
        let (good_dark, good_light) = (colour(solid(Tone::Good), &dark), colour(solid(Tone::Good), &light));
        assert!(good_dark != good_light && good_dark.l > good_light.l);
        // A hex value is the same colour in every look.
        let orange: Hsla = rgb(0xff6a00).into();
        assert_eq!(colour(solid(Tone::Rgb(0xff, 0x6a, 0x00)), &dark), orange);
        assert_eq!(colour(solid(Tone::Rgb(0xff, 0x6a, 0x00)), &light), orange);
    }

    #[test]
    fn opacity_thins_a_colour_out_and_the_background_is_solid_under_glass() {
        let dark = Theme::dark();
        let half = colour(Colour { tone: Tone::Accent, opacity: 0.5 }, &dark);
        assert_eq!(half, Hsla { a: 0.5, ..dark.accent });
        // A hairline is see-through already; its opacity is thinned further, not replaced.
        let line = colour(Colour { tone: Tone::Line, opacity: 0.5 }, &dark);
        assert!(close(line.a, dark.line.a / 2.));
        // A see-through window has a background that paints nothing. Asked for by a drawing,
        // it still covers what is under it.
        let glass = Theme::from_look(&config::Look { glass: true, ..config::Look::default() }, gpui::WindowAppearance::Dark, None);
        assert_eq!(glass.bg.a, 0.);
        assert_eq!(colour(Colour { tone: Tone::Background, opacity: 1. }, &glass), Theme::dark().bg);
    }
}
