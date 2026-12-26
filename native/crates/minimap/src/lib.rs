//! What the Minimap block has to work out before anything is drawn. No screen code here.
//!
//! It goes in three steps, and each is kept until something it depends on changes:
//! 1. `FileBars`: for every line of the file, where its words are and in which colour. Depends
//!    on the text only.
//! 2. `Fit`: how the lines share the height there is. Depends on the number of lines and on
//!    the height only.
//! 3. `Picture`: the bars to paint, row by row. Depends on the first two.

mod bars;
mod fit;
mod picture;

pub use bars::{Bar, COLUMNS, FileBars, MOST_COLOURED_BYTES, MOST_COLOURED_LINES, Tone, line_bars};
pub use fit::{Fit, last_line_touched, middle_scroll};
pub use picture::{MOST_BARS, MOST_LINES_LOOKED_AT, Picture, RowBar, STRENGTHS};
