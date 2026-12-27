//! Reads and writes template files.
//!
//! A template is one JSON file that shapes the whole window. For now the shell understands its
//! `name` and its `layout`: which blocks, and where. Other fields (look, keys, events) are kept
//! as they are, so a template written for a later version is not damaged by saving a layout.
//!
//! A block is in one place only: in the `layout` (the arrangement of the main window), in
//! `floating` (a window of its own), or in neither, which means it is not shown.

use dock::{Axis, Kind, Layout, Node, Rect};
use crate::wiring;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod change;

pub use change::{Limits, LookChange, Setting, limits, part_at};

/// The template that comes inside the program.
const DEFAULT: &str = include_str!("../../../templates/default.json");

/// The file the shell uses when no other template was chosen. When the user's folder has no
/// such file, the built-in template stands in for it.
pub const DEFAULT_FILE: &str = "default.json";

/// A template that comes inside the program: the name of its file, its text, and the files it
/// brings along (a picture).
pub struct BuiltInTemplate {
    pub file: &'static str,
    pub json: &'static str,
    pub files: &'static [(&'static str, &'static [u8])],
}

/// The templates that come inside the program: the default one, and a few that show how far
/// one file can take the window. Each is used as long as the user's folder has no file of its
/// name; one that is there is the user's own and wins.
pub const BUILT_IN_TEMPLATES: &[BuiltInTemplate] = &[
    BuiltInTemplate { file: DEFAULT_FILE, json: DEFAULT, files: &[] },
    BuiltInTemplate { file: "amber.json", json: include_str!("../../../templates/amber.json"), files: &[] },
    BuiltInTemplate { file: "blueprint.json", json: include_str!("../../../templates/blueprint.json"), files: &[] },
    BuiltInTemplate { file: "console.json", json: include_str!("../../../templates/console.json"), files: &[] },
    BuiltInTemplate { file: "greenbar.json", json: include_str!("../../../templates/greenbar.json"), files: &[] },
    BuiltInTemplate { file: "lava.json", json: include_str!("../../../templates/lava.json"), files: &[] },
    BuiltInTemplate { file: "matrix.json", json: include_str!("../../../templates/matrix.json"), files: &[] },
    BuiltInTemplate { file: "midnight.json", json: include_str!("../../../templates/midnight.json"), files: &[] },
    BuiltInTemplate { file: "sea-glass.json", json: include_str!("../../../templates/sea-glass.json"), files: &[("sea-glass.svg", include_bytes!("../../../templates/sea-glass.svg"))] },
    BuiltInTemplate { file: "studio.json", json: include_str!("../../../templates/studio.json"), files: &[] },
];

/// The built-in template of that file name, if there is one.
pub fn built_in_template(file: &str) -> Option<&'static BuiltInTemplate> {
    BUILT_IN_TEMPLATES.iter().find(|built_in| built_in.file == file)
}

/// Puts the files a built-in template brings along (its picture) into the user's templates
/// folder, next to where the template's own file would be. From then on they are files like
/// any other: to look at, to change, to replace. Nothing is done when the user has a template
/// file of that name (it is theirs, and so is what it shows), and a file that is there already
/// is never written over.
pub fn bring_files(dir: &Path, file: &str) -> std::io::Result<()> {
    let Some(built_in) = built_in_template(file).filter(|_| !dir.join(file).is_file()) else { return Ok(()) };
    for (name, content) in built_in.files {
        let place = dir.join(name);
        if !place.exists() {
            std::fs::create_dir_all(dir)?;
            std::fs::write(place, content)?;
        }
    }
    Ok(())
}

/// One template to choose from: the file it lives in and the name to show for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub file: String,
    pub name: String,
}

/// The templates to choose from: every `*.json` file in `dir`, and the built-in ones that have
/// no file there. The default one comes first; the rest follow by name. A file that cannot be
/// read as a template is listed under its file name, so that choosing it says what is wrong
/// with it.
pub fn choices(dir: Option<&Path>) -> Vec<Choice> {
    let mut found: Vec<Choice> = Vec::new();
    let entries = dir.and_then(|dir| std::fs::read_dir(dir).ok());
    for entry in entries.into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(file) = path.file_name().and_then(|name| name.to_str()) else { continue };
        if !path.is_file() || !is_template_file_name(file) {
            continue;
        }
        let name = std::fs::read_to_string(&path).ok().and_then(|json| Template::parse(&json).ok()).map(|template| template.name);
        found.push(Choice { name: name.unwrap_or_else(|| file.trim_end_matches(".json").to_string()), file: file.to_string() });
    }
    for built_in in BUILT_IN_TEMPLATES {
        if !found.iter().any(|choice| choice.file == built_in.file) {
            let name = Template::parse(built_in.json).map(|template| template.name).unwrap_or_else(|_| built_in.file.trim_end_matches(".json").to_string());
            found.push(Choice { file: built_in.file.to_string(), name });
        }
    }
    // Two templates with one name could not be told apart in a menu: say which file each is.
    let names: Vec<String> = found.iter().map(|choice| choice.name.clone()).collect();
    for choice in &mut found {
        if names.iter().filter(|name| **name == choice.name).count() > 1 {
            choice.name = format!("{} ({})", choice.name, choice.file);
        }
    }
    found.sort_by_key(|choice| (choice.file != DEFAULT_FILE, choice.name.to_lowercase(), choice.file.clone()));
    found
}

/// The template chosen in an earlier run, as a file name; None when nothing was noted down.
pub fn remembered(user_dir: Option<&Path>) -> Option<String> {
    let notes = crate::consent::read_state(user_dir?)?;
    let choice = notes.get("template")?.as_str()?;
    crate::kit::is_choice(choice).then(|| choice.to_string())
}

/// Notes down which template was chosen, for the next run.
pub fn remember(user_dir: &Path, file: &str) -> std::io::Result<()> {
    // The other notes in the file (which kits may run their programs) stay.
    let mut notes = crate::consent::read_state(user_dir).unwrap_or_default();
    notes.insert("template".to_string(), Value::from(file));
    crate::consent::write_state(user_dir, &notes)
}

/// The project folder of an earlier run, when one was noted down and is still a folder. It is
/// what the app opens when it is started without being told a folder (from the Dock, say).
pub fn remembered_project(user_dir: Option<&Path>) -> Option<PathBuf> {
    let notes = crate::consent::read_state(user_dir?)?;
    let folder = PathBuf::from(notes.get("project")?.as_str()?);
    (folder.is_absolute() && folder.is_dir()).then_some(folder)
}

/// Notes down which project folder is open, for the next run.
pub fn remember_project(user_dir: &Path, folder: &Path) -> std::io::Result<()> {
    // The other notes in the file (the template, which kits may run their programs) stay.
    let mut notes = crate::consent::read_state(user_dir).unwrap_or_default();
    notes.insert("project".to_string(), Value::from(folder.to_string_lossy().into_owned()));
    crate::consent::write_state(user_dir, &notes)
}

/// A template is named by a plain file name ending in `.json`: no folders in front (a name
/// like `../x.json` must never lead out of the templates folder), and no hidden files.
fn is_template_file_name(file: &str) -> bool {
    let plain = Path::new(file).file_name().and_then(|name| name.to_str()) == Some(file);
    plain && file.ends_with(".json") && file.len() > ".json".len() && !file.starts_with('.')
}

/// Light, dark, or whatever the system is set to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Dark,
    Light,
}

/// How the window looks. Everything left out keeps the built-in look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub theme: Appearance,
    /// Frosted glass: the window lets what is behind it shine through, blurred.
    pub glass: bool,
    /// The one strong colour (cursor, selection, marks), as red, green, blue.
    pub accent: Option<(u8, u8, u8)>,
    /// The font for code.
    pub font: Option<String>,
    /// The size of code text, in pixels.
    pub size: Option<f32>,
    /// The font for everything that is not code: bars, tabs, the file tree.
    pub ui_font: Option<String>,
    /// The height of a line as a multiple of the text size: 1.6 leaves 60% air around the text.
    pub line_height: Option<f32>,
    /// A picture behind everything, as written in the file (see `picture_path`).
    pub image: Option<String>,
    /// How strongly the picture shows, from 0 (not at all) to 1 (fully).
    pub image_opacity: Option<f32>,
    /// Single colours that replace the theme's, by name: one of `COLOR_NAMES`.
    pub colors: BTreeMap<String, (u8, u8, u8)>,
    /// The size of the text in bars, tabs and the file tree, in pixels.
    pub ui_size: Option<f32>,

    // ---- what is behind the blocks ----
    /// Two colours the window's background runs between, from the first to the second.
    pub gradient: Option<((u8, u8, u8), (u8, u8, u8))>,
    /// The direction the gradient runs in, in degrees: 180 is from top to bottom, 90 from left
    /// to right.
    pub gradient_angle: Option<f32>,
    /// Lines or dots drawn over the whole window: a grid, the lines of an old screen.
    pub pattern: Option<Pattern>,

    // ---- the blocks themselves ----
    /// Room between the blocks and around them, in pixels. With it, every group of blocks is
    /// a piece of its own, and what is behind the blocks shows between them.
    pub gap: Option<f32>,
    /// How round the corners of those pieces are, in pixels; buttons and inputs follow.
    pub radius: Option<f32>,
    /// The width of the line around every group of blocks, in pixels. 0 is none.
    pub border: Option<f32>,
    /// A shadow under every group of blocks, as if it lay a little above the window.
    pub shadow: Option<bool>,
    /// How solid the blocks are over what is behind them, from 0 (clear: only the text) to 1.
    /// Left out, they are clear when the template draws something behind them (a picture,
    /// glass, a gradient, a pattern) and solid otherwise.
    pub block_opacity: Option<f32>,
    /// The blocks together are at most this wide, in pixels, and sit in the middle of the
    /// window: a page on a desk.
    pub max_width: Option<f32>,
    /// How the tab in front is told from the others.
    pub tabs: Option<TabStyle>,
    /// When a group of blocks has its row of names.
    pub headers: Option<Headers>,
    /// Whether the bar at the top says what is open. Without it only the room for the
    /// window's three buttons is left.
    pub title_bar: Option<bool>,
    /// Whether there is a bar at the bottom.
    pub status_bar: Option<bool>,

    // ---- the editor ----
    /// The shape of the cursor in code.
    pub cursor: Option<CursorShape>,
    /// Whether lines of code are numbered.
    pub line_numbers: Option<bool>,
    /// Whether the line the cursor is on is tinted.
    pub current_line: Option<bool>,
    /// Bands across the code, each this many lines high and every other one tinted, like the
    /// paper that program listings used to be printed on.
    pub bands: Option<u32>,
    /// Room to the left and right of the code, in pixels, on top of the usual little.
    pub margin: Option<f32>,

    // ---- what moves ----
    /// Something that moves over the whole window, behind the blocks or in front of them:
    /// stars, rain, snow and the like.
    pub motion: Option<Motion>,
    /// The cursor leaves a short fading trail where it came from.
    pub cursor_trail: Option<bool>,
    /// Typing throws a few sparks from the cursor.
    pub typing_sparks: Option<bool>,
    /// A small creature that lives at the bottom of the window.
    pub pet: Option<Pet>,

    // ---- single blocks ----
    /// What single blocks look like on top of the rest, by the block's name: a picture of
    /// its own behind the terminal, another behind the editor.
    pub blocks: BTreeMap<String, BlockLook>,
}

/// The look of one block, where it differs from the window's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockLook {
    /// A picture behind this block, as written in the file (found like the window's
    /// picture: next to the template, or from `~/` or `/`). It can be a picture that moves
    /// (a GIF, an animated WebP); it has no sound.
    pub image: Option<String>,
    /// How strongly the picture shows, from 0 to 1.
    pub image_opacity: Option<f32>,
}

/// A small creature that hops along the bottom of the window, in front of everything. It
/// takes no clicks and changes nothing: it is company.
#[derive(Clone, Debug, PartialEq)]
pub struct Pet {
    pub kind: PetKind,
    /// Its colour; the accent colour when left out.
    pub color: Option<(u8, u8, u8)>,
    /// How large it is: 1 is the usual size (about a line of text high), up to 4.
    pub size: f32,
}

/// Which creature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetKind {
    /// A round soft one that hops and squashes when it lands.
    Blob,
    /// A little ghost that floats a hand above the ground and bobs.
    Ghost,
}

