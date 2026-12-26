//! Making up a whole look that fits together.
//!
//! One colour and a dark or a light ground are picked at random. Everything else follows from
//! them: the text, the accent and the colours of code are moved away from the ground until
//! they can be read on it. The rest (room between blocks, tabs, a pattern) is one of a few
//! sets that were put together by hand, because by chance alone they would rarely suit each
//! other.

use crate::colour::{Hsl, Rgb, made_readable};
use crate::template::Setting;

/// What a shuffle decides. Everything it does not name is taken out of the file, so that
/// nothing of the old look is left between the new. Not in here, and so left alone: fonts and
/// sizes, the room beside the code, which bars there are. Those are how someone reads and
/// works, not what the window looks like.
const DECIDED: &[&str] = &[
    "theme", "background", "accent", "image", "image_opacity", "gradient", "gradient_angle", "pattern", "gap", "radius", "border", "shadow", "block_opacity", "tabs", "cursor",
    "current_line", "bands", "colors.background", "colors.panel", "colors.text", "colors.keyword", "colors.string", "colors.comment", "colors.number", "colors.definition",
    "colors.call", "colors.builtin", "colors.window", "colors.line", "colors.selection", "colors.cursor", "colors.band", "colors.error", "colors.warning",
];

/// The contrast with everything behind it that the text, and the colours of code, have at
/// least. (Web pages are asked for 4.5. The text has far more, because it is also read on the
/// selection, which is a coat of the accent.)
const TEXT_CONTRAST: f32 = 12.0;
const CODE_CONTRAST: f32 = 5.0;
const QUIET_CONTRAST: f32 = 4.6;

/// Numbers that look random and are the same every time for the same seed, which is what lets
/// a test look at thousands of shuffles.
struct Dice(u64);

impl Dice {
    /// The next number, from 0 up to but not including 1.
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn between(&mut self, from: f32, to: f32) -> f32 {
        from + self.roll() * (to - from)
    }

    fn one_of<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[(self.roll() * choices.len() as f32) as usize]
    }
}

