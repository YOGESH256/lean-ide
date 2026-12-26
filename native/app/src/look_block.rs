//! The Look block: the look of the window, to change by hand and see at once.
//!
//! The template's file is the truth. This block draws what the template in use says each time
//! it is drawn, and asks the shell for every change with a note on the hub
//! (`hub::ChangeLook`). It keeps no look of its own that could differ from the file's.
//!
//! What can be changed is one list, `SECTIONS`. A setting that is not in it is not shown, and
//! nothing else has to know about it.

use crate::blocks::BlockView;
use crate::controls::{self, OnSlide, Track};
use crate::hub::change_look as ask;
use crate::line_input::{Entered, LineInput};
use crate::shell::Shell;
use crate::theme::Theme;
use config::{Appearance, CursorShape, Headers, Hsl, Look, LookChange, PatternKind, Rgb, Setting, TabStyle, Template, colour_code, least_contrast, limits, typed_colour};
use gpui::{AnyElement, App, Context, Div, Entity, FocusHandle, FontWeight, Hsla, Rgba, SharedString, Subscription, TextSystem, WeakEntity, Window, div, font, prelude::*, px, rgb};
use std::collections::HashSet;
use std::hash::{BuildHasher, Hasher};
use std::rc::Rc;

/// One thing to change, with the words in front of it.
struct Control {
    label: &'static str,
    kind: Kind,
}

