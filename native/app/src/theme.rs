//! Colours, type and spacing in one place. Every view reads these; none hard-codes its own.
//! Values are ported from the web app's tokens (src/styles/tokens.css); the comment names the token.

use config::{Appearance, Look};
use gpui::{Global, Hsla, SharedString, WindowAppearance, rgb, rgba};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub bg: Hsla,
    pub panel: Hsla,
    /// What the window itself is filled with, under every block and bar. The same as `bg`,
    /// except with a glass background.
    pub window: Hsla,
    pub ink: Hsla,
    pub ink_2: Hsla,
    pub ink_3: Hsla,
    pub line: Hsla,
    pub accent: Hsla,
    pub caret: Hsla,
    pub selection: Hsla,
    pub current_line: Hsla,
    pub err: Hsla,
    pub syn_keyword: Hsla,
    pub syn_string: Hsla,
    pub syn_comment: Hsla,
    pub syn_number: Hsla,
    pub syn_definition: Hsla,
    pub syn_call: Hsla,
    pub syn_builtin: Hsla,
    pub mono_font: SharedString,
    pub ui_font: SharedString,
    /// Editor text size and line height, in pixels.
    pub font_size: f32,
    pub line_height: f32,

    // ---- shell ----
    /// Window chrome behind the bars (--canvas).
    pub canvas: Hsla,
    /// UI text size for bar labels, in pixels (--fs-sm).
    pub ui_size: f32,
    /// Title bar and status bar heights, in pixels.
    pub bar_height: f32,
    pub status_height: f32,
    /// Room kept free on the left of the title bar for the macOS traffic lights.
    pub traffic_width: f32,
    /// The 4px spacing grid: space(n) = 4n px.
    pub grid: f32,
    pub is_dark: bool,
    /// The window is frosted glass: surfaces are see-through and what is behind is blurred.
    pub glass: bool,
    /// A picture drawn behind every block and bar, and how strongly it shows (0 to 1).
    pub image: Option<PathBuf>,
    pub image_opacity: f32,

    // ---- workspace: file tree and tabs ----
    /// Row under the pointer (--hover) and the chosen row or tab (--active).
    pub hover: Hsla,
    pub active: Hsla,
    /// Surface one step above the panel (--raised).
    pub raised: Hsla,
    /// Warnings from the language server (--warn).
    pub warn: Hsla,
    /// File tree width, tab bar height and tree row height, in pixels.
    pub sidebar_width: f32,
    pub tab_height: f32,
    pub row_height: f32,
}

impl Global for Theme {}

