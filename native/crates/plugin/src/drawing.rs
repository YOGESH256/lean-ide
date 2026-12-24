//! A drawing: the one shape on which a plugin places marks freely, for a chart, a diagram, a
//! piano roll, anything the ready-made shapes cannot say.
//!
//! ```json
//! { "draw": [
//!     { "rect": [20, 40, 60, 120], "fill": "accent", "radius": 4 },
//!     { "line": [0, 160, 400, 160], "stroke": "line" },
//!     { "path": [[0, 100], [50, 60], [100, 80]], "stroke": "accent", "width": 2 },
//!     { "circle": [200, 80, 6], "fill": "#ff6a00" },
//!     { "text": "Sales", "at": [20, 20], "size": 12, "color": "quiet", "align": "left" }
//!   ],
//!   "width": 400, "height": 200, "id": "chart" }
//! ```
//!
//! `width` and `height` are the drawing's own coordinate space: every number of every mark is
//! counted in it, from the top left corner. The shell scales the whole drawing to the room it
//! has, so the plugin never learns how large it is on screen and never needs to.
//!
//! This module only reads a drawing and refuses what could not be drawn. It paints nothing.

use crate::shapes::{cut, spend};
use serde_json::{Map, Value};

/// The farthest from zero a number in a drawing may lie, and the largest a drawing may be.
/// Numbers beyond it help no drawing, and scaled to the screen they would stop being numbers
/// the painter can work with.
const FARTHEST: f64 = 100_000.0;
/// The smallest width or height a drawing may have. The shell divides by them to find the
/// scale, so they must not come near zero.
const SMALLEST: f64 = 1.0;

/// What a plugin asked to have drawn: marks in a coordinate space of their own.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub width: f32,
    pub height: f32,
    /// In the order they are painted: a later mark covers an earlier one.
    pub marks: Vec<Mark>,
}

/// One thing on a drawing. Every number is in the drawing's own coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// A box from its top left corner, with corners rounded by `radius`.
    Rect { x: f32, y: f32, width: f32, height: f32, radius: f32, fill: Option<Colour>, stroke: Option<Stroke> },
    /// A straight line.
    Line { from: [f32; 2], to: [f32; 2], stroke: Stroke },
    /// Straight lines from point to point; `closed` adds the one back to the first point.
    Path { points: Vec<[f32; 2]>, closed: bool, fill: Option<Colour>, stroke: Option<Stroke> },
    Circle { centre: [f32; 2], radius: f32, fill: Option<Colour>, stroke: Option<Stroke> },
    /// One line of text, `size` high. `at` is its top, and its left end, middle or right end,
    /// as `align` says.
    Text { text: String, at: [f32; 2], size: f32, colour: Colour, align: Align },
}

/// The outline of a mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub colour: Colour,
    pub width: f32,
}

/// A colour, and how much of it shows: 1 is solid, 0 is nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    pub tone: Tone,
    pub opacity: f32,
}

/// Which colour. A name is a colour of the template's look, so a drawing that uses names
/// follows the theme; a hex value stays what it is in every theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Text.
    Ink,
    /// Quieter text: labels.
    Quiet,
    /// The faintest text: hints, numbers on an axis.
    Faint,
    Accent,
    /// Hairlines: borders, the lines of a grid.
    Line,
    Error,
    Warn,
    Good,
    /// What the block is filled with: for cutting a gap into something drawn before.
    Background,
    /// The shade of bars and panels.
    Panel,
    /// `#rrggbb`: red, green and blue.
    Rgb(u8, u8, u8),
}

/// The names a colour can have, as a plugin writes them.
const TONES: [(&str, Tone); 10] = [
    ("ink", Tone::Ink),
    ("quiet", Tone::Quiet),
    ("faint", Tone::Faint),
    ("accent", Tone::Accent),
    ("line", Tone::Line),
    ("error", Tone::Error),
    ("warn", Tone::Warn),
    ("good", Tone::Good),
    ("background", Tone::Background),
    ("panel", Tone::Panel),
];

/// Which part of a text sits at its `at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Drawing {
    /// Reads `{ "draw": [ ...marks... ], "width": 400, "height": 200 }` from its fields.
    /// Every mark counts as one shape against `budget`, and so does every point of a path.
    pub(crate) fn parse(fields: &Map<String, Value>, budget: &mut usize) -> Result<Drawing, String> {
        let Some(listed) = fields.get("draw").and_then(Value::as_array) else {
            return Err("\"draw\" must be a list of marks: [ { \"rect\": [0, 0, 10, 10] } ]".into());
        };
        let side = |field: &str| -> Result<f32, String> {
            let Some(value) = fields.get(field).filter(|value| !value.is_null()) else {
                return Err("a drawing needs a \"width\" and a \"height\", the size of its own coordinate space: { \"draw\": [...], \"width\": 400, \"height\": 200 }".into());
            };
            let side = number(value, &quoted(field))?;
            if f64::from(side) < SMALLEST {
                return Err(format!("the \"{field}\" of a drawing must be between {SMALLEST} and {FARTHEST}, but is {}", shown(value)));
            }
            Ok(side)
        };
        let (width, height) = (side("width")?, side("height")?);
        // Refused before a single mark is read: a list of a million marks costs nothing.
        spend(budget, listed.len())?;
        let mut marks = Vec::with_capacity(listed.len());
        for (index, mark) in listed.iter().enumerate() {
            // A drawing has many marks, so a mistake says in which one it is.
            marks.push(Mark::parse(mark, height, budget).map_err(|why| format!("mark {} of the drawing: {why}", index + 1))?);
        }
        Ok(Drawing { width, height, marks })
    }
}

