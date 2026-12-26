//! The Minimap block: the whole file in front, small, with marks on it.
//!
//! Which lines share a row of pixels, how their colours are combined and what a click means is
//! worked out in the `minimap` crate; what is known of the text comes from the text view
//! (`editor/for_minimap.rs`). Here is only the drawing, the mouse, and knowing when to draw.

use crate::blocks::BlockView;
use crate::editor::EditorView;
use crate::editor::for_minimap::{Kept, Shown, bar_colour, found_colour};
use crate::editor_area::EditorArea;
use crate::theme::Theme;
use ::minimap::{COLUMNS, Fit, STRENGTHS};
use gpui::{BorderStyle, Bounds, ContentMask, Context, Entity, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Subscription, Window, canvas, div, fill, point, prelude::*, px, quad, size};
use std::ops::Range;

/// The widest one column of text is drawn, in pixels. In a wide block the lines simply end,
/// like a short file does at the bottom.
const WIDEST_COLUMN: f32 = 2.0;
/// The strip at the right edge for errors and warnings, in pixels, and how low a mark on it
/// may get: one line in a long file must still catch the eye.
const PROBLEM_WIDTH: f32 = 4.0;
const LOWEST_PROBLEM: f32 = 3.0;
/// Letters are mostly air and bars are solid: thinned out, a bar looks as strong as the text
/// it stands for.
const BAR_OPACITY: f32 = 0.75;
const CURSOR_OPACITY: f32 = 0.6;

/// The file the map shows.
struct Front {
    editor: Entity<EditorView>,
    kept: Kept,
    _watch: Subscription,
}

pub struct MinimapArea {
    /// The editor block: where the file in front is.
    editor: Entity<EditorArea>,
    front: Option<Front>,
    /// Where the map was last drawn, and how its lines shared the height: what the mouse is
    /// on is worked out from this.
    drawn: Option<(Bounds<Pixels>, Fit)>,
    /// The mouse button went down on the map and is still held.
    dragging: bool,
    /// The block was drawn since it last asked for a drawing. A block that is not on screen
    /// asks once and is then quiet, however much is typed and scrolled.
    was_drawn: bool,
    _watch: Subscription,
}

impl MinimapArea {
    pub fn new(editor: Entity<EditorArea>, cx: &mut Context<Self>) -> Self {
        // The editor block says something when another file comes to the front or is closed.
        let watch = cx.observe(&editor, |map, _, cx| {
            map.follow_front(cx);
            map.ask_for_drawing(cx);
        });
        let mut map = Self { editor, front: None, drawn: None, dragging: false, was_drawn: false, _watch: watch };
        map.follow_front(cx);
        map
    }

    /// Turns to the file that is in front now, if it is another one than before.
    fn follow_front(&mut self, cx: &mut Context<Self>) {
        let now = self.editor.read(cx).active_editor().cloned();
        if self.front.as_ref().map(|front| &front.editor) == now.as_ref() {
            return;
        }
        self.dragging = false;
        self.drawn = None;
        self.front = now.map(|editor| {
            // The text view says something when it scrolls, when its text, its selection or
            // its problems change, and when the find bar looks for something else.
            let watch = cx.observe(&editor, |map, _, cx| map.ask_for_drawing(cx));
            Front { editor, kept: Kept::default(), _watch: watch }
        });
    }

    fn ask_for_drawing(&mut self, cx: &mut Context<Self>) {
        if self.was_drawn {
            self.was_drawn = false;
            cx.notify();
        }
    }

    /// A click brings the clicked line to the middle of the editor's view.
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The editor keeps the keyboard: without this the window would take it for the block.
        window.prevent_default();
        let (Some((area, fit)), Some(front)) = (self.drawn, &self.front) else { return };
        self.dragging = true;
        let line = fit.line_at(f32::from(event.position.y - area.top()));
        front.editor.update(cx, |editor, cx| editor.scroll_to_middle(line as f32 + 0.5, cx));
    }

    /// While the button is held the editor follows the pointer, also when it leaves the block
    /// at the side. Here not whole lines count but the place inside the line too, so that the
    /// text glides.
    fn mouse_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.dragging {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            // The button was let go where this window did not hear of it.
            self.dragging = false;
            return;
        }
        let (Some((area, fit)), Some(front)) = (self.drawn, &self.front) else { return };
        let place = fit.place_at(f32::from(event.position.y - area.top()));
        front.editor.update(cx, |editor, cx| editor.scroll_to_middle(place, cx));
    }

    fn paint(&mut self, block: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let theme = cx.global::<Theme>().clone();
        let (side, above) = (px(theme.space(2.0)), px(theme.space(1.0)));
        let area = Bounds::from_corners(point(block.left() + side, block.top() + above), point(block.right() - side, block.bottom() - above));
        self.drawn = None;
        if area.size.width <= px(0.) || area.size.height <= px(0.) {
            return;
        }
        let Some(Front { editor, kept, .. }) = &mut self.front else { return };
        let shown = editor.update(cx, |editor, cx| editor.for_minimap(kept, f32::from(area.size.height), cx));
        self.drawn = Some((area, shown.fit));
        window.with_content_mask(Some(ContentMask { bounds: block }), |window| paint_map(&shown, block, area, &theme, window));
    }
}