impl Theme {
    /// Dark or light to match the system appearance.
    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
        }
    }

    /// The built-in look for the system's appearance, changed by what the template's `look`
    /// asks for. Anything the template leaves out stays as built in. `image` is the template's
    /// picture as a file that exists; None when it names none.
    pub fn from_look(look: &Look, system: WindowAppearance, image: Option<PathBuf>) -> Self {
        // A background colour named by the template decides between the dark and the light
        // starting point, whatever `theme` says: everything that is not named (the tints for
        // hover and the current line, the colours of code, raised surfaces) has to suit it.
        let named_background = look.colors.get("background").map(|&(r, g, b)| colour_of(r, g, b));
        let mut theme = match (named_background, look.theme) {
            (Some(background), _) if background.l < 0.5 => Self::dark(),
            (Some(_), _) => Self::light(),
            (None, Appearance::System) => Self::for_appearance(system),
            (None, Appearance::Dark) => Self::dark(),
            (None, Appearance::Light) => Self::light(),
        };
        if let Some((r, g, b)) = look.accent {
            let accent = colour_of(r, g, b);
            theme.accent = accent;
            theme.caret = accent;
            // The selection is the accent, thinned out so text stays readable on it.
            theme.selection = accent.opacity(if theme.is_dark { 0.3 } else { 0.16 });
        }
        if let Some(font) = &look.font {
            theme.mono_font = font.clone().into();
        }
        if let Some(font) = &look.ui_font {
            theme.ui_font = font.clone().into();
        }
        if let Some(size) = look.size {
            // Lines keep the built-in ratio of height to text size.
            theme.line_height = (size * theme.line_height / theme.font_size).round();
            theme.font_size = size;
        }
        if let Some(ratio) = look.line_height {
            theme.line_height = (theme.font_size * ratio).round();
        }
        // Single colours from the template replace the theme's.
        for (name, (r, g, b)) in &look.colors {
            let colour = colour_of(*r, *g, *b);
            match name.as_str() {
                "background" => {
                    theme.bg = colour;
                    theme.window = colour;
                    // Bars and panels are a shade of the background, unless the template names
                    // their colour too: a little darker on a dark window, a touch on a light one.
                    if !look.colors.contains_key("panel") {
                        theme.panel = Hsla { l: colour.l * if colour.l < 0.5 { 0.8 } else { 0.975 }, ..colour };
                    }
                }
                "panel" => theme.panel = colour,
                "text" => {
                    // The two quieter kinds of text and the hairlines follow the main colour.
                    theme.ink = colour;
                    theme.ink_2 = colour.opacity(0.72);
                    theme.ink_3 = colour.opacity(0.46);
                    theme.line = colour.opacity(0.08);
                }
                "keyword" => theme.syn_keyword = colour,
                "string" => theme.syn_string = colour,
                "comment" => theme.syn_comment = colour,
                "number" => theme.syn_number = colour,
                "definition" => theme.syn_definition = colour,
                "call" => theme.syn_call = colour,
                "builtin" => theme.syn_builtin = colour,
                _ => {}
            }
        }
        theme.image = image;
        if let Some(strength) = look.image_opacity {
            theme.image_opacity = strength;
        }
        if look.glass {
            // Glass: the window gets one see-through coat of the background colour, and the
            // blurred desktop shows through it.
            theme.glass = true;
            theme.window = theme.bg.opacity(0.72);
        }
        if theme.see_through() {
            // Something shows through the window: the desktop (glass) or a picture. Everything
            // else is drawn on top of the window's own coat, so it must not add a second full
            // one (two near-solid coats would hide what is behind, and unevenly). The editor
            // adds nothing; bars and panels add a thin coat. Text stays solid.
            theme.bg = theme.bg.opacity(0.0);
            theme.panel = theme.panel.opacity(0.35);
        }
        theme
    }

    /// Whether something shows through the window: the desktop (glass) or a picture.
    pub fn see_through(&self) -> bool {
        self.glass || self.image.is_some()
    }

    /// n steps on the 4px grid, in pixels.
    pub fn space(&self, n: f32) -> f32 {
        self.grid * n
    }

    pub fn dark() -> Self {
        Self {
            bg: rgb(0x151a22).into(),             // --sheet
            window: rgb(0x151a22).into(),
            panel: rgb(0x10151c).into(),          // --panel
            ink: rgb(0xedf1f7).into(),            // --ink
            ink_2: rgb(0xaab3c2).into(),          // --ink-2
            ink_3: rgb(0x6f7a8c).into(),          // --ink-3
            line: rgba(0xcedcff12).into(),        // --line rgba(206,220,255,0.07)
            accent: rgb(0x3b6bff).into(),         // --accent
            caret: rgb(0x8fadff).into(),          // --caret
            selection: rgba(0x537aff4d).into(),   // --sel rgba(83,122,255,0.3)
            current_line: rgba(0xcedcff08).into(), // --line-hl rgba(206,220,255,0.03)
            err: rgb(0xff6b6b).into(),            // --err
            syn_keyword: rgb(0xc4a3ff).into(),    // --syn-keyword
            syn_string: rgb(0x8fdca9).into(),     // --syn-string
            syn_comment: rgb(0x5f6b80).into(),    // --syn-comment
            syn_number: rgb(0xffb27a).into(),     // --syn-number
            syn_definition: rgb(0x86b4ff).into(), // --syn-function
            syn_call: rgb(0x7fd0e4).into(),       // --syn-property
            syn_builtin: rgb(0x6fd3de).into(),    // --syn-escape
            mono_font: "Menlo".into(),
            ui_font: ".SystemUIFont".into(),
            font_size: 13.0, // --fs-md
            line_height: 21.0,
            canvas: rgb(0x0d1118).into(), // --canvas
            ui_size: 12.0,
            bar_height: 36.0,
            status_height: 24.0,
            traffic_width: 78.0,
            grid: 4.0,
            is_dark: true,
            glass: false,
            image: None,
            image_opacity: 0.25,
            hover: rgba(0xcedcff0d).into(), // --hover
            active: rgba(0xcedcff17).into(), // --active
            raised: rgb(0x1b212b).into(), // --raised
            warn: rgb(0xf5a524).into(), // --warn
            sidebar_width: 240.0,
            tab_height: 34.0,
            row_height: 26.0,
        }
    }

    pub fn light() -> Self {
        Self {
            bg: rgb(0xffffff).into(),             // --sheet
            window: rgb(0xffffff).into(),
            panel: rgb(0xf7f9fc).into(),          // --panel
            ink: rgb(0x121826).into(),            // --ink
            ink_2: rgb(0x48526a).into(),          // --ink-2
            ink_3: rgb(0x7b8498).into(),          // --ink-3
            line: rgba(0x16203a17).into(),        // --line rgba(22,32,58,0.09)
            accent: rgb(0x2f5bff).into(),         // --accent
            caret: rgb(0x2f5bff).into(),          // --caret
            selection: rgba(0x2f5bff29).into(),   // --sel rgba(47,91,255,0.16)
            current_line: rgba(0x16203a08).into(), // --line-hl rgba(22,32,58,0.03)
            err: rgb(0xe0433d).into(),            // --err
            syn_keyword: rgb(0x6a3ee0).into(),    // --syn-keyword
            syn_string: rgb(0x0f7f4a).into(),     // --syn-string
            syn_comment: rgb(0x8791a3).into(),    // --syn-comment
            syn_number: rgb(0xc2410c).into(),     // --syn-number
            syn_definition: rgb(0x1f5fd6).into(), // --syn-function
            syn_call: rgb(0x0d6f8a).into(),       // --syn-property
            syn_builtin: rgb(0x0b7e93).into(),    // --syn-escape
            mono_font: "Menlo".into(),
            ui_font: ".SystemUIFont".into(),
            font_size: 13.0,
            line_height: 21.0,
            canvas: rgb(0xeff2f7).into(), // --canvas
            ui_size: 12.0,
            bar_height: 36.0,
            status_height: 24.0,
            traffic_width: 78.0,
            grid: 4.0,
            is_dark: false,
            glass: false,
            image: None,
            image_opacity: 0.25,
            hover: rgba(0x16203a0d).into(), // --hover
            active: rgba(0x16203a16).into(), // --active
            raised: rgb(0xffffff).into(), // --raised
            warn: rgb(0xc07a00).into(), // --warn
            sidebar_width: 240.0,
            tab_height: 34.0,
            row_height: 26.0,
        }
    }
}