enum Kind {
    Colour(Spot),
    Font(&'static str),
    Number(&'static str, Unit),
    Switch(&'static str),
    /// One of a few words: as the file has it, and as people see it.
    Choice(&'static str, &'static [(&'static str, &'static str)]),
    /// Whether there is a gradient.
    Gradient,
}

/// A colour that can be changed: a setting of its own, or one of the two of the gradient
/// (which are one setting in the file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Setting(&'static str),
    GradientFrom,
    GradientTo,
}

/// How a number is written beside its slider.
#[derive(Clone, Copy)]
enum Unit {
    Pixels,
    Times,
    Percent,
    Degrees,
    Lines,
    /// "Every 5th".
    Every,
}

const fn colour(label: &'static str, path: &'static str) -> Control {
    Control { label, kind: Kind::Colour(Spot::Setting(path)) }
}

const fn number(label: &'static str, path: &'static str, unit: Unit) -> Control {
    Control { label, kind: Kind::Number(path, unit) }
}

const fn switch(label: &'static str, path: &'static str) -> Control {
    Control { label, kind: Kind::Switch(path) }
}

const fn choice(label: &'static str, path: &'static str, words: &'static [(&'static str, &'static str)]) -> Control {
    Control { label, kind: Kind::Choice(path, words) }
}

/// Everything the block can change, in the order it is shown.
const SECTIONS: &[(&str, &[Control])] = &[
    (
        "Colours",
        &[
            colour("Accent", "accent"),
            colour("Background", "colors.background"),
            colour("Panels", "colors.panel"),
            colour("Text", "colors.text"),
            colour("Behind the blocks", "colors.window"),
            colour("Lines", "colors.line"),
            colour("Selection", "colors.selection"),
            colour("Cursor", "colors.cursor"),
            colour("Bands", "colors.band"),
            colour("Error", "colors.error"),
            colour("Warning", "colors.warning"),
            colour("Code: keyword", "colors.keyword"),
            colour("Code: string", "colors.string"),
            colour("Code: comment", "colors.comment"),
            colour("Code: number", "colors.number"),
            colour("Code: definition", "colors.definition"),
            colour("Code: call", "colors.call"),
            colour("Code: built in", "colors.builtin"),
        ],
    ),
    (
        "Text",
        &[
            Control { label: "Code font", kind: Kind::Font("font") },
            number("Code size", "size", Unit::Pixels),
            number("Line height", "line_height", Unit::Times),
            Control { label: "Font of everything else", kind: Kind::Font("ui_font") },
            number("Size in bars", "ui_size", Unit::Pixels),
        ],
    ),
    (
        "Blocks",
        &[
            number("Room between", "gap", Unit::Pixels),
            number("Round corners", "radius", Unit::Pixels),
            number("Line around", "border", Unit::Pixels),
            switch("Shadow", "shadow"),
            number("Solid", "block_opacity", Unit::Percent),
            number("Widest together", "max_width", Unit::Pixels),
        ],
    ),
    (
        "Tabs and bars",
        &[
            choice("Tab in front", "tabs", &[("underline", "Line"), ("pill", "Pill"), ("block", "Filled"), ("plain", "Plain")]),
            choice("Row of names", "headers", &[("always", "Always"), ("tabs", "For several"), ("never", "Never")]),
            switch("Bar at the top", "title_bar"),
            switch("Bar at the bottom", "status_bar"),
        ],
    ),
    (
        "Editor",
        &[
            choice("Cursor", "cursor", &[("bar", "Bar"), ("block", "Box"), ("underline", "Underline")]),
            switch("Line numbers", "line_numbers"),
            switch("Tint the cursor's line", "current_line"),
            number("Bands", "bands", Unit::Lines),
            number("Room beside the code", "margin", Unit::Pixels),
        ],
    ),
    (
        "Behind the blocks",
        &[
            choice("Dark or light", "theme", &[("system", "As the system"), ("dark", "Dark"), ("light", "Light")]),
            choice("Window", "background", &[("solid", "Plain"), ("glass", "Glass")]),
            Control { label: "Gradient", kind: Kind::Gradient },
            Control { label: "From", kind: Kind::Colour(Spot::GradientFrom) },
            Control { label: "To", kind: Kind::Colour(Spot::GradientTo) },
            number("Direction", "gradient_angle", Unit::Degrees),
            choice("Pattern", "pattern.kind", &[(NO_PATTERN, "None"), ("grid", "Grid"), ("dots", "Dots"), ("lines", "Lines")]),
            number("Distance", "pattern.size", Unit::Pixels),
            number("Stronger lines", "pattern.major", Unit::Every),
            colour("Colour", "pattern.color"),
            number("How strongly", "pattern.opacity", Unit::Percent),
            switch("In front of everything", "pattern.front"),
        ],
    ),
];

/// Not a word of the file: picking it takes the pattern out.
const NO_PATTERN: &str = "none";

/// Whether there is something for the control to change right now. The distance between the
/// lines of a pattern means nothing without a pattern.
fn is_shown(kind: &Kind, look: &Look) -> bool {
    match kind {
        Kind::Colour(Spot::GradientFrom | Spot::GradientTo) | Kind::Number("gradient_angle", _) => look.gradient.is_some(),
        Kind::Choice("pattern.kind", _) => true,
        Kind::Number("pattern.major", _) => look.pattern.as_ref().is_some_and(|pattern| pattern.kind == PatternKind::Grid),
        Kind::Colour(Spot::Setting(path)) | Kind::Number(path, _) | Kind::Switch(path) if path.starts_with("pattern.") => look.pattern.is_some(),
        _ => true,
    }
}

/// What leaving a setting to the theme takes out of the file. A pattern cannot be without its
/// kind: the whole pattern goes.
fn taken_out(path: &'static str) -> &'static str {
    if path == "pattern.kind" { "pattern" } else { path }
}

/// What picking a word asks for.
fn picked(path: &'static str, word: &'static str) -> LookChange {
    if word == NO_PATTERN { LookChange::TakeOut(taken_out(path)) } else { LookChange::Set(path, Setting::Word(word.to_string())) }
}

// ---- what is in use now, whether the template says it or the theme ----

/// The number in use; None when there is none (no limit to the width, no bands).
fn number_now(path: &str, look: &Look, theme: &Theme) -> Option<f64> {
    let pattern = look.pattern.as_ref();
    let number = match path {
        "size" => theme.font_size,
        // The theme rounds lines to whole pixels; the file's own number is the one to show.
        "line_height" => look.line_height.unwrap_or(theme.line_height / theme.font_size),
        "ui_size" => theme.ui_size,
        "gap" => theme.gap,
        "radius" => theme.radius,
        "border" => theme.border,
        // Blocks that paint their own background have no coat, and are solid.
        "block_opacity" => look.block_opacity.unwrap_or(if theme.bg.a > 0.0 { 1.0 } else { theme.surface.a }),
        "max_width" => theme.max_width?,
        "bands" => theme.bands? as f32,
        "margin" => theme.margin,
        "gradient_angle" => theme.gradient.map_or(180.0, |(_, _, angle)| angle),
        "pattern.size" => pattern?.size,
        "pattern.major" => pattern?.major as f32,
        "pattern.opacity" => pattern?.opacity,
        _ => return None,
    };
    Some(number as f64)
}

fn switch_now(path: &str, look: &Look, theme: &Theme) -> bool {
    match path {
        "shadow" => theme.shadow,
        "title_bar" => theme.title_bar,
        "status_bar" => theme.status_bar,
        "line_numbers" => theme.line_numbers,
        "current_line" => theme.current_line.a > 0.0,
        "pattern.front" => look.pattern.as_ref().is_some_and(|pattern| pattern.front),
        _ => false,
    }
}

fn word_now(path: &str, look: &Look, theme: &Theme) -> &'static str {
    match path {
        "tabs" => match theme.tabs {
            TabStyle::Underline => "underline",
            TabStyle::Pill => "pill",
            TabStyle::Block => "block",
            TabStyle::Plain => "plain",
        },
        "headers" => match theme.headers {
            Headers::Always => "always",
            Headers::Tabs => "tabs",
            Headers::Never => "never",
        },
        "cursor" => match theme.cursor {
            CursorShape::Bar => "bar",
            CursorShape::Block => "block",
            CursorShape::Underline => "underline",
        },
        "theme" => match look.theme {
            Appearance::System => "system",
            Appearance::Dark => "dark",
            Appearance::Light => "light",
        },
        "background" => if theme.glass { "glass" } else { "solid" },
        "pattern.kind" => match look.pattern.as_ref().map(|pattern| pattern.kind) {
            None => NO_PATTERN,
            Some(PatternKind::Grid) => "grid",
            Some(PatternKind::Dots) => "dots",
            Some(PatternKind::Lines) => "lines",
        },
        _ => "",
    }
}

fn colour_now(spot: Spot, look: &Look, theme: &Theme) -> Rgb {
    let path = match spot {
        Spot::GradientFrom => return look.gradient.unwrap_or_default().0,
        Spot::GradientTo => return look.gradient.unwrap_or_default().1,
        Spot::Setting(path) => path,
    };
    // What the file says, exactly as it says it.
    let written = match path {
        "accent" => look.accent,
        "pattern.color" => look.pattern.as_ref().and_then(|pattern| pattern.color),
        _ => path.strip_prefix("colors.").and_then(|name| look.colors.get(name)).copied(),
    };
    let built_in = match path {
        "accent" => theme.accent,
        "colors.background" => theme.sheet,
        "colors.panel" => theme.panel_sheet,
        "colors.window" => Hsla { a: 1.0, ..theme.window },
        "colors.line" => theme.line,
        "colors.selection" => theme.selection,
        "colors.cursor" => theme.caret,
        "colors.band" => theme.band,
        "colors.error" => theme.err,
        "colors.warning" => theme.warn,
        "colors.keyword" => theme.syn_keyword,
        "colors.string" => theme.syn_string,
        "colors.comment" => theme.syn_comment,
        "colors.number" => theme.syn_number,
        "colors.definition" => theme.syn_definition,
        "colors.call" => theme.syn_call,
        "colors.builtin" => theme.syn_builtin,
        _ => theme.ink,
    };
    // Some of the theme's own colours are see-through; a colour in a file never is. What is
    // shown is what they look like on a block, which is where a change would start from.
    written.unwrap_or_else(|| rgb_of(theme.sheet.blend(built_in)))
}

/// The change that gives a place its new colour.
fn coloured(spot: Spot, colour: Rgb, look: &Look) -> LookChange {
    let (from, to) = look.gradient.unwrap_or((colour, colour));
    match spot {
        Spot::Setting(path) => LookChange::Set(path, Setting::Colour(colour)),
        Spot::GradientFrom => LookChange::Set("gradient", Setting::Colours(colour, to)),
        Spot::GradientTo => LookChange::Set("gradient", Setting::Colours(from, colour)),
    }
}

/// The gradient that is put in when someone asks for one: from the background to a colour
/// close to it, far enough away to be seen and near enough for the text to stay readable.
fn first_gradient(background: Rgb) -> Setting {
    let from = Hsl::of(background);
    let light = if from.light < 0.5 { from.light + 0.08 } else { from.light - 0.08 };
    let to = Hsl { hue: from.hue + 25.0, strength: from.strength.max(0.2), light };
    Setting::Colours(background, to.rgb())
}

fn written(number: Option<f64>, path: &str, unit: Unit) -> String {
    let Some(number) = number else { return if path == "max_width" { "no limit" } else { "none" }.to_string() };
    // At most two places after the point, and none that say nothing: 1.6, 13, 1.62.
    let short = (number * 100.0).round() / 100.0;
    match unit {
        Unit::Pixels => format!("{short} px"),
        Unit::Times => format!("{short} ×"),
        Unit::Percent => format!("{} %", (number * 100.0).round()),
        Unit::Degrees => format!("{short}°"),
        Unit::Lines if short == 1.0 => "1 line".to_string(),
        Unit::Lines => format!("{short} lines"),
        Unit::Every if short == 0.0 => "none".to_string(),
        Unit::Every if short == 1.0 => "every one".to_string(),
        Unit::Every => format!("1 in {short}"),
    }
}

fn rgb_of(colour: Hsla) -> Rgb {
    let colour = Rgba::from(colour);
    let part = |part: f32| (part * 255.0).round().clamp(0.0, 255.0) as u8;
    (part(colour.r), part(colour.g), part(colour.b))
}

fn hsla_of((r, g, b): Rgb) -> Hsla {
    rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32).into()
}

/// The theme this block draws itself with. It is the window's own, unless the text cannot be
/// told from what is behind it: someone has just dragged the one into the other. The controls
/// that would bring it back must not vanish with it, so they turn black or white until then.
fn legible(theme: &Theme) -> Theme {
    let grounds = match theme.gradient {
        Some((from, to, _)) if theme.bg.a == 0.0 && theme.surface.a < 0.5 => vec![rgb_of(from), rgb_of(to)],
        _ => vec![rgb_of(theme.sheet)],
    };
    if least_contrast(rgb_of(theme.ink), &grounds) >= 2.5 {
        return theme.clone();
    }
    let (white, black) = ((255, 255, 255), (0, 0, 0));
    let ink = hsla_of(if least_contrast(white, &grounds) > least_contrast(black, &grounds) { white } else { black });
    Theme { ink, ink_2: ink.opacity(0.8), ink_3: ink.opacity(0.6), line: ink.opacity(0.2), hover: ink.opacity(0.08), active: ink.opacity(0.14), ..theme.clone() }
}

// ---- fonts ----

/// The lines of the list of fonts for what was typed to narrow it, each with whether it is a
/// likely choice. With `same_width` (the fonts whose letters all have the same width, which
/// is what code is written in) those come first.
fn font_lines(names: &[SharedString], same_width: Option<&HashSet<SharedString>>, typed: &str) -> Vec<(SharedString, bool)> {
    let typed = typed.trim().to_lowercase();
    let mut lines: Vec<(SharedString, bool)> =
        names.iter().filter(|name| name.to_lowercase().contains(&typed)).map(|name| (name.clone(), same_width.is_none_or(|fonts| fonts.contains(name)))).collect();
    // Within each half the names stay in the order they were in.
    lines.sort_by_key(|(_, likely)| !likely);
    lines
}

/// Whether the letters of a font all have the same width. Narrow and wide ones are compared;
/// a font that cannot be loaded, or has no such letters, is not one of them.
fn has_one_width(name: &SharedString, texts: &TextSystem) -> bool {
    let id = texts.resolve_font(&font(name.clone()));
    // For a font it cannot load the toolkit hands out another one.
    if texts.get_font_for_id(id).is_none_or(|found| found.family != *name) {
        return false;
    }
    let widths: Vec<f32> = ['i', 'l', '.', 'm', 'W'].iter().filter_map(|letter| texts.advance(id, px(100.), *letter).ok()).map(|size| size.width.into()).collect();
    widths.len() == 5 && widths[0] > 0.0 && widths.iter().all(|width| (width - widths[0]).abs() < 0.1)
}

/// The fonts on this computer, asked for when a list of them is first opened.
#[derive(Default)]
struct Fonts {
    names: Vec<SharedString>,
    /// Those whose letters all have the same width; None until that is known. Every font has
    /// to be opened to find out, which takes a while and happens out of the way.
    same_width: Option<HashSet<SharedString>>,
    looking: bool,
}

// ---- the block ----

/// What is opened up inside the block: one thing at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    Colour(Spot),
    Font(&'static str),
}

/// The three sliders of a colour.
#[derive(Clone, Copy)]
enum Part {
    Hue,
    Strength,
    Light,
}

pub struct LookArea {
    /// Where the template in use is asked for, each time the block is drawn.
    shell: WeakEntity<Shell>,
    open: Option<Open>,
    /// Where the three sliders of the open colour were left (see `Hsl::shown`).
    left_at: Option<Hsl>,
    /// The line to type a colour's code in, and its text as it was last looked at. The line
    /// says "something changed" for more than its text; only a new text is a new colour.
    code: Entity<LineInput>,
    code_seen: String,
    /// The line to type in to narrow the list of fonts.
    font_filter: Entity<LineInput>,
    fonts: Fonts,
    /// Reset was clicked, and waits for a second word.
    asks_to_reset: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl LookArea {
    pub fn new(shell: WeakEntity<Shell>, cx: &mut Context<Self>) -> Self {
        let code = cx.new(|cx| LineInput::new("#rrggbb", cx));
        let font_filter = cx.new(|cx| LineInput::new("Type to find a font", cx));
        let subscriptions = vec![
            cx.observe(&code, |area, _, cx| area.code_typed(cx)),
            cx.observe(&font_filter, |_, _, cx| cx.notify()),
            // Enter takes the font at the top of the list.
            cx.subscribe(&font_filter, |area, _, _: &Entered, cx| {
                if let Some(Open::Font(path)) = area.open
                    && let Some((name, _)) = area.font_lines(path, cx).first()
                {
                    ask(LookChange::Set(path, Setting::Word(name.to_string())), cx);
                }
            }),
        ];
        Self { shell, open: None, left_at: None, code, code_seen: String::new(), font_filter, fonts: Fonts::default(), asks_to_reset: false, focus: cx.focus_handle(), _subscriptions: subscriptions }
    }

    /// The look the file asks for right now.
    fn look(&self, cx: &App) -> Look {
        self.shell.upgrade().map(|shell| shell.read(cx).template.look.clone()).unwrap_or_default()
    }

    /// Opens a colour or a list of fonts below its line; a second click closes it.
    fn toggle(&mut self, what: Open, window: &mut Window, cx: &mut Context<Self>) {
        self.open = (self.open != Some(what)).then_some(what);
        self.left_at = None;
        if let Some(Open::Font(path)) = self.open {
            self.look_for_fonts(path, cx);
            self.font_filter.update(cx, |line, cx| line.set_text("", cx));
            let keyboard = self.font_filter.read(cx).focus.clone();
            window.focus(&keyboard, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// One of the three sliders was put somewhere.
    fn slid(&mut self, spot: Spot, which: Part, part: f32, cx: &mut Context<Self>) {
        let look = self.look(cx);
        let mut colour = Hsl::shown(colour_now(spot, &look, cx.global::<Theme>()), self.left_at);
        match which {
            Part::Hue => colour.hue = part * 360.0,
            Part::Strength => colour.strength = part,
            Part::Light => colour.light = part,
        }
        self.left_at = Some(colour);
        ask(coloured(spot, colour.rgb(), &look), cx);
        cx.notify();
    }

    /// Something about the line with the colour's code changed. As soon as a whole code
    /// stands there it is used; `#abc` could still become `#abcdef`, so it waits for more.
    fn code_typed(&mut self, cx: &mut Context<Self>) {
        let text = self.code.read(cx).text().to_string();
        if text == self.code_seen {
            return;
        }
        self.code_seen = text;
        if let Some(Open::Colour(spot)) = self.open
            && self.code_seen.trim().trim_start_matches('#').len() == 6
            && let Some(colour) = typed_colour(&self.code_seen)
        {
            ask(coloured(spot, colour, &self.look(cx)), cx);
        }
        cx.notify();
    }

    /// Keeps the line with the code on the colour that is in use, except while someone is
    /// typing in it.
    fn follow_colour(&mut self, look: &Look, theme: &Theme, window: &Window, cx: &mut Context<Self>) {
        let Some(Open::Colour(spot)) = self.open else { return };
        let code = colour_code(colour_now(spot, look, theme));
        if self.code_seen != code && !self.code.read(cx).focus.is_focused(window) {
            self.code_seen = code.clone();
            self.code.update(cx, |line, cx| line.set_text(&code, cx));
        }
    }

    fn look_for_fonts(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.fonts.names.is_empty() {
            // A name that starts with a point is the system's own and not for choosing.
            self.fonts.names = cx.text_system().all_font_names().into_iter().filter(|name| !name.starts_with('.')).map(SharedString::from).collect();
        }
        if path != "font" || self.fonts.looking || self.fonts.same_width.is_some() {
            return;
        }
        self.fonts.looking = true;
        let (names, texts) = (self.fonts.names.clone(), cx.text_system().clone());
        let look = cx.background_executor().spawn(async move { names.into_iter().filter(|name| has_one_width(name, &texts)).collect::<HashSet<_>>() });
        cx.spawn(async move |area, cx| {
            let same_width = look.await;
            let _ = area.update(cx, |area, cx| {
                area.fonts.looking = false;
                area.fonts.same_width = Some(same_width);
                cx.notify();
            });
        })
        .detach();
    }

    fn font_lines(&self, path: &str, cx: &App) -> Vec<(SharedString, bool)> {
        let same_width = self.fonts.same_width.as_ref().filter(|_| path == "font");
        font_lines(&self.fonts.names, same_width, self.font_filter.read(cx).text())
    }

    // ---- drawing ----

    /// The buttons at the top, for the look as a whole. They do not scroll away.
    fn draw_top(&self, template: &Template, theme: &Theme, cx: &Context<Self>) -> Div {
        let row = || div().flex_none().flex().flex_wrap().items_center().gap(px(theme.space(1.5))).p(px(theme.space(3.))).border_b_1().border_color(theme.line);
        if self.asks_to_reset {
            let answer = |area: &mut Self, reset: bool, cx: &mut Context<Self>| {
                area.asks_to_reset = false;
                if reset {
                    ask(LookChange::TakeOutAll, cx);
                }
                cx.notify();
            };
            return row()
                .child(div().w_full().text_color(theme.ink).child("Take every setting of the look out of the template's file?"))
                .child(controls::button("look-reset-yes", "Reset", theme).on_click(cx.listener(move |area, _, _, cx| answer(area, true, cx))))
                .child(controls::button("look-reset-no", "Keep it", theme).on_click(cx.listener(move |area, _, _, cx| answer(area, false, cx))));
        }
        let shuffle = controls::button("look-shuffle", "Shuffle", theme).on_click(|_, _, cx| {
            // The standard library makes a new random key for every one of its tables. That
            // is all the chance a shuffle needs.
            let seed = std::collections::hash_map::RandomState::new().build_hasher().finish();
            ask(LookChange::Shuffle(config::shuffle(seed)), cx);
        });
        row()
            .child(shuffle)
            .when(template.can_undo_shuffle(), |row| row.child(controls::button("look-undo", "Undo shuffle", theme).on_click(|_, _, cx| ask(LookChange::UndoShuffle, cx))))
            .when(template.has_look(), |row| {
                row.child(controls::button("look-reset", "Reset", theme).on_click(cx.listener(|area, _, _, cx| {
                    area.asks_to_reset = true;
                    cx.notify();
                })))
            })
    }

    fn draw_control(&self, control: &Control, template: &Template, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let (look, label) = (&template.look, control.label);
        match control.kind {
            Kind::Number(path, unit) => {
                let (number, says) = (number_now(path, look, theme), template.says(path));
                let Some(limits) = limits(path) else { return div().into_any_element() };
                // No limit to the width is the far end of its slider, no bands the near one.
                let part = number.map_or(if path == "max_width" { 1.0 } else { 0.0 }, |number| limits.part_of(number));
                let on_slide: OnSlide = Rc::new(move |part, _, cx| ask(LookChange::Set(path, Setting::Number(limits.value_at(part))), cx));
                // The slider has a line of its own: in a narrow block it is still long enough
                // to be set with some care.
                let value = div().flex_none().text_color(value_ink(says, theme)).child(written(number, path, unit));
                div()
                    .child(line(label, theme).child(value).child(take_out(path, says, theme)))
                    .child(controls::slider(format!("look-{path}"), part, Track::Filled, !says, theme, on_slide))
                    .into_any_element()
            }
            Kind::Switch(path) => {
                let (on, says) = (switch_now(path, look, theme), template.says(path));
                let tick = controls::tick(format!("look-{path}"), on, !says, theme).on_click(move |_, _, cx| ask(LookChange::Set(path, Setting::Switch(!on)), cx));
                line(label, theme).child(tick).child(take_out(path, says, theme)).into_any_element()
            }
            Kind::Choice(path, words) => {
                let says = template.says(taken_out(path));
                let on_pick = Rc::new(move |word, _: &mut Window, cx: &mut App| ask(picked(path, word), cx));
                // A background colour of the template's own settles this whatever is chosen
                // here (see `Theme::from_look`); better to say so than to seem broken.
                let settled = path == "theme" && look.colors.contains_key("background");
                div()
                    .child(line(label, theme).child(take_out(taken_out(path), says, theme)))
                    .child(controls::choice(&format!("look-{path}"), words, word_now(path, look, theme), !says, theme, on_pick))
                    .when(settled, |choice| choice.child(div().pt(px(theme.space(1.))).text_color(theme.ink_3).child("The background colour above decides this while the template names one.")))
                    .into_any_element()
            }
            Kind::Gradient => {
                let on = look.gradient.is_some();
                let sheet = rgb_of(theme.sheet);
                let tick = controls::tick("look-gradient", on, !on, theme).on_click(move |_, _, cx| ask(if on { LookChange::TakeOut("gradient") } else { LookChange::Set("gradient", first_gradient(sheet)) }, cx));
                line(label, theme).child(tick).child(take_out("gradient", template.says("gradient"), theme)).into_any_element()
            }
            Kind::Colour(spot) => self.draw_colour(label, spot, template, theme, cx),
            Kind::Font(path) => self.draw_font(label, path, template, theme, cx),
        }
    }

    fn draw_colour(&self, label: &'static str, spot: Spot, template: &Template, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let colour = colour_now(spot, &template.look, theme);
        // The two colours of a gradient are there or not together: its own line has the mark
        // that takes both out.
        let (path, says) = match spot {
            Spot::Setting(path) => (Some(path), template.says(path)),
            Spot::GradientFrom | Spot::GradientTo => (None, true),
        };
        let what = Open::Colour(spot);
        let name = format!("look-colour-{spot:?}");
        let head = line(label, theme)
            .child(div().flex_none().font_family(theme.mono_font.clone()).text_color(value_ink(says, theme)).child(colour_code(colour)))
            .child(controls::swatch(hsla_of(colour), theme));
        let head = div().id(SharedString::from(name.clone())).flex_1().min_w_0().cursor_pointer().rounded(px(theme.control_radius)).hover(|style| style.bg(theme.hover)).on_click(cx.listener(move |area, _, window, cx| area.toggle(what, window, cx))).child(head);
        // The mark is beside what opens the colour, not in it: a click on it is no click there.
        let mark = match path {
            Some(path) => take_out(path, says, theme),
            None => div().flex_none().w(px(controls::sign_size(theme))).into_any_element(),
        };
        let head = div().flex().items_center().gap(px(theme.space(1.5))).child(head).child(mark);
        if self.open != Some(what) {
            return head.into_any_element();
        }

        let at = Hsl::shown(colour, self.left_at);
        let area = cx.entity().downgrade();
        let part = |word: &'static str, which: Part, stands: f32, colours: Vec<Hsl>| {
            let area = area.clone();
            let on_slide: OnSlide = Rc::new(move |part, _, cx| {
                let _ = area.update(cx, |area, cx| area.slid(spot, which, part, cx));
            });
            let track = Track::Colours(colours.into_iter().map(|colour| hsla_of(colour.rgb())).collect());
            div()
                .flex()
                .items_center()
                .gap(px(theme.space(2.)))
                .child(div().flex_none().w(px(theme.ui_size * 4.5)).text_color(theme.ink_3).child(word))
                .child(div().flex_1().min_w_0().child(controls::slider(format!("{name}-{word}"), stands, track, false, theme, on_slide)))
        };
        // The line with the hues is always in full colour: in the shades of a grey there
        // would be nothing to choose by.
        let hues = (0..=6).map(|sixth| Hsl { hue: sixth as f32 * 60.0, strength: 0.8, light: 0.55 }).collect();
        let strengths = vec![Hsl { strength: 0.0, ..at }, Hsl { strength: 1.0, ..at }];
        let lights = [0.0, 0.25, 0.5, 0.75, 1.0].map(|light| Hsl { light, ..at }).to_vec();
        let unfinished = typed_colour(&self.code_seen).is_none();
        opened(theme)
            .child(part("Hue", Part::Hue, at.hue / 360.0, hues))
            .child(part("Strong", Part::Strength, at.strength, strengths))
            .child(part("Light", Part::Light, at.light, lights))
            .child(self.code.clone())
            .when(unfinished, |opened| opened.child(div().text_color(theme.ink_3).child("Write it like #3b6bff")))
            .when_some(path.filter(|_| says), |opened, path| {
                opened.child(div().flex().child(controls::button(format!("{name}-leave"), "Leave it to the theme", theme).on_click(move |_, _, cx| ask(LookChange::TakeOut(path), cx))))
            })
            .map(|opened| div().child(head).child(opened))
            .into_any_element()
    }

    fn draw_font(&self, label: &'static str, path: &'static str, template: &Template, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let says = template.says(path);
        let in_use = if path == "font" { theme.mono_font.clone() } else { theme.ui_font.clone() };
        let name = if in_use.starts_with('.') { "The system's own".into() } else { in_use.clone() };
        let is_open = self.open == Some(Open::Font(path));
        let field = div()
            .id(SharedString::from(format!("look-{path}")))
            .h(px(theme.row_height + 2.))
            .px(px(theme.space(2.)))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(theme.space(2.)))
            .rounded(px(theme.control_radius))
            .border_1()
            .border_color(if is_open { theme.accent } else { theme.line })
            .cursor_pointer()
            .hover(|style| style.bg(theme.hover))
            .on_click(cx.listener(move |area, _, window, cx| area.toggle(Open::Font(path), window, cx)))
            .child(div().min_w_0().truncate().text_color(value_ink(says, theme)).child(name))
            .child(div().flex_none().text_color(theme.ink_3).child(if is_open { "▴" } else { "▾" }));
        let whole = div().child(line(label, theme).child(take_out(path, says, theme))).child(field);
        if !is_open {
            return whole.into_any_element();
        }
        let lines = self.font_lines(path, cx);
        let nothing = lines.is_empty();
        let on_pick = Rc::new(move |name: &SharedString, _: &mut Window, cx: &mut App| ask(LookChange::Set(path, Setting::Word(name.to_string())), cx));
        whole
            .child(
                opened(theme)
                    .child(self.font_filter.clone())
                    .when(path == "font" && self.fonts.looking, |opened| opened.child(div().text_color(theme.ink_3).child("Looking for the fonts made for code…")))
                    .when(nothing, |opened| opened.child(div().text_color(theme.ink_3).child("No font of that name")))
                    .child(controls::pick_list(format!("look-{path}-list"), lines, in_use, theme, on_pick)),
            )
            .into_any_element()
    }
}

/// The line a control begins with: its name on the left, the rest at the right end.
fn line(label: &'static str, theme: &Theme) -> Div {
    div()
        .min_h(px(theme.row_height))
        .flex()
        .items_center()
        .gap(px(theme.space(1.5)))
        .child(div().flex_1().min_w_0().truncate().text_color(theme.ink_2).child(label))
}

/// The room below a line for what was opened there.
fn opened(theme: &Theme) -> Div {
    div().flex().flex_col().gap(px(theme.space(1.5))).pt(px(theme.space(1.))).pb(px(theme.space(2.)))
}

/// A value the template says is written in the colour of the text, one that is only built in
/// fainter: so it is plain which is which.
fn value_ink(says: bool, theme: &Theme) -> Hsla {
    if says { theme.ink } else { theme.ink_3 }
}

/// The mark that takes a setting out of the file, where the file has it. Its room is always
/// kept, so that nothing jumps aside when it appears in the middle of a drag.
fn take_out(path: &'static str, says: bool, theme: &Theme) -> AnyElement {
    if !says {
        return div().flex_none().w(px(controls::sign_size(theme))).into_any_element();
    }
    controls::sign(format!("look-out-{path}"), "×", "Leave it to the theme", theme).on_click(move |_, _, cx| ask(LookChange::TakeOut(path), cx)).into_any_element()
}

impl BlockView for LookArea {
    fn focus_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }
}

impl Render for LookArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let whole = div().size_full().flex().flex_col().track_focus(&self.focus);
        // The shell is asked anew each time: whoever changed the template (this block, a hand
        // in the file, the Kit menu), what is shown is what it says now.
        let Some(shell) = self.shell.upgrade() else { return whole };
        let template = shell.read(cx).template.clone();
        let theme = legible(cx.global::<Theme>());
        // What was open may be gone with the gradient or the pattern it belonged to.
        let still_there = |open: Open| SECTIONS.iter().flat_map(|(_, controls)| *controls).any(|control| match (&control.kind, open) {
            (Kind::Colour(spot), Open::Colour(open)) => *spot == open && is_shown(&control.kind, &template.look),
            (Kind::Font(path), Open::Font(open)) => *path == open,
            _ => false,
        });
        self.open = self.open.filter(|open| still_there(*open));
        self.follow_colour(&template.look, &theme, window, cx);

