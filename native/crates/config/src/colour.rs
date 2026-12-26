//! Working with colours: `#rrggbb` as a template writes it, the three numbers a person can
//! think in (which colour, how strong, how light), and whether text can be read on a colour.
//! No screen code here.

/// A colour as red, green and blue, each from 0 to 255: how a template's colours are kept.
pub type Rgb = (u8, u8, u8);

/// The same colour as three numbers that can each be changed by hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsl {
    /// Where on the circle of colours, in degrees: 0 red, 120 green, 240 blue.
    pub hue: f32,
    /// How strong the colour is, from 0 (grey) to 1.
    pub strength: f32,
    /// How light it is, from 0 (black) to 1 (white).
    pub light: f32,
}

impl Hsl {
    pub fn of((r, g, b): Rgb) -> Hsl {
        let [r, g, b] = [r, g, b].map(|part| part as f32 / 255.0);
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let (light, spread) = ((most + least) / 2.0, most - least);
        // Grey has no place on the circle and no strength.
        if spread == 0.0 {
            return Hsl { hue: 0.0, strength: 0.0, light };
        }
        let strength = spread / (1.0 - (2.0 * light - 1.0).abs());
        let sixth = if most == r {
            ((g - b) / spread).rem_euclid(6.0)
        } else if most == g {
            (b - r) / spread + 2.0
        } else {
            (r - g) / spread + 4.0
        };
        Hsl { hue: sixth * 60.0, strength: strength.min(1.0), light }
    }

    pub fn rgb(self) -> Rgb {
        let spread = (1.0 - (2.0 * self.light - 1.0).abs()) * self.strength;
        let sixth = self.hue.rem_euclid(360.0) / 60.0;
        let middle = spread * (1.0 - (sixth % 2.0 - 1.0).abs());
        let (r, g, b) = match sixth as u32 {
            0 => (spread, middle, 0.0),
            1 => (middle, spread, 0.0),
            2 => (0.0, spread, middle),
            3 => (0.0, middle, spread),
            4 => (middle, 0.0, spread),
            _ => (spread, 0.0, middle),
        };
        let least = self.light - spread / 2.0;
        let part = |part: f32| ((part + least) * 255.0).round().clamp(0.0, 255.0) as u8;
        (part(r), part(g), part(b))
    }

    /// Where the three sliders stand for a colour. Black, white and grey have lost their hue
    /// (and black and white their strength): going by the colour alone, a slider dragged to
    /// the end would make the others jump to 0, and the way back would lead to grey. So the
    /// place the sliders were left in counts for as long as it still means this very colour.
    pub fn shown(colour: Rgb, left_at: Option<Hsl>) -> Hsl {
        left_at.filter(|left| left.rgb() == colour).unwrap_or_else(|| Hsl::of(colour))
    }
}

/// A colour as a template writes it: `#3b6bff`.
pub fn colour_code((r, g, b): Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// A colour as a person types it: like in a template, but the `#` may be missing.
pub fn typed_colour(text: &str) -> Option<Rgb> {
    let text = text.trim();
    crate::template::colour(&format!("#{}", text.strip_prefix('#').unwrap_or(text)))
}

/// How well two colours can be told apart, from 1 (not at all) to 21 (black on white). This is
/// the measure used for web pages; there, 4.5 is asked for between text and what is behind it.
pub fn contrast(one: Rgb, other: Rgb) -> f32 {
    let (one, other) = (brightness(one), brightness(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// How bright a colour is to the eye, from 0 to 1: green counts most, blue least.
fn brightness((r, g, b): Rgb) -> f32 {
    let part = |part: u8| {
        let part = part as f32 / 255.0;
        if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)
}

/// The worst contrast of a colour with any of several grounds it may stand on.
pub fn least_contrast(colour: Rgb, grounds: &[Rgb]) -> f32 {
    grounds.iter().map(|ground| contrast(colour, *ground)).fold(21.0, f32::min)
}

/// `wish`, made lighter (`lighter`) or darker until it can be read on every one of the
/// grounds, and no further than needed: the hue and the strength stay.
pub fn made_readable(wish: Hsl, grounds: &[Rgb], at_least: f32, lighter: bool) -> Rgb {
    let mut tried = wish;
    while least_contrast(tried.rgb(), grounds) < at_least && (0.0..=1.0).contains(&tried.light) {
        tried.light += if lighter { 0.01 } else { -0.01 };
    }
    Hsl { light: tried.light.clamp(0.0, 1.0), ..tried }.rgb()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_survives_the_way_to_hue_strength_and_light_and_back() {
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    let colour = (r as u8, g as u8, b as u8);
                    assert_eq!(Hsl::of(colour).rgb(), colour);
                }
            }
        }
        let blue = Hsl::of((0, 0, 255));
        assert_eq!((blue.hue, blue.strength, blue.light), (240.0, 1.0, 0.5));
    }

    #[test]
    fn the_sliders_stay_where_they_were_left_while_the_colour_is_still_theirs() {
        // Dragged down to black: the colour alone knows nothing of blue any more.
        let left = Hsl { hue: 220.0, strength: 0.8, light: 0.0 };
        assert_eq!(Hsl::shown((0, 0, 0), Some(left)), left);
        // Another colour came from the file: the sliders follow it.
        assert_eq!(Hsl::shown((255, 0, 0), Some(left)), Hsl { hue: 0.0, strength: 1.0, light: 0.5 });
        assert_eq!(Hsl::shown((0, 0, 0), None).hue, 0.0);
    }

    #[test]
    fn a_colour_is_written_and_read_as_a_code() {
        assert_eq!(colour_code((0x3b, 0x6b, 0xff)), "#3b6bff");
        assert_eq!(colour_code((0, 1, 2)), "#000102");
        for typed in ["#3b6bff", "3b6bff", " #3B6BFF "] {
            assert_eq!(typed_colour(typed), Some((0x3b, 0x6b, 0xff)), "{typed}");
        }
        assert_eq!(typed_colour("abc"), Some((0xaa, 0xbb, 0xcc)));
        for wrong in ["", "#", "#12", "#12345", "blue", "##3b6bff", "é12345"] {
            assert_eq!(typed_colour(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn contrast_runs_from_one_to_twenty_one() {
        assert!((contrast((0, 0, 0), (255, 255, 255)) - 21.0).abs() < 0.01);
        assert_eq!(contrast((9, 99, 199), (9, 99, 199)), 1.0);
        // The same both ways round.
        assert_eq!(contrast((1, 2, 3), (200, 100, 0)), contrast((200, 100, 0), (1, 2, 3)));
    }

    #[test]
    fn a_colour_is_moved_until_it_can_be_read_and_no_further() {
        let dark = [(0x15, 0x1a, 0x22), (0x10, 0x15, 0x1c)];
        let blue = Hsl { hue: 230.0, strength: 0.7, light: 0.3 };
        let readable = made_readable(blue, &dark, 4.5, true);
        assert!(least_contrast(readable, &dark) >= 4.5 && least_contrast(readable, &dark) < 5.0);
        // One that can be read already stays as it was wished for.
        let pale = Hsl { light: 0.9, ..blue };
        assert_eq!(made_readable(pale, &dark, 4.5, true), pale.rgb());
        // What cannot be reached ends at white, not in an endless search.
        assert_eq!(made_readable(blue, &[(128, 128, 128)], 21.0, true), (255, 255, 255));
    }
}
