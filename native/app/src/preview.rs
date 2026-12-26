//! The Preview block: the file in front as it will look.
//!
//! The text is read by the `preview` crate, which knows Markdown, JSON and tables and nothing
//! about screens; this file draws what it gives. Reading happens in the background, a moment
//! after the last key, and only while the block is drawn at all: when it is behind another
//! block or closed, typing costs nothing for it.

use crate::blocks::BlockView;
use crate::editor_area::EditorArea;
use crate::hub::{self, Note};
use crate::paths;
use crate::theme::Theme;
// The crate that reads the files, not this module of the same name.
use ::preview::Kind as FileKind;
use ::preview::inline::{self, Span};
use ::preview::json::{self, Label, Mistake, Tree, Value};
use ::preview::markdown::{self, Block, Frame, Kind, Side, Sign};
use ::preview::table::{self, Table};
use gpui::{
    AnyElement, Context, Div, Entity, FocusHandle, FontWeight, HighlightStyle, Hsla, Image, ImageFormat, InteractiveText, ListAlignment, ListHorizontalSizingBehavior, ListState, ObjectFit, RenderImage, ScrollHandle, SharedString,
    StrikethroughStyle, StyledText, Subscription, SvgRenderer, Task, TextRun, UnderlineStyle, UniformList, UniformListScrollHandle, Window, div, font, img, list, prelude::*, px, relative, uniform_list,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// How long after the last key the text is read again.
const WAIT: Duration = Duration::from_millis(200);
/// A picture file larger than this is not shown: it would take the memory of a small program.
const MOST_PICTURE_BYTES: u64 = 64 * 1024 * 1024;
/// A picture wider or higher than this cannot be handed to the graphics card in one piece.
const MOST_PICTURE_SIDE: i32 = 16_384;
/// The narrowest and the widest a column of a CSV file is drawn, in pixels.
const COLUMN: Range<f32> = 32.0..320.0;
/// A field of a CSV file is drawn up to this many characters; no column is wider.
const FIELD_CHARS: usize = 200;
/// Letters of a Markdown page are this far apart from line to line, as a share of their size.
const LEADING: f32 = 1.55;

/// Which file is to be shown.
#[derive(Clone, Debug, PartialEq)]
struct Wanted {
    path: Option<PathBuf>,
    kind: FileKind,
    /// The version of the text in the editor; 0 for a picture, which is read from disk.
    version: u64,
}

/// What the block shows.
enum Shown {
    NoFile,
    NoPreview,
    /// The file was not read yet. It takes a moment at most, so nothing is said.
    Reading,
    Page(Page),
    Picture(PathBuf),
    Json(Json),
    Grid(Grid),
}

/// A Markdown file.
struct Page {
    /// Shared with the background, where a new text is compared with it.
    blocks: Arc<Vec<Block>>,
    /// The folder the file is in: where its pictures are looked for.
    folder: PathBuf,
    /// The folder a picture must really lie in to be shown: the project, or the file's own
    /// folder when the file is not part of the project. A text must not be able to show a
    /// picture from anywhere on the disk (see `inline::inside`).
    within: PathBuf,
    list: ListState,
    /// How far each block of code is scrolled sideways, by the place of its first part. All
    /// parts of long code share one, so that they move together.
    sideways: HashMap<usize, ScrollHandle>,
}

/// A JSON file.
struct Json {
    /// The last text that was valid.
    tree: Tree,
    /// What is wrong with the text as it is now.
    mistake: Option<Mistake>,
    /// The places that are folded.
    folded: HashSet<u64>,
    /// The rows to be seen, as numbers of the tree's nodes, and which of them is the widest.
    rows: Vec<usize>,
    widest: Option<usize>,
    scroll: UniformListScrollHandle,
}

/// A CSV or TSV file.
struct Grid {
    table: Table,
    /// How wide the columns are. Measured when the table is first drawn, and again when the
    /// look changes.
    widths: Option<Vec<f32>>,
    sideways: ScrollHandle,
    scroll: UniformListScrollHandle,
}

/// What reading a text gave.
enum Read {
    /// The blocks, and which of the old ones were replaced by how many new ones.
    Page(Vec<Block>, Range<usize>, usize),
    Json(Result<Tree, Mistake>),
    Grid(Table),
}

/// A picture file: shown by itself, or named in a Markdown file.
struct Picture {
    /// What the file was like when it was read, to notice that it has changed.
    stamp: Option<(SystemTime, u64)>,
    state: PictureState,
    /// The folder the file must really lie in to be shown. None for a picture the person
    /// opened themselves; Some for a picture that a Markdown text names.
    within: Option<PathBuf>,
    /// The reading that is going on. Dropping it stops it.
    _reading: Option<Task<()>>,
}

#[derive(Clone)]
enum PictureState {
    Reading,
    Ready(ReadyPicture),
    /// Why it cannot be shown.
    Failed(String),
}

#[derive(Clone)]
struct ReadyPicture {
    image: Arc<RenderImage>,
    /// Its own size in pixels.
    width: f32,
    height: f32,
}

pub struct PreviewArea {
    /// The editor block: where the file in front is.
    editor: Entity<EditorArea>,
    wanted: Option<Wanted>,
    shown: Shown,
    /// Reading is due, after this wait. It is begun by drawing, because only a block that is
    /// on screen is drawn: that is how the block does nothing while nobody sees it.
    due: Option<Duration>,
    /// The reading that is going on or waits for its moment. A new one takes its place, and
    /// dropping it stops it.
    reading: Option<Task<()>>,
    /// A picture someone asked to open, and the file that was in front then. The editor takes
    /// only text, so a picture never becomes the file in front; the note that asks for it is
    /// all there is to go by. It holds until something changes in the editor.
    asked: Option<(PathBuf, Option<(Option<PathBuf>, u64)>)>,
    pictures: HashMap<PathBuf, Picture>,
    /// The look everything was measured in.
    look: Option<Theme>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl PreviewArea {
    pub fn new(editor: Entity<EditorArea>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![
            cx.observe(&editor, |area, _, cx| area.follow(cx)),
            cx.subscribe(&hub::hub(cx), |area, _, note: &Note, cx| match note {
                Note::OpenFile(path, _) if FileKind::of(path) == FileKind::Picture => {
                    area.asked = Some((paths::canonical(path), area.front(cx)));
                    area.follow(cx);
                }
                Note::ActiveFile(_) => {
                    area.asked = None;
                    area.follow(cx);
                }
                // Pictures are shown as they are on disk.
                Note::FileSaved(_) | Note::CommandDone => area.look_at_pictures(cx),
                _ => {}
            }),
            // Back from another program, which may have changed a picture.
            cx.observe_window_activation(window, |area, window, cx| {
                if window.is_window_active() {
                    area.look_at_pictures(cx);
                }
            }),
            // The graphics card keeps a picture until it is told that it is not needed.
            cx.on_release(|area, cx| {
                for (_, picture) in area.pictures.drain() {
                    release(picture, cx);
                }
            }),
        ];
        let mut area = Self {
            editor,
            wanted: None,
            shown: Shown::NoFile,
            due: None,
            reading: None,
            asked: None,
            pictures: HashMap::new(),
            look: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        area.follow(cx);
        area
    }

    /// The path and the text version of the file in front.
    fn front(&self, cx: &Context<Self>) -> Option<(Option<PathBuf>, u64)> {
        self.editor.read(cx).front_file(cx).map(|file| (file.path, file.version))
    }

    // ---- following the editor ----

    /// Looks which file is in front and whether its text has changed. The editor says "something
    /// changed" for every step of the cursor too; then there is nothing to do.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let front = self.front(cx);
        if self.asked.as_ref().is_some_and(|(_, then)| *then != front) {
            self.asked = None;
        }
        let wanted = match (&self.asked, front) {
            (Some((path, _)), _) => Some(Wanted { path: Some(path.clone()), kind: FileKind::Picture, version: 0 }),
            (None, Some((path, version))) => {
                let kind = path.as_deref().map_or(FileKind::Other, FileKind::of);
                let version = if kind == FileKind::Picture { 0 } else { version };
                Some(Wanted { path, kind, version })
            }
            (None, None) => None,
        };
        if wanted == self.wanted {
            return;
        }
        let same_file = matches!((&wanted, &self.wanted), (Some(new), Some(old)) if new.path == old.path && new.kind == old.kind);
        self.wanted = wanted;
        self.reading = None;
        self.due = None;
        let (path, kind) = self.wanted.as_ref().map(|wanted| (wanted.path.clone(), wanted.kind)).unzip();
        match (kind, path.flatten()) {
            (None, _) => self.shown = Shown::NoFile,
            (Some(FileKind::Other), _) | (_, None) => self.shown = Shown::NoPreview,
            (Some(FileKind::Picture), Some(path)) => self.shown = Shown::Picture(path),
            // The same file with another text: what is shown stays until the new text is read.
            _ if same_file => self.due = Some(WAIT),
            _ => {
                self.shown = Shown::Reading;
                self.due = Some(Duration::ZERO);
            }
        }
        if !same_file {
            self.keep_pictures(&HashSet::new(), cx);
        }
        cx.notify();
    }

    /// Reads the text, after a wait.
    fn read(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.reading = Some(cx.spawn(async move |area, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok(Some((text, kind, old))) = area.update(cx, |area, cx| area.what_to_read(cx)) else { return };
            // Away from the thread that draws: a large file takes a moment.
            let read = cx.background_executor().spawn(async move {
                match kind {
                    FileKind::Json => Read::Json(json::read(&text)),
                    FileKind::Table(separator) => Read::Grid(table::read(&text, separator)),
                    _ => {
                        let blocks = markdown::read(&text);
                        let (replaced, by) = difference(&old, &blocks);
                        Read::Page(blocks, replaced, by)
                    }
                }
            });
            let read = read.await;
            let _ = area.update(cx, |area, cx| area.take(read, cx));
        }));
    }

    /// The text of the file in front, its kind, and the blocks that are on the page now.
    fn what_to_read(&self, cx: &Context<Self>) -> Option<(String, FileKind, Arc<Vec<Block>>)> {
        let kind = self.wanted.as_ref()?.kind;
        let old = match &self.shown {
            Shown::Page(page) => page.blocks.clone(),
            _ => Arc::default(),
        };
        Some((self.editor.read(cx).front_text(cx)?, kind, old))
    }

    /// Shows what was read. What the person did with the block (scrolled, folded) stays.
    fn take(&mut self, read: Read, cx: &mut Context<Self>) {
        match read {
            Read::Page(blocks, replaced, by) => {
                let count = blocks.len();
                let blocks = Arc::new(blocks);
                if let Shown::Page(page) = &mut self.shown {
                    if replaced.len() == by {
                        // The same number of blocks: the page need not move at all.
                        page.list.remeasure_items(replaced);
                    } else {
                        page.list.splice(replaced, by);
                        // The places of the code have changed.
                        page.sideways.clear();
                    }
                    page.blocks = blocks;
                } else {
                    let path = self.wanted.as_ref().and_then(|wanted| wanted.path.as_deref());
                    let folder = path.and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
                    let within = self.editor.read(cx).project().filter(|project| folder.starts_with(project)).map(Path::to_path_buf).unwrap_or_else(|| folder.clone());
                    // A little more than what is in view is measured, so that scrolling is smooth.
                    self.shown = Shown::Page(Page { blocks, folder, within, list: ListState::new(count, ListAlignment::Top, px(400.)), sideways: HashMap::new() });
                }
                let needed = self.pictures_on_page();
                self.keep_pictures(&needed, cx);
            }
            Read::Json(read) => {
                if !matches!(self.shown, Shown::Json(_)) {
                    self.shown = Shown::Json(Json { tree: Tree::default(), mistake: None, folded: HashSet::new(), rows: Vec::new(), widest: None, scroll: UniformListScrollHandle::new() });
                }
                if let Shown::Json(json) = &mut self.shown {
                    match read {
                        Ok(tree) => {
                            json.tree = tree;
                            json.mistake = None;
                            json.lay_out();
                        }
                        // The tree stays: it is the last one that was valid.
                        Err(mistake) => json.mistake = Some(mistake),
                    }
                }
            }
            Read::Grid(table) => match &mut self.shown {
                Shown::Grid(grid) => {
                    grid.table = table;
                    grid.widths = None;
                }
                _ => self.shown = Shown::Grid(Grid { table, widths: None, sideways: ScrollHandle::new(), scroll: UniformListScrollHandle::new() }),
            },
        }
        cx.notify();
    }

    // ---- pictures ----

    /// The files of all pictures on the Markdown page.
    fn pictures_on_page(&self) -> HashSet<PathBuf> {
        let Shown::Page(page) = &self.shown else { return HashSet::new() };
        page.blocks
            .iter()
            .filter_map(|block| match &block.kind {
                Kind::Picture { file, .. } => Some(page.folder.join(file)),
                _ => None,
            })
            .collect()
    }

    /// Lets go of every picture that is not needed any more.
    fn keep_pictures(&mut self, needed: &HashSet<PathBuf>, cx: &mut Context<Self>) {
        let gone: Vec<PathBuf> = self.pictures.keys().filter(|path| !needed.contains(*path)).cloned().collect();
        for path in gone {
            if let Some(picture) = self.pictures.remove(&path) {
                release(picture, cx);
            }
        }
    }

    /// The picture in this file. It is read when it is first asked for, which is when it comes
    /// into view: a page with a hundred pictures reads those that are looked at.
    /// `within` is the folder the file must really lie in (see `Picture::within`).
    fn picture(&mut self, path: &Path, within: Option<&Path>, cx: &mut Context<Self>) -> PictureState {
        // The same file asked for with another limit is read anew under that limit: a picture
        // the person opened themselves must not stay readable for a text that names it.
        let known = self.pictures.get(path).is_some_and(|picture| picture.within.as_deref() == within);
        if !known {
            let reading = self.read_picture(path, within.map(Path::to_path_buf), cx);
            if let Some(old) = self.pictures.insert(path.to_path_buf(), Picture { stamp: None, state: PictureState::Reading, within: within.map(Path::to_path_buf), _reading: Some(reading) }) {
                release(old, cx);
            }
        }
        self.pictures[path].state.clone()
    }

    fn read_picture(&self, path: &Path, within: Option<PathBuf>, cx: &mut Context<Self>) -> Task<()> {
        let path = path.to_path_buf();
        let svg = cx.svg_renderer();
        cx.spawn(async move |area, cx| {
            let read = cx.background_executor().spawn({
                let (path, within) = (path.clone(), within.clone());
                async move {
                    // The check is made on the disk as it is right now, each time the file is
                    // read: "..", and links, are followed before the answer is given.
                    let allowed = within.as_deref().is_none_or(|within| inline::inside(&path, within));
                    let read = if allowed { load(&path, svg) } else { Err("it is not inside the project".to_string()) };
                    (paths::stamp(&path), read)
                }
            });
            let (stamp, read) = read.await;
            let _ = area.update(cx, |area, cx| {
                let state = read.map_or_else(PictureState::Failed, PictureState::Ready);
                if let Some(old) = area.pictures.insert(path.clone(), Picture { stamp, state, within, _reading: None }) {
                    release(old, cx);
                }
                // The blocks that show it have another height now.
                if let Shown::Page(page) = &area.shown {
                    for (at, block) in page.blocks.iter().enumerate() {
                        if matches!(&block.kind, Kind::Picture { file, .. } if page.folder.join(file) == path) {
                            page.list.remeasure_items(at..at + 1);
                        }
                    }
                }
                cx.notify();
            });
        })
    }

    /// Reads those pictures again whose files have changed. The old one stays until then.
    fn look_at_pictures(&mut self, cx: &mut Context<Self>) {
        let changed: Vec<PathBuf> = self.pictures.iter().filter(|(path, picture)| !matches!(picture.state, PictureState::Reading) && paths::stamp(path) != picture.stamp).map(|(path, _)| path.clone()).collect();
        for path in changed {
            let within = self.pictures.get(&path).and_then(|picture| picture.within.clone());
            let reading = self.read_picture(&path, within, cx);
            if let Some(picture) = self.pictures.get_mut(&path) {
                picture._reading = Some(reading);
            }
        }
    }

    // ---- drawing ----

    fn draw_picture_file(&mut self, path: &Path, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        match self.picture(path, None, cx) {
            PictureState::Reading => div().into_any_element(),
            PictureState::Failed(why) => quiet(why, theme),
            PictureState::Ready(picture) => {
                // As large as it is, or smaller when the block is; never larger than it is,
                // where it would only be blurred.
                let shown = img(picture.image.clone()).id("preview-picture").size_full().object_fit(ObjectFit::Contain);
                let shown = div().size_full().max_w(px(picture.width)).max_h(px(picture.height)).child(shown);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(theme.space(2.)))
                    .p(px(theme.space(4.)))
                    .child(div().flex_1().min_h_0().w_full().flex().items_center().justify_center().child(shown))
                    .child(div().flex_none().w_full().text_center().text_color(theme.ink_3).child(format!("{} × {} pixels", picture.width, picture.height)))
                    .into_any_element()
            }
        }
    }

    /// One block of the Markdown page.
    fn draw_block(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let Shown::Page(page) = &mut self.shown else { return div().into_any_element() };
        let blocks = page.blocks.clone();
        let Some(block) = blocks.get(at) else { return div().into_any_element() };
        // The page is written in the size of the editor's text.
        let size = theme.font_size;
        let line = (size * LEADING).round();

        let content = match &block.kind {
            Kind::Text(text) if text.is_empty() => div().h(px(line)).into_any_element(),
            Kind::Text(text) => words(("preview-text", at), text, &theme),
            Kind::Heading { level, text } => {
                let larger = size * [1.8, 1.45, 1.2, 1.05, 1.0, 0.9][(level - 1).min(5)];
                div()
                    .text_size(px(larger))
                    .line_height(px((larger * 1.35).round()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if *level == 6 { theme.ink_2 } else { theme.ink })
                    // A heading that is being typed has no text yet, but it has its height.
                    .min_h(px((larger * 1.35).round()))
                    .child(words(("preview-text", at), text, &theme))
                    .into_any_element()
            }
            Kind::Rule => div().py(px(theme.space(1.))).child(div().h(px(1.)).w_full().bg(theme.ink_3.opacity(0.35))).into_any_element(),
            Kind::Code { text, part, last, widest, .. } => {
                let sideways = page.sideways.entry(at - part).or_default().clone();
                // Every part is as wide as the widest line of the whole, so that all of them
                // can be scrolled equally far.
                let wide = width("0", &theme.mono_font, FontWeight::NORMAL, theme.font_size, window) * *widest as f32;
                let round = px(theme.control_radius);
                div()
                    .id(("preview-code", at))
                    .w_full()
                    .overflow_x_scroll()
                    // Turning the wheel up and down moves the page, not the code sideways.
                    .restrict_scroll_to_axis()
                    .track_scroll(&sideways)
                    .bg(theme.hover)
                    .when(*part == 0, |code| code.rounded_t(round).pt(px(theme.space(2.))))
                    .when(*last, |code| code.rounded_b(round).pb(px(theme.space(2.))))
                    .px(px(theme.space(3.)))
                    .font_family(theme.mono_font.clone())
                    .text_size(px(theme.font_size))
                    .line_height(px(theme.line_height))
                    .whitespace_nowrap()
                    .child(div().min_w(px(wide)).min_h(px(theme.line_height)).child(text.clone()))
                    .into_any_element()
            }
            Kind::Row { cells, columns, heading } => {
                // Columns share the width by the length of their texts, within limits: one long
                // text must not leave the others a sliver.
                let shares: Vec<f32> = columns.iter().map(|column| column.longest.clamp(4, 48) as f32 + 3.0).collect();
                let all: f32 = shares.iter().sum();
                let cells = cells.iter().zip(columns.iter()).zip(&shares).enumerate().map(|(number, ((cell, column), share))| {
                    let cell = div()
                        .flex_none()
                        .w(relative(share / all))
                        .min_w_0()
                        .px(px(theme.space(2.)))
                        .py(px(theme.space(1.)))
                        .child(words(SharedString::from(format!("preview-cell-{at}-{number}")), cell, &theme));
                    match column.side {
                        Side::Left => cell,
                        Side::Middle => cell.text_center(),
                        Side::Right => cell.text_right(),
                    }
                });
                div()
                    .w_full()
                    // No wider than the texts need. Letters are about 0.6 of their size wide.
                    .max_w(px(all * size * 0.6))
                    .flex()
                    .min_h(px(line))
                    .border_b_1()
                    .border_color(if *heading { theme.ink_3.opacity(0.5) } else { theme.line })
                    .when(*heading, |row| row.font_weight(FontWeight::SEMIBOLD))
                    .children(cells)
                    .into_any_element()
            }
            Kind::Picture { file, words, link } => {
                let path = page.folder.join(file);
                let within = page.within.clone();
                let link = link.as_deref().and_then(inline::address_to_open);
                let picture = match self.picture(&path, Some(&within), cx) {
                    PictureState::Ready(picture) => {
                        // Its own size, or as wide as the page when that is narrower; the
                        // height follows the width.
                        let shown = img(picture.image.clone()).id(("preview-picture", at)).size_full();
                        div().w(px(picture.width)).max_w_full().aspect_ratio(picture.width / picture.height).child(shown)
                    }
                    PictureState::Reading => div().text_color(theme.ink_3).child(words.clone()),
                    PictureState::Failed(why) => div().text_color(theme.ink_3).child(format!("{words} ({why})")),
                };
                match link {
                    Some(address) => picture.id(("preview-picture-link", at)).cursor_pointer().on_click(move |_, _, cx| cx.open_url(&address)).into_any_element(),
                    None => picture.into_any_element(),
                }
            }
        };

        // The room above the block. The bar of a quote runs on through it when the block above
        // is in the same quote.
        let room = if at == 0 { theme.space(4.) } else { room_above(&blocks[at - 1], block) * size };
        let above = div().h(px(room.round())).flex().children(block.frames[..block.shared].iter().map(|frame| draw_frame(frame, false, line, &theme)));
        let in_quote = block.frames.contains(&Frame::Quote);
        let row = div().flex().children(block.frames.iter().map(|frame| draw_frame(frame, true, line, &theme))).child(div().flex_1().min_w_0().child(content));
        div()
            .w_full()
            .px(px(theme.space(5.)))
            .when(at + 1 == blocks.len(), |block| block.pb(px(theme.space(8.))))
            .text_size(px(size))
            .line_height(px(line))
            .text_color(if in_quote { theme.ink_2 } else { theme.ink })
            .child(above)
            .child(row)
            .into_any_element()
    }

    fn draw_json(&self, json: &Json, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mistake = json.mistake.as_ref().map(|mistake| {
            div().flex_none().w_full().px(px(theme.space(3.))).py(px(theme.space(1.5))).border_b_1().border_color(theme.line).text_color(theme.err).child(mistake.to_string())
        });
        // Only the rows in view are built, however large the file is.
        let rows = cx.processor(|area: &mut Self, range: Range<usize>, _, cx| {
            let theme = cx.global::<Theme>().clone();
            let Shown::Json(json) = &area.shown else { return Vec::new() };
            range.filter_map(|row| json.draw_row(row, &theme, cx)).collect::<Vec<_>>()
        });
        let tree = one_way(uniform_list("preview-json", json.rows.len(), rows))
            .track_scroll(&json.scroll)
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .with_width_from_item(json.widest)
            .flex_1()
            .min_h_0()
            .py(px(theme.space(2.)));
        div().size_full().flex().flex_col().children(mistake).child(tree).into_any_element()
    }

    /// Folds an object or array of the JSON file, or opens it again.
    fn fold(&mut self, place: u64, cx: &mut Context<Self>) {
        let Shown::Json(json) = &mut self.shown else { return };
        if !json.folded.remove(&place) {
            json.folded.insert(place);
        }
        json.lay_out();
        cx.notify();
    }

    fn draw_grid(&self, grid: &Grid, widths: &[f32], theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if grid.table.columns.is_empty() {
            return quiet("The table is empty".into(), theme);
        }
        let heading = draw_fields(&grid.table.headings, &grid.table, widths, theme).text_color(theme.ink).font_weight(FontWeight::SEMIBOLD).border_color(theme.ink_3.opacity(0.5));
        let rows = cx.processor(|area: &mut Self, range: Range<usize>, _, cx| {
            let theme = cx.global::<Theme>();
            let Shown::Grid(Grid { table, widths: Some(widths), .. }) = &area.shown else { return Vec::new() };
            range.filter_map(|row| table.rows.get(row)).map(|row| draw_fields(row, table, widths, theme).text_color(theme.ink_2).hover(|row| row.bg(theme.hover))).collect::<Vec<_>>()
        });
        // The wheel up and down is for the rows, sideways for the whole table with its headings.
        let rows = one_way(uniform_list("preview-rows", grid.table.rows.len(), rows)).track_scroll(&grid.scroll).flex_1().min_h_0();
        let all: f32 = widths.iter().sum();
        let sheet = div().min_w_full().w(px(all)).flex_none().flex().flex_col().child(heading).child(rows);
        let sheet = div().id("preview-grid").flex_1().min_h_0().w_full().flex().overflow_x_scroll().restrict_scroll_to_axis().track_scroll(&grid.sideways).child(sheet);
        // What was left out is said: rows past the last one kept, columns past the last one.
        let mut left_out = Vec::new();
        if grid.table.is_cut() {
            left_out.push(format!("The first {} of {} rows", grouped(grid.table.rows.len()), grouped(grid.table.total)));
        }
        if grid.table.is_cut_sideways() {
            left_out.push(format!("The first {} of {} columns", grouped(preview::table::KEEP_COLUMNS), grouped(grid.table.widest)));
        }
        let cut = (!left_out.is_empty()).then(|| div().flex_none().w_full().px(px(theme.space(3.))).py(px(theme.space(1.5))).border_t_1().border_color(theme.line).text_color(theme.ink_3).child(left_out.join("; ")));
        div().size_full().flex().flex_col().child(sheet).children(cut).into_any_element()
    }
}

impl BlockView for PreviewArea {
    fn focus_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }
    fn woke(&mut self, cx: &mut Context<Self>) {
        self.look_at_pictures(cx);
    }
    fn came_back(&mut self, cx: &mut Context<Self>) {
        self.look_at_pictures(cx);
    }
}