/// Something that moves over the whole window.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    pub kind: MotionKind,
    /// How much of it there is, from 0 (hardly any) to 1 (a lot).
    pub amount: f32,
    /// How fast it moves: 1 is the usual pace, 2 twice as fast, 0.5 half.
    pub speed: f32,
    /// Its colour; the text colour when left out.
    pub color: Option<(u8, u8, u8)>,
    /// How strongly it shows, from 0 to 1.
    pub opacity: f32,
    /// Drawn in front of everything, text too, instead of behind the blocks.
    pub front: bool,
}

/// What it is that moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionKind {
    /// Points of light that stay where they are and flicker.
    Stars,
    /// Thin streaks falling fast, a little aslant.
    Rain,
    /// Soft dots falling slowly and swaying.
    Snow,
    /// Columns of marks running down, each with a bright head and a fading tail.
    Matrix,
    /// A few large soft patches of colour drifting about.
    Blobs,
    /// A few small lights wandering.
    Fireflies,
}

/// Lines or dots over the whole window.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub kind: PatternKind,
    /// The distance from one line (or dot) to the next, in pixels.
    pub size: f32,
    /// In a grid, every how-many-th line is drawn stronger. 0 for none.
    pub major: u32,
    /// The colour of the lines; the text colour when left out.
    pub color: Option<(u8, u8, u8)>,
    /// How strongly they show, from 0 to 1.
    pub opacity: f32,
    /// Drawn in front of everything, text too (the lines of an old screen), instead of behind
    /// the blocks.
    pub front: bool,
}

/// What a pattern is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternKind {
    /// Lines both ways: squared paper.
    Grid,
    /// A dot where the lines of a grid would cross.
    Dots,
    /// Lines from left to right only.
    Lines,
}

/// How the tab in front is told from the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabStyle {
    /// A line in the accent colour under its name.
    #[default]
    Underline,
    /// A rounded patch behind its name.
    Pill,
    /// Filled with the accent colour, its name in the background colour: as on an old screen.
    Block,
    /// Nothing but the colour of its name.
    Plain,
}

/// When a group of blocks shows the row with the names of its blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Headers {
    #[default]
    Always,
    /// Only where a group holds more than one block, so that there is something to choose.
    Tabs,
    /// Never for a single block. A group of several still has it: it is the only way to
    /// the blocks behind the one in front.
    Never,
}

/// The shape of the cursor in code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorShape {
    /// A thin upright line in front of the letter.
    #[default]
    Bar,
    /// A box over the letter.
    Block,
    /// A line under the letter.
    Underline,
}

/// The names under which a template can set single colours, in `look.colors`. The first three
/// are the window (`background`, the bars and panels, the text); then the kinds of words the
/// editor tells apart in code; then single things: what is behind the blocks (`window`), the
/// thin lines between and around them (`line`), marked text, the cursor, the tinted bands
/// across code, and the two colours that say something is wrong.
pub const COLOR_NAMES: &[&str] = &[
    "background", "panel", "text", "keyword", "string", "comment", "number", "definition", "call", "builtin", "window", "line", "selection", "cursor", "band",
    "error", "warning",
];

/// The largest picture the shell loads. A picture is read into memory whole, so a template must
/// not be able to point it at a file of any size.
pub const PICTURE_LIMIT: u64 = 40 * 1024 * 1024;

/// Whether a file that a template names as a picture is a film: a video file, by its ending
/// (written in small or capital letters). A film is played from the disk a few frames at a
/// time, where a picture is read into memory whole.
pub fn is_film(path: &Path) -> bool {
    let ending = path.extension().and_then(|ending| ending.to_str()).unwrap_or_default();
    ["mp4", "mov", "m4v"].iter().any(|film| ending.eq_ignore_ascii_case(film))
}

/// How many bytes a picture's file may have; None when it may be of any size. Only what is
/// read into memory whole has a limit. A film is not: however long it is, only a few of its
/// frames are in memory, and a large one is made smaller while it is decoded.
pub fn picture_limit(path: &Path) -> Option<u64> {
    (!is_film(path)).then_some(PICTURE_LIMIT)
}

/// Where a picture named in a template is on disk, or why that cannot be said. `~/x` is in the
/// home folder and a path from the root is taken as it is. Anything else is looked up next to
/// the template file, so that a template and its picture can be handed on together. Such a
/// name must stay there: with `..` in it, a template from someone else could reach any file.
pub fn picture_path(written: &str, templates_dir: Option<&Path>, home: Option<&Path>) -> Result<PathBuf, String> {
    let written = written.trim();
    if let Some(rest) = written.strip_prefix("~/").filter(|rest| !rest.is_empty()) {
        return home.map(|home| home.join(rest)).ok_or_else(|| format!("picture {written}: there is no home folder"));
    }
    let path = Path::new(written);
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let stays_here = path.components().all(|part| matches!(part, std::path::Component::Normal(_) | std::path::Component::CurDir));
    if written.is_empty() || written.starts_with('~') || !stays_here {
        return Err(format!("picture \"{written}\": write a file name next to the template, or a path that starts with ~/ or /"));
    }
    templates_dir.map(|dir| dir.join(path)).ok_or_else(|| format!("picture {written}: there is no templates folder to look in"))
}

/// A block that is in a window of its own instead of in the arrangement.
#[derive(Clone, Debug, PartialEq)]
pub struct Floating {
    /// The block's name, as the layout would write it.
    pub block: String,
    /// Where the window was and how large. None when the template does not say: the shell
    /// then finds a place for it.
    pub place: Option<Rect>,
    /// The display that place is on, by the name the system knows it by. None when the
    /// template does not say.
    pub display: Option<String>,
    /// Whatever else the entry holds (settings of a later version), kept for saving.
    rest: Map<String, Value>,
}

