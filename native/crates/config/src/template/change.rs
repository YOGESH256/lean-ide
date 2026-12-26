//! Changing the look of a template from inside the window, one setting at a time.
//!
//! The file's own JSON is what is changed, and the look is then read from it again, the same
//! way as when the file is opened. So there is one truth, and whatever else the file holds
//! (settings of a later version, mistakes someone has yet to fix) stays as it was written.

use super::{Look, Template, look_from};
use crate::colour::{Rgb, colour_code};
use serde_json::{Map, Value, json};

/// The value of one setting, before it is written into the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Number(f64),
    Switch(bool),
    /// One of a few words ("pill"), or a name (of a font).
    Word(String),
    Colour(Rgb),
    /// The two colours of a gradient.
    Colours(Rgb, Rgb),
}

impl Setting {
    fn to_json(&self) -> Option<Value> {
        Some(match self {
            Setting::Number(number) if !number.is_finite() => return None,
            Setting::Number(number) => {
                // Three places after the point are finer than anything here can be seen, and
                // keep 0.30000000000000004 out of the file. A whole number is written as one:
                // 13, not 13.0 (and some settings take nothing else).
                let number = (number * 1000.0).round() / 1000.0;
                if number.fract() == 0.0 { json!(number as i64) } else { json!(number) }
            }
            Setting::Switch(on) => json!(on),
            Setting::Word(word) => json!(word),
            Setting::Colour(colour) => json!(colour_code(*colour)),
            Setting::Colours(from, to) => json!([colour_code(*from), colour_code(*to)]),
        })
    }
}