impl Render for PreviewArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Being drawn means being on screen: now the text is worth reading.
        if let Some(wait) = self.due.take() {
            self.read(wait, cx);
        }
        let theme = cx.global::<Theme>().clone();
        // With another look, texts have other sizes.
        if self.look.as_ref() != Some(&theme) {
            match &mut self.shown {
                Shown::Page(page) => page.list.remeasure(),
                Shown::Grid(grid) => grid.widths = None,
                _ => {}
            }
            self.look = Some(theme.clone());
        }
        if let Shown::Grid(grid) = &mut self.shown
            && grid.widths.is_none()
        {
            grid.widths = Some(measure(&grid.table, &theme, window));
        }

        let content = match &self.shown {
            Shown::NoFile => quiet("No file".into(), &theme),
            Shown::NoPreview => quiet("Nothing to preview for this kind of file".into(), &theme),
            Shown::Reading => div().into_any_element(),
            Shown::Page(page) if page.blocks.is_empty() => quiet("The file is empty".into(), &theme),
            // Only the blocks in view are built, however long the file is.
            Shown::Page(page) => list(page.list.clone(), cx.processor(|area: &mut Self, at: usize, window, cx| area.draw_block(at, window, cx))).size_full().into_any_element(),
            Shown::Picture(path) => {
                let path = path.clone();
                self.draw_picture_file(&path, &theme, cx)
            }
            Shown::Json(json) => self.draw_json(json, &theme, cx),
            Shown::Grid(grid) => self.draw_grid(grid, grid.widths.as_deref().unwrap_or_default(), &theme, cx),
        };
        div().size_full().overflow_hidden().bg(theme.bg).track_focus(&self.focus).font_family(theme.ui_font.clone()).text_size(px(theme.ui_size)).child(content)
    }
}