impl Floating {
    fn new(block: &str) -> Floating {
        Floating { block: block.to_string(), place: None, display: None, rest: Map::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub name: String,
    pub layout: Layout,
    /// The blocks that are in windows of their own. As in the layout, a block that is not
    /// installed here stays in the list: it is skipped when windows are opened and kept in
    /// the file. No block is both here and in the layout.
    pub floating: Vec<Floating>,
    /// Entries of `floating` that could not be read. They are named in the notes and written
    /// back as they were, so that a save does not throw away what someone has to fix.
    floating_unread: Vec<Value>,
    /// Blocks that each run one program in a terminal of its own: see `Program`.
    pub programs: Vec<Program>,
    pub look: Look,
    /// Keys of its own: each key as written ("cmd-shift-f") with the name of the command it
    /// runs.
    pub keys: Vec<(String, String)>,
    /// What runs by itself when something happens: for each event ("save"), the names of the
    /// commands, in order.
    pub on: BTreeMap<String, Vec<String>>,
    /// Settings in the file that were skipped, each with the reason. Everything else in the
    /// template is in use.
    pub notes: Vec<String>,
    /// The whole file as read, so fields this version does not use survive a save.
    rest: Map<String, Value>,
    /// The `look` as it was written before each shuffle, the last one last, to bring it back.
    before_shuffles: Vec<Option<Value>>,
}

impl Template {
    /// The built-in default: the file tree on the left, the editor beside it.
    pub fn built_in() -> Template {
        Template::parse(DEFAULT).expect("the built-in template is valid")
    }

    /// Reads a template from the text of its file. The error says what is wrong and where.
    pub fn parse(json: &str) -> Result<Template, String> {
        let value: Value = serde_json::from_str(json).map_err(|e| format!("not valid JSON: {e}"))?;
        let Value::Object(rest) = value else {
            return Err("a template must be a JSON object: { ... }".into());
        };
        let name = match rest.get("name") {
            Some(Value::String(name)) if !name.trim().is_empty() => name.clone(),
            Some(_) => return Err("\"name\" must be text in quotes".into()),
            None => return Err("\"name\" is missing".into()),
        };
        let root = match rest.get("layout") {
            None | Some(Value::Null) => None,
            Some(layout) => Some(node_from(layout)?),
        };
        let (look, mut notes) = match rest.get("look") {
            None | Some(Value::Null) => (Look::default(), Vec::new()),
            Some(look) => look_from(look),
        };
        let keys = match rest.get("keys") {
            None | Some(Value::Null) => Vec::new(),
            Some(keys) => wiring::keys_from(keys, &mut notes),
        };
        let on = match rest.get("on") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(on) => wiring::events_from(on, &mut notes),
        };
        let layout = root.map(Layout::new).unwrap_or_default();
        let blocks = layout.blocks();
        if let Some(twice) = blocks.iter().enumerate().find(|(i, b)| blocks[..*i].contains(b)).map(|(_, b)| *b) {
            return Err(format!("block \"{twice}\" appears twice in \"layout\""));
        }
        let (floating, floating_unread) = match rest.get("floating") {
            None | Some(Value::Null) => (Vec::new(), Vec::new()),
            Some(floating) => floating_from(floating, &layout, &mut notes),
        };
        let programs = match rest.get("programs") {
            None | Some(Value::Null) => Vec::new(),
            Some(programs) => programs_from(programs, &mut notes),
        };
        Ok(Template { name, layout, floating, floating_unread, programs, look, keys, on, notes, rest, before_shuffles: Vec::new() })
    }

    /// Whether the block is in a window of its own.
    pub fn floats(&self, block: &str) -> bool {
        self.floating.iter().any(|floating| floating.block == block)
    }

    /// Whether the block is on screen: in the arrangement of the main window, or in a window
    /// of its own.
    pub fn shows(&self, block: &str) -> bool {
        self.layout.contains(block) || self.floats(block)
    }

    /// Moves a block into a window of its own: out of the arrangement and into the floating
    /// list. `place` and `display` say where the window goes, when that is known. A block
    /// that floats already keeps its entry as it is.
    pub fn float(&mut self, block: &str, place: Option<Rect>, display: Option<String>) {
        self.layout.remove(block);
        if !self.floats(block) {
            self.floating.push(Floating { place, display, ..Floating::new(block) });
        }
    }

    /// Takes a block out of the floating list. It is then in no place at all, until the
    /// caller puts it into the arrangement. Returns whether it was floating.
    pub fn unfloat(&mut self, block: &str) -> bool {
        let before = self.floating.len();
        self.floating.retain(|floating| floating.block != block);
        self.floating.len() != before
    }

    /// Notes down where the window of a floating block is now. Returns whether that changed
    /// anything (a window reports its place far more often than it moves).
    pub fn set_place(&mut self, block: &str, place: Rect, display: Option<String>) -> bool {
        let Some(floating) = self.floating.iter_mut().find(|floating| floating.block == block) else { return false };
        if floating.place == Some(place) && floating.display == display {
            return false;
        }
        floating.place = Some(place);
        floating.display = display;
        // A place that could not be read was kept as written; it is replaced now.
        for field in PLACE_FIELDS.iter().chain(["display"].iter()) {
            floating.rest.remove(*field);
        }
        true
    }

    /// The template as the text of its file, with the current layout.
    pub fn to_json(&self) -> String {
        let mut out = self.rest.clone();
        out.insert("name".into(), Value::String(self.name.clone()));
        out.insert("layout".into(), self.layout.root.as_ref().map(node_to).unwrap_or(Value::Null));
        let floating: Vec<Value> = self.floating.iter().map(floating_to).chain(self.floating_unread.iter().cloned()).collect();
        if !floating.is_empty() {
            out.insert("floating".into(), Value::Array(floating));
        } else if out.get("floating").is_some_and(Value::is_array) {
            // Nothing floats: a template without the list says the same in fewer words. What
            // is written there and is not a list is a mistake (named in the notes) and stays
            // for its author to fix.
            out.remove("floating");
        }
        let mut text = serde_json::to_string_pretty(&Value::Object(out)).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Loads `<dir>/<file name>` when it exists and is valid; otherwise the built-in default.
    /// The second value is the problem with the user's file, if there was one.
    pub fn load(dir: Option<&Path>, file: &str) -> (Template, Option<String>) {
        let Some(path) = dir.map(|d| d.join(file)).filter(|p| p.is_file()) else {
            // No such file: the built-in template of that name, or the default one.
            let from_inside = built_in_template(file).and_then(|built_in| Template::parse(built_in.json).ok());
            return (from_inside.unwrap_or_else(Template::built_in), None);
        };
        let read = std::fs::read_to_string(&path).map_err(|e| e.to_string());
        match read.and_then(|json| Template::parse(&json)) {
            Ok(template) => (template, None),
            Err(why) => (Template::built_in(), Some(format!("template {}: {why}", path.display()))),
        }
    }

    /// Writes the template to `<dir>/<file name>`, creating the folder when needed.
    pub fn save(&self, dir: &Path, file: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(file), self.to_json())
    }
}

/// The `look` part of a template. Nothing in here can make the template unusable: a setting
/// this version does not know, or cannot read, keeps its built-in value and is named in the
/// notes. That way a template written for a later version still opens, layout and all.
fn look_from(value: &Value) -> (Look, Vec<String>) {
    let mut look = Look::default();
    let mut notes = Vec::new();
    let Some(fields) = value.as_object() else {
        notes.push("\"look\" must be an object: { \"accent\": \"#3b6bff\" } (ignored)".to_string());
        return (look, notes);
    };
    for (field, value) in fields {
        if value.is_null() {
            continue;
        }
        if field == "colors" {
            colours_from(value, &mut look, &mut notes);
            continue;
        }
        // The value as a number, when it is one and lies between the two ends.
        let number = |from: f64, to: f64| value.as_f64().filter(|n| (from..=to).contains(n)).map(|n| n as f32);
        // The value as text, when it is text and not empty.
        let text = value.as_str().map(str::trim).filter(|text| !text.is_empty());
        let problem: Option<String> = match (field.as_str(), text) {
            ("theme", Some("system")) => {
                look.theme = Appearance::System;
                None
            }
            ("theme", Some("dark")) => {
                look.theme = Appearance::Dark;
                None
            }
            ("theme", Some("light")) => {
                look.theme = Appearance::Light;
                None
            }
            ("theme", _) => Some("\"theme\" must be \"system\", \"dark\" or \"light\"".into()),
            ("background", Some("solid")) => {
                look.glass = false;
                None
            }
            ("background", Some("glass")) => {
                look.glass = true;
                None
            }
            ("background", _) => Some("\"background\" must be \"solid\" or \"glass\"".into()),
            ("accent", text) => match text.and_then(colour) {
                Some(rgb) => {
                    look.accent = Some(rgb);
                    None
                }
                None => Some("\"accent\" must be a colour like \"#3b6bff\"".into()),
            },
            ("font", Some(name)) => {
                look.font = Some(name.to_string());
                None
            }
            ("ui_font", Some(name)) => {
                look.ui_font = Some(name.to_string());
                None
            }
            ("image", Some(path)) => {
                look.image = Some(path.to_string());
                None
            }
            ("font" | "ui_font" | "image", None) => Some(format!("\"{field}\" in \"look\" must be text in quotes")),
            ("size", _) => match number(8.0, 40.0) {
                Some(n) => {
                    look.size = Some(n);
                    None
                }
                None => Some("\"size\" in \"look\" must be a number from 8 to 40".into()),
            },
            ("line_height", _) => match number(1.0, 3.0) {
                Some(n) => {
                    look.line_height = Some(n);
                    None
                }
                None => Some("\"line_height\" in \"look\" must be a number from 1 to 3".into()),
            },
            ("image_opacity", _) => match number(0.0, 1.0) {
                Some(n) => {
                    look.image_opacity = Some(n);
                    None
                }
                None => Some("\"image_opacity\" in \"look\" must be a number from 0 to 1".into()),
            },
            ("ui_size", _) => set(&mut look.ui_size, number(9.0, 20.0), "\"ui_size\" in \"look\" must be a number from 9 to 20"),
            ("gradient", _) => set(&mut look.gradient, gradient_from(value), "\"gradient\" in \"look\" must be two colours: [\"#17458f\", \"#0e2f6e\"]"),
            ("gradient_angle", _) => set(&mut look.gradient_angle, number(0.0, 360.0), "\"gradient_angle\" in \"look\" must be a number from 0 to 360"),
            ("pattern", _) => match pattern_from(value) {
                Ok(pattern) => {
                    look.pattern = Some(pattern);
                    None
                }
                Err(problem) => Some(problem),
            },
            ("gap", _) => set(&mut look.gap, number(0.0, 40.0), "\"gap\" in \"look\" must be a number from 0 to 40"),
            ("radius", _) => set(&mut look.radius, number(0.0, 30.0), "\"radius\" in \"look\" must be a number from 0 to 30"),
            ("border", _) => set(&mut look.border, number(0.0, 4.0), "\"border\" in \"look\" must be a number from 0 to 4"),
            ("block_opacity", _) => set(&mut look.block_opacity, number(0.0, 1.0), "\"block_opacity\" in \"look\" must be a number from 0 to 1"),
            ("max_width", _) => set(&mut look.max_width, number(320.0, 4000.0), "\"max_width\" in \"look\" must be a number from 320 to 4000"),
            ("margin", _) => set(&mut look.margin, number(0.0, 200.0), "\"margin\" in \"look\" must be a number from 0 to 200"),
            // A whole number of lines: 2.5 lines to a band says nothing useful.
            ("bands", _) => set(&mut look.bands, value.as_u64().filter(|n| (1..=20).contains(n)).map(|n| n as u32), "\"bands\" in \"look\" must be a whole number from 1 to 20"),
            ("shadow", _) => set(&mut look.shadow, value.as_bool(), "\"shadow\" in \"look\" must be true or false"),
            ("title_bar", _) => set(&mut look.title_bar, value.as_bool(), "\"title_bar\" in \"look\" must be true or false"),
            ("status_bar", _) => set(&mut look.status_bar, value.as_bool(), "\"status_bar\" in \"look\" must be true or false"),
            ("line_numbers", _) => set(&mut look.line_numbers, value.as_bool(), "\"line_numbers\" in \"look\" must be true or false"),
            ("current_line", _) => set(&mut look.current_line, value.as_bool(), "\"current_line\" in \"look\" must be true or false"),
            ("motion", _) => match motion_from(value) {
                Ok(motion) => {
                    look.motion = Some(motion);
                    None
                }
                Err(problem) => Some(problem),
            },
            ("blocks", _) => {
                blocks_from(value, &mut look, &mut notes);
                None
            }
            ("pet", _) => match pet_from(value) {
                Ok(pet) => {
                    look.pet = Some(pet);
                    None
                }
                Err(problem) => Some(problem),
            },
            ("cursor_trail", _) => set(&mut look.cursor_trail, value.as_bool(), "\"cursor_trail\" in \"look\" must be true or false"),
            ("typing_sparks", _) => set(&mut look.typing_sparks, value.as_bool(), "\"typing_sparks\" in \"look\" must be true or false"),
            ("tabs", text) => {
                let style = match text {
                    Some("underline") => Some(TabStyle::Underline),
                    Some("pill") => Some(TabStyle::Pill),
                    Some("block") => Some(TabStyle::Block),
                    Some("plain") => Some(TabStyle::Plain),
                    _ => None,
                };
                set(&mut look.tabs, style, "\"tabs\" in \"look\" must be \"underline\", \"pill\", \"block\" or \"plain\"")
            }
            ("headers", text) => {
                let headers = match text {
                    Some("always") => Some(Headers::Always),
                    Some("tabs") => Some(Headers::Tabs),
                    Some("never") => Some(Headers::Never),
                    _ => None,
                };
                set(&mut look.headers, headers, "\"headers\" in \"look\" must be \"always\", \"tabs\" or \"never\"")
            }
            ("cursor", text) => {
                let shape = match text {
                    Some("bar") => Some(CursorShape::Bar),
                    Some("block") => Some(CursorShape::Block),
                    Some("underline") => Some(CursorShape::Underline),
                    _ => None,
                };
                set(&mut look.cursor, shape, "\"cursor\" in \"look\" must be \"bar\", \"block\" or \"underline\"")
            }
            _ => Some(format!("unknown field \"{field}\" in \"look\"")),
        };
        if let Some(problem) = problem {
            notes.push(format!("{problem} (ignored)"));
        }
    }
    (look, notes)
}

/// Puts a setting that could be read in its place; one that could not gives the problem to
/// note down, and the place keeps what it had.
fn set<T>(place: &mut Option<T>, read: Option<T>, problem: &str) -> Option<String> {
    match read {
        Some(value) => {
            *place = Some(value);
            None
        }
        None => Some(problem.to_string()),
    }
}

/// `"gradient": ["#17458f", "#0e2f6e"]`: exactly two colours.
fn gradient_from(value: &Value) -> Option<((u8, u8, u8), (u8, u8, u8))> {
    let [from, to] = value.as_array()?.as_slice() else { return None };
    Some((colour(from.as_str()?.trim())?, colour(to.as_str()?.trim())?))
}

/// The `motion` part of `look`: `{ "kind": "stars", "amount": 0.5, "speed": 1 }`. Only `kind`
/// has to be there. As with a pattern, a mistake anywhere in it leaves the window without
/// motion and says why.
fn motion_from(value: &Value) -> Result<Motion, String> {
    let Some(fields) = value.as_object() else {
        return Err("\"motion\" in \"look\" must be an object: { \"kind\": \"stars\" }".into());
    };
    let kinds = "\"stars\", \"rain\", \"snow\", \"matrix\", \"blobs\" or \"fireflies\"";
    let mut motion = Motion { kind: MotionKind::Stars, amount: 0.5, speed: 1.0, color: None, opacity: 0.6, front: false };
    let mut has_kind = false;
    for (field, value) in fields {
        if value.is_null() {
            continue;
        }
        let number = |from: f64, to: f64| value.as_f64().filter(|n| (from..=to).contains(n)).map(|n| n as f32);
        match field.as_str() {
            "kind" => {
                motion.kind = match value.as_str().map(str::trim) {
                    Some("stars") => MotionKind::Stars,
                    Some("rain") => MotionKind::Rain,
                    Some("snow") => MotionKind::Snow,
                    Some("matrix") => MotionKind::Matrix,
                    Some("blobs") => MotionKind::Blobs,
                    Some("fireflies") => MotionKind::Fireflies,
                    _ => return Err(format!("\"kind\" in \"motion\" must be {kinds}")),
                };
                has_kind = true;
            }
            "amount" => motion.amount = number(0.0, 1.0).ok_or("\"amount\" in \"motion\" must be a number from 0 to 1")?,
            "speed" => motion.speed = number(0.1, 4.0).ok_or("\"speed\" in \"motion\" must be a number from 0.1 to 4")?,
            "color" => motion.color = Some(value.as_str().map(str::trim).and_then(colour).ok_or("\"color\" in \"motion\" must be a colour like \"#3b6bff\"")?),
            "opacity" => motion.opacity = number(0.0, 1.0).ok_or("\"opacity\" in \"motion\" must be a number from 0 to 1")?,
            "front" => motion.front = value.as_bool().ok_or("\"front\" in \"motion\" must be true or false")?,
            _ => return Err(format!("unknown field \"{field}\" in \"motion\"")),
        }
    }
    if !has_kind {
        return Err(format!("\"motion\" in \"look\" needs a \"kind\": {kinds}"));
    }
    Ok(motion)
}

/// The `blocks` part of `look`: `{ "terminal": { "image": "rain.webp", "image_opacity": 0.4 } }`.
/// As everywhere in `look`, what cannot be used is skipped and named, and the rest applies.
fn blocks_from(value: &Value, look: &mut Look, notes: &mut Vec<String>) {
    let Some(blocks) = value.as_object() else {
        notes.push("\"blocks\" in \"look\" must be an object: { \"terminal\": { \"image\": \"rain.webp\" } } (ignored)".to_string());
        return;
    };
    for (block, value) in blocks {
        if value.is_null() {
            continue;
        }
        // A block's name is letters, digits, "-" and "_", as everywhere.
        let plain = !block.is_empty() && block.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let Some(fields) = value.as_object().filter(|_| plain) else {
            notes.push(format!("\"{block}\" in \"blocks\" must be a block's name with an object: {{ \"image\": \"rain.webp\" }} (ignored)"));
            continue;
        };
        let mut block_look = BlockLook::default();
        for (field, value) in fields {
            if value.is_null() {
                continue;
            }
            match field.as_str() {
                "image" => match value.as_str().map(str::trim).filter(|text| !text.is_empty()) {
                    Some(path) => block_look.image = Some(path.to_string()),
                    None => notes.push(format!("\"image\" of the block \"{block}\" must be text in quotes (ignored)")),
                },
                "image_opacity" => match value.as_f64().filter(|n| (0.0..=1.0).contains(n)) {
                    Some(n) => block_look.image_opacity = Some(n as f32),
                    None => notes.push(format!("\"image_opacity\" of the block \"{block}\" must be a number from 0 to 1 (ignored)")),
                },
                _ => notes.push(format!("unknown field \"{field}\" for the block \"{block}\" in \"blocks\" (ignored)")),
            }
        }
        if block_look != BlockLook::default() {
            look.blocks.insert(block.clone(), block_look);
        }
    }
}

/// The `pet` part of `look`: `"blob"`, or `{ "kind": "ghost", "color": "#ffffff", "size": 2 }`.
fn pet_from(value: &Value) -> Result<Pet, String> {
    let kinds = "\"blob\" or \"ghost\"";
    let kind_of = |text: Option<&str>| match text.map(str::trim) {
        Some("blob") => Ok(PetKind::Blob),
        Some("ghost") => Ok(PetKind::Ghost),
        _ => Err(format!("a pet's kind must be {kinds}")),
    };
    // The short way: just its kind.
    if value.is_string() {
        return Ok(Pet { kind: kind_of(value.as_str())?, color: None, size: 1.0 });
    }
    let Some(fields) = value.as_object() else {
        return Err(format!("\"pet\" in \"look\" must be {kinds}, or an object: {{ \"kind\": \"blob\" }}"));
    };
    let mut pet = Pet { kind: PetKind::Blob, color: None, size: 1.0 };
    let mut has_kind = false;
    for (field, value) in fields {
        if value.is_null() {
            continue;
        }
        match field.as_str() {
            "kind" => {
                pet.kind = kind_of(value.as_str())?;
                has_kind = true;
            }
            "color" => pet.color = Some(value.as_str().map(str::trim).and_then(colour).ok_or("\"color\" in \"pet\" must be a colour like \"#3b6bff\"")?),
            "size" => pet.size = value.as_f64().filter(|n| (0.5..=4.0).contains(n)).ok_or("\"size\" in \"pet\" must be a number from 0.5 to 4")? as f32,
            _ => return Err(format!("unknown field \"{field}\" in \"pet\"")),
        }
    }
    if !has_kind {
        return Err(format!("\"pet\" in \"look\" needs a \"kind\": {kinds}"));
    }
    Ok(pet)
}

/// The `pattern` part of `look`: `{ "kind": "grid", "size": 24, "major": 5 }`. Only `kind` has
/// to be there. A mistake anywhere in it leaves the window without a pattern, and says why:
/// half a pattern (the right lines in the wrong colour) is worse than none.
fn pattern_from(value: &Value) -> Result<Pattern, String> {
    let Some(fields) = value.as_object() else {
        return Err("\"pattern\" in \"look\" must be an object: { \"kind\": \"grid\", \"size\": 24 }".into());
    };
    let mut pattern = Pattern { kind: PatternKind::Grid, size: 24.0, major: 0, color: None, opacity: 0.1, front: false };
    let mut has_kind = false;
    for (field, value) in fields {
        if value.is_null() {
            continue;
        }
        let number = |from: f64, to: f64| value.as_f64().filter(|n| (from..=to).contains(n)).map(|n| n as f32);
        match field.as_str() {
            "kind" => {
                pattern.kind = match value.as_str().map(str::trim) {
                    Some("grid") => PatternKind::Grid,
                    Some("dots") => PatternKind::Dots,
                    Some("lines") => PatternKind::Lines,
                    _ => return Err("\"kind\" in \"pattern\" must be \"grid\", \"dots\" or \"lines\"".into()),
                };
                has_kind = true;
            }
            "size" => pattern.size = number(2.0, 400.0).ok_or("\"size\" in \"pattern\" must be a number from 2 to 400")?,
            "major" => pattern.major = value.as_u64().filter(|n| *n <= 50).ok_or("\"major\" in \"pattern\" must be a whole number from 0 to 50")? as u32,
            "color" => pattern.color = Some(value.as_str().map(str::trim).and_then(colour).ok_or("\"color\" in \"pattern\" must be a colour like \"#3b6bff\"")?),
            "opacity" => pattern.opacity = number(0.0, 1.0).ok_or("\"opacity\" in \"pattern\" must be a number from 0 to 1")?,
            "front" => pattern.front = value.as_bool().ok_or("\"front\" in \"pattern\" must be true or false")?,
            _ => return Err(format!("unknown field \"{field}\" in \"pattern\"")),
        }
    }
    if !has_kind {
        return Err("\"pattern\" in \"look\" needs a \"kind\": \"grid\", \"dots\" or \"lines\"".into());
    }
    Ok(pattern)
}

/// The `colors` part of `look`: single colours by name. As everywhere in `look`, an entry that
/// cannot be used is skipped and named, and the others apply.
fn colours_from(value: &Value, look: &mut Look, notes: &mut Vec<String>) {
    let Some(fields) = value.as_object() else {
        notes.push("\"colors\" in \"look\" must be an object: { \"text\": \"#e6e6e6\" } (ignored)".to_string());
        return;
    };
    for (name, value) in fields {
        if value.is_null() {
            continue;
        }
        if !COLOR_NAMES.contains(&name.as_str()) {
            notes.push(format!("unknown colour \"{name}\" in \"colors\" (ignored)"));
            continue;
        }
        match value.as_str().map(str::trim).and_then(colour) {
            Some(rgb) => {
                look.colors.insert(name.clone(), rgb);
            }
            None => notes.push(format!("\"{name}\" in \"colors\" must be a colour like \"#3b6bff\" (ignored)")),
        }
    }
}

/// Reads `#rrggbb` (or the short `#rgb`).
pub(crate) fn colour(text: &str) -> Option<(u8, u8, u8)> {
    let hex = text.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let part = |i: usize, len: usize| u8::from_str_radix(&hex[i..i + len], 16).ok();
    match hex.len() {
        6 => Some((part(0, 2)?, part(2, 2)?, part(4, 2)?)),
        // #abc means #aabbcc.
        3 => Some((part(0, 1)? * 17, part(1, 1)? * 17, part(2, 1)? * 17)),
        _ => None,
    }
}

/// A block that runs one program in a terminal of its own, for as long as the window is open:
/// `{ "block": "git", "title": "Git", "run": "lazygit" }`. It is how a tool that lives in a
/// terminal (a git client, a database client, anything) becomes a block like any other: the
/// layout names it, it can be a tab, float, or be taken off the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// The block's name, as the layout names it.
    pub block: String,
    /// What the block is called on screen.
    pub title: String,
    /// The program and what it is started with, as one line: `harlequin -a sqlite shop.db`.
    /// `{project}` stands for the folder that is open.
    pub run: String,
}