impl Mark {
    /// Reads one mark. `tallest` is the height of the drawing, which no text may exceed.
    fn parse(value: &Value, tallest: f32, budget: &mut usize) -> Result<Mark, String> {
        let Some(fields) = value.as_object() else {
            return Err("a mark must be a JSON object: { \"rect\": [0, 0, 10, 10] }".into());
        };
        // One opacity for the whole mark: its filling, its outline and its letters are all
        // thinned out by it, also where they get their colour without naming one.
        let opacity = match given(fields, "opacity") {
            None => 1.0,
            Some(value) => match value.as_f64().filter(|opacity| (0.0..=1.0).contains(opacity)) {
                Some(opacity) => opacity as f32,
                None => return Err(format!("\"opacity\" must be a number from 0 to 1, but is {}", shown(value))),
            },
        };
        let ink = Colour { tone: Tone::Ink, opacity };
        let colour = |field: &str| -> Result<Option<Colour>, String> {
            let Some(value) = given(fields, field) else { return Ok(None) };
            match value.as_str().and_then(tone) {
                Some(tone) => Ok(Some(Colour { tone, opacity })),
                None => Err(format!("\"{field}\" is {}, which is no colour: use {}, or a hex value like \"#ff6a00\"", shown(value), one_of(&TONES.map(|(name, _)| name), "or"))),
            }
        };
        let size = |field: &str| -> Result<Option<f32>, String> {
            let Some(value) = given(fields, field) else { return Ok(None) };
            match number(value, &quoted(field))? {
                size if size < 0.0 => Err(format!("\"{field}\" cannot be less than 0, but is {}", shown(value))),
                size => Ok(Some(size)),
            }
        };
        // An outline is asked for by its colour or by its width; the one left out is ink, or 1.
        let stroke = || -> Result<Option<Stroke>, String> {
            Ok(match (colour("stroke")?, size("width")?) {
                (None, None) => None,
                (colour, width) => Some(Stroke { colour: colour.unwrap_or(ink), width: width.unwrap_or(1.0) }),
            })
        };
        // A mark that names no colour at all is still drawn, in ink: an outline for a line or
        // a path, which have nothing to fill, and a filling for a rect or a circle.
        let outline = Stroke { colour: ink, width: 1.0 };
        let filled = |fill: Option<Colour>, stroke: &Option<Stroke>| if fill.is_none() && stroke.is_none() { Some(ink) } else { fill };

        if let Some(rect) = fields.get("rect") {
            only(fields, "rect", &["fill", "stroke", "width", "radius", "opacity"])?;
            let [x, y, width, height] = numbers(rect, "\"rect\"", "[x, y, width, height]")?;
            if width < 0.0 || height < 0.0 {
                return Err("the width and the height of a rect cannot be less than 0".into());
            }
            let stroke = stroke()?;
            Ok(Mark::Rect { x, y, width, height, radius: size("radius")?.unwrap_or(0.0), fill: filled(colour("fill")?, &stroke), stroke })
        } else if let Some(line) = fields.get("line") {
            only(fields, "line", &["stroke", "width", "opacity"])?;
            let [x1, y1, x2, y2] = numbers(line, "\"line\"", "[x1, y1, x2, y2]")?;
            Ok(Mark::Line { from: [x1, y1], to: [x2, y2], stroke: stroke()?.unwrap_or(outline) })
        } else if let Some(path) = fields.get("path") {
            only(fields, "path", &["closed", "fill", "stroke", "width", "opacity"])?;
            let Some(listed) = path.as_array() else {
                return Err("\"path\" must be a list of points: [[0, 100], [50, 60]]".into());
            };
            if listed.len() < 2 {
                return Err(format!("a path needs at least 2 points, but has {}", listed.len()));
            }
            spend(budget, listed.len())?;
            let mut points = Vec::with_capacity(listed.len());
            for (index, point) in listed.iter().enumerate() {
                points.push(numbers::<2>(point, &format!("point {} of \"path\"", index + 1), "[x, y]")?);
            }
            let closed = match given(fields, "closed") {
                None => false,
                Some(Value::Bool(closed)) => *closed,
                Some(_) => return Err("\"closed\" must be true or false".into()),
            };
            let (fill, stroke) = (colour("fill")?, stroke()?);
            let stroke = if fill.is_none() && stroke.is_none() { Some(outline) } else { stroke };
            Ok(Mark::Path { points, closed, fill, stroke })
        } else if let Some(circle) = fields.get("circle") {
            only(fields, "circle", &["fill", "stroke", "width", "opacity"])?;
            let [x, y, radius] = numbers(circle, "\"circle\"", "[x, y, radius]")?;
            if radius < 0.0 {
                return Err("the radius of a circle cannot be less than 0".into());
            }
            let stroke = stroke()?;
            Ok(Mark::Circle { centre: [x, y], radius, fill: filled(colour("fill")?, &stroke), stroke })
        } else if let Some(text) = fields.get("text") {
            only(fields, "text", &["at", "size", "color", "align", "opacity"])?;
            let text = match text {
                Value::String(text) => one_line(&cut(text)),
                // A number is taken as the text it reads as, as it is for the other shapes.
                Value::Number(n) => n.to_string(),
                _ => return Err("\"text\" must be text in quotes".into()),
            };
            let Some(at) = given(fields, "at") else {
                return Err("a text needs \"at\", the place where it starts: \"at\": [20, 20]".into());
            };
            let at = numbers::<2>(at, "\"at\"", "[x, y]")?;
            let size = size("size")?.unwrap_or(12.0);
            if size <= 0.0 {
                return Err("\"size\" must be more than 0".into());
            }
            // Letters taller than the whole drawing show nothing that can be read, and they
            // would be the one thing on a drawing that grows without a limit. This holds for
            // the size a text has when it names none, too: a drawing may be 1 high.
            if size > tallest {
                return Err(format!("a text of size {size} is taller than the drawing, which is {tallest} high: give it a smaller \"size\""));
            }
            let align = match given(fields, "align") {
                None => Align::Left,
                Some(Value::String(align)) if align == "left" => Align::Left,
                Some(Value::String(align)) if align == "center" => Align::Center,
                Some(Value::String(align)) if align == "right" => Align::Right,
                Some(_) => return Err("\"align\" must be \"left\", \"center\" or \"right\"".into()),
            };
            Ok(Mark::Text { text, at, size, colour: colour("color")?.unwrap_or(ink), align })
        } else {
            // The word that was meant to say what the mark is: the first one that is not
            // something a mark can have.
            const HAVE: [&str; 10] = ["fill", "stroke", "width", "radius", "opacity", "closed", "at", "size", "color", "align"];
            match fields.keys().find(|key| !HAVE.contains(&key.as_str())) {
                Some(kind) => Err(format!("unknown mark {{ \"{}\": ... }}: use rect, line, path, circle or text", short(kind))),
                None => Err("a mark must say what it is: use rect, line, path, circle or text".into()),
            }
        }
    }
}