impl Json {
    /// Works out the rows to be seen, after the tree or what is folded has changed.
    fn lay_out(&mut self) {
        self.rows = self.tree.rows(&self.folded);
        let length = |node: &json::Node| {
            let label = match &node.label {
                Label::Name(name) => name.chars().count(),
                _ => 4,
            };
            let value = match &node.value {
                Value::Text(text) | Value::Number(text) => text.chars().count(),
                _ => 16,
            };
            node.depth * 2 + label + value
        };
        // The list has to know its widest row to scroll sideways far enough.
        self.widest = (0..self.rows.len()).max_by_key(|row| length(&self.tree.nodes[self.rows[*row]]));
    }

    fn draw_row(&self, row: usize, theme: &Theme, cx: &mut Context<PreviewArea>) -> Option<AnyElement> {
        let node = self.tree.nodes.get(*self.rows.get(row)?)?;
        let mut pieces: Vec<(String, Hsla)> = Vec::new();
        match &node.label {
            Label::None => {}
            Label::Name(name) => pieces.extend([(name.clone(), theme.syn_call), (": ".into(), theme.ink_3)]),
            Label::Place(place) => pieces.push((format!("{place}: "), theme.ink_3)),
        }
        pieces.push(match &node.value {
            Value::Text(text) => (text.clone(), theme.syn_string),
            Value::Number(number) => (number.clone(), theme.syn_number),
            Value::Bool(yes) => (yes.to_string(), theme.syn_keyword),
            Value::Null => ("null".into(), theme.syn_builtin),
            Value::Object(count) => (format!("{{ }} {}", entries(*count)), theme.ink_3),
            Value::Array(count) => (format!("[ ] {}", entries(*count)), theme.ink_3),
        });
        let mut text = String::new();
        let mut looks = Vec::new();
        for (piece, colour) in pieces {
            let start = text.len();
            text.push_str(&piece);
            looks.push((start..text.len(), HighlightStyle { color: Some(colour), ..HighlightStyle::default() }));
        }
        let is_folded = self.folded.contains(&node.place);
        let step = theme.space(4.);
        let line = div()
            .id(("preview-json-row", row))
            .w_full()
            .h(px(theme.line_height))
            .pl(px(theme.space(2.) + node.depth as f32 * step))
            .pr(px(theme.space(3.)))
            .flex()
            .items_center()
            .whitespace_nowrap()
            .font_family(theme.mono_font.clone())
            .text_size(px(theme.font_size))
            // The arrow has a slot of its own, so that names line up with and without one.
            .child(div().w(px(step)).flex_none().text_color(theme.ink_3).when(node.can_fold(), |slot| slot.child(if is_folded { "▸" } else { "▾" })))
            .child(StyledText::new(text).with_highlights(looks));
        if !node.can_fold() {
            return Some(line.into_any_element());
        }
        let place = node.place;
        Some(line.hover(|line| line.bg(theme.hover)).on_click(cx.listener(move |area, _, _, cx| area.fold(place, cx))).into_any_element())
    }
}

