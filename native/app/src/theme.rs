//! Colours, type and spacing in one place. Every view reads these; none hard-codes its own.
//! Values are ported from the web app's tokens (src/styles/tokens.css); the comment names the token.

use config::{Appearance, CursorShape, Headers, Look, Motion, Pattern, Pet, TabStyle};
use gpui::{Global, Hsla, Rgba, SharedString, WindowAppearance, rgb, rgba};
use std::collections::BTreeMap;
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

    // ---- what is behind the blocks, and how the blocks lie on it ----
    /// The background colour of the blocks as a solid colour, whatever shows through them:
    /// for a letter that stands on the accent colour, and for working out what can be read.
    pub sheet: Hsla,
    /// The coat a group of blocks paints under what it shows. Clear when the blocks paint
    /// their own background, which is the built-in way.
    pub surface: Hsla,
    /// What the bars at the top and the bottom are filled with: the coat of a piece with a
    /// panel's coat on it.
    pub bar: Hsla,
    /// The colour of panels as a solid colour, whatever shows through them: for a drawing
    /// that fills something with it.
    pub panel_sheet: Hsla,
    /// Two colours the window's background runs between, and the direction in degrees.
    pub gradient: Option<(Hsla, Hsla, f32)>,
    /// Lines or dots over the whole window, and their colour (how strongly they show is in
    /// the colour).
    pub pattern: Option<(Pattern, Hsla)>,
    /// Room between the groups of blocks and around them, in pixels.
    pub gap: f32,
    /// How round the corners of a group of blocks are, and those of buttons and inputs.
    pub radius: f32,
    pub control_radius: f32,
    /// The width of the line around a group of blocks; 0 for none.
    pub border: f32,
    /// A shadow under every group of blocks.
    pub shadow: bool,
    /// The blocks together are at most this wide and sit in the middle of the window.
    pub max_width: Option<f32>,
    pub tabs: TabStyle,
    pub headers: Headers,
    pub title_bar: bool,
    pub status_bar: bool,

    // ---- the editor ----
    pub cursor: CursorShape,
    pub line_numbers: bool,
    /// Bands across the code, each this many lines high, every other one in `band`.
    pub bands: Option<u32>,
    pub band: Hsla,
    /// Room to the left and right of the code, in pixels.
    pub margin: f32,

    // ---- what moves ----
    /// Something that moves over the whole window, and its colour (how strongly it shows is
    /// in the colour).
    pub motion: Option<(Motion, Hsla)>,
    /// The cursor leaves a short fading trail, and typing throws sparks.
    pub cursor_trail: bool,
    pub typing_sparks: bool,
    /// A small creature at the bottom of the window, and its colour.
    pub pet: Option<(Pet, Hsla)>,
    /// Pictures that single blocks have behind them, by the block's name: the file, and how
    /// strongly it shows. (The shell fills this in, once it knows which files are there.)
    pub block_pictures: BTreeMap<String, (PathBuf, f32)>,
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
                    // Unless the template names the colour of the lines itself.
                    if !look.colors.contains_key("line") {
                        theme.line = colour.opacity(0.08);
                    }
                }
                "keyword" => theme.syn_keyword = colour,
                "string" => theme.syn_string = colour,
                "comment" => theme.syn_comment = colour,
                "number" => theme.syn_number = colour,
                "definition" => theme.syn_definition = colour,
                "call" => theme.syn_call = colour,
                "builtin" => theme.syn_builtin = colour,
                // The single things. They are taken as they are written: a line that should
                // be faint is given a faint colour.
                "line" => theme.line = colour,
                "selection" => theme.selection = colour,
                "cursor" => theme.caret = colour,
                "band" => theme.band = colour,
                "error" => theme.err = colour,
                "warning" => theme.warn = colour,
                // "window" is taken further down, once the background is known.
                _ => {}
            }
        }
        theme.image = image;
        if let Some(strength) = look.image_opacity {
            theme.image_opacity = strength;
        }
        theme.sheet = theme.bg;
        // What is behind the blocks: its own colour when the template names one (a desk under
        // a sheet of paper), else the colour of the blocks themselves.
        let named_window = look.colors.get("window").map(|&(r, g, b)| colour_of(r, g, b));
        if let Some(window) = named_window {
            theme.window = window;
        }
        if let Some((from, to)) = look.gradient {
            theme.gradient = Some((colour_of(from.0, from.1, from.2), colour_of(to.0, to.1, to.2), look.gradient_angle.unwrap_or(180.0)));
        }
        if let Some(pattern) = &look.pattern {
            let colour = pattern.color.map(|(r, g, b)| colour_of(r, g, b)).unwrap_or(Hsla { a: 1.0, ..theme.ink });
            theme.pattern = Some((pattern.clone(), colour.opacity(pattern.opacity)));
        }
        if look.glass {
            // Glass: the window gets one see-through coat of its colour, and the blurred
            // desktop shows through it.
            theme.glass = true;
            theme.window = theme.window.opacity(0.72);
        }
        // Blocks as pieces of their own, with room between them.
        theme.gap = look.gap.unwrap_or(0.0);
        theme.radius = look.radius.unwrap_or(if theme.gap > 0.0 { 8.0 } else { 0.0 });
        // Buttons and inputs follow the corners of the blocks, but stay small things: a
        // button as round as a block would be a blob.
        theme.control_radius = look.radius.map_or(4.0, |radius| radius.min(6.0));
        theme.border = look.border.unwrap_or(if theme.gap > 0.0 { 1.0 } else { 0.0 });
        let pieces = theme.gap > 0.0 || theme.radius > 0.0;
        // Something may show through the blocks, or between them: the desktop (glass), a
        // picture, a gradient, a pattern, or a window of another colour than the blocks.
        // Then the blocks must not each lay a full coat of the background over it (two
        // near-solid coats would hide what is behind, and unevenly). Instead every group of
        // blocks lays ONE coat, the `surface`, as solid as the template says, and the blocks
        // on it add nothing. Text stays solid.
        let pattern_behind = look.pattern.as_ref().is_some_and(|pattern| !pattern.front);
        let motion_behind = look.motion.as_ref().is_some_and(|motion| !motion.front);
        // Whether the template draws something behind the blocks.
        let drawn_behind = theme.see_through() || look.gradient.is_some() || pattern_behind || motion_behind;
        // A block with a picture of its own: the picture is painted on the group's coat, so the
        // blocks themselves must not paint over it.
        let block_pictures = look.blocks.values().any(|block| block.image.is_some());
        let layered = drawn_behind || look.block_opacity.is_some() || named_window.is_some() || pieces || block_pictures;
        theme.panel_sheet = theme.panel;
        if layered {
            // What a template draws behind the blocks was put there to be seen: the blocks
            // are clear unless it says otherwise. With only a window of another colour, or
            // pieces, they are solid unless it says otherwise: that colour shows between and
            // around them.
            let solid = look.block_opacity.unwrap_or(if drawn_behind { 0.0 } else { 1.0 });
            theme.surface = theme.sheet.opacity(solid);
            theme.bg = theme.bg.opacity(0.0);
            // Panels (the file tree, the rows of tabs) are a shade of their own on that coat.
            // On a solid coat they keep their colour. Where something shows through, a solid
            // panel would hide it, so it thins to a light coat. And inside a see-through
            // piece with round corners it is left out, because it would be a square patch
            // inside the curve; unless the template names the colour, which is a wish for it.
            // A block's own picture lies on the coat too, so it counts as something that
            // shows through, however solid the coat is: a solid panel (the file tree, a row
            // of names) would cover the picture whole.
            let strength = if solid >= 1.0 && !block_pictures {
                1.0
            } else if theme.radius > 0.0 && !look.colors.contains_key("panel") {
                0.0
            } else {
                0.35
            };
            theme.panel = theme.panel.opacity(strength);
        }
        // A bar lies on the window itself, not on a piece: it lays the piece's coat and its
        // own in one.
        theme.bar = over(theme.panel, theme.surface);
        theme.shadow = look.shadow.unwrap_or(false);
        theme.max_width = look.max_width;
        theme.tabs = look.tabs.unwrap_or_default();
        theme.headers = look.headers.unwrap_or_default();
        theme.title_bar = look.title_bar.unwrap_or(true);
        theme.status_bar = look.status_bar.unwrap_or(true);
        if let Some(size) = look.ui_size {
            // Rows and tabs keep the built-in ratio of height to text size.
            let ratio = size / theme.ui_size;
            theme.row_height = (theme.row_height * ratio).round();
            theme.tab_height = (theme.tab_height * ratio).round();
            theme.status_height = (theme.status_height * ratio).round();
            theme.ui_size = size;
        }
        // The editor.
        theme.cursor = look.cursor.unwrap_or_default();
        theme.line_numbers = look.line_numbers.unwrap_or(true);
        if look.current_line == Some(false) {
            theme.current_line = gpui::transparent_black();
        }
        theme.bands = look.bands;
        theme.margin = look.margin.unwrap_or(0.0);
        // What moves. Its colour is the text colour unless it names one.
        if let Some(motion) = &look.motion {
            let colour = motion.color.map(|(r, g, b)| colour_of(r, g, b)).unwrap_or(Hsla { a: 1.0, ..theme.ink });
            theme.motion = Some((motion.clone(), colour.opacity(motion.opacity)));
        }
        // The pet takes the accent colour unless it names its own.
        theme.pet = look.pet.clone().map(|pet| {
            let colour = pet.color.map(|(r, g, b)| colour_of(r, g, b)).unwrap_or(theme.accent);
            (pet, colour)
        });
        theme.cursor_trail = look.cursor_trail.unwrap_or(false);
        theme.typing_sparks = look.typing_sparks.unwrap_or(false);
        theme
    }

    /// Whether something shows through the window: the desktop (glass) or a picture.
    pub fn see_through(&self) -> bool {
        self.glass || self.image.is_some()
    }

    /// What is behind the piece of a block, as one solid colour: the piece's coat with the
    /// window's colour under it. (Nothing a template draws over the window counts here.)
    pub fn under_block(&self) -> Hsla {
        over(self.surface, self.under_window_picture())
    }

    /// The window's own colour, solid also when the window is glass.
    pub fn under_window_picture(&self) -> Hsla {
        Hsla { a: 1.0, ..self.window }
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
            sheet: rgb(0x151a22).into(),
            surface: gpui::transparent_black(),
            bar: rgb(0x10151c).into(),
            panel_sheet: rgb(0x10151c).into(),
            gradient: None,
            pattern: None,
            gap: 0.0,
            radius: 0.0,
            control_radius: 4.0,
            border: 0.0,
            shadow: false,
            max_width: None,
            tabs: TabStyle::Underline,
            headers: Headers::Always,
            title_bar: true,
            status_bar: true,
            cursor: CursorShape::Bar,
            line_numbers: true,
            bands: None,
            band: rgba(0xcedcff0a).into(),
            margin: 0.0,
            motion: None,
            cursor_trail: false,
            typing_sparks: false,
            pet: None,
            block_pictures: BTreeMap::new(),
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
            sheet: rgb(0xffffff).into(),
            surface: gpui::transparent_black(),
            bar: rgb(0xf7f9fc).into(),
            panel_sheet: rgb(0xf7f9fc).into(),
            gradient: None,
            pattern: None,
            gap: 0.0,
            radius: 0.0,
            control_radius: 4.0,
            border: 0.0,
            shadow: false,
            max_width: None,
            tabs: TabStyle::Underline,
            headers: Headers::Always,
            title_bar: true,
            status_bar: true,
            cursor: CursorShape::Bar,
            line_numbers: true,
            bands: None,
            band: rgba(0x16203a0a).into(),
            margin: 0.0,
            motion: None,
            cursor_trail: false,
            typing_sparks: false,
            pet: None,
            block_pictures: BTreeMap::new(),
        }
    }
}