/// Paints the map. `block` is the whole block (marks go from edge to edge), `area` the part of
/// it that the bars are in.
fn paint_map(shown: &Shown, block: Bounds<Pixels>, area: Bounds<Pixels>, theme: &Theme, window: &mut Window) {
    let row_h = shown.fit.row_height();
    let column = (f32::from(area.size.width) / COLUMNS as f32).min(WIDEST_COLUMN);
    // A little air between the rows, so that they read as lines and not as one surface.
    let bar_h = (row_h - 1.0).max(1.0);
    // One layer for all bars: they do not cover each other, and the toolkit then need not
    // find out for each of thousands what it lies on.
    window.paint_layer(|window| {
        for bar in shown.bars {
            let colour = bar_colour(bar.tone, theme).opacity(BAR_OPACITY * strength(bar.strength));
            let at = area.origin + point(px(f32::from(bar.from) * column), px(shown.fit.top(bar.row as usize)));
            window.paint_quad(fill(Bounds::new(at, size(px(f32::from(bar.to - bar.from) * column), px(bar_h))), colour));
        }
    });
    let stripe = |rows: &Range<usize>, left: Pixels, least: f32, colour: Hsla| {
        let (top, bottom) = (shown.fit.top(rows.start), shown.fit.top(rows.end));
        let height = (bottom - top).max(least);
        fill(Bounds::from_corners(point(left, area.top() + px(top)), point(block.right(), area.top() + px(top + height))), colour)
    };
    if let Some(rows) = &shown.selection {
        window.paint_quad(stripe(rows, block.left(), row_h, theme.selection));
    }
    for rows in shown.found {
        window.paint_quad(stripe(rows, block.left(), row_h, found_colour(theme)));
    }
    window.paint_quad(stripe(&(shown.cursor..shown.cursor + 1), block.left(), row_h, theme.caret.opacity(CURSOR_OPACITY)));
    if let Some((top, height)) = shown.frame {
        let frame = Bounds::new(point(block.left(), area.top() + px(top)), size(block.size.width, px(height)));
        window.paint_quad(quad(frame, px(2.0), theme.active, px(1.0), theme.line, BorderStyle::Solid));
    }
    // Errors last: where a row has both, the error is what counts.
    for (marks, colour) in [(shown.warnings, theme.warn), (shown.errors, theme.err)] {
        for rows in marks {
            window.paint_quad(stripe(rows, block.right() - px(PROBLEM_WIDTH), LOWEST_PROBLEM, colour));
        }
    }
}

/// How strongly a bar is painted that few or all of the lines in its row have a part in. Even
/// the faintest can be seen.
fn strength(steps: u8) -> f32 {
    0.25 + 0.75 * f32::from(steps) / f32::from(STRENGTHS)
}

impl BlockView for MinimapArea {}

impl Render for MinimapArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.was_drawn = true;
        let theme = cx.global::<Theme>();
        let block = div().size_full().overflow_hidden();
        if self.front.is_none() {
            return block.flex().items_center().justify_center().text_center().p(px(theme.space(2.0))).font_family(theme.ui_font.clone()).text_size(px(theme.ui_size)).text_color(theme.ink_3).child("No file is open");
        }
        let (map, for_mouse) = (cx.entity(), cx.entity());
        let drawing = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                map.update(cx, |map, cx| map.paint(bounds, window, cx));
                // Heard wherever the pointer is: a drag goes on beside the block.
                window.on_mouse_event({
                    let map = for_mouse.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.bubble() {
                            map.update(cx, |map, cx| map.mouse_moved(event, cx));
                        }
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble() && event.button == MouseButton::Left {
                        for_mouse.update(cx, |map, _| map.dragging = false);
                    }
                });
            },
        );
        block.on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down)).child(drawing.size_full())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syntax::TokenKind;

    #[test]
    fn a_bar_has_the_colour_its_text_has_in_the_editor_in_every_look() {
        for theme in [Theme::dark(), Theme::light()] {
            assert_eq!(bar_colour(None, &theme), theme.ink);
            assert_eq!(bar_colour(Some(TokenKind::Keyword), &theme), theme.syn_keyword);
            assert_eq!(bar_colour(Some(TokenKind::String), &theme), theme.syn_string);
            assert_eq!(bar_colour(Some(TokenKind::Comment), &theme), theme.syn_comment);
        }
    }

    #[test]
    fn a_bar_is_the_stronger_the_more_lines_have_a_part_in_it() {
        let steps: Vec<f32> = (1..=STRENGTHS).map(strength).collect();
        assert!(steps.is_sorted() && steps[0] > 0.3);
        assert_eq!(steps.last(), Some(&1.0));
    }
}