/// A list that takes only what is meant for it from a wheel or a pad: without this, a push
/// sideways would also move the rows up and down.
fn one_way(mut list: UniformList) -> UniformList {
    list.style().restrict_scroll_to_axis = Some(true);
    list
}

/// A few quiet words in the middle of the block.
fn quiet(text: String, theme: &Theme) -> AnyElement {
    div().size_full().flex().flex_col().justify_center().p(px(theme.space(4.))).child(div().w_full().text_center().text_color(theme.ink_3).child(text)).into_any_element()
}

fn entries(count: usize) -> String {
    match count {
        0 => "empty".into(),
        1 => "1 entry".into(),
        _ => format!("{} entries", grouped(count)),
    }
}

/// 12345 as "12,345".
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Which blocks of the old page the new one does not have, and how many it has in their place.
/// Typing changes one block or two; all others keep their measured heights, and the page stays
/// where it is.
fn difference(old: &[Block], new: &[Block]) -> (Range<usize>, usize) {
    let least = old.len().min(new.len());
    let front = (0..least).take_while(|at| old[*at] == new[*at]).count();
    let back = (1..=least - front).take_while(|at| old[old.len() - at] == new[new.len() - at]).count();
    (front..old.len() - back, new.len() - back - front)
}

/// The room between two blocks, as a share of the text size.
fn room_above(above: &Block, block: &Block) -> f32 {
    let in_entry = block.frames.iter().any(|frame| matches!(frame, Frame::Entry { .. }));
    match (&above.kind, &block.kind) {
        // The parts of long code, and the rows of a table, are one thing.
        (_, Kind::Code { part: 1.., .. }) | (_, Kind::Row { heading: false, .. }) => 0.0,
        // Under a heading there is less room than above it: it belongs to what follows.
        (Kind::Heading { .. }, _) => 0.6,
        (_, Kind::Heading { .. }) => 1.5,
        _ if block.close && in_entry => 0.25,
        _ => 0.85,
    }
}