/// The field, when the mark has it. `null` counts as left out, as it does in every shape.
fn given<'a>(fields: &'a Map<String, Value>, field: &str) -> Option<&'a Value> {
    fields.get(field).filter(|value| !value.is_null())
}

/// Refuses a field this kind of mark does not have. Other shapes let unknown fields pass; a
/// mark does not, because a misspelled one ("colour", "strok") would silently give the wrong
/// picture, and the look of a drawing is all there is to it.
fn only(fields: &Map<String, Value>, kind: &str, takes: &[&str]) -> Result<(), String> {
    match fields.keys().find(|field| field.as_str() != kind && !takes.contains(&field.as_str())) {
        Some(unknown) => Err(format!("a {kind} has no \"{}\": it takes {}", short(unknown), one_of(takes, "and"))),
        None => Ok(()),
    }
}

/// One number of a drawing: a number at all, and no farther out than the farthest allowed.
/// `what` names it for the plugin's author.
fn number(value: &Value, what: &str) -> Result<f32, String> {
    let Some(number) = value.as_f64() else {
        return Err(format!("{what} must be a number, but is {}", shown(value)));
    };
    // JSON cannot hold a number that is not finite, but it can hold 1e300, which is one no
    // longer once it is made as small as the numbers the painter works with.
    if !number.is_finite() || number.abs() > FARTHEST {
        return Err(format!("{what} is {}, which is too far out: the numbers of a drawing lie between -{FARTHEST} and {FARTHEST}", shown(value)));
    }
    Ok(number as f32)
}

/// A list of exactly `N` numbers, such as the four of a rect. `order` says what each stands for.
fn numbers<const N: usize>(value: &Value, what: &str, order: &str) -> Result<[f32; N], String> {
    let Some(listed) = value.as_array() else {
        return Err(format!("{what} must be {N} numbers, {order}, but is {}", shown(value)));
    };
    if listed.len() != N {
        return Err(format!("{what} must be {N} numbers, {order}, but has {}", listed.len()));
    }
    let mut read = [0.0; N];
    for (index, value) in listed.iter().enumerate() {
        read[index] = number(value, &format!("number {} of {what}", index + 1))?;
    }
    Ok(read)
}