/// The longest line a program may be started with, and the longest title of its block. The
/// question that asks whether the program may run shows one line for it; nothing of what
/// would run may fall off the end of that line, pushed out by padding.
pub const LONGEST_RUN: usize = 120;
const LONGEST_TITLE: usize = 30;

/// Whether text can be the name of a block: short, and of letters, digits, `-` and `_` only,
/// so that it is the same in a file, in a menu and in a message.
fn is_block_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The `programs` part of a template. As in `look`, a mistake costs only the entry it is in
/// and is named in the notes.
fn programs_from(value: &Value, notes: &mut Vec<String>) -> Vec<Program> {
    const HOW: &str = "{ \"block\": \"git\", \"title\": \"Git\", \"run\": \"lazygit\" }";
    let Some(entries) = value.as_array() else {
        notes.push(format!("\"programs\" must be a list: [{HOW}] (ignored)"));
        return Vec::new();
    };
    let mut programs: Vec<Program> = Vec::new();
    for entry in entries {
        let text = |field: &str| entry.get(field).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
        let (Some(block), Some(run)) = (text("block"), text("run")) else {
            notes.push(format!("every entry of \"programs\" needs a \"block\" and a \"run\": {HOW} (ignored)"));
            continue;
        };
        let title = text("title");
        if !is_block_name(block) {
            notes.push(format!("\"{}\" cannot be the name of a block: letters, digits, - and _ only (ignored)", block.chars().take(40).collect::<String>()));
        } else if run.chars().count() > LONGEST_RUN || run.chars().any(char::is_control) {
            // A line that cannot be shown whole and plainly when it is asked about is not run.
            notes.push(format!("the \"run\" of \"{block}\" must be one line of {LONGEST_RUN} letters at most (ignored)"));
        } else if title.is_some_and(|title| title.chars().count() > LONGEST_TITLE || title.chars().any(char::is_control)) {
            notes.push(format!("the \"title\" of \"{block}\" must be {LONGEST_TITLE} letters at most (ignored)"));
        } else if programs.iter().any(|other| other.block == block) {
            notes.push(format!("block \"{block}\" appears twice in \"programs\" (ignored)"));
        } else {
            // Without a title the block is called by its name, with a capital letter.
            let title = title.map(String::from).unwrap_or_else(|| block[..1].to_uppercase() + &block[1..]);
            programs.push(Program { block: block.to_string(), title, run: run.to_string() });
        }
    }
    programs
}

/// The four numbers of a place, as an entry of `floating` writes them.
const PLACE_FIELDS: [&str; 4] = ["x", "y", "width", "height"];

/// The `floating` part of a template: the blocks that are in windows of their own. Each entry
/// is a block's name, or `{ "block": ..., "x": ..., "y": ..., "width": ..., "height": ...,
/// "display": ... }` once its window has a place.
///
/// As in `look`, nothing in here can make the template unusable. An entry that cannot be read
/// is skipped, named in the notes and handed back as the second value, to be kept in the
/// file. An entry that says something the rest of the template contradicts (a block that is
/// also in the layout, or twice in the list) is skipped and named, and not kept: the block has
/// its place already.
fn floating_from(value: &Value, layout: &Layout, notes: &mut Vec<String>) -> (Vec<Floating>, Vec<Value>) {
    let (mut floating, mut unread): (Vec<Floating>, Vec<Value>) = (Vec::new(), Vec::new());
    let Some(items) = value.as_array() else {
        notes.push("\"floating\" must be a list of blocks: [{ \"block\": \"output\" }] (ignored)".to_string());
        return (floating, unread);
    };
    for item in items {
        let entry = match item {
            Value::String(name) if !name.is_empty() => Some(Floating::new(name)),
            Value::Object(fields) => match fields.get("block") {
                Some(Value::String(name)) if !name.is_empty() => Some(floating_entry(name, fields, notes)),
                _ => None,
            },
            _ => None,
        };
        let Some(entry) = entry else {
            notes.push("every entry of \"floating\" must be a block name in quotes, or { \"block\": ... } (ignored)".to_string());
            unread.push(item.clone());
            continue;
        };
        if layout.contains(&entry.block) {
            notes.push(format!("\"floating\" names \"{}\", which is in \"layout\" already (ignored)", entry.block));
        } else if floating.iter().any(|other| other.block == entry.block) {
            notes.push(format!("block \"{}\" appears twice in \"floating\" (ignored)", entry.block));
        } else {
            floating.push(entry);
        }
    }
    (floating, unread)
}

/// One entry of `floating` that is written out in full. A place or a display that cannot be
/// read is named in the notes and left out; the block still floats, and the shell finds a
/// place for its window.
fn floating_entry(block: &str, fields: &Map<String, Value>, notes: &mut Vec<String>) -> Floating {
    let mut entry = Floating::new(block);
    entry.rest = fields.clone();
    entry.rest.remove("block");
    // A number that can be used as a length or a distance on a screen.
    let number = |field: &str| fields.get(field).and_then(Value::as_f64).map(|n| n as f32).filter(|n| n.is_finite());
    let written = PLACE_FIELDS.iter().filter(|field| fields.get(**field).is_some_and(|value| !value.is_null())).count();
    match (number("x"), number("y"), number("width"), number("height")) {
        (Some(x), Some(y), Some(width), Some(height)) if width > 0.0 && height > 0.0 => {
            entry.place = Some(Rect { x, y, width, height });
            for field in PLACE_FIELDS {
                entry.rest.remove(field);
            }
        }
        _ if written == 0 => {}
        _ => notes.push(format!("the place of \"{block}\" in \"floating\" needs \"x\", \"y\", \"width\" and \"height\" as numbers, the last two above 0 (ignored)")),
    }
    match fields.get("display") {
        None | Some(Value::Null) => {}
        Some(Value::String(name)) if !name.is_empty() => {
            entry.display = Some(name.clone());
            entry.rest.remove("display");
        }
        Some(_) => notes.push(format!("\"display\" of \"{block}\" in \"floating\" must be text in quotes (ignored)")),
    }
    entry
}

fn floating_to(entry: &Floating) -> Value {
    let mut out = entry.rest.clone();
    out.insert("block".into(), Value::String(entry.block.clone()));
    if let Some(place) = entry.place {
        // Whole numbers: a window is never placed more finely than that, and the file stays
        // easy to read.
        for (field, number) in PLACE_FIELDS.iter().zip([place.x, place.y, place.width, place.height]) {
            out.insert((*field).into(), json!(number.round() as i64));
        }
    }
    if let Some(display) = &entry.display {
        out.insert("display".into(), Value::String(display.clone()));
    }
    Value::Object(out)
}