/// What a block is inside of, drawn to its left: the bar of a quote, or the indent of a list
/// entry with its sign. `with_sign` is off for the room between two blocks.
fn draw_frame(frame: &Frame, with_sign: bool, line: f32, theme: &Theme) -> Div {
    let size = theme.font_size;
    let Frame::Entry { sign, room } = frame else {
        return div().flex_none().w(px(theme.space(4.))).border_l_2().border_color(theme.ink_3.opacity(0.45));
    };
    // Room for the widest sign of the list, so that all its entries begin at one place.
    let wide = (*room as f32 * 0.62 + 0.6).max(1.7) * size;
    let slot = div().flex_none().w(px(wide)).pr(px(size * 0.5)).flex().justify_end();
    match sign.as_ref().filter(|_| with_sign) {
        None => slot,
        Some(Sign::Bullet) => slot.text_color(theme.ink_3).child("•"),
        Some(Sign::Number(number)) => slot.text_color(theme.ink_3).child(div().flex_none().whitespace_nowrap().child(number.clone())),
        Some(Sign::Task { done }) => {
            let tick = div()
                .size(px(size))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(3.))
                .border_1()
                .border_color(if *done { theme.accent } else { theme.ink_3 })
                .when(*done, |tick| tick.bg(theme.accent).text_color(gpui::white()).text_size(px(size - 3.)).line_height(px(size - 2.)).child("✓"));
            // In the middle of the first line of the entry.
            slot.child(div().h(px(line)).flex().items_center().child(tick))
        }
    }
}