        let sections = SECTIONS.iter().map(|(title, controls)| {
            let shown = controls.iter().filter(|control| is_shown(&control.kind, &template.look));
            div()
                .flex()
                .flex_col()
                .gap(px(theme.space(1.)))
                .child(div().pb(px(theme.space(1.))).text_color(theme.ink).font_weight(FontWeight::MEDIUM).child(*title))
                .children(shown.map(|control| self.draw_control(control, &template, &theme, cx)).collect::<Vec<_>>())
        });
        let sections = div().flex().flex_col().gap(px(theme.space(5.))).p(px(theme.space(3.))).children(sections.collect::<Vec<_>>());
        whole
            .bg(theme.bg)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            .child(self.draw_top(&template, &theme, cx))
            .child(div().id("look-settings").flex_1().min_h_0().overflow_y_scroll().child(sections))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::WindowAppearance;

    fn template(look: &str) -> Template {
        Template::parse(&format!(r#"{{ "name": "T", "look": {look} }}"#)).unwrap()
    }

    fn themed(template: &Template) -> Theme {
        Theme::from_look(&template.look, WindowAppearance::Dark, None)
    }

    fn controls() -> impl Iterator<Item = &'static Control> {
        SECTIONS.iter().flat_map(|(_, controls)| *controls)
    }

    #[test]
    fn whatever_a_control_changes_is_what_it_shows_afterwards() {
        for control in controls() {
            // Everything a control may need to be shown is there.
            let mut template = template(r##"{ "gradient": ["#101010", "#202020"], "pattern": { "kind": "grid" } }"##);
            let mut change = |change: LookChange| {
                template.change_look(&change).unwrap_or_else(|why| panic!("{}: {why}", control.label));
                (template.look.clone(), themed(&template))
            };
            match control.kind {
                Kind::Number(path, _) => {
                    let limits = limits(path).unwrap_or_else(|| panic!("{path} has no limits"));
                    for part in [0.0, 0.3, 1.0] {
                        let (look, theme) = change(LookChange::Set(path, Setting::Number(limits.value_at(part))));
                        let shown = number_now(path, &look, &theme).unwrap();
                        assert!((shown - limits.value_at(part)).abs() < 0.001, "{path}: {shown}");
                    }
                }
                Kind::Switch(path) => {
                    for on in [false, true, false] {
                        let (look, theme) = change(LookChange::Set(path, Setting::Switch(on)));
                        assert_eq!(switch_now(path, &look, &theme), on, "{path}");
                    }
                }
                Kind::Choice(path, words) => {
                    for (word, _) in words {
                        let (look, theme) = change(picked(path, word));
                        assert_eq!(word_now(path, &look, &theme), *word, "{path}");
                    }
                }
                Kind::Colour(spot) => {
                    let look = change(LookChange::TakeOut("colors")).0;
                    let (look, theme) = change(coloured(spot, (200, 30, 60), &look));
                    assert_eq!(colour_now(spot, &look, &theme), (200, 30, 60), "{}", control.label);
                }
                Kind::Font(path) => {
                    let (_, theme) = change(LookChange::Set(path, Setting::Word("Monaco".into())));
                    assert_eq!(if path == "font" { theme.mono_font } else { theme.ui_font }, "Monaco");
                }
                Kind::Gradient => {
                    let (look, _) = change(LookChange::Set("gradient", first_gradient((20, 20, 30))));
                    assert_eq!(look.gradient.unwrap().0, (20, 20, 30));
                }
            }
        }
    }

    #[test]
    fn every_colour_a_template_can_name_has_its_square() {
        for name in config::COLOR_NAMES {
            let path = format!("colors.{name}");
            assert!(controls().any(|control| matches!(control.kind, Kind::Colour(Spot::Setting(shown)) if shown == path)), "{name}");
        }
    }

    #[test]
    fn what_belongs_to_a_gradient_or_a_pattern_is_shown_only_with_one() {
        let shown = |look: &str| {
            let look = template(look).look;
            controls().filter(|control| is_shown(&control.kind, &look)).map(|control| control.label).collect::<Vec<_>>()
        };
        let without = shown("{}");
        assert!(without.contains(&"Gradient") && without.contains(&"Pattern"));
        assert!(!without.contains(&"Direction") && !without.contains(&"Distance") && !without.contains(&"Colour"));
        assert!(shown(r##"{ "gradient": ["#000", "#111"] }"##).contains(&"Direction"));
        // Only a grid has stronger lines.
        assert!(shown(r#"{ "pattern": { "kind": "grid" } }"#).contains(&"Stronger lines"));
        let dots = shown(r#"{ "pattern": { "kind": "dots" } }"#);
        assert!(dots.contains(&"Distance") && !dots.contains(&"Stronger lines"));
    }

    #[test]
    fn taking_the_pattern_away_takes_all_of_it() {
        let mut template = template(r#"{ "pattern": { "kind": "grid", "size": 30 } }"#);
        template.change_look(&picked("pattern.kind", NO_PATTERN)).unwrap();
        assert!(!template.says("pattern"));
    }

    #[test]
    fn a_setting_the_block_does_not_know_disturbs_nothing() {
        let template = template(r##"{ "sparkle": { "speed": 3 }, "colors": { "aura": "#123456" }, "accent": "#ff0000" }"##);
        let theme = themed(&template);
        for control in controls() {
            if let Kind::Colour(spot) = control.kind {
                colour_now(spot, &template.look, &theme);
            }
        }
        assert_eq!(colour_now(Spot::Setting("accent"), &template.look, &theme), (255, 0, 0));
    }

    #[test]
    fn a_colour_only_built_in_is_shown_as_it_looks_on_a_block() {
        let plain = template("{}");
        let theme = themed(&plain);
        // The theme's thin lines are nearly clear: what is seen lies close to the background.
        let (line, sheet) = (colour_now(Spot::Setting("colors.line"), &plain.look, &theme), rgb_of(theme.sheet));
        assert!(line != sheet && line.0.abs_diff(sheet.0) < 30, "{line:?} on {sheet:?}");
        assert_eq!(colour_now(Spot::Setting("colors.background"), &plain.look, &theme), (0x15, 0x1a, 0x22));
    }

    #[test]
    fn numbers_say_what_they_are_in() {
        assert_eq!(written(Some(13.5), "size", Unit::Pixels), "13.5 px");
        assert_eq!(written(Some(21.0 / 13.0), "line_height", Unit::Times), "1.62 ×");
        assert_eq!(written(Some(0.52f32 as f64), "block_opacity", Unit::Percent), "52 %");
        assert_eq!(written(None, "max_width", Unit::Pixels), "no limit");
        assert_eq!(written(None, "bands", Unit::Lines), "none");
        assert_eq!(written(Some(0.0), "pattern.major", Unit::Every), "none");
        assert_eq!(written(Some(5.0), "pattern.major", Unit::Every), "1 in 5");
    }

    #[test]
    fn the_controls_can_be_seen_while_the_text_has_the_colour_of_the_background() {
        // A look that can be read is left alone.
        let fine = themed(&template("{}"));
        assert_eq!(legible(&fine), fine);
        for ground in ["#101010", "#fafafa", "#808080", "#ff0000"] {
            let lost = themed(&template(&format!(r#"{{ "colors": {{ "background": "{ground}", "text": "{ground}" }} }}"#)));
            let seen = legible(&lost);
            assert!(least_contrast(rgb_of(seen.ink), &[rgb_of(lost.sheet)]) > 4.0, "{ground}");
        }
        // Over a gradient it is the gradient that is behind the text.
        let lost = themed(&template(r##"{ "gradient": ["#ffffff", "#eeeeee"], "theme": "dark" }"##));
        assert!(legible(&lost).ink.l < 0.1);
    }

    #[test]
    fn fonts_for_code_come_first_and_typing_narrows_the_list() {
        let names: Vec<SharedString> = ["Arial", "Courier", "Georgia", "Menlo"].map(SharedString::from).to_vec();
        let code: HashSet<SharedString> = ["Courier", "Menlo"].map(SharedString::from).into();
        let shown = |same_width, typed: &str| font_lines(&names, same_width, typed).into_iter().map(|(name, _)| name.to_string()).collect::<Vec<_>>();
        assert_eq!(shown(Some(&code), ""), ["Courier", "Menlo", "Arial", "Georgia"]);
        assert_eq!(shown(None, ""), ["Arial", "Courier", "Georgia", "Menlo"]);
        assert_eq!(shown(Some(&code), " IE"), ["Courier"]);
        assert!(shown(None, "xyz").is_empty());
    }
}