/// The colour a plugin wrote: a name of the look, or `#rrggbb`, or the short `#rgb`.
fn tone(text: &str) -> Option<Tone> {
    if let Some((_, tone)) = TONES.iter().find(|(name, _)| *name == text) {
        return Some(*tone);
    }
    let hex = text.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let part = |from: usize, len: usize| u8::from_str_radix(&hex[from..from + len], 16).ok();
    match hex.len() {
        6 => Some(Tone::Rgb(part(0, 2)?, part(2, 2)?, part(4, 2)?)),
        // Each digit stands for itself twice: #f60 is #ff6600.
        3 => Some(Tone::Rgb(part(0, 1)? * 17, part(1, 1)? * 17, part(2, 1)? * 17)),
        _ => None,
    }
}

/// Text for a single line: a line end or a tab becomes a space. A text on a drawing is one
/// line, and the painter cannot be handed anything else.
fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// A value as it is repeated to the plugin's author: as it was written, but never at length.
fn shown(value: &Value) -> String {
    short(&value.to_string())
}

/// Something the plugin wrote, cut to what a message about it needs. The message is shown in
/// the plugin's block, and a name of a million letters must not get there.
fn short(written: &str) -> String {
    match written.char_indices().nth(40) {
        Some((at, _)) => format!("{}…", &written[..at]),
        None => written.to_string(),
    }
}

fn quoted(field: &str) -> String {
    format!("\"{field}\"")
}