/// Pieces of text as one text that wraps, with their looks. A click on a link opens it, if it
/// is of a kind that is opened.
fn words(id: impl Into<gpui::ElementId>, spans: &[Span], theme: &Theme) -> AnyElement {
    let mut text = String::new();
    let mut looks = Vec::new();
    let mut code = Vec::new();
    let mut links: Vec<Range<usize>> = Vec::new();
    let mut addresses: Vec<String> = Vec::new();
    for span in spans {
        let range = text.len()..text.len() + span.text.len();
        text.push_str(&span.text);
        let address = span.link.as_deref().and_then(inline::address_to_open);
        let colour = if span.link.is_some() {
            Some(theme.accent)
        } else {
            // The words of a picture that is not shown.
            span.picture.is_some().then_some(theme.ink_3)
        };
        let look = HighlightStyle {
            color: colour,
            font_weight: span.style.bold.then_some(FontWeight::BOLD),
            font_style: span.style.italic.then_some(gpui::FontStyle::Italic),
            background_color: span.style.code.then_some(theme.active),
            // Only a link that does something looks like it does.
            underline: address.is_some().then(|| UnderlineStyle { thickness: px(1.), color: Some(theme.accent.opacity(0.4)), wavy: false }),
            strikethrough: span.style.struck.then(|| StrikethroughStyle { thickness: px(1.), color: None }),
            fade_out: None,
        };
        if span.style.code {
            code.push((range.clone(), theme.mono_font.clone()));
        }
        if look != HighlightStyle::default() || span.style.code {
            looks.push((range.clone(), look));
        }
        if let Some(address) = address {
            links.push(range);
            addresses.push(address);
        }
    }
    let text = StyledText::new(text).with_highlights(looks).with_font_family_overrides(code);
    if links.is_empty() {
        return text.into_any_element();
    }
    InteractiveText::new(id, text).on_click(links, move |link, _, cx| cx.open_url(&addresses[link])).into_any_element()
}