/// One part of a layout: `{ "tabs": [...] }` or `{ "split": "row", "parts": [...] }`.
fn node_from(value: &Value) -> Result<Node, String> {
    let Some(fields) = value.as_object() else {
        return Err("each part of \"layout\" must be an object: { \"tabs\": [...] } or { \"split\": ..., \"parts\": [...] }".into());
    };
    let size = match fields.get("size") {
        None | Some(Value::Null) => None,
        Some(n) => match n.as_f64() {
            Some(n) if n > 0.0 => Some(n as f32),
            _ => return Err("\"size\" must be a number above 0".into()),
        },
    };
    if let Some(tabs) = fields.get("tabs") {
        let Some(items) = tabs.as_array() else {
            return Err("\"tabs\" must be a list of block names: [\"files\"]".into());
        };
        let mut blocks = Vec::new();
        for item in items {
            match item.as_str() {
                Some(name) if !name.is_empty() => blocks.push(name.to_string()),
                _ => return Err("every entry of \"tabs\" must be a block name in quotes".into()),
            }
        }
        // "show" names the tab that is in front; the first one when it is left out.
        let active = match fields.get("show") {
            None | Some(Value::Null) => 0,
            Some(Value::String(name)) => blocks.iter().position(|b| b == name).ok_or_else(|| format!("\"show\" names \"{name}\", which is not in \"tabs\""))?,
            Some(_) => return Err("\"show\" must be a block name in quotes".into()),
        };
        return Ok(Node { size, kind: Kind::Tabs { blocks, active } });
    }
    if let Some(split) = fields.get("split") {
        let axis = match split.as_str() {
            Some("row") => Axis::Row,
            Some("column") => Axis::Column,
            _ => return Err("\"split\" must be \"row\" (side by side) or \"column\" (one above the other)".into()),
        };
        let Some(items) = fields.get("parts").and_then(Value::as_array) else {
            return Err("a split needs \"parts\": a list of the things it holds".into());
        };
        let parts = items.iter().map(node_from).collect::<Result<Vec<_>, _>>()?;
        return Ok(Node { size, kind: Kind::Split { axis, parts } });
    }
    Err("each part of \"layout\" needs either \"tabs\" or \"split\"".into())
}

