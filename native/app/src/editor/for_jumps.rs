//! Jumping to where a name is defined, as the text view has it: the name under the pointer
//! while Cmd is held, the click on it, and putting the cursor where a jump ends.
//!
//! The language helper is asked by the editor block (`editor_area/names.rs`).

use super::*;
use gpui::{Modifiers, ModifiersChangedEvent};

impl EditorView {
    /// Whether the helper of this file is running, so that a name can be clicked. The editor
    /// block says so each time it is drawn.
    pub fn set_can_jump(&mut self, can_jump: bool) {
        self.can_jump = can_jump;
    }

    /// The name at the cursor. None where there is none (a sign, a number, a space).
    pub fn name_at_cursor(&self) -> Option<Range<Pos>> {
        motion::name_at(&self.buffer, self.cursor())
    }

    /// Puts the cursor at a place and scrolls it into view, with lines around it.
    pub fn go_to(&mut self, pos: Pos, cx: &mut Context<Self>) {
        self.goal_col = None;
        self.selection = Selection::at(self.buffer.clamp(pos));
        self.center_cursor(cx);
        self.move_head(pos, false, cx);
    }

    /// Puts the cursor at a place named the way language helpers count.
    pub fn go_to_place(&mut self, (line, utf16): lsp::Place, cx: &mut Context<Self>) {
        let line = line.min(self.buffer.line_count().saturating_sub(1));
        self.go_to(Pos::new(line, lsp::utf16_to_byte(self.buffer.line(line), utf16)), cx);
    }

    /// The name right under a point of the window. Unlike a click, which goes to the nearest
    /// letter, this wants the point on the name itself.
    pub(super) fn name_under(&self, point: Point<Pixels>, cx: &App) -> Option<Range<Pos>> {
        let bounds = self.last_bounds.filter(|bounds| bounds.contains(&point))?;
        let line = ((f32::from(point.y - bounds.top()) + self.scroll_y) / Self::line_h(cx)) as usize;
        if line >= self.buffer.line_count() || point.x < bounds.left() + self.text_x {
            return None;
        }
        let (_, shaped) = self.layouts.iter().find(|(shown, _)| *shown == line)?;
        let col = shaped.index_for_x(point.x - bounds.left() - self.text_x + px(self.scroll_x))?;
        // A name the point only touches from outside does not count.
        motion::name_at(&self.buffer, Pos::new(line, col)).filter(|name| col < name.end.col)
    }

    /// The pointer moved, or Cmd was pressed or let go: the name under the pointer is
    /// underlined while Cmd is held.
    pub(super) fn update_link(&mut self, pointer: Point<Pixels>, held: Modifiers, cx: &mut Context<Self>) {
        let link = if held.platform && self.can_jump && !self.dragging { self.name_under(pointer, cx) } else { None };
        if link != self.link {
            self.link = link;
            cx.notify();
        }
    }

    pub(super) fn on_modifiers(&mut self, event: &ModifiersChangedEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.update_link(window.mouse_position(), event.modifiers, cx);
    }

    /// Cmd+click on a name: the cursor goes there, as with any click, and the editor block is
    /// asked to jump. Returns false when it was no such click.
    pub(super) fn click_name(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        // Without a helper to ask there is nothing to jump to: the click stays an ordinary
        // click (and may start a selection by dragging), as it always was.
        if !self.can_jump || !event.modifiers.platform || event.click_count != 1 || self.name_under(event.position, cx).is_none() {
            return false;
        }
        self.dragging = false;
        self.link = None;
        self.goal_col = None;
        let pos = self.pos_for_point(event.position, cx);
        self.move_head(pos, false, cx);
        cx.emit(EditorEvent::WantsDefinition);
        true
    }
}