/// One row of a table file. A field that is too long for its column ends with "…".
fn draw_fields(fields: &[String], table: &Table, widths: &[f32], theme: &Theme) -> Div {
    let cells = table.columns.iter().zip(widths).enumerate().map(|(column, (about, width))| {
        div()
            .flex_none()
            .w(px(*width))
            .px(px(theme.space(3.)))
            .truncate()
            .when(about.numbers, |cell| cell.text_right())
            .child(fields.get(column).map(|field| in_one_line(field)).unwrap_or_default())
    });
    div().w_full().h(px(theme.row_height)).flex_none().flex().items_center().border_b_1().border_color(theme.line).children(cells)
}

/// How wide the columns of a table have to be.
fn measure(table: &Table, theme: &Theme, window: &Window) -> Vec<f32> {
    table
        .columns
        .iter()
        .enumerate()
        .map(|(column, about)| {
            let heading = table.headings.get(column).map(String::as_str).unwrap_or_default();
            let heading = width(heading, &theme.ui_font, FontWeight::SEMIBOLD, theme.ui_size, window);
            let field = width(&about.longest, &theme.ui_font, FontWeight::NORMAL, theme.ui_size, window);
            // The text with the most letters is not always the widest one: a little more room
            // than it needs keeps the others from being cut.
            (heading.max(field) * 1.06).ceil().clamp(COLUMN.start, COLUMN.end) + theme.space(6.)
        })
        .collect()
}

