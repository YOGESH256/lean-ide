//! Plays a film from a video file: without sound, over and over, a few frames at a time.
//!
//! A film is far too large to be kept in memory whole. So a thread of its own takes one frame
//! after another out of the file and puts it into a short queue; whoever draws takes the frame
//! that is due out of that queue. While nobody draws, the queue is full and the thread sleeps.
//!
//! - `pacing.rs` decides which frame is shown at which moment. It knows nothing of files or
//!   of macOS, only of times.
//! - `patience.rs` decides whether a film that failed is tried again.
//! - `player.rs` is the thread and the queue between it and the window.
//! - `mac.rs` is the only part that talks to macOS: it takes the frames out of a file.
//!   `elsewhere.rs` stands in its place on other systems, where no film is played yet.

#[cfg(not(target_os = "macos"))]
mod elsewhere;
#[cfg(target_os = "macos")]
mod mac;
mod pacing;
mod patience;
mod player;

#[cfg(not(target_os = "macos"))]
pub use elsewhere::{Frame, open};
#[cfg(target_os = "macos")]
pub use mac::{Frame, open};
pub use pacing::{LONGEST_STEP, MOST_WAITING};
pub use player::{Player, Source, Taken};