/// The one colour that two coats give together: `top` laid over `under`, each as see-through
/// as it is.
fn over(top: Hsla, under: Hsla) -> Hsla {
    let (top, under) = (Rgba::from(top), Rgba::from(under));
    let alpha = top.a + under.a * (1.0 - top.a);
    if alpha <= 0.0 {
        return gpui::transparent_black();
    }
    let part = |top_part: f32, under_part: f32| (top_part * top.a + under_part * under.a * (1.0 - top.a)) / alpha;
    Rgba { r: part(top.r, under.r), g: part(top.g, under.g), b: part(top.b, under.b), a: alpha }.into()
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

    #[test]
    fn blocks_paint_their_own_background_unless_something_is_behind_them() {
        // The built-in way: no coat under the blocks, each block paints a solid background.
        let plain = themed(&Look::default());
        assert_eq!((plain.surface.a, plain.bg.a, plain.panel.a), (0.0, 1.0, 1.0));
        assert_eq!(plain.sheet, plain.bg);
        // A window of another colour than the blocks (a desk under paper): the group lays one
        // solid coat, and the blocks on it add nothing.
        let desk = themed(&colours(&[("window", (0x23, 0x42, 0x3a)), ("background", (0xfb, 0xfa, 0xf6))]));
        assert_eq!(desk.window, colour_of(0x23, 0x42, 0x3a));
        assert_eq!(desk.sheet, colour_of(0xfb, 0xfa, 0xf6));
        assert_eq!(desk.surface, desk.sheet);
        assert_eq!(desk.bg.a, 0.0);
        // A gradient with clear blocks: nothing is laid over it but a thin coat for bars.
        let clear = themed(&Look { gradient: Some(((0x17, 0x45, 0x8f), (0x0e, 0x2f, 0x6e))), block_opacity: Some(0.0), ..Look::default() });
        assert_eq!((clear.surface.a, clear.bg.a), (0.0, 0.0));
        assert!(clear.panel.a < 0.5);
        assert_eq!(clear.gradient.map(|(_, _, angle)| angle), Some(180.0));
        // A picture, as before there was a setting: clear blocks. With the setting: as told.
        let picture = |look: &Look| Theme::from_look(look, WindowAppearance::Dark, Some(PathBuf::from("/x.png")));
        assert_eq!(picture(&Look::default()).surface.a, 0.0);
        assert_eq!(picture(&Look { block_opacity: Some(0.6), ..Look::default() }).surface.a, 0.6);
    }

    #[test]
    fn a_gap_makes_pieces_of_the_blocks_with_round_corners_and_a_line() {
        let plain = themed(&Look::default());
        assert_eq!((plain.gap, plain.radius, plain.border, plain.control_radius), (0.0, 0.0, 0.0, 4.0));
        let pieces = themed(&Look { gap: Some(10.0), ..Look::default() });
        assert_eq!((pieces.gap, pieces.radius, pieces.border), (10.0, 8.0, 1.0));
        // What the template says wins; buttons follow the corners but stay small.
        let square = themed(&Look { gap: Some(10.0), radius: Some(0.0), border: Some(0.0), ..Look::default() });
        assert_eq!((square.radius, square.border, square.control_radius), (0.0, 0.0, 0.0));
        assert_eq!(themed(&Look { radius: Some(16.0), ..Look::default() }).control_radius, 6.0);
    }

    #[test]
    fn a_named_colour_for_lines_is_kept_when_the_text_colour_is_named_too() {
        let theme = themed(&colours(&[("text", (0xea, 0xf2, 0xff)), ("line", (0x70, 0x88, 0xbb))]));
        assert_eq!(theme.line, colour_of(0x70, 0x88, 0xbb));
        // Without it the lines follow the text, faintly.
        assert!(themed(&colours(&[("text", (0xea, 0xf2, 0xff))])).line.a < 0.2);
    }

    #[test]
    fn the_text_of_bars_and_rows_grows_together_with_their_height() {
        let plain = themed(&Look::default());
        let large = themed(&Look { ui_size: Some(18.0), ..Look::default() });
        assert_eq!(large.ui_size, 18.0);
        assert_eq!(large.row_height, (plain.row_height * 1.5).round());
        assert_eq!(large.tab_height, (plain.tab_height * 1.5).round());
    }

    #[test]
    fn the_settings_of_the_editor_reach_the_theme() {
        let plain = themed(&Look::default());
        assert!(plain.line_numbers && plain.current_line.a > 0.0 && plain.bands.is_none());
        let look = Look { cursor: Some(CursorShape::Block), line_numbers: Some(false), current_line: Some(false), bands: Some(3), margin: Some(48.0), ..Look::default() };
        let theme = themed(&look);
        assert_eq!((theme.cursor, theme.line_numbers, theme.current_line.a, theme.bands, theme.margin), (CursorShape::Block, false, 0.0, Some(3), 48.0));
    }

    #[test]
    fn a_pattern_takes_the_text_colour_unless_it_names_its_own() {
        let pattern = |color| config::Pattern { kind: config::PatternKind::Grid, size: 24.0, major: 5, color, opacity: 0.1, front: false };
        let theme = themed(&Look { pattern: Some(pattern(None)), ..Look::default() });
        let (_, colour) = theme.pattern.clone().unwrap();
        assert_eq!((colour.h, colour.l, colour.a), (theme.ink.h, theme.ink.l, 0.1));
        let theme = themed(&Look { pattern: Some(pattern(Some((255, 0, 0)))), ..Look::default() });
        assert_eq!(theme.pattern.unwrap().1, colour_of(255, 0, 0).opacity(0.1));
    }

    #[test]
    fn a_bar_is_filled_with_the_coat_of_a_piece_and_a_panels_coat_in_one() {
        // Built in: the bars are the panel colour, solid.
        let plain = themed(&Look::default());
        assert_eq!((plain.bar.a, plain.panel.a), (1.0, 1.0));
        assert!((plain.bar.l - plain.panel.l).abs() < 0.01);
        // Clear blocks over a gradient: only the thin coat of a panel.
        let clear = themed(&Look { gradient: Some(((0x17, 0x45, 0x8f), (0x0e, 0x2f, 0x6e))), block_opacity: Some(0.0), ..Look::default() });
        assert!((clear.bar.a - 0.35).abs() < 0.01);
        // Solid pieces: a bar is the panel colour, solid, as built in.
        let pieces = themed(&Look { gap: Some(10.0), ..Look::default() });
        assert_eq!((pieces.panel.a, pieces.bar.a), (1.0, 1.0));
        assert!((pieces.bar.l - pieces.panel_sheet.l).abs() < 0.01);
        // Two half-solid coats together are three quarters solid.
        let half = Hsla { h: 0.0, s: 0.0, l: 1.0, a: 0.5 };
        assert!((over(half, half).a - 0.75).abs() < 0.001);
        assert_eq!(over(gpui::transparent_black(), gpui::transparent_black()).a, 0.0);
    }

    #[test]
    fn what_a_template_draws_behind_the_blocks_is_seen_without_asking_twice() {
        // A gradient and nothing else: the blocks are clear, or it would be drawn for nobody.
        let gradient = themed(&Look { gradient: Some(((0x17, 0x45, 0x8f), (0x0e, 0x2f, 0x6e))), ..Look::default() });
        assert_eq!((gradient.surface.a, gradient.bg.a), (0.0, 0.0));
        assert!(gradient.bar.a < 0.5);
        // The same for a pattern behind the blocks.
        let grid = config::Pattern { kind: config::PatternKind::Grid, size: 24.0, major: 0, color: None, opacity: 0.1, front: false };
        assert_eq!(themed(&Look { pattern: Some(grid.clone()), ..Look::default() }).surface.a, 0.0);
        // A pattern in front of everything is seen anyway: the blocks stay as built in.
        let in_front = themed(&Look { pattern: Some(config::Pattern { front: true, ..grid }), ..Look::default() });
        assert_eq!((in_front.surface.a, in_front.bg.a, in_front.panel.a), (0.0, 1.0, 1.0));
        // What the template says wins.
        assert_eq!(themed(&Look { gradient: Some(((0, 0, 0), (9, 9, 9))), block_opacity: Some(1.0), ..Look::default() }).surface.a, 1.0);
        // A window of another colour is not something drawn behind: the blocks stay solid on
        // it, and it shows between and around them.
        assert_eq!(themed(&colours(&[("window", (0x23, 0x42, 0x3a))])).surface.a, 1.0);
    }

    #[test]
    fn panels_keep_their_colour_on_solid_blocks_and_thin_out_where_something_shows_through() {
        let red = ("panel", (0xff, 0x00, 0x00));
        // Solid pieces with round corners: the panel colour as named, solid.
        let solid = themed(&Look { gap: Some(10.0), ..colours(&[red]) });
        assert_eq!(solid.panel, colour_of(0xff, 0, 0));
        assert_eq!(solid.panel_sheet, colour_of(0xff, 0, 0));
        // Over a picture with square corners: a thin coat, as before.
        let picture = |look: &Look| Theme::from_look(look, WindowAppearance::Dark, Some(PathBuf::from("/x.png")));
        assert!((picture(&Look::default()).panel.a - 0.35).abs() < 0.01);
        // See-through pieces with round corners: no patch inside the curve…
        let glass = Look { gap: Some(12.0), radius: Some(16.0), block_opacity: Some(0.5), ..Look::default() };
        assert_eq!(picture(&glass).panel.a, 0.0);
        // …unless the template names the colour, which is a wish for it.
        let named = picture(&Look { colors: colours(&[red]).colors, ..glass });
        assert!((named.panel.a - 0.35).abs() < 0.01);
        // Whatever shows through, the solid colour is kept for what needs one.
        assert_eq!((named.panel_sheet.a, named.panel_sheet), (1.0, colour_of(0xff, 0, 0)));
    }

    #[test]
    fn what_moves_reaches_the_theme_and_what_moves_behind_the_blocks_is_seen() {
        let plain = themed(&Look::default());
        assert!(plain.motion.is_none() && !plain.cursor_trail && !plain.typing_sparks);
        let stars = |front, color| config::Motion { kind: config::MotionKind::Stars, amount: 0.5, speed: 1.0, color, opacity: 0.5, front };
        // Behind the blocks: they are clear, so that it is seen. Its colour is the text's.
        let behind = themed(&Look { motion: Some(stars(false, None)), cursor_trail: Some(true), typing_sparks: Some(true), ..Look::default() });
        assert_eq!((behind.surface.a, behind.bg.a), (0.0, 0.0));
        let (_, colour) = behind.motion.clone().unwrap();
        assert_eq!((colour.h, colour.l, colour.a), (behind.ink.h, behind.ink.l, 0.5));
        assert!(behind.cursor_trail && behind.typing_sparks);
        // In front of everything: the blocks stay as built in, and a named colour is taken.
        let in_front = themed(&Look { motion: Some(stars(true, Some((255, 0, 0)))), ..Look::default() });
        assert_eq!((in_front.bg.a, in_front.panel.a), (1.0, 1.0));
        assert_eq!(in_front.motion.unwrap().1, colour_of(255, 0, 0).opacity(0.5));
    }

    #[test]
    fn a_block_with_a_picture_of_its_own_lies_on_the_groups_coat() {
        let mut look = Look::default();
        look.blocks.insert("terminal".into(), config::BlockLook { image: Some("rain.webp".into()), image_opacity: Some(0.4) });
        let theme = themed(&look);
        // The blocks paint nothing over it; the group's coat under it is solid, as built in.
        assert_eq!((theme.bg.a, theme.surface.a), (0.0, 1.0));
        // Panels (the file tree, a row of names) thin to a light coat, or they would cover
        // the picture; in a piece with round corners they are left out, as over any picture.
        assert_eq!(theme.panel.a, 0.35);
        look.radius = Some(12.0);
        assert_eq!(themed(&look).panel.a, 0.0);
        // Without a picture for a block the panels of a plain template stay solid.
        assert_eq!(themed(&Look::default()).panel.a, 1.0);
        // Which files there are is for the shell to find out.
        assert!(theme.block_pictures.is_empty());
    }
}
