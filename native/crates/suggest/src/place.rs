//! Where the list is drawn, so that it stays inside the editor.

use crate::MOST_ROWS;

/// The list's place in the editor, in pixels from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub left: f32,
    pub top: f32,
    /// How many rows there is room for.
    pub rows: usize,
}

/// What the place depends on, all in pixels.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// How wide and how high the editor is.
    pub editor: (f32, f32),
    /// Where the word begins that is being typed: how far right, and the top of its line.
    pub word: (f32, f32),
    pub line_height: f32,
    /// How wide the list would like to be, and how high a row of it is.
    pub width: f32,
    pub row_height: f32,
    /// What the list adds above and below its rows, both together.
    pub frame: f32,
}

/// Places a list of `count` suggestions: under the line, starting at the word. Near the
/// bottom it goes above the line, and near the right edge it moves left. When neither side has
/// room for all rows, the larger side gets as many as fit there.
pub fn place(room: Room, count: usize) -> Placed {
    let wanted = count.min(MOST_ROWS);
    let fitting = |height: f32| ((height - room.frame) / room.row_height).floor().max(0.0) as usize;
    let below = room.word.1 + room.line_height;
    let (rows_above, rows_below) = (fitting(room.word.1), fitting(room.editor.1 - below));
    let is_above = rows_below < wanted && rows_above > rows_below;
    // At least one row is always there: a list that has the keys must be seen.
    let rows = wanted.min(if is_above { rows_above } else { rows_below }).max(1);
    let height = rows as f32 * room.row_height + room.frame;
    let left = room.word.0.min(room.editor.0 - room.width).max(0.0);
    let top = if is_above { room.word.1 - height } else { below };
    Placed { left, top, rows }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(x: f32, y: f32) -> Room {
        Room { editor: (800.0, 600.0), word: (x, y), line_height: 20.0, width: 300.0, row_height: 22.0, frame: 10.0 }
    }

    #[test]
    fn the_list_is_under_the_line_and_goes_above_it_near_the_bottom() {
        assert_eq!(place(room(100.0, 40.0), 30), Placed { left: 100.0, top: 60.0, rows: 10 });
        // Ten rows are 230 high: from line 400 on they no longer fit below.
        assert_eq!(place(room(100.0, 400.0), 30), Placed { left: 100.0, top: 170.0, rows: 10 });
        // A short list still fits there.
        assert_eq!(place(room(100.0, 400.0), 3), Placed { left: 100.0, top: 420.0, rows: 3 });
    }

    #[test]
    fn it_moves_left_at_the_right_edge_and_never_past_the_left_one() {
        assert_eq!(place(room(700.0, 40.0), 5).left, 500.0);
        let narrow = Room { editor: (200.0, 600.0), ..room(50.0, 40.0) };
        assert_eq!(place(narrow, 5).left, 0.0);
    }

    #[test]
    fn a_low_editor_shows_fewer_rows_on_its_larger_side() {
        let low = |y: f32| Room { editor: (800.0, 160.0), ..room(0.0, y) };
        assert_eq!(place(low(20.0), 30), Placed { left: 0.0, top: 40.0, rows: 5 });
        assert_eq!(place(low(120.0), 30), Placed { left: 0.0, top: 0.0, rows: 5 });
        // No room at all: one row all the same.
        let none = Room { editor: (800.0, 20.0), ..room(0.0, 0.0) };
        assert_eq!(place(none, 30).rows, 1);
    }
}