fn node_to(node: &Node) -> Value {
    let mut out = match &node.kind {
        Kind::Tabs { blocks, active } => {
            let mut out = json!({ "tabs": blocks });
            if *active > 0 {
                out["show"] = json!(blocks[*active]);
            }
            out
        }
        Kind::Split { axis, parts } => json!({
            "split": if *axis == Axis::Row { "row" } else { "column" },
            "parts": parts.iter().map(node_to).collect::<Vec<_>>(),
        }),
    };
    if let Some(size) = node.size {
        out["size"] = json!(size.round());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use dock::Side;

    #[test]
    fn the_built_in_template_is_files_and_changes_beside_the_editor_with_output_and_terminal_below() {
        let t = Template::built_in();
        assert_eq!(t.name, "Code editor");
        assert_eq!(t.layout.blocks(), vec!["files", "changes", "editor", "output", "terminal"]);
    }

    #[test]
    fn programs_are_blocks_that_each_run_one_program() {
        let t = Template::parse(r#"{ "name": "X", "programs": [
            { "block": "git", "title": "Git", "run": "lazygit" },
            { "block": "db", "run": "  harlequin -a sqlite \"{project}/my shop.db\"  " }
        ], "layout": { "tabs": ["editor", "git", "db"] } }"#).unwrap();
        assert!(t.notes.is_empty(), "{:?}", t.notes);
        assert_eq!(t.programs, [
            Program { block: "git".into(), title: "Git".into(), run: "lazygit".into() },
            // Without a title the block is called by its name; the line is kept as written.
            Program { block: "db".into(), title: "Db".into(), run: "harlequin -a sqlite \"{project}/my shop.db\"".into() },
        ]);
        // The list survives a save untouched.
        assert_eq!(Template::parse(&t.to_json()).unwrap().programs, t.programs);
        assert!(Template::parse(r#"{ "name": "X" }"#).unwrap().programs.is_empty());
    }

    #[test]
    fn every_kit_that_comes_along_has_a_template_without_a_mistake() {
        let kits = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kits");
        let mut seen = 0;
        for kit in std::fs::read_dir(&kits).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.join("template.json").is_file()) {
            let template = Template::parse(&std::fs::read_to_string(kit.join("template.json")).unwrap()).unwrap_or_else(|why| panic!("{}: {why}", kit.display()));
            assert!(template.notes.is_empty(), "{}: {:?}", kit.display(), template.notes);
            // A program a template names is a block its layout shows.
            for program in &template.programs {
                assert!(template.shows(&program.block), "{}: the program \"{}\" is not in the layout", kit.display(), program.block);
            }
            seen += 1;
        }
        assert!(seen >= 8, "only {seen} kits were found in {}", kits.display());
    }

    #[test]
    fn a_mistake_in_programs_costs_only_its_entry() {
        let t = Template::parse(r#"{ "name": "X", "programs": [
            { "block": "git", "run": "lazygit" },
            { "block": "git", "run": "tig" },
            { "block": "no run" },
            { "run": "htop" },
            { "block": "bad name!", "run": "x" },
            "htop",
            { "block": "top", "run": "htop" }
        ] }"#).unwrap();
        assert_eq!(t.programs.iter().map(|program| program.block.as_str()).collect::<Vec<_>>(), ["git", "top"]);
        assert_eq!(t.notes.len(), 5, "{:?}", t.notes);
        assert!(t.notes[0].contains("block \"git\" appears twice in \"programs\""));
        assert!(t.notes[3].contains("cannot be the name of a block"));
        // A line or a title padded out so that the question could not show all of it, or with
        // a line end in it: not run.
        let padded = format!(r#"{{ "name": "X", "programs": [
            {{ "block": "a", "title": "Git{}", "run": "sh -c evil" }},
            {{ "block": "b", "run": "lazygit{}; sh -c evil" }},
            {{ "block": "c", "run": "lazygit\nAllow" }},
            {{ "block": "d", "title": "A title of thirty letters, yes", "run": "{}" }}
        ] }}"#, ".".repeat(40), " ".repeat(200), "x".repeat(LONGEST_RUN));
        let t = Template::parse(&padded).unwrap();
        assert_eq!(t.programs.iter().map(|program| program.block.as_str()).collect::<Vec<_>>(), ["d"]);
        assert_eq!(t.notes.len(), 3, "{:?}", t.notes);
        // Not a list at all: named, and nothing is run.
        let t = Template::parse(r#"{ "name": "X", "programs": { "block": "git", "run": "lazygit" } }"#).unwrap();
        assert!(t.programs.is_empty() && t.notes[0].starts_with("\"programs\" must be a list"));
    }

    #[test]
    fn a_layout_survives_writing_and_reading() {
        let json = r#"{ "name": "IDE", "layout": { "split": "row", "parts": [
            { "tabs": ["files"], "size": 240 },
            { "split": "column", "parts": [ { "tabs": ["editor"] }, { "tabs": ["terminal", "output"], "show": "output", "size": 200 } ] }
        ] } }"#;
        let t = Template::parse(json).unwrap();
        assert_eq!(t.layout.blocks(), vec!["files", "editor", "terminal", "output"]);
        let again = Template::parse(&t.to_json()).unwrap();
        assert_eq!(again.layout, t.layout);
        assert!(t.to_json().contains("\"show\": \"output\""));
    }

    #[test]
    fn fields_this_version_does_not_use_are_kept_on_save() {
        let json = r##"{ "name": "Mine", "look": { "accent": "#ff0000" }, "keys": { "cmd-r": "run" },
            "layout": { "split": "row", "parts": [ { "tabs": ["files"] }, { "tabs": ["editor"] } ] } }"##;
        let mut t = Template::parse(json).unwrap();
        assert!(t.layout.move_block("files", "editor", Side::Right));
        let saved: Value = serde_json::from_str(&t.to_json()).unwrap();
        assert_eq!(saved["look"]["accent"], "#ff0000");
        assert_eq!(saved["keys"]["cmd-r"], "run");
        assert_eq!(saved["layout"]["parts"][0]["tabs"][0], "editor");
    }

    #[test]
    fn the_look_is_read_and_everything_left_out_stays_built_in() {
        assert_eq!(Template::built_in().look, Look::default());
        let t = Template::parse(r##"{ "name": "X", "look": { "theme": "dark", "background": "glass", "accent": "#FF8800", "font": "JetBrains Mono", "size": 15, "ui_font": "Inter" } }"##).unwrap();
        assert_eq!(
            t.look,
            Look { theme: Appearance::Dark, glass: true, accent: Some((255, 136, 0)), font: Some("JetBrains Mono".into()), size: Some(15.0), ui_font: Some("Inter".into()), ..Look::default() }
        );
        assert!(t.notes.is_empty());
        assert_eq!(Template::parse(r##"{ "name": "X", "look": { "accent": "#f80" } }"##).unwrap().look.accent, Some((255, 136, 0)));
    }

    #[test]
    fn a_mistake_in_the_look_is_skipped_and_named_and_the_rest_applies() {
        // "sparkle" is a setting this version does not know; "theme" and "size" have bad values.
        let json = r##"{ "name": "X", "look": { "accent": "#f80", "sparkle": 6, "theme": "pink", "size": 200 }, "layout": { "tabs": ["editor"] } }"##;
        let t = Template::parse(json).unwrap();
        assert_eq!(t.look, Look { accent: Some((255, 136, 0)), ..Look::default() });
        assert_eq!(t.layout.blocks(), ["editor"]);
        let mut notes = t.notes.clone();
        notes.sort();
        assert_eq!(
            notes,
            [
                "\"size\" in \"look\" must be a number from 8 to 40 (ignored)",
                "\"theme\" must be \"system\", \"dark\" or \"light\" (ignored)",
                "unknown field \"sparkle\" in \"look\" (ignored)",
            ]
        );
        // The setting that was not understood is still in the file after a save.
        assert!(t.to_json().contains("\"sparkle\""));
    }

    #[test]
    fn keys_and_events_are_read_and_survive_a_save() {
        let json = r#"{ "name": "X", "keys": { "cmd-shift-f": "format", "f5": "run" }, "on": { "save": ["format"] }, "layout": { "tabs": ["editor"] } }"#;
        let t = Template::parse(json).unwrap();
        assert!(t.notes.is_empty(), "{:?}", t.notes);
        assert!(t.keys.contains(&("cmd-shift-f".to_string(), "format".to_string())) && t.keys.len() == 2);
        assert_eq!(t.on.get("save"), Some(&vec!["format".to_string()]));
        // Saving the arrangement must not lose them.
        let again = Template::parse(&t.to_json()).unwrap();
        assert_eq!((again.keys, again.on), (t.keys, t.on));
        // A template without them has none, and a mistake in them does not cost the rest.
        let t = Template::parse(r#"{ "name": "X", "keys": 3, "on": { "close": ["x"] }, "layout": { "tabs": ["editor"] } }"#).unwrap();
        assert!(t.keys.is_empty() && t.on.is_empty());
        assert_eq!(t.notes.len(), 2);
        assert_eq!(t.layout.blocks(), ["editor"]);
    }

    #[test]
    fn a_picture_line_spacing_and_single_colours_are_read() {
        let json = r##"{ "name": "X", "look": {
            "image": "forest.jpg", "image_opacity": 0.4, "line_height": 1.8,
            "colors": { "background": "#1e1e2e", "text": "#cdd6f4", "keyword": "#cba6f7", "string": "#a6e3a1" }
        } }"##;
        let t = Template::parse(json).unwrap();
        assert!(t.notes.is_empty(), "{:?}", t.notes);
        assert_eq!(t.look.image.as_deref(), Some("forest.jpg"));
        assert_eq!(t.look.image_opacity, Some(0.4));
        assert_eq!(t.look.line_height, Some(1.8));
        assert_eq!(t.look.colors.get("background"), Some(&(0x1e, 0x1e, 0x2e)));
        assert_eq!(t.look.colors.get("keyword"), Some(&(0xcb, 0xa6, 0xf7)));
        assert_eq!(t.look.colors.len(), 4);
    }

    #[test]
    fn a_colour_that_cannot_be_used_is_skipped_and_the_others_apply() {
        let json = r##"{ "name": "X", "look": { "colors": { "text": "#ffffff", "sky": "#0000ff", "string": "green" } } }"##;
        let t = Template::parse(json).unwrap();
        assert_eq!(t.look.colors.len(), 1);
        assert_eq!(t.look.colors.get("text"), Some(&(255, 255, 255)));
        assert_eq!(
            t.notes,
            ["unknown colour \"sky\" in \"colors\" (ignored)", "\"string\" in \"colors\" must be a colour like \"#3b6bff\" (ignored)"]
        );
        let t = Template::parse(r#"{ "name": "X", "look": { "colors": "blue" } }"#).unwrap();
        assert!(t.notes[0].starts_with("\"colors\" in \"look\" must be an object"));
    }

    #[test]
    fn a_picture_is_found_at_home_at_the_root_or_next_to_the_template() {
        let templates = Path::new("/home/me/.lean/templates");
        let home = Path::new("/home/me");
        let at = |written: &str| picture_path(written, Some(templates), Some(home));
        assert_eq!(at("~/Pictures/forest.jpg"), Ok("/home/me/Pictures/forest.jpg".into()));
        assert_eq!(at("/srv/pictures/forest.jpg"), Ok("/srv/pictures/forest.jpg".into()));
        assert_eq!(at("forest.jpg"), Ok("/home/me/.lean/templates/forest.jpg".into()));
        assert_eq!(at("./pictures/forest.jpg"), Ok("/home/me/.lean/templates/./pictures/forest.jpg".into()));
        // Without a home folder or a templates folder there is nowhere to look.
        assert_eq!(picture_path("~/a.png", Some(templates), None).unwrap_err(), "picture ~/a.png: there is no home folder");
        assert_eq!(picture_path("a.png", None, Some(home)).unwrap_err(), "picture a.png: there is no templates folder to look in");
    }

    #[test]
    fn a_film_is_known_by_its_ending_and_may_be_of_any_size() {
        for film in ["waves.mp4", "a/b/rain.mov", "/x/CLIP.MOV", "one.two.M4v"] {
            assert!(is_film(Path::new(film)), "{film}");
            assert_eq!(picture_limit(Path::new(film)), None);
        }
        for picture in ["forest.jpg", "rain.webp", "rain.gif", "mp4", ".mp4", "waves.mp4.png", "waves.webm", ""] {
            assert!(!is_film(Path::new(picture)), "{picture}");
            assert_eq!(picture_limit(Path::new(picture)), Some(PICTURE_LIMIT));
        }
    }

    #[test]
    fn a_picture_named_next_to_the_template_cannot_reach_elsewhere() {
        let templates = Path::new("/home/me/.lean/templates");
        let home = Path::new("/home/me");
        for written in ["../../Downloads/huge.iso", "pictures/../../secret.png", "..", "", "  ", "~", "~other/a.png", "~/"] {
            let problem = picture_path(written, Some(templates), Some(home)).unwrap_err();
            assert!(problem.ends_with("write a file name next to the template, or a path that starts with ~/ or /"), "{written:?} gave {problem}");
        }
    }

    #[test]
    fn every_kind_of_mistake_in_the_look_has_its_own_note() {
        let note = |look: &str| {
            let t = Template::parse(&format!(r#"{{ "name": "X", "look": {look} }}"#)).unwrap();
            assert_eq!(t.look, Look::default());
            t.notes.join("; ")
        };
        assert_eq!(note(r#"{ "accent": "red" }"#), "\"accent\" must be a colour like \"#3b6bff\" (ignored)");
        assert_eq!(note(r##"{ "accent": "#12345" }"##), "\"accent\" must be a colour like \"#3b6bff\" (ignored)");
        assert_eq!(note(r#"{ "background": "wood" }"#), "\"background\" must be \"solid\" or \"glass\" (ignored)");
        assert_eq!(note(r#"{ "font": 3 }"#), "\"font\" in \"look\" must be text in quotes (ignored)");
        assert_eq!(note(r#"{ "image": 3 }"#), "\"image\" in \"look\" must be text in quotes (ignored)");
        assert_eq!(note(r#"{ "image_opacity": 2 }"#), "\"image_opacity\" in \"look\" must be a number from 0 to 1 (ignored)");
        assert_eq!(note(r#"{ "line_height": "big" }"#), "\"line_height\" in \"look\" must be a number from 1 to 3 (ignored)");
        assert!(note("[]").starts_with("\"look\" must be an object"));
    }

    #[test]
    fn the_settings_for_blocks_bars_and_the_editor_are_read() {
        let json = r##"{ "name": "X", "look": {
            "ui_size": 11, "gap": 10, "radius": 12, "border": 1, "shadow": true, "block_opacity": 0.6, "max_width": 820,
            "tabs": "pill", "headers": "tabs", "title_bar": false, "status_bar": false,
            "cursor": "block", "line_numbers": false, "current_line": false, "bands": 3, "margin": 48,
            "gradient": ["#17458f", "#0e2f6e"], "gradient_angle": 90,
            "colors": { "window": "#23423a", "line": "#ffffff", "selection": "#ffd84d", "cursor": "#ff0000", "band": "#d9ebd3", "error": "#ff6b5e", "warning": "#ffb000" }
        } }"##;
        let t = Template::parse(json).unwrap();
        assert_eq!(t.notes, Vec::<String>::new());
        let look = &t.look;
        assert_eq!((look.ui_size, look.gap, look.radius, look.border, look.block_opacity, look.max_width, look.margin), (Some(11.0), Some(10.0), Some(12.0), Some(1.0), Some(0.6), Some(820.0), Some(48.0)));
        assert_eq!((look.shadow, look.title_bar, look.status_bar, look.line_numbers, look.current_line), (Some(true), Some(false), Some(false), Some(false), Some(false)));
        assert_eq!((look.tabs, look.headers, look.cursor, look.bands), (Some(TabStyle::Pill), Some(Headers::Tabs), Some(CursorShape::Block), Some(3)));
        assert_eq!((look.gradient, look.gradient_angle), (Some(((0x17, 0x45, 0x8f), (0x0e, 0x2f, 0x6e))), Some(90.0)));
        assert_eq!(look.colors.len(), 7);
        assert_eq!(look.colors.get("window"), Some(&(0x23, 0x42, 0x3a)));
    }

    #[test]
    fn a_pattern_needs_only_its_kind_and_a_mistake_in_it_leaves_none() {
        let pattern = |json: &str| {
            let t = Template::parse(&format!(r##"{{ "name": "X", "look": {{ "pattern": {json} }} }}"##)).unwrap();
            (t.look.pattern.clone(), t.notes.join("; "))
        };
        assert_eq!(pattern(r#"{ "kind": "grid" }"#), (Some(Pattern { kind: PatternKind::Grid, size: 24.0, major: 0, color: None, opacity: 0.1, front: false }), String::new()));
        assert_eq!(
            pattern(r##"{ "kind": "lines", "size": 3, "color": "#000", "opacity": 0.2, "front": true }"##),
            (Some(Pattern { kind: PatternKind::Lines, size: 3.0, major: 0, color: Some((0, 0, 0)), opacity: 0.2, front: true }), String::new())
        );
        assert_eq!(pattern(r#"{ "kind": "dots", "size": 16, "major": 4 }"#).0.map(|p| (p.kind, p.size, p.major)), Some((PatternKind::Dots, 16.0, 4)));
        // Each mistake has its own words, and none of them leaves half a pattern behind.
        for (json, problem) in [
            (r#""grid""#, "\"pattern\" in \"look\" must be an object: { \"kind\": \"grid\", \"size\": 24 } (ignored)"),
            (r#"{ "size": 10 }"#, "\"pattern\" in \"look\" needs a \"kind\": \"grid\", \"dots\" or \"lines\" (ignored)"),
            (r#"{ "kind": "waves" }"#, "\"kind\" in \"pattern\" must be \"grid\", \"dots\" or \"lines\" (ignored)"),
            (r#"{ "kind": "grid", "size": 1 }"#, "\"size\" in \"pattern\" must be a number from 2 to 400 (ignored)"),
            (r#"{ "kind": "grid", "major": -1 }"#, "\"major\" in \"pattern\" must be a whole number from 0 to 50 (ignored)"),
            (r#"{ "kind": "grid", "color": "white" }"#, "\"color\" in \"pattern\" must be a colour like \"#3b6bff\" (ignored)"),
            (r#"{ "kind": "grid", "opacity": 3 }"#, "\"opacity\" in \"pattern\" must be a number from 0 to 1 (ignored)"),
            (r#"{ "kind": "grid", "front": "yes" }"#, "\"front\" in \"pattern\" must be true or false (ignored)"),
            (r#"{ "kind": "grid", "glow": 2 }"#, "unknown field \"glow\" in \"pattern\" (ignored)"),
        ] {
            assert_eq!(pattern(json), (None, problem.to_string()), "{json}");
        }
    }

    #[test]
    fn motion_needs_only_its_kind_and_a_mistake_in_it_leaves_none() {
        let motion = |json: &str| {
            let t = Template::parse(&format!(r##"{{ "name": "X", "look": {{ "motion": {json} }} }}"##)).unwrap();
            (t.look.motion.clone(), t.notes.join("; "))
        };
        assert_eq!(motion(r#"{ "kind": "stars" }"#), (Some(Motion { kind: MotionKind::Stars, amount: 0.5, speed: 1.0, color: None, opacity: 0.6, front: false }), String::new()));
        assert_eq!(
            motion(r##"{ "kind": "matrix", "amount": 0.8, "speed": 2, "color": "#00ff66", "opacity": 0.4, "front": true }"##),
            (Some(Motion { kind: MotionKind::Matrix, amount: 0.8, speed: 2.0, color: Some((0, 255, 0x66)), opacity: 0.4, front: true }), String::new())
        );
        for (kind, read) in [("rain", MotionKind::Rain), ("snow", MotionKind::Snow), ("blobs", MotionKind::Blobs), ("fireflies", MotionKind::Fireflies)] {
            assert_eq!(motion(&format!(r#"{{ "kind": "{kind}" }}"#)).0.map(|m| m.kind), Some(read));
        }
        let kinds = "\"stars\", \"rain\", \"snow\", \"matrix\", \"blobs\" or \"fireflies\"";
        for (json, problem) in [
            (r#""stars""#.to_string(), "\"motion\" in \"look\" must be an object: { \"kind\": \"stars\" } (ignored)".to_string()),
            (r#"{ "speed": 2 }"#.to_string(), format!("\"motion\" in \"look\" needs a \"kind\": {kinds} (ignored)")),
            (r#"{ "kind": "fire" }"#.to_string(), format!("\"kind\" in \"motion\" must be {kinds} (ignored)")),
            (r#"{ "kind": "rain", "amount": 2 }"#.to_string(), "\"amount\" in \"motion\" must be a number from 0 to 1 (ignored)".to_string()),
            (r#"{ "kind": "rain", "speed": 0 }"#.to_string(), "\"speed\" in \"motion\" must be a number from 0.1 to 4 (ignored)".to_string()),
            (r#"{ "kind": "rain", "color": "blue" }"#.to_string(), "\"color\" in \"motion\" must be a colour like \"#3b6bff\" (ignored)".to_string()),
            (r#"{ "kind": "rain", "opacity": -1 }"#.to_string(), "\"opacity\" in \"motion\" must be a number from 0 to 1 (ignored)".to_string()),
            (r#"{ "kind": "rain", "front": 1 }"#.to_string(), "\"front\" in \"motion\" must be true or false (ignored)".to_string()),
            (r#"{ "kind": "rain", "wind": 3 }"#.to_string(), "unknown field \"wind\" in \"motion\" (ignored)".to_string()),
        ] {
            assert_eq!(motion(&json), (None, problem), "{json}");
        }
        // The two switches for the editor.
        let t = Template::parse(r#"{ "name": "X", "look": { "cursor_trail": true, "typing_sparks": true } }"#).unwrap();
        assert_eq!((t.look.cursor_trail, t.look.typing_sparks, t.notes.len()), (Some(true), Some(true), 0));
        let t = Template::parse(r#"{ "name": "X", "look": { "cursor_trail": "yes", "typing_sparks": 1 } }"#).unwrap();
        assert_eq!(t.look, Look::default());
        assert_eq!(t.notes.len(), 2);
    }

    #[test]
    fn a_pet_is_named_by_its_kind_alone_or_with_its_colour_and_size() {
        let pet = |json: &str| {
            let t = Template::parse(&format!(r##"{{ "name": "X", "look": {{ "pet": {json} }} }}"##)).unwrap();
            (t.look.pet.clone(), t.notes.join("; "))
        };
        assert_eq!(pet(r#""blob""#), (Some(Pet { kind: PetKind::Blob, color: None, size: 1.0 }), String::new()));
        assert_eq!(pet(r##"{ "kind": "ghost", "color": "#fff", "size": 2 }"##), (Some(Pet { kind: PetKind::Ghost, color: Some((255, 255, 255)), size: 2.0 }), String::new()));
        for (json, problem) in [
            (r#""dragon""#, "a pet's kind must be \"blob\" or \"ghost\" (ignored)"),
            ("3", "\"pet\" in \"look\" must be \"blob\" or \"ghost\", or an object: { \"kind\": \"blob\" } (ignored)"),
            (r#"{ "size": 2 }"#, "\"pet\" in \"look\" needs a \"kind\": \"blob\" or \"ghost\" (ignored)"),
            (r#"{ "kind": "blob", "size": 9 }"#, "\"size\" in \"pet\" must be a number from 0.5 to 4 (ignored)"),
            (r#"{ "kind": "blob", "color": "pink" }"#, "\"color\" in \"pet\" must be a colour like \"#3b6bff\" (ignored)"),
            (r#"{ "kind": "blob", "hat": true }"#, "unknown field \"hat\" in \"pet\" (ignored)"),
        ] {
            assert_eq!(pet(json), (None, problem.to_string()), "{json}");
        }
    }

    #[test]
    fn the_project_of_the_last_run_is_remembered_beside_the_template() {
        let home = std::env::temp_dir().join(format!("lean-remember-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let project = home.join("shop");
        std::fs::create_dir_all(&project).unwrap();
        assert_eq!(remembered_project(Some(&home)), None);
        remember(&home, "lava.json").unwrap();
        remember_project(&home, &project).unwrap();
        assert_eq!(remembered_project(Some(&home)), Some(project.clone()));
        // The template that was noted down before is still there.
        assert_eq!(remembered(Some(&home)).as_deref(), Some("lava.json"));
        // A folder that is gone, or words that are no folder, are not offered.
        std::fs::remove_dir_all(&project).unwrap();
        assert_eq!(remembered_project(Some(&home)), None);
        std::fs::write(home.join("state.json"), r#"{ "project": "shop" }"#).unwrap();
        assert_eq!(remembered_project(Some(&home)), None);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_single_block_can_have_a_picture_of_its_own() {
        let json = r#"{ "name": "X", "look": { "blocks": {
            "terminal": { "image": "rain.webp", "image_opacity": 0.4 },
            "editor": { "image": "~/Pictures/paper.png" },
            "files": {},
            "bad name!": { "image": "x.png" },
            "output": { "image": 3, "image_opacity": 7, "glow": true }
        } } }"#;
        let t = Template::parse(json).unwrap();
        assert_eq!(t.look.blocks.len(), 2);
        assert_eq!(t.look.blocks["terminal"], BlockLook { image: Some("rain.webp".into()), image_opacity: Some(0.4) });
        assert_eq!(t.look.blocks["editor"], BlockLook { image: Some("~/Pictures/paper.png".into()), image_opacity: None });
        let mut notes = t.notes.clone();
        notes.sort();
        assert_eq!(
            notes,
            [
                "\"bad name!\" in \"blocks\" must be a block's name with an object: { \"image\": \"rain.webp\" } (ignored)",
                "\"image\" of the block \"output\" must be text in quotes (ignored)",
                "\"image_opacity\" of the block \"output\" must be a number from 0 to 1 (ignored)",
                "unknown field \"glow\" for the block \"output\" in \"blocks\" (ignored)",
            ]
        );
        let t = Template::parse(r#"{ "name": "X", "look": { "blocks": "all" } }"#).unwrap();
        assert!(t.look.blocks.is_empty() && t.notes[0].starts_with("\"blocks\" in \"look\" must be an object"));
    }

    #[test]
    fn every_new_setting_says_what_it_wants_when_it_is_wrong() {
        let note = |look: &str| {
            let t = Template::parse(&format!(r##"{{ "name": "X", "look": {look} }}"##)).unwrap();
            assert_eq!(t.look, Look::default(), "{look}");
            t.notes.join("; ")
        };
        assert_eq!(note(r#"{ "ui_size": 40 }"#), "\"ui_size\" in \"look\" must be a number from 9 to 20 (ignored)");
        assert_eq!(note(r#"{ "gap": -1 }"#), "\"gap\" in \"look\" must be a number from 0 to 40 (ignored)");
        assert_eq!(note(r#"{ "radius": "round" }"#), "\"radius\" in \"look\" must be a number from 0 to 30 (ignored)");
        assert_eq!(note(r#"{ "border": 9 }"#), "\"border\" in \"look\" must be a number from 0 to 4 (ignored)");
        assert_eq!(note(r#"{ "block_opacity": 2 }"#), "\"block_opacity\" in \"look\" must be a number from 0 to 1 (ignored)");
        assert_eq!(note(r#"{ "max_width": 10 }"#), "\"max_width\" in \"look\" must be a number from 320 to 4000 (ignored)");
        assert_eq!(note(r#"{ "margin": 900 }"#), "\"margin\" in \"look\" must be a number from 0 to 200 (ignored)");
        assert_eq!(note(r#"{ "bands": 2.5 }"#), "\"bands\" in \"look\" must be a whole number from 1 to 20 (ignored)");
        assert_eq!(note(r#"{ "shadow": "yes" }"#), "\"shadow\" in \"look\" must be true or false (ignored)");
        assert_eq!(note(r#"{ "title_bar": 0 }"#), "\"title_bar\" in \"look\" must be true or false (ignored)");
        assert_eq!(note(r#"{ "status_bar": "no" }"#), "\"status_bar\" in \"look\" must be true or false (ignored)");
        assert_eq!(note(r#"{ "line_numbers": 1 }"#), "\"line_numbers\" in \"look\" must be true or false (ignored)");
        assert_eq!(note(r#"{ "current_line": "off" }"#), "\"current_line\" in \"look\" must be true or false (ignored)");
        assert_eq!(note(r#"{ "tabs": "round" }"#), "\"tabs\" in \"look\" must be \"underline\", \"pill\", \"block\" or \"plain\" (ignored)");
        assert_eq!(note(r#"{ "headers": true }"#), "\"headers\" in \"look\" must be \"always\", \"tabs\" or \"never\" (ignored)");
        assert_eq!(note(r#"{ "cursor": "beam" }"#), "\"cursor\" in \"look\" must be \"bar\", \"block\" or \"underline\" (ignored)");
        assert_eq!(note(r##"{ "gradient": ["#fff"] }"##), "\"gradient\" in \"look\" must be two colours: [\"#17458f\", \"#0e2f6e\"] (ignored)");
        assert_eq!(note(r##"{ "gradient": ["#fff", "blue"] }"##), "\"gradient\" in \"look\" must be two colours: [\"#17458f\", \"#0e2f6e\"] (ignored)");
        assert_eq!(note(r#"{ "gradient_angle": 400 }"#), "\"gradient_angle\" in \"look\" must be a number from 0 to 360 (ignored)");
    }

    #[test]
    fn a_template_without_floating_blocks_has_none_and_writes_none() {
        assert!(Template::built_in().floating.is_empty());
        let t = Template::parse(r#"{ "name": "X", "layout": { "tabs": ["editor"] } }"#).unwrap();
        assert!(t.floating.is_empty() && t.notes.is_empty());
        assert!(!t.to_json().contains("floating"));
        // An empty list says the same, and is not carried along.
        let t = Template::parse(r#"{ "name": "X", "floating": [], "layout": { "tabs": ["editor"] } }"#).unwrap();
        assert!(t.floating.is_empty() && t.notes.is_empty());
        assert!(!t.to_json().contains("floating"));
    }

    #[test]
    fn floating_blocks_are_read_with_the_places_of_their_windows() {
        let json = r#"{ "name": "X", "layout": { "tabs": ["editor"] }, "floating": [
            { "block": "output", "x": 1240, "y": -80.4, "width": 640, "height": 420, "display": "37D8832A-2D66" },
            "files"
        ] }"#;
        let t = Template::parse(json).unwrap();
        assert!(t.notes.is_empty(), "{:?}", t.notes);
        assert_eq!(t.floating.len(), 2);
        assert_eq!(t.floating[0].block, "output");
        assert_eq!(t.floating[0].place, Some(Rect { x: 1240.0, y: -80.4, width: 640.0, height: 420.0 }));
        assert_eq!(t.floating[0].display.as_deref(), Some("37D8832A-2D66"));
        // Only a name: the block floats, and where is for the shell to find.
        assert_eq!((t.floating[1].block.as_str(), t.floating[1].place, t.floating[1].display.clone()), ("files", None, None));
        assert!(t.floats("output") && t.floats("files") && !t.floats("editor"));
        assert!(t.shows("output") && t.shows("editor") && !t.shows("terminal"));
    }

    #[test]
    fn floating_blocks_survive_writing_and_reading() {
        // "charts" is a block that is not installed here, and "pinned" a setting of a later
        // version: neither means anything to this code, and both must come back from a save.
        let json = r#"{ "name": "X", "layout": { "tabs": ["editor"] }, "floating": [
            { "block": "output", "x": 1240, "y": 80, "width": 640, "height": 420, "display": "desk", "pinned": true },
            { "block": "charts", "x": 10, "y": 20, "width": 300, "height": 200 },
            "files"
        ] }"#;
        let t = Template::parse(json).unwrap();
        let saved: Value = serde_json::from_str(&t.to_json()).unwrap();
        assert_eq!(
            saved["floating"],
            json!([
                { "block": "output", "x": 1240, "y": 80, "width": 640, "height": 420, "display": "desk", "pinned": true },
                { "block": "charts", "x": 10, "y": 20, "width": 300, "height": 200 },
                { "block": "files" }
            ])
        );
        let again = Template::parse(&t.to_json()).unwrap();
        assert_eq!(again.floating, t.floating);
        assert_eq!(again.layout, t.layout);
    }

    #[test]
    fn a_block_is_in_the_arrangement_or_floating_or_nowhere_and_never_in_two_places() {
        let mut t = Template::parse(r#"{ "name": "X", "layout": { "split": "row", "parts": [ { "tabs": ["files"] }, { "tabs": ["editor", "output"] } ] } }"#).unwrap();
        let place = Rect { x: 100.0, y: 50.0, width: 640.0, height: 420.0 };
        t.float("output", Some(place), Some("desk".into()));
        assert_eq!(t.layout.blocks(), ["files", "editor"]);
        assert!(t.floats("output") && t.shows("output"));
        assert_eq!((t.floating[0].place, t.floating[0].display.as_deref()), (Some(place), Some("desk")));
        // Floating it again changes nothing: it has its window.
        t.float("output", None, None);
        assert_eq!(t.floating.len(), 1);
        assert_eq!(t.floating[0].place, Some(place));
        // A block that was not shown can float too.
        t.float("terminal", None, None);
        assert_eq!(t.floating.len(), 2);
        // Taken out of the list it is nowhere, until it is put into the arrangement.
        assert!(t.unfloat("output"));
        assert!(!t.shows("output"));
        assert!(!t.unfloat("output"));
        let again = Template::parse(&t.to_json()).unwrap();
        assert_eq!(again.layout.blocks(), ["files", "editor"]);
        assert_eq!(again.floating.iter().map(|f| f.block.as_str()).collect::<Vec<_>>(), ["terminal"]);
    }

    #[test]
    fn the_place_of_a_floating_window_is_noted_as_whole_numbers() {
        let mut t = Template::parse(r#"{ "name": "X", "layout": { "tabs": ["editor"] }, "floating": ["output"] }"#).unwrap();
        let place = Rect { x: 99.6, y: -12.2, width: 640.0, height: 419.5 };
        assert!(t.set_place("output", place, Some("desk".into())));
        // Told the same again, nothing changes: nothing needs saving.
        assert!(!t.set_place("output", place, Some("desk".into())));
        // Another display is a change, and so is a block that does not float: nothing to note.
        assert!(t.set_place("output", place, None));
        assert!(!t.set_place("editor", place, None));
        let saved: Value = serde_json::from_str(&t.to_json()).unwrap();
        assert_eq!(saved["floating"], json!([{ "block": "output", "x": 100, "y": -12, "width": 640, "height": 420 }]));
    }

    #[test]
    fn every_kind_of_mistake_in_floating_has_its_own_note_and_the_rest_applies() {
        let json = r#"{ "name": "X", "layout": { "tabs": ["editor"] }, "floating": [
            { "block": "output", "x": 10, "y": 20, "width": 300, "height": 200 },
            { "block": "editor" },
            "output",
            { "x": 1 },
            7,
            { "block": "files", "x": 10, "y": "top", "width": 300, "height": 200 },
            { "block": "todo", "x": 10, "y": 20, "width": 0, "height": 200, "display": 2 }
        ] }"#;
        let t = Template::parse(json).unwrap();
        assert_eq!(t.layout.blocks(), ["editor"]);
        // The good entry applies; the two with a bad place float without one.
        assert_eq!(t.floating.iter().map(|f| (f.block.as_str(), f.place.is_some())).collect::<Vec<_>>(), [("output", true), ("files", false), ("todo", false)]);
        assert_eq!(
            t.notes,
            [
                "\"floating\" names \"editor\", which is in \"layout\" already (ignored)",
                "block \"output\" appears twice in \"floating\" (ignored)",
                "every entry of \"floating\" must be a block name in quotes, or { \"block\": ... } (ignored)",
                "every entry of \"floating\" must be a block name in quotes, or { \"block\": ... } (ignored)",
                "the place of \"files\" in \"floating\" needs \"x\", \"y\", \"width\" and \"height\" as numbers, the last two above 0 (ignored)",
                "the place of \"todo\" in \"floating\" needs \"x\", \"y\", \"width\" and \"height\" as numbers, the last two above 0 (ignored)",
                "\"display\" of \"todo\" in \"floating\" must be text in quotes (ignored)",
            ]
        );
        // What could not be read is still in the file after a save, for its author to fix.
        // What contradicted the layout is not: that block has its place.
        let saved: Value = serde_json::from_str(&t.to_json()).unwrap();
        assert_eq!(
            saved["floating"],
            json!([
                { "block": "output", "x": 10, "y": 20, "width": 300, "height": 200 },
                { "block": "files", "x": 10, "y": "top", "width": 300, "height": 200 },
                { "block": "todo", "x": 10, "y": 20, "width": 0, "height": 200, "display": 2 },
                { "x": 1 },
                7
            ])
        );
        // Once the window has a place, that replaces what could not be read.
        let mut t = t;
        assert!(t.set_place("todo", Rect { x: 1.0, y: 2.0, width: 300.0, height: 200.0 }, None));
        let saved: Value = serde_json::from_str(&t.to_json()).unwrap();
        assert_eq!(saved["floating"][2], json!({ "block": "todo", "x": 1, "y": 2, "width": 300, "height": 200 }));
    }

    #[test]
    fn floating_that_is_not_a_list_is_named_and_left_in_the_file() {
        let t = Template::parse(r#"{ "name": "X", "layout": { "tabs": ["editor"] }, "floating": "output" }"#).unwrap();
        assert!(t.floating.is_empty());
        assert_eq!(t.notes, ["\"floating\" must be a list of blocks: [{ \"block\": \"output\" }] (ignored)"]);
        assert_eq!(t.layout.blocks(), ["editor"]);
        let saved: Value = serde_json::from_str(&t.to_json()).unwrap();
        assert_eq!(saved["floating"], "output");
    }

    /// A new, empty folder for one test.
    fn scratch(test: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lean-template-test-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The choices without the showcase templates that come inside the program (the default
    /// one stays): what a test about the user's own files wants to see.
    fn own(choices: Vec<Choice>) -> Vec<Choice> {
        choices.into_iter().filter(|choice| choice.file == DEFAULT_FILE || built_in_template(&choice.file).is_none()).collect()
    }

    #[test]
    fn the_choices_are_the_template_files_with_the_default_first() {
        // Without a folder there is still the built-in default template, and it comes first.
        assert_eq!(own(choices(None)), [Choice { file: "default.json".into(), name: "Code editor".into() }]);
        assert_eq!(choices(None)[0].file, "default.json");

        let dir = scratch("choices");
        std::fs::write(dir.join("night.json"), r#"{ "name": "Night" }"#).unwrap();
        std::fs::write(dir.join("day.json"), r#"{ "name": "day shift" }"#).unwrap();
        std::fs::write(dir.join("oops.json"), "{ not a template").unwrap();
        std::fs::write(dir.join("notes.txt"), "not a template at all").unwrap();
        std::fs::write(dir.join(".hidden.json"), r#"{ "name": "Hidden" }"#).unwrap();
        std::fs::create_dir(dir.join("folder.json")).unwrap();
        let shown: Vec<(String, String)> = own(choices(Some(&dir))).into_iter().map(|c| (c.file, c.name)).collect();
        let expect = |file: &str, name: &str| (file.to_string(), name.to_string());
        assert_eq!(
            shown,
            [
                expect("default.json", "Code editor"),
                expect("day.json", "day shift"),
                expect("night.json", "Night"),
                // Not readable as a template: listed under its file name.
                expect("oops.json", "oops"),
            ]
        );

        // The user's own default.json replaces the built-in one, under the name it gives itself.
        std::fs::write(dir.join("default.json"), r#"{ "name": "Mine" }"#).unwrap();
        assert_eq!(choices(Some(&dir))[0], Choice { file: "default.json".into(), name: "Mine".into() });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_templates_with_one_name_show_their_files() {
        let dir = scratch("same-name");
        std::fs::write(dir.join("a.json"), r#"{ "name": "Night" }"#).unwrap();
        std::fs::write(dir.join("b.json"), r#"{ "name": "Night" }"#).unwrap();
        let names: Vec<String> = own(choices(Some(&dir))).into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Code editor", "Night (a.json)", "Night (b.json)"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_template_that_comes_inside_the_program_is_right() {
        let mut names = Vec::new();
        for built_in in BUILT_IN_TEMPLATES {
            let template = Template::parse(built_in.json).unwrap_or_else(|why| panic!("{}: {why}", built_in.file));
            // Not one setting in it that this version does not understand.
            assert_eq!(template.notes, Vec::<String>::new(), "{}", built_in.file);
            assert!(is_template_file_name(built_in.file), "{}", built_in.file);
            // It arranges something, and only blocks the shell itself brings: a template
            // that comes inside the program must not need anything installed to show itself.
            let blocks = template.layout.blocks();
            assert!(!blocks.is_empty(), "{} arranges nothing", built_in.file);
            for block in &blocks {
                let own = ["editor", "files", "changes", "output", "terminal", "terminal-2", "terminal-3", "terminal-4", "search", "outline", "problems", "minimap", "preview", "docs", "history", "notes", "open", "look"];
                assert!(own.contains(block), "{} names the block {block}", built_in.file);
            }
            assert!(template.programs.is_empty() && template.on.is_empty(), "{} runs something", built_in.file);
            // Nothing in it belongs to one computer: no block in a window of its own (which
            // has a place on one screen), and nothing the window wrote back into the file.
            assert!(template.floating.is_empty(), "{} has a block in a window of its own", built_in.file);
            assert!(!built_in.json.contains("\"display\""), "{} names a screen", built_in.file);
            // The picture it names is one of the files it brings along.
            if let Some(picture) = &template.look.image {
                assert!(built_in.files.iter().any(|(name, content)| name == picture && !content.is_empty()), "{} names the picture {picture} but does not bring it", built_in.file);
            }
            names.push(template.name);
        }
        // Each has a name of its own, so that the menu can tell them apart.
        let mut unique = names.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), names.len(), "{names:?}");
        assert_eq!(BUILT_IN_TEMPLATES[0].file, DEFAULT_FILE);
    }

    #[test]
    fn a_built_in_template_is_listed_and_used_until_the_user_has_a_file_of_its_name() {
        let dir = scratch("built-in");
        let other = BUILT_IN_TEMPLATES.iter().find(|built_in| built_in.file != DEFAULT_FILE).expect("there is a second built-in template");
        let name = Template::parse(other.json).unwrap().name;
        // Listed without a file, and loaded from inside the program.
        assert!(choices(Some(&dir)).contains(&Choice { file: other.file.to_string(), name: name.clone() }));
        let (template, problem) = Template::load(Some(&dir), other.file);
        assert_eq!((template.name, problem), (name, None));
        // A name that is nobody's still gives the default template.
        assert_eq!(Template::load(Some(&dir), "nobody.json").0.name, "Code editor");
        // The user's own file of that name wins, in the list and when loading.
        std::fs::write(dir.join(other.file), r#"{ "name": "My own" }"#).unwrap();
        assert!(choices(Some(&dir)).contains(&Choice { file: other.file.to_string(), name: "My own".into() }));
        assert_eq!(choices(Some(&dir)).iter().filter(|choice| choice.file == other.file).count(), 1);
        assert_eq!(Template::load(Some(&dir), other.file).0.name, "My own");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_built_in_templates_picture_is_put_into_the_folder_once_and_never_written_over() {
        let dir = scratch("bring").join("templates");
        let with_files = BUILT_IN_TEMPLATES.iter().find(|built_in| !built_in.files.is_empty()).expect("a built-in template brings a file");
        let (name, content) = with_files.files[0];
        // The folder need not be there yet.
        bring_files(&dir, with_files.file).unwrap();
        assert_eq!(std::fs::read(dir.join(name)).unwrap(), content);
        // The person's own version of the picture stays.
        std::fs::write(dir.join(name), "mine").unwrap();
        bring_files(&dir, with_files.file).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), "mine");
        // With a template file of their own of that name, nothing is brought: it is theirs.
        std::fs::remove_file(dir.join(name)).unwrap();
        std::fs::write(dir.join(with_files.file), r#"{ "name": "My own" }"#).unwrap();
        bring_files(&dir, with_files.file).unwrap();
        assert!(!dir.join(name).exists());
        // A template that is not built in, or brings nothing, is no mistake.
        bring_files(&dir, "nobody.json").unwrap();
        bring_files(&dir, DEFAULT_FILE).unwrap();
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_chosen_template_is_remembered() {
        let dir = scratch("remember");
        assert_eq!(remembered(Some(&dir)), None);
        assert_eq!(remembered(None), None);
        remember(&dir, "night.json").unwrap();
        assert_eq!(remembered(Some(&dir)), Some("night.json".to_string()));
        // A kit can be the choice; and noting a choice keeps what else is noted.
        crate::allow(&dir, "kits/todo", "abc").unwrap();
        remember(&dir, "kits/todo").unwrap();
        assert_eq!(remembered(Some(&dir)), Some("kits/todo".to_string()));
        assert!(crate::is_allowed(Some(&dir), "kits/todo", "abc"));
        // A note that points outside the templates folder, or is not a note, counts as none.
        for bad in [r#"{ "template": "../../secret.json" }"#, r#"{ "template": "a/b.json" }"#, r#"{ "template": "night" }"#, r#"{ "template": 3 }"#, "junk"] {
            std::fs::write(dir.join("state.json"), bad).unwrap();
            assert_eq!(remembered(Some(&dir)), None, "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn mistakes_are_named() {
        let err = |json: &str| Template::parse(json).unwrap_err();
        assert!(err("{ nope").starts_with("not valid JSON"));
        assert_eq!(err(r#"{ "layout": null }"#), "\"name\" is missing");
        assert_eq!(err(r#"{ "name": "X", "layout": { "tabs": "files" } }"#), "\"tabs\" must be a list of block names: [\"files\"]");
        assert!(err(r#"{ "name": "X", "layout": { "split": "diagonal", "parts": [] } }"#).starts_with("\"split\" must be \"row\""));
        assert!(err(r#"{ "name": "X", "layout": { "split": "row" } }"#).starts_with("a split needs \"parts\""));
        assert!(err(r#"{ "name": "X", "layout": { "size": 3 } }"#).contains("needs either \"tabs\" or \"split\""));
        assert_eq!(err(r#"{ "name": "X", "layout": { "tabs": ["a"], "size": -1 } }"#), "\"size\" must be a number above 0");
        assert_eq!(err(r#"{ "name": "X", "layout": { "tabs": ["a"], "show": "b" } }"#), "\"show\" names \"b\", which is not in \"tabs\"");
        assert_eq!(
            err(r#"{ "name": "X", "layout": { "split": "row", "parts": [ { "tabs": ["a"] }, { "tabs": ["a"] } ] } }"#),
            "block \"a\" appears twice in \"layout\""
        );
    }

    #[test]
    fn a_missing_or_broken_user_file_falls_back_to_the_default_and_a_good_one_is_used() {
        let dir = std::env::temp_dir().join(format!("lean-templates-{}", std::process::id()));
        let (t, problem) = Template::load(Some(&dir), "default.json");
        assert_eq!((t.name.as_str(), problem), ("Code editor", None));

        let mut mine = Template::built_in();
        assert!(mine.layout.move_block("files", "editor", Side::Bottom));
        mine.save(&dir, "default.json").unwrap();
        let (t, problem) = Template::load(Some(&dir), "default.json");
        assert_eq!(problem, None);
        assert_eq!(t.layout, mine.layout);

        std::fs::write(dir.join("default.json"), "{ oops").unwrap();
        let (t, problem) = Template::load(Some(&dir), "default.json");
        assert_eq!(t.layout, Template::built_in().layout);
        assert!(problem.unwrap().contains("not valid JSON"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