/// Words as a sentence lists them: "fill, stroke and width".
fn one_of(words: &[&str], last: &str) -> String {
    match words {
        [] => String::new(),
        [only] => only.to_string(),
        [first @ .., end] => format!("{} {last} {end}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A drawing of 400 by 200 with these marks, read with room for a thousand shapes.
    fn drawing(marks: Value) -> Result<Drawing, String> {
        let shape = json!({ "draw": marks, "width": 400, "height": 200 });
        Drawing::parse(shape.as_object().unwrap(), &mut 1000)
    }

    /// The one mark of a drawing.
    fn mark(mark: Value) -> Result<Mark, String> {
        drawing(json!([mark])).map(|mut drawing| drawing.marks.remove(0))
    }

    fn solid(tone: Tone) -> Colour {
        Colour { tone, opacity: 1.0 }
    }

    #[test]
    fn a_drawing_has_a_size_of_its_own_and_marks_in_the_order_they_are_painted() {
        let read = drawing(json!([{ "rect": [0, 0, 400, 200], "fill": "panel" }, { "circle": [200, 100, 6], "fill": "accent" }])).unwrap();
        assert_eq!((read.width, read.height), (400.0, 200.0));
        assert!(matches!(read.marks[..], [Mark::Rect { .. }, Mark::Circle { .. }]));
        assert!(drawing(json!([])).unwrap().marks.is_empty());
    }

    #[test]
    fn every_kind_of_mark_is_read() {
        assert_eq!(
            mark(json!({ "rect": [20, 40, 60, 120], "fill": "accent", "radius": 4 })).unwrap(),
            Mark::Rect { x: 20.0, y: 40.0, width: 60.0, height: 120.0, radius: 4.0, fill: Some(solid(Tone::Accent)), stroke: None }
        );
        assert_eq!(
            mark(json!({ "line": [0, 160, 400, 160], "stroke": "line" })).unwrap(),
            Mark::Line { from: [0.0, 160.0], to: [400.0, 160.0], stroke: Stroke { colour: solid(Tone::Line), width: 1.0 } }
        );
        assert_eq!(
            mark(json!({ "path": [[0, 100], [50, 60], [100, 80.5]], "stroke": "accent", "width": 2 })).unwrap(),
            Mark::Path { points: vec![[0.0, 100.0], [50.0, 60.0], [100.0, 80.5]], closed: false, fill: None, stroke: Some(Stroke { colour: solid(Tone::Accent), width: 2.0 }) }
        );
        assert_eq!(
            mark(json!({ "path": [[0, 0], [10, 0], [5, 8]], "closed": true, "fill": "good", "stroke": "ink" })).unwrap(),
            Mark::Path { points: vec![[0.0, 0.0], [10.0, 0.0], [5.0, 8.0]], closed: true, fill: Some(solid(Tone::Good)), stroke: Some(Stroke { colour: solid(Tone::Ink), width: 1.0 }) }
        );
        assert_eq!(
            mark(json!({ "circle": [200, 80, 6], "fill": "#ff6a00" })).unwrap(),
            Mark::Circle { centre: [200.0, 80.0], radius: 6.0, fill: Some(solid(Tone::Rgb(0xff, 0x6a, 0x00))), stroke: None }
        );
        assert_eq!(
            mark(json!({ "text": "Sales", "at": [20, 20], "size": 12, "color": "quiet", "align": "right" })).unwrap(),
            Mark::Text { text: "Sales".into(), at: [20.0, 20.0], size: 12.0, colour: solid(Tone::Quiet), align: Align::Right }
        );
        // What a text leaves out: size 12, in ink, starting at its place. A number is its text.
        assert_eq!(mark(json!({ "text": 42, "at": [0, 0] })).unwrap(), Mark::Text { text: "42".into(), at: [0.0, 0.0], size: 12.0, colour: solid(Tone::Ink), align: Align::Left });
        assert!(matches!(mark(json!({ "text": "x", "at": [0, 0], "align": "center" })).unwrap(), Mark::Text { align: Align::Center, .. }));
    }

    #[test]
    fn a_mark_that_names_no_colour_is_drawn_in_ink() {
        let ink = solid(Tone::Ink);
        let outline = Stroke { colour: ink, width: 1.0 };
        // A rect and a circle are filled; a line and a path, which have nothing to fill, are outlined.
        assert!(matches!(mark(json!({ "rect": [0, 0, 10, 10] })).unwrap(), Mark::Rect { fill: Some(fill), stroke: None, .. } if fill == ink));
        assert!(matches!(mark(json!({ "circle": [5, 5, 5] })).unwrap(), Mark::Circle { fill: Some(fill), stroke: None, .. } if fill == ink));
        assert!(matches!(mark(json!({ "line": [0, 0, 10, 10] })).unwrap(), Mark::Line { stroke, .. } if stroke == outline));
        assert!(matches!(mark(json!({ "path": [[0, 0], [10, 10]], "closed": true })).unwrap(), Mark::Path { fill: None, stroke: Some(stroke), .. } if stroke == outline));
    }

    #[test]
    fn an_outline_is_asked_for_by_its_colour_or_by_its_width() {
        // Only an outline: nothing is filled in behind it.
        assert!(matches!(mark(json!({ "rect": [0, 0, 10, 10], "stroke": "line" })).unwrap(), Mark::Rect { fill: None, stroke: Some(Stroke { width, .. }), .. } if width == 1.0));
        // A width alone means an outline in ink.
        let wide = Stroke { colour: solid(Tone::Ink), width: 3.0 };
        assert!(matches!(mark(json!({ "circle": [5, 5, 5], "width": 3 })).unwrap(), Mark::Circle { fill: None, stroke: Some(stroke), .. } if stroke == wide));
        assert!(matches!(mark(json!({ "line": [0, 0, 10, 10], "width": 3 })).unwrap(), Mark::Line { stroke, .. } if stroke == wide));
        // A filling keeps a path from getting the outline it would have by itself.
        assert!(matches!(mark(json!({ "path": [[0, 0], [10, 0], [5, 8]], "fill": "accent" })).unwrap(), Mark::Path { fill: Some(_), stroke: None, .. }));
        assert!(matches!(mark(json!({ "path": [[0, 0], [10, 0], [5, 8]], "fill": "accent", "width": 2 })).unwrap(), Mark::Path { fill: Some(_), stroke: Some(_), .. }));
    }

    #[test]
    fn a_colour_can_be_a_name_from_the_look_or_a_hex_value() {
        let named = TONES.map(|(name, _)| name);
        assert_eq!(named, ["ink", "quiet", "faint", "accent", "line", "error", "warn", "good", "background", "panel"]);
        for (name, tone) in TONES {
            assert!(matches!(mark(json!({ "rect": [0, 0, 1, 1], "fill": name })).unwrap(), Mark::Rect { fill: Some(fill), .. } if fill == solid(tone)));
        }
        assert_eq!(tone("#ff6a00"), Some(Tone::Rgb(255, 106, 0)));
        assert_eq!(tone("#FF6A00"), Some(Tone::Rgb(255, 106, 0)));
        assert_eq!(tone("#f60"), Some(Tone::Rgb(255, 102, 0)));
        for wrong in ["blue", "#ff6a0", "#ff6a00ff", "#gg0000", "ff6a00", "", "Accent", "#é00"] {
            assert_eq!(tone(wrong), None, "{wrong:?} was taken for a colour");
        }
    }

    #[test]
    fn opacity_makes_the_whole_mark_see_through() {
        let faded = |tone| Colour { tone, opacity: 0.25 };
        assert_eq!(
            mark(json!({ "rect": [0, 0, 10, 10], "fill": "accent", "stroke": "#000", "opacity": 0.25 })).unwrap(),
            Mark::Rect { x: 0.0, y: 0.0, width: 10.0, height: 10.0, radius: 0.0, fill: Some(faded(Tone::Accent)), stroke: Some(Stroke { colour: faded(Tone::Rgb(0, 0, 0)), width: 1.0 }) }
        );
        // The ink a mark gets without being asked is faded as well.
        assert!(matches!(mark(json!({ "line": [0, 0, 10, 10], "opacity": 0.25 })).unwrap(), Mark::Line { stroke, .. } if stroke.colour == faded(Tone::Ink)));
        assert!(matches!(mark(json!({ "text": "x", "at": [0, 0], "opacity": 0.25 })).unwrap(), Mark::Text { colour, .. } if colour == faded(Tone::Ink)));
        for wrong in [json!(40), json!(-0.1), json!("half")] {
            assert_eq!(mark(json!({ "rect": [0, 0, 1, 1], "opacity": wrong })).unwrap_err(), format!("mark 1 of the drawing: \"opacity\" must be a number from 0 to 1, but is {wrong}"));
        }
    }

    #[test]
    fn a_drawing_without_a_size_says_what_to_write() {
        let read = |shape: Value| Drawing::parse(shape.as_object().unwrap(), &mut 1000).unwrap_err();
        let needs = "a drawing needs a \"width\" and a \"height\", the size of its own coordinate space: { \"draw\": [...], \"width\": 400, \"height\": 200 }";
        assert_eq!(read(json!({ "draw": [] })), needs);
        assert_eq!(read(json!({ "draw": [], "width": 400 })), needs);
        assert_eq!(read(json!({ "draw": [], "width": 400, "height": null })), needs);
        assert_eq!(read(json!({ "draw": [], "width": "wide", "height": 200 })), "\"width\" must be a number, but is \"wide\"");
        assert_eq!(read(json!({ "draw": [], "width": 400, "height": 0 })), "the \"height\" of a drawing must be between 1 and 100000, but is 0");
        assert_eq!(read(json!({ "draw": [], "width": -400, "height": 200 })), "the \"width\" of a drawing must be between 1 and 100000, but is -400");
        assert_eq!(read(json!({ "draw": { "rect": [0, 0, 1, 1] }, "width": 400, "height": 200 })), "\"draw\" must be a list of marks: [ { \"rect\": [0, 0, 10, 10] } ]");
    }

    #[test]
    fn a_missing_number_says_which_one() {
        assert_eq!(mark(json!({ "text": "Sales" })).unwrap_err(), "mark 1 of the drawing: a text needs \"at\", the place where it starts: \"at\": [20, 20]");
        assert_eq!(mark(json!({ "rect": [20, 40, null, 120] })).unwrap_err(), "mark 1 of the drawing: number 3 of \"rect\" must be a number, but is null");
        assert_eq!(mark(json!({ "circle": [20, "40", 6] })).unwrap_err(), "mark 1 of the drawing: number 2 of \"circle\" must be a number, but is \"40\"");
        assert_eq!(mark(json!({ "path": [[0, 0], [10, true]] })).unwrap_err(), "mark 1 of the drawing: number 2 of point 2 of \"path\" must be a number, but is true");
        assert_eq!(mark(json!({ "line": [0, 0, 10, 10], "width": "thick" })).unwrap_err(), "mark 1 of the drawing: \"width\" must be a number, but is \"thick\"");
    }

    #[test]
    fn a_wrong_count_of_numbers_says_how_many_are_needed() {
        assert_eq!(mark(json!({ "rect": [20, 40, 60] })).unwrap_err(), "mark 1 of the drawing: \"rect\" must be 4 numbers, [x, y, width, height], but has 3");
        assert_eq!(mark(json!({ "line": [0, 160, 400, 160, 2] })).unwrap_err(), "mark 1 of the drawing: \"line\" must be 4 numbers, [x1, y1, x2, y2], but has 5");
        assert_eq!(mark(json!({ "circle": [200, 80] })).unwrap_err(), "mark 1 of the drawing: \"circle\" must be 3 numbers, [x, y, radius], but has 2");
        assert_eq!(mark(json!({ "circle": 6 })).unwrap_err(), "mark 1 of the drawing: \"circle\" must be 3 numbers, [x, y, radius], but is 6");
        assert_eq!(mark(json!({ "text": "Sales", "at": [20] })).unwrap_err(), "mark 1 of the drawing: \"at\" must be 2 numbers, [x, y], but has 1");
        assert_eq!(mark(json!({ "path": [[0, 0], [50, 60, 70]] })).unwrap_err(), "mark 1 of the drawing: point 2 of \"path\" must be 2 numbers, [x, y], but has 3");
        assert_eq!(mark(json!({ "path": [[0, 0], 50] })).unwrap_err(), "mark 1 of the drawing: point 2 of \"path\" must be 2 numbers, [x, y], but is 50");
        assert_eq!(mark(json!({ "path": [[0, 0]] })).unwrap_err(), "mark 1 of the drawing: a path needs at least 2 points, but has 1");
        assert_eq!(mark(json!({ "path": "0 0 10 10" })).unwrap_err(), "mark 1 of the drawing: \"path\" must be a list of points: [[0, 100], [50, 60]]");
    }

    #[test]
    fn an_unknown_colour_names_the_ones_there_are() {
        let colours = "use ink, quiet, faint, accent, line, error, warn, good, background or panel, or a hex value like \"#ff6a00\"";
        assert_eq!(mark(json!({ "rect": [0, 0, 1, 1], "fill": "blue" })).unwrap_err(), format!("mark 1 of the drawing: \"fill\" is \"blue\", which is no colour: {colours}"));
        assert_eq!(mark(json!({ "line": [0, 0, 1, 1], "stroke": "#12345" })).unwrap_err(), format!("mark 1 of the drawing: \"stroke\" is \"#12345\", which is no colour: {colours}"));
        assert_eq!(mark(json!({ "text": "x", "at": [0, 0], "color": [255, 0, 0] })).unwrap_err(), format!("mark 1 of the drawing: \"color\" is [255,0,0], which is no colour: {colours}"));
    }

    #[test]
    fn an_unknown_mark_names_the_ones_there_are() {
        assert_eq!(mark(json!({ "square": [0, 0, 10], "fill": "accent" })).unwrap_err(), "mark 1 of the drawing: unknown mark { \"square\": ... }: use rect, line, path, circle or text");
        assert_eq!(mark(json!({ "fill": "accent" })).unwrap_err(), "mark 1 of the drawing: a mark must say what it is: use rect, line, path, circle or text");
        assert_eq!(mark(json!([0, 0, 10, 10])).unwrap_err(), "mark 1 of the drawing: a mark must be a JSON object: { \"rect\": [0, 0, 10, 10] }");
        // The mistake is found in the mark it is in.
        assert_eq!(drawing(json!([{ "rect": [0, 0, 1, 1] }, { "line": [0, 0, 1, 1] }, { "blob": 1 }])).unwrap_err(), "mark 3 of the drawing: unknown mark { \"blob\": ... }: use rect, line, path, circle or text");
    }

    #[test]
    fn a_misspelled_field_is_named_and_not_silently_left_out() {
        assert_eq!(mark(json!({ "text": "x", "at": [0, 0], "colour": "quiet" })).unwrap_err(), "mark 1 of the drawing: a text has no \"colour\": it takes at, size, color, align and opacity");
        assert_eq!(mark(json!({ "line": [0, 0, 1, 1], "fill": "accent" })).unwrap_err(), "mark 1 of the drawing: a line has no \"fill\": it takes stroke, width and opacity");
        assert_eq!(mark(json!({ "rect": [0, 0, 1, 1], "circle": [0, 0, 1] })).unwrap_err(), "mark 1 of the drawing: a rect has no \"circle\": it takes fill, stroke, width, radius and opacity");
        assert_eq!(mark(json!({ "circle": [0, 0, 1], "radius": 2 })).unwrap_err(), "mark 1 of the drawing: a circle has no \"radius\": it takes fill, stroke, width and opacity");
        assert_eq!(mark(json!({ "path": [[0, 0], [1, 1]], "close": true })).unwrap_err(), "mark 1 of the drawing: a path has no \"close\": it takes closed, fill, stroke, width and opacity");
        // A field that is there but empty is as good as left out.
        assert!(mark(json!({ "rect": [0, 0, 1, 1], "fill": null, "stroke": null, "width": null, "radius": null, "opacity": null })).is_ok());
    }

    #[test]
    fn a_number_too_far_out_never_reaches_the_painter() {
        let far = "which is too far out: the numbers of a drawing lie between -100000 and 100000";
        assert_eq!(mark(json!({ "rect": [0, 0, 1e300, 10] })).unwrap_err(), format!("mark 1 of the drawing: number 3 of \"rect\" is 1e+300, {far}"));
        assert_eq!(mark(json!({ "line": [0, -100000.5, 1, 1] })).unwrap_err(), format!("mark 1 of the drawing: number 2 of \"line\" is -100000.5, {far}"));
        assert_eq!(mark(json!({ "path": [[0, 0], [1, 1e39]] })).unwrap_err(), format!("mark 1 of the drawing: number 2 of point 2 of \"path\" is 1e+39, {far}"));
        assert_eq!(mark(json!({ "circle": [0, 0, 1], "width": 1e12 })).unwrap_err(), format!("mark 1 of the drawing: \"width\" is 1000000000000.0, {far}"));
        assert_eq!(mark(json!({ "text": "x", "at": [u64::MAX, 0] })).unwrap_err(), format!("mark 1 of the drawing: number 1 of \"at\" is 18446744073709551615, {far}"));
        let read = |shape: Value| Drawing::parse(shape.as_object().unwrap(), &mut 1000).unwrap_err();
        assert_eq!(read(json!({ "draw": [], "width": 1e300, "height": 200 })), format!("\"width\" is 1e+300, {far}"));
        // The farthest allowed is still read, and every number that is read is finite.
        let Mark::Line { from, to, .. } = mark(json!({ "line": [-100000, 100000, 0.5, -0.5] })).unwrap() else { panic!() };
        assert_eq!((from, to), ([-100000.0, 100000.0], [0.5, -0.5]));
        assert!(from.iter().chain(&to).all(|number| number.is_finite()));
    }

    #[test]
    fn a_size_cannot_be_less_than_nothing() {
        assert_eq!(mark(json!({ "rect": [0, 0, -10, 10] })).unwrap_err(), "mark 1 of the drawing: the width and the height of a rect cannot be less than 0");
        assert_eq!(mark(json!({ "circle": [0, 0, -1] })).unwrap_err(), "mark 1 of the drawing: the radius of a circle cannot be less than 0");
        assert_eq!(mark(json!({ "rect": [0, 0, 10, 10], "radius": -2 })).unwrap_err(), "mark 1 of the drawing: \"radius\" cannot be less than 0, but is -2");
        assert_eq!(mark(json!({ "line": [0, 0, 10, 10], "width": -1 })).unwrap_err(), "mark 1 of the drawing: \"width\" cannot be less than 0, but is -1");
        assert_eq!(mark(json!({ "text": "x", "at": [0, 0], "size": 0 })).unwrap_err(), "mark 1 of the drawing: \"size\" must be more than 0");
        // Nothing at all is allowed: a bar for the value 0, an outline that is switched off.
        assert!(mark(json!({ "rect": [0, 0, 10, 0], "width": 0 })).is_ok());
    }

    #[test]
    fn a_text_is_one_line_no_taller_than_the_drawing_and_cut_like_other_text() {
        assert_eq!(mark(json!({ "text": "x", "at": [0, 0], "size": 200 })).map(|_| ()), Ok(()));
        assert_eq!(mark(json!({ "text": "x", "at": [0, 0], "size": 900 })).unwrap_err(), "mark 1 of the drawing: a text of size 900 is taller than the drawing, which is 200 high: give it a smaller \"size\"");
        // A drawing that counts from 0 to 1 cannot take the size a text has by itself.
        let unit = json!({ "draw": [{ "text": "x", "at": [0, 0] }], "width": 1, "height": 1 });
        assert_eq!(Drawing::parse(unit.as_object().unwrap(), &mut 1000).unwrap_err(), "mark 1 of the drawing: a text of size 12 is taller than the drawing, which is 1 high: give it a smaller \"size\"");
        // A line end would be more than the one line a text is.
        let Mark::Text { text, .. } = mark(json!({ "text": "Sales\nin\tMay\r\n", "at": [0, 0] })).unwrap() else { panic!() };
        assert_eq!(text, "Sales in May  ");
        let Mark::Text { text, .. } = mark(json!({ "text": "é".repeat(10_050), "at": [0, 0] })).unwrap() else { panic!() };
        assert_eq!(text.chars().count(), 10_001);
        assert!(text.ends_with('…'));
        assert_eq!(mark(json!({ "text": ["x"], "at": [0, 0] })).unwrap_err(), "mark 1 of the drawing: \"text\" must be text in quotes");
        assert_eq!(mark(json!({ "text": "x", "at": [0, 0], "align": "middle" })).unwrap_err(), "mark 1 of the drawing: \"align\" must be \"left\", \"center\" or \"right\"");
        assert_eq!(mark(json!({ "path": [[0, 0], [1, 1]], "closed": "yes" })).unwrap_err(), "mark 1 of the drawing: \"closed\" must be true or false");
    }

    #[test]
    fn every_mark_and_every_point_of_a_path_counts_as_a_shape() {
        let too_many = format!("too many shapes in one message (more than {})", crate::MOST_SHAPES);
        let read = |marks: Value, budget: usize| {
            let (shape, mut budget) = (json!({ "draw": marks, "width": 400, "height": 200 }), budget);
            Drawing::parse(shape.as_object().unwrap(), &mut budget).map(|_| budget)
        };
        // Three marks use three; a path uses one more for each of its points.
        assert_eq!(read(json!([{ "rect": [0, 0, 1, 1] }, { "circle": [0, 0, 1] }, { "line": [0, 0, 1, 1] }]), 10), Ok(7));
        assert_eq!(read(json!([{ "path": [[0, 0], [1, 1], [2, 0]] }]), 10), Ok(6));
        assert_eq!(read(json!([{ "path": [[0, 0], [1, 1], [2, 0]] }]), 4), Ok(0));
        assert_eq!(read(json!([{ "path": [[0, 0], [1, 1], [2, 0]] }]), 3).unwrap_err(), format!("mark 1 of the drawing: {too_many}"));
        assert_eq!(read(json!(vec![json!({ "rect": [0, 0, 1, 1] }); 11]), 10).unwrap_err(), too_many);
        // A path with a hundred thousand points is refused before a single one is read: the
        // last of them is no point at all, and nobody gets as far as saying so.
        let mut points = vec![json!([0, 0]); 100_000];
        points.push(json!("no point"));
        assert_eq!(read(json!([{ "path": points }]), crate::MOST_SHAPES).unwrap_err(), format!("mark 1 of the drawing: {too_many}"));
    }

    #[test]
    fn what_is_repeated_to_the_author_is_never_long() {
        let why = mark(json!({ "rect": [0, 0, 1, 1], "fill": "x".repeat(5000) })).unwrap_err();
        assert!(why.len() < 300, "the message is {} letters long", why.len());
        assert!(why.starts_with("mark 1 of the drawing: \"fill\" is \"xxxx"));
        // The name of a field is the plugin's own writing as well.
        let long = "x".repeat(5000);
        for unknown in [json!({ "rect": [0, 0, 1, 1], long.as_str(): 1 }), json!({ long.as_str(): 1 })] {
            let why = mark(unknown).unwrap_err();
            assert!(why.len() < 300 && why.contains("xxxx…"), "the message is {} letters long", why.len());
        }
        assert_eq!(one_of(&["a"], "or"), "a");
        assert_eq!(one_of(&["a", "b"], "or"), "a or b");
        assert_eq!(one_of(&["a", "b", "c"], "and"), "a, b and c");
    }
}