/// One change to the look. A setting is named by its path in `look`: "size", or
/// "colors.text" and "pattern.kind" for one that sits a step deeper.
#[derive(Clone, Debug, PartialEq)]
pub enum LookChange {
    Set(&'static str, Setting),
    /// Takes the setting out of the file: the theme decides again.
    TakeOut(&'static str),
    /// Many settings at once, set or taken out. The look before it is remembered.
    Shuffle(Vec<(&'static str, Option<Setting>)>),
    /// Brings back the look from before the last shuffle.
    UndoShuffle,
    /// Takes the whole look out of the file.
    TakeOutAll,
}

/// How many shuffles can be taken back.
const SHUFFLES_KEPT: usize = 50;

impl Template {
    /// Whether the file itself has this setting of the look (even with a mistake in it), and
    /// it is not just what the theme does by itself.
    pub fn says(&self, path: &str) -> bool {
        let look = self.rest.get("look");
        let value = match path.split_once('.') {
            Some((part, name)) => look.and_then(|look| look.get(part)).and_then(|part| part.get(name)),
            None => look.and_then(|look| look.get(path)),
        };
        value.is_some_and(|value| !value.is_null())
    }

    /// Whether the file has a look at all.
    pub fn has_look(&self) -> bool {
        self.rest.get("look").is_some_and(|look| !look.is_null())
    }

    /// Whether there is a shuffle to take back. It is forgotten when the template is read from
    /// its file again: the look from before may then be older than what someone wrote there.
    pub fn can_undo_shuffle(&self) -> bool {
        !self.before_shuffles.is_empty()
    }

    /// Changes the look. Returns whether that made a difference. A change that is not allowed
    /// (a number past its limits, an unknown name) changes nothing; the error says why.
    pub fn change_look(&mut self, change: &LookChange) -> Result<bool, String> {
        let before = self.rest.get("look").filter(|look| !look.is_null()).cloned();
        let after = match change {
            LookChange::Set(path, setting) => with(before.clone(), path, Some(allowed(path, setting)?))?,
            LookChange::TakeOut(path) => with(before.clone(), path, None)?,
            LookChange::Shuffle(settings) => {
                let mut look = before.clone();
                for (path, setting) in settings {
                    let value = setting.as_ref().map(|setting| allowed(path, setting)).transpose()?;
                    look = with(look, path, value)?;
                }
                look
            }
            LookChange::UndoShuffle => match self.before_shuffles.last() {
                Some(look) => look.clone(),
                None => return Ok(false),
            },
            LookChange::TakeOutAll => None,
        };
        let read = |look: &Option<Value>| look.as_ref().map_or_else(|| (Look::default(), Vec::new()), look_from);
        let ((_, old_notes), (look, notes)) = (read(&before), read(&after));
        // Each value was allowed by itself; together with the rest of the file it must not
        // make a new mistake either (a pattern without its kind). Mistakes that were there
        // already are not this change's fault. Bringing an old look back is always right.
        let brings_back = matches!(change, LookChange::UndoShuffle);
        if let Some(new) = notes.iter().find(|note| !brings_back && !old_notes.contains(note)) {
            return Err(plain(new));
        }
        match change {
            LookChange::UndoShuffle => {
                self.before_shuffles.pop();
            }
            LookChange::Shuffle(_) => {
                if self.before_shuffles.len() == SHUFFLES_KEPT {
                    self.before_shuffles.remove(0);
                }
                self.before_shuffles.push(before.clone());
            }
            _ => {}
        }
        if after == before {
            return Ok(false);
        }
        self.look = look;
        // What was said about the old look makes way for what there is to say about the new
        // one. The notes about the look come first (see `parse`).
        self.notes.splice(..old_notes.len().min(self.notes.len()), notes);
        match after {
            Some(look) => {
                self.rest.insert("look".into(), look);
            }
            None => self.rest = without(std::mem::take(&mut self.rest), "look"),
        }
        Ok(true)
    }
}

/// The value as it goes into the file, when a template may have it: it is read by itself, the
/// way it would be read from a file, and nothing may be wrong with it.
fn allowed(path: &str, setting: &Setting) -> Result<Value, String> {
    let value = setting.to_json().ok_or_else(|| format!("\"{path}\" must be a number"))?;
    // A pattern is only read when it has its kind.
    let start = path.starts_with("pattern.").then(|| json!({ "pattern": { "kind": "grid" } }));
    let alone = with(start, path, Some(value.clone()))?.unwrap_or_default();
    match look_from(&alone).1.first() {
        Some(problem) => Err(plain(problem)),
        None => Ok(value),
    }
}

/// A note about a mistake in a file, without the word that says the setting was skipped.
fn plain(note: &str) -> String {
    note.trim_end_matches(" (ignored)").to_string()
}

/// The look with one setting put in (`Some`) or taken out (`None`). A part that is left empty
/// by that goes as well: `"colors": {}` says nothing.
fn with(look: Option<Value>, path: &str, value: Option<Value>) -> Result<Option<Value>, String> {
    let mut fields = fields_of(look, "look")?;
    let (name, value) = match path.split_once('.') {
        Some((part, name)) => {
            let inner = put(fields_of(fields.get(part).cloned(), part)?, name, value);
            (part, (!inner.is_empty()).then_some(Value::Object(inner)))
        }
        None => (path, value),
    };
    fields = put(fields, name, value);
    Ok((!fields.is_empty()).then_some(Value::Object(fields)))
}

/// What a part of the file holds. One that is there and is no object is a mistake its author
/// has to fix: it is not written over.
fn fields_of(part: Option<Value>, name: &str) -> Result<Map<String, Value>, String> {
    match part {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(fields)) => Ok(fields),
        Some(_) => Err(format!("\"{name}\" in the template's file is not an object {{ ... }}; fix that first")),
    }
}

fn put(mut fields: Map<String, Value>, name: &str, value: Option<Value>) -> Map<String, Value> {
    match value {
        Some(value) => {
            fields.insert(name.to_string(), value);
            fields
        }
        None => without(fields, name),
    }
}

/// The fields without one of them, the others in the order they had: the file is read by
/// people too. (The map's own `remove` puts the last field into the gap.)
fn without(fields: Map<String, Value>, name: &str) -> Map<String, Value> {
    fields.into_iter().filter(|(field, _)| field != name).collect()
}

/// The smallest and the largest value a number in the look may have, and the steps a slider
/// takes between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub least: f64,
    pub most: f64,
    pub step: f64,
    /// The slider gives the small values more room: between 2 and 400 pixels, it is the first
    /// forty that people choose among.
    small_first: bool,
}

const fn limits_of(least: f64, most: f64, step: f64) -> Limits {
    Limits { least, most, step, small_first: false }
}

/// The limits of every number in the look. They are the ones `look_from` and `pattern_from`
/// read by; a test tries both ends of each, so that the two cannot drift apart.
const LIMITS: &[(&str, Limits)] = &[
    ("size", limits_of(8.0, 40.0, 0.5)),
    ("line_height", limits_of(1.0, 3.0, 0.05)),
    ("ui_size", limits_of(9.0, 20.0, 0.5)),
    ("image_opacity", limits_of(0.0, 1.0, 0.01)),
    ("gradient_angle", limits_of(0.0, 360.0, 5.0)),
    ("gap", limits_of(0.0, 40.0, 1.0)),
    ("radius", limits_of(0.0, 30.0, 1.0)),
    ("border", limits_of(0.0, 4.0, 0.5)),
    ("block_opacity", limits_of(0.0, 1.0, 0.01)),
    ("max_width", limits_of(320.0, 4000.0, 20.0)),
    ("margin", limits_of(0.0, 200.0, 2.0)),
    ("bands", limits_of(1.0, 20.0, 1.0)),
    ("pattern.size", Limits { small_first: true, ..limits_of(2.0, 400.0, 1.0) }),
    ("pattern.major", limits_of(0.0, 50.0, 1.0)),
    ("pattern.opacity", limits_of(0.0, 1.0, 0.01)),
];

/// The limits of a number in the look, by its path. None for what is no number.
pub fn limits(path: &str) -> Option<Limits> {
    LIMITS.iter().find(|(known, _)| *known == path).map(|(_, limits)| *limits)
}

impl Limits {
    /// The value a slider stands for when it is `part` of the way along, from 0 to 1.
    pub fn value_at(&self, part: f32) -> f64 {
        let part = part.clamp(0.0, 1.0) as f64;
        let part = if self.small_first { part * part } else { part };
        let steps = (part * (self.most - self.least) / self.step).round();
        // The last step may be a short one: it must not lead past the end.
        (self.least + steps * self.step).clamp(self.least, self.most)
    }

    /// How far along its way a slider is that stands for `value`.
    pub fn part_of(&self, value: f64) -> f32 {
        let part = ((value - self.least) / (self.most - self.least)).clamp(0.0, 1.0);
        (if self.small_first { part.sqrt() } else { part }) as f32
    }
}

/// How far along a slider the pointer is, from 0 to 1. The slider starts at `left` and is
/// `width` long; a pointer beside it counts as at that end.
pub fn part_at(pointer: f32, left: f32, width: f32) -> f32 {
    if width <= 0.0 { 0.0 } else { ((pointer - left) / width).clamp(0.0, 1.0) }
}

#[cfg(test)]
mod tests {
    use super::super::BUILT_IN_TEMPLATES;
    use super::*;

    fn template(look: &str) -> Template {
        Template::parse(&format!(r#"{{ "name": "T", "look": {look}, "later": [1, 2] }}"#)).unwrap()
    }

    fn look_in(template: &Template) -> Value {
        serde_json::from_str::<Value>(&template.to_json()).unwrap()["look"].clone()
    }

    /// The template as it would be after closing the window and opening it again.
    fn reopened(template: &Template) -> Template {
        Template::parse(&template.to_json()).unwrap()
    }

    #[test]
    fn one_setting_is_changed_and_everything_else_in_the_file_stays() {
        let mut template = template(r##"{ "size": 13, "sparkle": { "speed": 2 }, "colors": { "text": "#ffffff", "aura": "#123456" } }"##);
        assert_eq!(template.change_look(&LookChange::Set("size", Setting::Number(15.5))), Ok(true));
        assert_eq!(template.change_look(&LookChange::Set("colors.keyword", Setting::Colour((1, 2, 3)))), Ok(true));
        assert_eq!(look_in(&template), json!({ "size": 15.5, "sparkle": { "speed": 2 }, "colors": { "text": "#ffffff", "aura": "#123456", "keyword": "#010203" } }));
        assert_eq!((template.look.size, template.look.colors["keyword"]), (Some(15.5), (1, 2, 3)));
        assert!(template.to_json().contains("later"));
        assert_eq!(reopened(&template).look, template.look);
        assert_eq!(reopened(&template).notes, template.notes);
        // The same again is no change: nothing has to be saved for it.
        assert_eq!(template.change_look(&LookChange::Set("size", Setting::Number(15.5))), Ok(false));
    }

    #[test]
    fn a_value_that_is_not_allowed_changes_nothing_and_says_why() {
        let mut template = template(r##"{ "size": 13, "pattern": { "kind": "dots", "sparkle": 1 } }"##);
        let before = template.clone();
        for (path, setting) in [
            ("size", Setting::Number(400.0)),
            ("size", Setting::Number(f64::NAN)),
            ("size", Setting::Word("large".into())),
            ("tabs", Setting::Word("round".into())),
            ("bands", Setting::Number(2.5)),
            ("colors.nonsense", Setting::Colour((1, 2, 3))),
            ("nonsense", Setting::Switch(true)),
            // Also inside a part that has a mistake already.
            ("pattern.size", Setting::Number(1000.0)),
        ] {
            let refused = template.change_look(&LookChange::Set(path, setting)).unwrap_err();
            assert!(!refused.is_empty() && !refused.contains("ignored"), "{refused}");
            assert_eq!(template, before, "{path}");
        }
    }

    #[test]
    fn a_setting_taken_out_is_the_themes_again() {
        let mut template = template(r##"{ "gap": 10, "accent": "#ff0000", "colors": { "text": "#ffffff" }, "radius": 4 }"##);
        assert!(template.says("accent") && template.says("colors.text"));
        template.change_look(&LookChange::TakeOut("accent")).unwrap();
        template.change_look(&LookChange::TakeOut("colors.text")).unwrap();
        assert!(!template.says("accent") && !template.says("colors.text"));
        assert_eq!(template.look.accent, None);
        // The last colour takes the empty list of colours along.
        assert_eq!(look_in(&template), json!({ "gap": 10, "radius": 4 }));
        // What is not there cannot be taken out, and the last setting takes the look along.
        assert_eq!(template.change_look(&LookChange::TakeOut("size")), Ok(false));
        template.change_look(&LookChange::TakeOut("gap")).unwrap();
        template.change_look(&LookChange::TakeOut("radius")).unwrap();
        assert!(!template.has_look() && !template.to_json().contains("look"));
    }

    #[test]
    fn a_pattern_begins_with_its_kind_and_cannot_lose_it() {
        let mut template = template("{}");
        // Without a kind there is no pattern whose lines could be further apart.
        assert!(template.change_look(&LookChange::Set("pattern.size", Setting::Number(30.0))).is_err());
        assert!(!template.says("pattern"));
        template.change_look(&LookChange::Set("pattern.kind", Setting::Word("grid".into()))).unwrap();
        template.change_look(&LookChange::Set("pattern.size", Setting::Number(30.0))).unwrap();
        assert_eq!(template.look.pattern.as_ref().map(|pattern| pattern.size), Some(30.0));
        assert!(template.change_look(&LookChange::TakeOut("pattern.kind")).is_err());
        template.change_look(&LookChange::TakeOut("pattern")).unwrap();
        assert_eq!(template.look.pattern, None);
    }

    #[test]
    fn a_change_that_puts_a_mistake_right_takes_its_note_away() {
        let mut template = Template::parse(r#"{ "name": "T", "look": { "size": "big", "gap": -1 }, "keys": { "nonsense key": "run" } }"#).unwrap();
        let notes = template.notes.len();
        // The setting is in the file, though it cannot be used.
        assert!(template.says("size") && template.look.size.is_none());
        template.change_look(&LookChange::Set("size", Setting::Number(14.0))).unwrap();
        assert_eq!(template.notes.len(), notes - 1);
        assert_eq!(template.notes, reopened(&template).notes);
    }

    #[test]
    fn a_part_of_the_file_that_is_no_object_is_not_written_over() {
        for look in [r#""dark""#, r#"{ "colors": "red" }"#] {
            let mut template = template(look);
            let before = template.clone();
            assert!(template.change_look(&LookChange::Set("colors.text", Setting::Colour((1, 2, 3)))).is_err());
            assert_eq!(template, before);
            // Asked for in so many words, the whole look goes, mistakes and all.
            assert_eq!(template.change_look(&LookChange::TakeOutAll), Ok(true));
            assert!(!template.has_look() && template.notes.is_empty());
        }
    }

    #[test]
    fn numbers_are_written_the_way_a_person_would_write_them() {
        let mut template = template("{}");
        template.change_look(&LookChange::Set("line_height", Setting::Number(0.1 + 0.2 + 1.0))).unwrap();
        template.change_look(&LookChange::Set("bands", Setting::Number(3.0))).unwrap();
        assert_eq!(look_in(&template).to_string().replace(' ', ""), look_in(&reopened(&template)).to_string());
        assert_eq!((look_in(&template)["line_height"].to_string(), look_in(&template)["bands"].to_string()), ("1.3".to_string(), "3".to_string()));
    }

    #[test]
    fn the_limits_of_the_sliders_are_the_limits_the_file_is_read_with() {
        for (path, limits) in LIMITS {
            let mut template = template(r#"{ "pattern": { "kind": "grid" } }"#);
            let mut allows = |number: f64| template.change_look(&LookChange::Set(path, Setting::Number(number))).is_ok();
            assert!(allows(limits.least) && allows(limits.most), "{path}: both ends are allowed");
            assert!(!allows(limits.least - limits.step) && !allows(limits.most + limits.step), "{path}: nothing beyond them is");
        }
    }

    #[test]
    fn a_slider_finds_its_value_from_the_pointer_and_back() {
        assert_eq!([90.0, 100.0, 150.0, 300.0, 999.0].map(|x| part_at(x, 100.0, 200.0)), [0.0, 0.0, 0.25, 1.0, 1.0]);
        assert_eq!(part_at(50.0, 0.0, 0.0), 0.0);
        for (path, limits) in LIMITS {
            assert_eq!((limits.value_at(0.0), limits.value_at(1.0)), (limits.least, limits.most), "{path}");
            // Every value a slider can give is one a file may hold, and the slider stands at
            // the same value when it is drawn from the file again.
            for step in 0..=200 {
                let value = limits.value_at(step as f32 / 200.0);
                assert!((limits.least..=limits.most).contains(&value), "{path} {value}");
                assert!((limits.value_at(limits.part_of(value)) - value).abs() < 1e-9, "{path} {value}");
            }
        }
        // Where small values matter most, half the way is far less than half the value.
        assert!(super::limits("pattern.size").unwrap().value_at(0.5) < 110.0);
    }

    #[test]
    fn a_shuffle_fits_every_template_and_can_be_taken_back_step_by_step() {
        for built_in in BUILT_IN_TEMPLATES {
            let mut template = Template::parse(built_in.json).unwrap();
            let original = template.to_json();
            assert!(!template.can_undo_shuffle());
            template.change_look(&LookChange::Shuffle(crate::shuffle(1))).unwrap();
            let first = template.to_json();
            template.change_look(&LookChange::Shuffle(crate::shuffle(2))).unwrap();
            assert!(template.notes.is_empty(), "{}: {:?}", built_in.file, template.notes);
            // A setting changed in between goes with the shuffle it was made on.
            template.change_look(&LookChange::Set("gap", Setting::Number(33.0))).unwrap();
            template.change_look(&LookChange::UndoShuffle).unwrap();
            assert_eq!(template.to_json(), first);
            template.change_look(&LookChange::UndoShuffle).unwrap();
            assert_eq!(template.to_json(), original);
            assert_eq!(template.change_look(&LookChange::UndoShuffle), Ok(false));
        }
    }

    #[test]
    fn a_shuffle_keeps_the_fonts_and_what_this_version_does_not_know() {
        let mut template = template(r##"{ "font": "Monaco", "size": 15, "margin": 20, "image": "x.png", "sparkle": 1, "colors": { "aura": "#123456", "text": "#000000" } }"##);
        template.change_look(&LookChange::Shuffle(crate::shuffle(7))).unwrap();
        assert_eq!((template.look.font.as_deref(), template.look.size, template.look.margin), (Some("Monaco"), Some(15.0), Some(20.0)));
        assert_eq!((&look_in(&template)["sparkle"], &look_in(&template)["colors"]["aura"]), (&json!(1), &json!("#123456")));
        // Nobody can say whether text could be read over a picture.
        assert_eq!(template.look.image, None);
    }
}