/// A colour from its red, green and blue parts.
fn colour_of(r: u8, g: u8, b: u8) -> Hsla {
    rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The theme a `look` gives on a dark system, without a picture.
    fn themed(look: &Look) -> Theme {
        Theme::from_look(look, WindowAppearance::Dark, None)
    }

    fn colours(pairs: &[(&str, (u8, u8, u8))]) -> Look {
        Look { colors: pairs.iter().map(|(name, rgb)| (name.to_string(), *rgb)).collect(), ..Look::default() }
    }

    #[test]
    fn every_colour_a_template_may_name_changes_the_theme() {
        let built_in = themed(&Look::default());
        for name in config::COLOR_NAMES {
            let theme = themed(&colours(&[(name, (1, 2, 3))]));
            assert!(theme != built_in, "naming the colour \"{name}\" changed nothing");
        }
    }

    #[test]
    fn single_colours_replace_the_themes() {
        let theme = themed(&colours(&[("background", (0x1e, 0x1e, 0x2e)), ("text", (0xcd, 0xd6, 0xf4)), ("keyword", (0xcb, 0xa6, 0xf7))]));
        assert_eq!(theme.bg, colour_of(0x1e, 0x1e, 0x2e));
        assert_eq!(theme.window, theme.bg);
        assert_eq!(theme.ink, colour_of(0xcd, 0xd6, 0xf4));
        assert_eq!(theme.syn_keyword, colour_of(0xcb, 0xa6, 0xf7));
        // Not named, so the quieter text follows the main text and bars follow the background.
        assert!(theme.ink_3.a < theme.ink_2.a && theme.ink_2.a < 1.0);
        assert!(theme.panel.l < theme.bg.l && theme.panel.h == theme.bg.h);
        // Named, so it is taken as given.
        let theme = themed(&colours(&[("background", (0x1e, 0x1e, 0x2e)), ("panel", (9, 9, 9))]));
        assert_eq!(theme.panel, colour_of(9, 9, 9));
    }

    #[test]
    fn a_named_background_picks_the_dark_or_the_light_starting_point() {
        // A dark background on a system (or a template) that says light: without this, pale
        // text would sit on white raised surfaces and the tints would be invisible.
        let dark = colours(&[("background", (0x1e, 0x1e, 0x2e)), ("text", (0xcd, 0xd6, 0xf4))]);
        for system in [WindowAppearance::Light, WindowAppearance::Dark] {
            let theme = Theme::from_look(&Look { theme: Appearance::Light, ..dark.clone() }, system, None);
            assert!(theme.is_dark);
            assert_eq!((theme.hover, theme.active, theme.raised, theme.syn_comment), (Theme::dark().hover, Theme::dark().active, Theme::dark().raised, Theme::dark().syn_comment));
        }
        let light = colours(&[("background", (0xfa, 0xf4, 0xed))]);
        let theme = Theme::from_look(&Look { theme: Appearance::Dark, ..light }, WindowAppearance::Dark, None);
        assert!(!theme.is_dark);
        assert_eq!(theme.raised, Theme::light().raised);
    }

    #[test]
    fn line_spacing_is_a_multiple_of_the_text_size() {
        let theme = themed(&Look { size: Some(20.0), line_height: Some(2.0), ..Look::default() });
        assert_eq!(theme.line_height, 40.0);
        let theme = themed(&Look { line_height: Some(1.2), ..Look::default() });
        assert_eq!(theme.line_height, (theme.font_size * 1.2).round());
    }

    #[test]
    fn a_picture_shows_through_every_surface_of_a_solid_window() {
        let look = Look { image_opacity: Some(0.4), ..Look::default() };
        let theme = Theme::from_look(&look, WindowAppearance::Dark, Some("/pictures/forest.jpg".into()));
        assert!(theme.see_through() && !theme.glass);
        assert_eq!(theme.image_opacity, 0.4);
        // The window itself stays solid (nothing of the desktop comes through), the editor adds
        // no coat over the picture, and bars add a thin one.
        assert_eq!(theme.window.a, 1.0);
        assert_eq!(theme.bg.a, 0.0);
        assert!(theme.panel.a > 0.0 && theme.panel.a < 0.5);
        // Without a picture and without glass nothing is see-through.
        assert!(!themed(&Look::default()).see_through());
    }

    #[test]
    fn a_solid_window_is_filled_with_the_background_colour() {
        let theme = Theme::from_look(&Look::default(), WindowAppearance::Dark, None);
        assert_eq!(theme.window, theme.bg);
        assert_eq!(theme.bg.a, 1.0);
        assert!(!theme.glass);
    }

    #[test]
    fn glass_coats_the_window_once() {
        let theme = Theme::from_look(&Look { glass: true, ..Look::default() }, WindowAppearance::Dark, None);
        assert!(theme.glass);
        // The window's own coat is see-through, and the editor adds nothing on top of it.
        assert!(theme.window.a > 0.5 && theme.window.a < 0.8);
        assert_eq!(theme.bg.a, 0.0);
        // A bar is the window's coat plus the panel's thin one: a little more solid than the
        // editor, and still see-through.
        let bar = 1.0 - (1.0 - theme.window.a) * (1.0 - theme.panel.a);
        assert!(bar > theme.window.a && bar < 0.9, "a bar covers {bar}");
    }

    #[test]
    fn a_larger_text_size_keeps_the_ratio_of_line_height_to_text() {
        let built_in = Theme::dark();
        let theme = Theme::from_look(&Look { size: Some(26.0), ..Look::default() }, WindowAppearance::Dark, None);
        assert_eq!(theme.font_size, 26.0);
        assert_eq!(theme.line_height, (26.0 * built_in.line_height / built_in.font_size).round());
    }

    #[test]
    fn the_accent_colours_the_cursor_and_the_selection() {
        let theme = Theme::from_look(&Look { accent: Some((255, 136, 0)), ..Look::default() }, WindowAppearance::Light, None);
        assert_eq!(theme.caret, theme.accent);
        assert!(theme.selection.a < 0.5, "text must stay readable on the selection");
    }
}
