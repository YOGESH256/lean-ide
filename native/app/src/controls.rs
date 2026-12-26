//! Small things to change a value with: a slider, a tick, a choice of a few, a square of
//! colour, a list to pick from, buttons. Any block can use them.
//!
//! They draw what they are told and say what the person did; none keeps a value of its own.
//! So a control always shows what is really there, also when that was changed somewhere else.
//!
//! `quiet` means that the value is not the person's own choice but what is there without one:
//! it is drawn fainter.

use crate::theme::Theme;
use config::part_at;
use gpui::{
    AnyElement, App, Bounds, Context, Div, DragMoveEvent, EmptyView, Global, Hsla, MouseButton, MouseDownEvent, Pixels, SharedString, Stateful, Window, canvas, div, linear_color_stop,
    linear_gradient, prelude::*, px, relative, uniform_list,
};
use std::cell::Cell;
use std::rc::Rc;

/// What a slider calls with how far along it was put, from 0 to 1.
pub type OnSlide = Rc<dyn Fn(f32, &mut Window, &mut App)>;
/// What a choice of a few calls with the word that was picked.
pub type OnPick = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;
/// What a list calls with the line that was picked.
pub type OnPickLine = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// What travels with the pointer while a slider is dragged: which one it is.
struct DraggedSlider(SharedString);

/// Where the slider that is held right now was when it was taken hold of. The value it
/// changes can move the slider itself (more room between blocks makes this block narrower).
/// Measured against where it is now, the value would run away from under the pointer. There
/// is one pointer, so one of these for the whole program is enough.
struct Held {
    name: SharedString,
    left: f32,
    width: f32,
}

impl Global for Held {}

/// The line a slider runs on.
pub enum Track {
    /// Filled up to where the slider stands.
    Filled,
    /// Running through these colours from left to right.
    Colours(Vec<Hsla>),
}

/// How wide the round part of a slider is that is taken hold of, in pixels.
const KNOB: f32 = 12.0;

/// A slider as wide as its place, standing `part` of the way along (0 to 1). It can be
/// dragged, and a click anywhere on it brings it there. `name` must be its alone.
pub fn slider(name: impl Into<SharedString>, part: f32, track: Track, quiet: bool, theme: &Theme, on_slide: OnSlide) -> Stateful<Div> {
    let name: SharedString = name.into();
    let part = part.clamp(0.0, 1.0);
    let ink = if quiet { theme.ink_3 } else { theme.ink };
    let line = div().absolute().left_0().right_0().top(px(KNOB / 2. - 2.)).h(px(4.)).rounded(px(2.)).overflow_hidden().flex();
    let line = match track {
        Track::Filled => line.bg(theme.active).child(div().h_full().w(relative(part)).bg(if quiet { theme.ink_3 } else { theme.accent })),
        // The toolkit's gradients know two colours each: more of them lie side by side.
        Track::Colours(colours) => line.children(colours.windows(2).map(|pair| div().h_full().flex_1().bg(linear_gradient(90., linear_color_stop(pair[0], 0.), linear_color_stop(pair[1], 1.)))).collect::<Vec<_>>()),
    };
    // The round part has a rim in the colour of the block, so that it stands out on a line of
    // any colour.
    let knob = div().absolute().left(relative(part)).top_0().ml(px(-KNOB / 2.)).size(px(KNOB)).rounded_full().border_2().border_color(theme.sheet).bg(ink);
    // Notes where the line is drawn, for the press that may follow.
    let drawn: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
    let measure = canvas(|_, _, _| (), {
        let drawn = drawn.clone();
        move |bounds, _, _, _| drawn.set(Some(bounds))
    })
    .absolute()
    .inset_0();
    let way = div().relative().w_full().h(px(KNOB)).child(measure).child(line).child(knob);

    let (pressed, moved) = ((name.clone(), on_slide.clone()), (name.clone(), on_slide));
    div()
        .id(name.clone())
        .w_full()
        .h(px(KNOB + theme.space(2.)))
        .flex()
        .items_center()
        // Half the round part sticks out at either end.
        .px(px(KNOB / 2.))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |press: &MouseDownEvent, window, cx| {
            let Some(bounds) = drawn.get() else { return };
            let (name, on_slide) = &pressed;
            let held = Held { name: name.clone(), left: bounds.left().into(), width: bounds.size.width.into() };
            let part = part_at(press.position.x.into(), held.left, held.width);
            cx.set_global(held);
            on_slide(part, window, cx);
        })
        .on_drag(DraggedSlider(name), |_, _, _, cx| cx.new(|_| EmptyView))
        // The toolkit tells every slider of every move; each answers only for itself.
        .on_drag_move(move |drag: &DragMoveEvent<DraggedSlider>, window, cx| {
            let (name, on_slide) = &moved;
            if drag.drag(cx).0 != *name {
                return;
            }
            let Some(held) = cx.try_global::<Held>().filter(|held| held.name == *name) else { return };
            let part = part_at(drag.event.position.x.into(), held.left, held.width);
            on_slide(part, window, cx);
        })
        .child(way)
}

