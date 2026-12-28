//! What the Minimap block needs from the editor's text view.
//!
//! Kept in a file of its own so that several things can be built at the same time without
//! all of them changing `editor.rs`. Code in here can see everything the text view has.
//!
//! What is worked out here is kept in a `Kept` that belongs to the minimap, not to the text
//! view: an editor without a minimap on screen pays nothing for it.

use super::*;
use minimap::{FileBars, Fit, Picture, RowBar, Tone, last_line_touched, middle_scroll};

/// What the minimap keeps of one file from one drawing to the next. Every part remembers what
/// it was made from, and is made again only when that is different now.
#[derive(Default)]
pub struct Kept {
    bars: FileBars,
    /// The text the bars were made from; None while there are none.
    bars_of: Option<Snapshot>,
    /// The language the bars were coloured for.
    pack: Option<Arc<Pack>>,
    /// The text's version, and how its lines shared the height, when the picture was made.
    picture_of: Option<(u64, Fit)>,
    picture: Picture,
    marks_of: Option<MarksOf>,
    marks: Marks,
}

/// What the marks depend on.
#[derive(PartialEq)]
struct MarksOf {
    version: u64,
    fit: Fit,
    diagnostics: u64,
    /// What the find bar looks for; None while it is closed.
    search: Option<Query>,
}

/// Marks that stay where they are while the cursor moves, as stretches of rows.
#[derive(Default)]
struct Marks {
    errors: Vec<Range<usize>>,
    warnings: Vec<Range<usize>>,
    found: Vec<Range<usize>>,
}

/// Everything there is to paint for one drawing of the minimap.
pub struct Shown<'a> {
    pub fit: Fit,
    pub bars: &'a [RowBar],
    pub errors: &'a [Range<usize>],
    pub warnings: &'a [Range<usize>],
    pub found: &'a [Range<usize>],
    /// The rows of the selection, None when nothing is selected.
    pub selection: Option<Range<usize>>,
    /// The row of the line the cursor is on.
    pub cursor: usize,
    /// Top and height of the frame for the part in view. None for an editor never drawn yet.
    pub frame: Option<(f32, f32)>,
}

impl EditorView {
    /// What the minimap shows of this text in a map at most `room` high. Only what has changed
    /// since `kept` was last used is worked out again.
    pub fn for_minimap<'a>(&mut self, kept: &'a mut Kept, room: f32, cx: &App) -> Shown<'a> {
        let fit = Fit::new(self.buffer.line_count(), room);
        let version = self.buffer.version();
        let same_pack = match (&kept.pack, &self.pack) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same_pack {
            // Saved under a new name: another language, so other colours for the same text.
            *kept = Kept { pack: self.pack.clone(), ..Kept::default() };
        }
        if kept.picture_of != Some((version, fit)) {
            let (buffer, count) = (&self.buffer, self.buffer.line_count());
            // (The line ends do not count.)
            if FileBars::has_colours_with(count, buffer.len() + 1 - count) {
                let now = buffer.snapshot();
                let (head, tail) = lines_as_before(kept.bars_of.as_ref(), &now);
                kept.bars.work_out(count, head, tail, now.lines_from(head), self.pack.as_ref().map(|pack| &pack.rules));
                kept.picture = Picture::coloured(&kept.bars, &fit);
                kept.bars_of = Some(now);
            } else {
                kept.bars = FileBars::default();
                kept.bars_of = None;
                kept.picture = Picture::plain(|i| buffer.line(i), &fit);
            }
            kept.picture_of = Some((version, fit));
        }
        let marks_of = MarksOf { version, fit, diagnostics: self.diagnostics_version, search: self.search.as_ref().filter(|_| self.show_found).map(|search| search.query().clone()) };
        if kept.marks_of.as_ref() != Some(&marks_of) {
            let problems = |errors: bool| {
                let lines = self.diagnostics.iter().filter(move |d| d.is_error == errors);
                fit.marked(lines.map(|d| (d.range.start.line, last_line_touched(d.range.start.line, d.range.end.line, d.range.end.col))))
            };
            let (errors, warnings) = (problems(true), problems(false));
            // Asked row by row: the search has its places in order, and past the ones it lists
            // it looks at the lines themselves, so places far down are marked as well.
            let rows = (0..fit.rows()).filter(|row| !self.found_in_lines(fit.lines_of(*row)).is_empty());
            let found = fit.marked(rows.map(|row| fit.lines_of(row)).map(|lines| (lines.start, lines.start)).collect::<Vec<_>>());
            kept.marks = Marks { errors, warnings, found };
            kept.marks_of = Some(marks_of);
        }
        let selected = self.selection.range();
        // A selection that is a place the find bar found is marked as that and nothing else, as in
        // the editor: the two tints together would be a third colour.
        let line = selected.start.line;
        let on_found = self.show_found && find::current(&self.found_in_lines(line..line + 1), &self.selection).is_some();
        let selection = (!self.selection.is_empty() && !on_found).then(|| {
            let last = last_line_touched(selected.start.line, selected.end.line, selected.end.col);
            fit.row_of(selected.start.line)..fit.row_of(last) + 1
        });
        // Scrolled lines are counted with the height a line had when the scroll was set: right
        // after a change of the text size the editor has not converted its offset yet.
        let frame = self.last_bounds.filter(|_| self.scroll_line_h > 0.0).map(|seen| fit.frame(self.scroll_y / self.scroll_line_h, f32::from(seen.size.height) / Self::line_h(cx)));
        Shown {
            fit,
            bars: &kept.picture.bars,
            errors: &kept.marks.errors,
            warnings: &kept.marks.warnings,
            found: &kept.marks.found,
            selection,
            cursor: fit.row_of(self.selection.head.line),
            frame,
        }
    }

    /// Scrolls so that a place in the text (counted in lines: 10.5 is the middle of the line
    /// with ten above it) is in the middle of the view. The cursor stays where it is.
    pub fn scroll_to_middle(&mut self, place: f32, cx: &mut Context<Self>) {
        self.scrolled_away(cx);
        self.scroll_y = middle_scroll(place, Self::line_h(cx), self.viewport_h());
        self.clamp_scroll(cx);
        cx.notify();
    }

    /// Tells those who watch this editor, once the drawing that is going on is over, that it
    /// shows another part of the text than before. (What is said during a drawing is not
    /// passed on by the toolkit.)
    pub(super) fn tell_after_drawing(&self, cx: &mut Context<Self>) {
        let editor = cx.entity_id();
        cx.defer(move |cx| cx.notify(editor));
    }
}

/// How many lines at the top and how many at the bottom are the same as they were `before`.
fn lines_as_before(before: Option<&Snapshot>, now: &Snapshot) -> (usize, usize) {
    match before.map(|before| now.difference_from(before)) {
        None => (0, 0),
        Some(None) => (now.line_count(), 0),
        Some(Some(changed)) => (changed.start.line, now.line_count() - 1 - changed.new_end.line),
    }
}

/// The colour a bar has: the one its text has in the editor.
pub fn bar_colour(tone: Tone, theme: &Theme) -> Hsla {
    tone.map_or(theme.ink, |kind| kind_color(kind, theme))
}

/// The colour of the places the find bar found: the editor's mark, in its stronger tint,
/// because a mark two pixels high in the thinner one could hardly be seen.
pub fn found_colour(theme: &Theme) -> Hsla {
    theme.warn.opacity(FOUND_CHOSEN_TINT)
}