/// The settings of a new look, each with its value, or None for "take it out". The same seed
/// gives the same look.
pub fn shuffle(seed: u64) -> Vec<(&'static str, Option<Setting>)> {
    let mut dice = Dice(seed);
    let dark = dice.roll() < 0.5;
    let hue = dice.between(0.0, 360.0);
    let strength = if dark { dice.between(0.1, 0.4) } else { dice.between(0.2, 0.7) };
    let ground = |hue: f32, light: f32| Hsl { hue, strength, light }.rgb();
    let light = if dark { dice.between(0.07, 0.13) } else { dice.between(0.95, 0.985) };
    let background = ground(hue, light);
    let panel = ground(hue, if dark { light * 0.8 } else { light - 0.02 });
    // The second colour of a gradient, and what shows between blocks that lie apart.
    let deeper = ground(hue + 25.0, if dark { light * 0.6 } else { light - 0.05 });
    // All that text can come to stand on.
    let grounds = [background, panel, deeper];
    let ink = |hue: f32, strength: f32, contrast: f32| -> Rgb {
        let wish = Hsl { hue: hue.rem_euclid(360.0), strength, light: if dark { 0.6 } else { 0.45 } };
        made_readable(wish, &grounds, contrast, dark)
    };

    // The accent is the colour of the ground, one close to it, or one from across the circle.
    let accent_hue = hue + dice.one_of(&[0.0, 30.0, -30.0, 150.0, 180.0, 210.0]);
    let vivid = dice.between(0.6, 0.9);
    let mut look: Vec<(&'static str, Setting)> = vec![
        ("theme", Setting::Word(if dark { "dark" } else { "light" }.into())),
        ("accent", Setting::Colour(ink(accent_hue, vivid, CODE_CONTRAST))),
        ("colors.background", Setting::Colour(background)),
        ("colors.panel", Setting::Colour(panel)),
        ("colors.text", Setting::Colour(ink(hue, 0.2, TEXT_CONTRAST))),
        // Kinds of words that stand next to each other in code are far apart on the circle.
        ("colors.keyword", Setting::Colour(ink(accent_hue, vivid, CODE_CONTRAST))),
        ("colors.string", Setting::Colour(ink(accent_hue + 120.0, 0.55, CODE_CONTRAST))),
        ("colors.number", Setting::Colour(ink(accent_hue + 180.0, 0.7, CODE_CONTRAST))),
        ("colors.definition", Setting::Colour(ink(accent_hue + 60.0, 0.75, CODE_CONTRAST + 1.0))),
        ("colors.call", Setting::Colour(ink(accent_hue + 240.0, 0.55, CODE_CONTRAST))),
        ("colors.builtin", Setting::Colour(ink(accent_hue + 300.0, 0.55, CODE_CONTRAST))),
        ("colors.comment", Setting::Colour(ink(hue, 0.12, QUIET_CONTRAST))),
        // Red and amber mean the same in every look.
        ("colors.error", Setting::Colour(ink(3.0, 0.8, CODE_CONTRAST))),
        ("colors.warning", Setting::Colour(ink(38.0, 0.85, CODE_CONTRAST))),
    ];

    let (number, word) = (|number: f64| Setting::Number(number), |word: &str| Setting::Word(word.into()));
    look.extend(match dice.one_of(&[0, 1, 2, 3, 4]) {
        // Flat and plain, as built in.
        0 => vec![("tabs", word("underline"))],
        // Cards that lie on a desk.
        1 => vec![
            ("colors.window", Setting::Colour(deeper)),
            ("gap", number(10.0)),
            ("radius", number(10.0)),
            ("border", number(1.0)),
            ("shadow", Setting::Switch(true)),
            ("tabs", word("pill")),
        ],
        // A drawing sheet: clear blocks over squared paper.
        2 => vec![
            ("gradient", Setting::Colours(background, deeper)),
            ("pattern.kind", word("grid")),
            ("pattern.size", number(20.0)),
            ("pattern.major", number(5.0)),
            ("pattern.opacity", number(0.04)),
            ("gap", number(12.0)),
            ("radius", number(0.0)),
            ("border", number(1.0)),
            ("tabs", word("block")),
            ("cursor", word("underline")),
        ],
        // Soft shapes without lines.
        3 => vec![
            ("colors.window", Setting::Colour(deeper)),
            ("gap", number(8.0)),
            ("radius", number(16.0)),
            ("border", number(0.0)),
            ("tabs", word("plain")),
            ("current_line", Setting::Switch(false)),
        ],
        // An old screen: square, with a box for a cursor.
        _ => vec![
            ("gradient", Setting::Colours(deeper, background)),
            ("gradient_angle", number(135.0)),
            ("pattern.kind", word("dots")),
            ("pattern.size", number(16.0)),
            ("pattern.opacity", number(0.06)),
            ("tabs", word("block")),
            ("cursor", word("block")),
        ],
    });

    // First everything the old look said goes, then the new one is put in.
    DECIDED.iter().map(|path| (*path, None)).chain(look.into_iter().map(|(path, setting)| (path, Some(setting)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::{contrast, least_contrast};
    use crate::{COLOR_NAMES, Look, LookChange, Template};

    fn shuffled(seed: u64) -> Look {
        let mut template = Template::parse(r#"{ "name": "T" }"#).unwrap();
        template.change_look(&LookChange::Shuffle(shuffle(seed))).unwrap();
        assert!(template.notes.is_empty());
        template.look
    }

    /// The colour that `top` gives when it is laid over `under`, `solid` from 0 to 1.
    fn laid_over(top: Rgb, under: Rgb, solid: f32) -> Rgb {
        let part = |top: u8, under: u8| (top as f32 * solid + under as f32 * (1.0 - solid)).round() as u8;
        (part(top.0, under.0), part(top.1, under.1), part(top.2, under.2))
    }

    #[test]
    fn text_and_code_can_be_read_in_every_shuffled_look() {
        for seed in 0..3000 {
            let look = shuffled(seed);
            let colour = |name: &str| look.colors[name];
            let mut grounds = vec![colour("background"), colour("panel")];
            grounds.extend(look.gradient.into_iter().flat_map(|(from, to)| [from, to]));
            let accent = look.accent.unwrap();
            for ground in &grounds {
                let said = |what: &str| format!("seed {seed}: {what} on {ground:?}");
                assert!(contrast(colour("text"), *ground) >= 7.0, "{}", said("text"));
                // The quieter text of lists and bars is the text at 72 % (see `Theme`).
                assert!(contrast(laid_over(colour("text"), *ground, 0.72), *ground) >= 4.5, "{}", said("quieter text"));
                for name in ["keyword", "string", "comment", "number", "definition", "call", "builtin", "error", "warning"] {
                    assert!(contrast(colour(name), *ground) >= 4.5, "{}", said(name));
                }
                // A tab can be filled with the accent, its name in the ground's colour.
                assert!(contrast(accent, *ground) >= 4.5, "{}", said("accent"));
            }
            // Marked text: the accent, thinned out as the theme does it, lies behind it.
            let dark = contrast(colour("background"), (255, 255, 255)) > 4.5;
            let selection = laid_over(accent, colour("background"), if dark { 0.3 } else { 0.16 });
            assert!(contrast(colour("text"), selection) >= 4.5, "seed {seed}: text on the selection");
        }
    }

    #[test]
    fn shuffles_differ_and_the_same_seed_gives_the_same_look() {
        assert_eq!(shuffle(5), shuffle(5));
        let looks: Vec<Look> = (0..60).map(shuffled).collect();
        let dark = looks.iter().filter(|look| least_contrast((255, 255, 255), &[look.colors["background"]]) > 4.5).count();
        assert!((15..45).contains(&dark), "{dark} of 60 are dark");
        assert!(looks.iter().any(|look| look.gap.is_none()) && looks.iter().any(|look| look.gap.is_some()) && looks.iter().any(|look| look.pattern.is_some()));
        // Words that stand side by side in code are not one colour.
        for look in &looks {
            assert!(look.colors["keyword"] != look.colors["string"] && look.colors["string"] != look.colors["number"]);
        }
    }

    #[test]
    fn a_shuffle_decides_every_colour_and_takes_out_what_it_does_not_use() {
        for name in COLOR_NAMES {
            assert!(DECIDED.contains(&format!("colors.{name}").as_str()), "the old \"{name}\" would stay in the new look");
        }
        // Whatever a set brings must be something the next shuffle takes out again.
        for seed in 0..200 {
            for (path, setting) in shuffle(seed) {
                let whole = path.split_once('.').filter(|(part, _)| *part == "pattern").map_or(path, |(part, _)| part);
                assert!(setting.is_none() || DECIDED.contains(&whole), "{path}");
            }
        }
    }
}
