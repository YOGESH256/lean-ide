//! Systems other than macOS: there a film is not played yet, and the template is told so.

use crate::player::{Source, Taken};
use std::path::Path;

/// A decoded frame. There is none on these systems, and this type has no value: whatever is
/// written for a frame can be compiled here and is never run.
#[derive(Clone)]
pub enum Frame {}

/// A film that is never opened (see `open`).
struct NoSource;

impl Source for NoSource {
    type Frame = Frame;

    fn rewind(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Taken<Frame>>, String> {
        Ok(None)
    }
}

/// Opens the film in a file: here only to say that it cannot be played.
pub fn open(_path: &Path) -> Result<impl Source<Frame = Frame> + use<>, String> {
    Err::<NoSource, _>("films are played on the Mac only for now".into())
}