/// How wide a text is when it is drawn in one line, in pixels.
fn width(text: &str, family: &SharedString, weight: FontWeight, size: f32, window: &Window) -> f32 {
    let text: SharedString = in_one_line(text).into();
    let run = TextRun { len: text.len(), font: gpui::Font { weight, ..font(family.clone()) }, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(text, px(size), &[run], None).width().into()
}

/// A field of a table as one line of a sensible length, with a sign where a line ended.
fn in_one_line(field: &str) -> String {
    let short: String = field.chars().take(FIELD_CHARS).collect();
    let mut line = short.replace("\r\n", "\n").replace(['\n', '\r'], " ↵ ");
    if short.len() < field.len() {
        line.push('…');
    }
    line
}

/// Reads and decodes a picture. The reason when that fails is written for the person.
fn load(path: &Path, svg: SvgRenderer) -> Result<ReadyPicture, String> {
    let meta = std::fs::metadata(path).map_err(|_| "there is no such file".to_string())?;
    if !meta.is_file() {
        return Err("this is not a file".into());
    }
    if meta.len() > MOST_PICTURE_BYTES {
        return Err("the picture is too large to show".into());
    }
    let bytes = std::fs::read(path).map_err(|problem| format!("the picture cannot be read: {problem}"))?;
    let format = format_of(&bytes);
    let image = Image::from_bytes(format, bytes).to_image_data(svg).map_err(|_| "this is not a picture that can be shown".to_string())?;
    let size = image.size(0);
    let (width, height) = (size.width.0, size.height.0);
    if width <= 0 || height <= 0 {
        return Err("the picture is empty".into());
    }
    if width > MOST_PICTURE_SIDE || height > MOST_PICTURE_SIDE {
        return Err("the picture is too large to show".into());
    }
    // Drawings made of lines are painted larger than they are, to be sharp on fine screens.
    let scale = if format == ImageFormat::Svg { gpui::SMOOTH_SVG_SCALE_FACTOR } else { 1.0 };
    Ok(ReadyPicture { image, width: (width as f32 / scale).round().max(1.0), height: (height as f32 / scale).round().max(1.0) })
}

/// What kind of picture this is, by its first bytes: the name of a file is often wrong about
/// it. Whatever is none of the others can only be an SVG, which is a text.
fn format_of(bytes: &[u8]) -> ImageFormat {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => ImageFormat::Png,
        [0xff, 0xd8, 0xff, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', b'8', ..] => ImageFormat::Gif,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => ImageFormat::Webp,
        [b'B', b'M', ..] => ImageFormat::Bmp,
        _ => ImageFormat::Svg,
    }
}

/// Tells the graphics card that a picture is not needed any more.
fn release(picture: Picture, cx: &mut gpui::App) {
    if let PictureState::Ready(picture) = picture.state {
        cx.drop_image(picture.image, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changed(old: &str, new: &str) -> (Range<usize>, usize) {
        difference(&markdown::read(old), &markdown::read(new))
    }

    #[test]
    fn typing_in_a_paragraph_replaces_that_paragraph_only() {
        assert_eq!(changed("a\n\nb\n\nc", "a\n\nbb\n\nc"), (1..2, 1));
        assert_eq!(changed("a\n\nb", "a\n\nb"), (2..2, 0));
    }

    #[test]
    fn a_new_paragraph_in_the_middle_leaves_the_others_alone() {
        assert_eq!(changed("a\n\nc", "a\n\nb\n\nc"), (1..1, 1));
        assert_eq!(changed("a\n\nb\n\nc", "a\n\nc"), (1..2, 0));
        assert_eq!(changed("", "a"), (0..0, 1));
        assert_eq!(changed("a", ""), (0..1, 0));
    }

    #[test]
    fn whatever_changes_the_new_page_is_the_old_one_with_the_difference_put_in() {
        let texts = ["", "a", "a\n\na", "b\n\na", "a\n\nb\n\na", "- a\n- a\n- b", "> a\n\na\n\n# b"];
        for old in texts {
            for new in texts {
                let (old, new) = (markdown::read(old), markdown::read(new));
                let (replaced, by) = difference(&old, &new);
                let mut made = old.clone();
                made.splice(replaced.clone(), new[replaced.start..replaced.start + by].to_vec());
                assert_eq!(made, new);
            }
        }
    }

    #[test]
    fn the_first_bytes_of_a_picture_tell_its_kind() {
        assert_eq!(format_of(b"\x89PNG\r\n\x1a\n"), ImageFormat::Png);
        assert_eq!(format_of(b"\xff\xd8\xff\xe0"), ImageFormat::Jpeg);
        assert_eq!(format_of(b"GIF89a"), ImageFormat::Gif);
        assert_eq!(format_of(b"RIFF\0\0\0\0WEBPVP8 "), ImageFormat::Webp);
        assert_eq!(format_of(b"BM\0\0"), ImageFormat::Bmp);
        assert_eq!(format_of(b"<svg xmlns"), ImageFormat::Svg);
        assert_eq!(format_of(b""), ImageFormat::Svg);
    }

    #[test]
    fn a_field_with_several_lines_is_drawn_in_one() {
        assert_eq!(in_one_line("a\r\nb\nc"), "a ↵ b ↵ c");
        assert_eq!(in_one_line(&"é".repeat(FIELD_CHARS)).chars().count(), FIELD_CHARS);
        assert!(in_one_line(&"é".repeat(FIELD_CHARS + 1)).ends_with('…'));
    }

    #[test]
    fn numbers_of_entries_are_easy_to_read() {
        assert_eq!([entries(0), entries(1), entries(12), entries(1234567)], ["empty", "1 entry", "12 entries", "1,234,567 entries"]);
    }
}