/// A box with a tick in it, or without one. Whoever draws it adds what a click does.
pub fn tick(name: impl Into<SharedString>, on: bool, quiet: bool, theme: &Theme) -> Stateful<Div> {
    let colour = if quiet { theme.ink_3 } else { theme.accent };
    div()
        .id(name.into())
        .flex_none()
        .size(px(theme.ui_size + 4.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(theme.control_radius.min(4.)))
        .border_1()
        .border_color(if on { colour } else { theme.ink_3 })
        .cursor_pointer()
        .text_size(px(theme.ui_size - 2.))
        .text_color(theme.sheet)
        .hover(|style| style.border_color(theme.ink))
        .when(on, |tick| tick.bg(colour).child("✓"))
}

/// A few words side by side, one of them chosen. They go on in a second row when the block is
/// too narrow for one.
pub fn choice(name: &str, words: &[(&'static str, &'static str)], chosen: &str, quiet: bool, theme: &Theme, on_pick: OnPick) -> Div {
    let words = words.iter().map(|&(word, label)| {
        let on_pick = on_pick.clone();
        let part = div()
            .id(SharedString::from(format!("{name}-{word}")))
            .flex_none()
            .h(px(theme.row_height - 2.))
            .px(px(theme.space(2.)))
            .flex()
            .items_center()
            .rounded(px(theme.control_radius))
            .border_1()
            .cursor_pointer()
            .on_click(move |_, window, cx| on_pick(word, window, cx))
            .child(label);
        match (word == chosen, quiet) {
            (true, false) => part.border_color(theme.accent).bg(theme.active).text_color(theme.ink),
            (true, true) => part.border_color(theme.ink_3).text_color(theme.ink_2),
            (false, _) => part.border_color(theme.line).text_color(theme.ink_3).hover(|style| style.bg(theme.hover).text_color(theme.ink)),
        }
    });
    div().flex().flex_wrap().gap(px(theme.space(1.))).children(words.collect::<Vec<_>>())
}

/// A small square of a colour. Its rim is drawn in the colour of the text: the square may well
/// have the very colour it lies on.
pub fn swatch(colour: Hsla, theme: &Theme) -> Div {
    div().flex_none().size(px(theme.ui_size + 4.)).rounded(px(theme.control_radius.min(4.))).border_1().border_color(theme.ink_3).bg(colour)
}

/// A button with words on it.
pub fn button(name: impl Into<SharedString>, label: &'static str, theme: &Theme) -> Stateful<Div> {
    div()
        .id(name.into())
        .flex_none()
        .h(px(theme.row_height + 2.))
        .px(px(theme.space(3.)))
        .flex()
        .items_center()
        .rounded(px(theme.control_radius))
        .border_1()
        .border_color(theme.line)
        .text_color(theme.ink_2)
        .cursor_pointer()
        .hover(|style| style.bg(theme.hover).text_color(theme.ink))
        .active(|style| style.bg(theme.active))
        .child(label)
}

/// A single sign to click, with a few words that say what it does when the pointer rests on
/// it.
pub fn sign(name: impl Into<SharedString>, sign: &'static str, words: &'static str, theme: &Theme) -> Stateful<Div> {
    div()
        .id(name.into())
        .flex_none()
        .size(px(sign_size(theme)))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(theme.control_radius))
        .text_color(theme.ink_3)
        .cursor_pointer()
        .hover(|style| style.bg(theme.active).text_color(theme.ink))
        .tooltip(move |_, cx| cx.new(|_| Words(words)).into())
        .child(sign)
}

/// How wide and high a `sign` is: for the room to keep where one may appear.
pub fn sign_size(theme: &Theme) -> f32 {
    theme.row_height - 6.
}

/// The words that appear beside the pointer when it rests on a sign.
struct Words(&'static str);

impl Render for Words {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        div()
            .px(px(theme.space(2.)))
            .py(px(theme.space(1.)))
            .rounded(px(theme.control_radius))
            .border_1()
            .border_color(theme.line)
            .bg(theme.raised)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size - 1.))
            .text_color(theme.ink_2)
            .child(self.0)
    }
}

/// How many lines of a list to pick from are in view at once.
const LINES_IN_VIEW: usize = 8;

/// A list to pick one line from; it scrolls when it is long. Each line comes with whether it
/// is one of the likely ones (the others are drawn fainter).
pub fn pick_list(name: impl Into<SharedString>, lines: Vec<(SharedString, bool)>, chosen: SharedString, theme: &Theme, on_pick: OnPickLine) -> AnyElement {
    let (count, row, theme) = (lines.len(), theme.row_height, theme.clone());
    // Only the lines in view are made: a computer can have a thousand fonts.
    let draw = move |range: std::ops::Range<usize>, _: &mut Window, _: &mut App| {
        let lines = range.map(|ix| {
            let (line, likely) = lines[ix].clone();
            let on_pick = on_pick.clone();
            let is_chosen = line == chosen;
            div()
                .id(ix)
                .h(px(row))
                .w_full()
                .px(px(theme.space(2.)))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_color(if is_chosen { theme.ink } else if likely { theme.ink_2 } else { theme.ink_3 })
                .when(is_chosen, |line| line.bg(theme.active))
                .hover(|style| style.bg(theme.hover).text_color(theme.ink))
                .child(div().min_w_0().truncate().child(line.clone()))
                .on_click(move |_, window, cx| on_pick(&line, window, cx))
        });
        lines.collect::<Vec<_>>()
    };
    uniform_list(name.into(), count, draw).w_full().h(px(count.min(LINES_IN_VIEW) as f32 * row)).into_any_element()
}
