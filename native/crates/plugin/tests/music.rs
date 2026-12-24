//! The music kit's plugin, run for real. Under test it plays nothing out loud: the sound is
//! worked out and timed, and the picture moves, but no program that makes sound is started.
//! The plugin is a Python program. Where there is no `python3`, these tests say so and pass.

mod common;

use common::{Session, folder, has, opened, shown, status};
use plugin::{FromPlugin, Id, Mark, Shape, ToPlugin};
use std::path::PathBuf;
use std::process::Command;

fn plugin_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kits/music/plugins/music")
}

/// The marks of the drawing in what the block was last asked to show.
fn marks(said: &[FromPlugin]) -> Vec<Mark> {
    let last = said.iter().rev().find_map(|message| if let FromPlugin::Show { shapes, .. } = message { Some(shapes) } else { None }).unwrap();
    last.iter().find_map(|shape| if let Shape::Draw { drawing, .. } = shape { Some(drawing.marks.clone()) } else { None }).unwrap_or_default()
}

/// Whether the picture has the line that shows where the playing is: the one upright line
/// that reaches from the top of the notes to their bottom and is not a bar line (those are
/// faint, this one is drawn in the colour of text).
fn has_playing_line(said: &[FromPlugin]) -> bool {
    marks(said).iter().any(|mark| matches!(mark, Mark::Line { stroke, .. } if stroke.width > 1.2 && stroke.width < 1.8))
}

#[test]
fn a_song_is_read_and_its_sound_worked_out_as_musicians_expect() {
    if !has("python3") {
        return;
    }
    // The parts that need no editor have tests of their own, in Python.
    let tests = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/music/song_test.py");
    let output = Command::new("python3").arg(&tests).output().unwrap();
    assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
}

#[test]
fn a_song_is_shown_played_and_followed_by_a_moving_line() {
    if !has("python3") {
        return;
    }
    let (project, data) = (folder("music", "play"), folder("music", "play-data"));
    // Two notes at a quick pace: four tenths of a second of music.
    let song = project.join("tiny.song");
    std::fs::write(&song, "// a very short song\ntempo 300\nlead: c4 e4\n").unwrap();
    let mut session = Session::start(&plugin_folder(), &project, &data);
    session.until_shown("player", "tiny.song  ·  2 beats  ·  0.4 s");
    let at_rest = shown(&session.said, "player");
    assert_eq!(&at_rest[..4], ["[New]", "[Play]", "tiny.song  ·  2 beats  ·  0.4 s", "a drawing of 6 marks"]);
    assert!(!has_playing_line(&session.said));

    // Play: the button turns into Stop, and the picture gets the line that moves.
    session.click("play");
    session.until("the song to play", |said| shown(said, "player").contains(&"[Stop]".to_string()) && has_playing_line(said));
    // When the song is over, the button is Play again and the line is gone; the picture now
    // shows how loud the song is from start to end (150 lines in place of the hint).
    session.until("the song to end", |said| shown(said, "player").contains(&"[Play]".to_string()) && !has_playing_line(said));
    assert!(shown(&session.said, "player").contains(&"a drawing of 155 marks".to_string()), "{:?}", shown(&session.said, "player"));

    // A click into the picture plays from there; Stop ends it at once.
    session.tell(&ToPlugin::Click { id: Id::text("roll"), row: None, at: Some([300.0, 80.0]), inputs: vec![] });
    session.until("the song to play from the middle", |said| has_playing_line(said));
    session.click("play");
    session.until("the song to stop", |said| shown(said, "player").contains(&"[Play]".to_string()) && !has_playing_line(said));
    session.finish();
    // Under test no sound file is written and no program started.
    assert!(std::fs::read_dir(&data).unwrap().next().is_none());
}

#[test]
fn a_mistake_in_a_song_is_named_and_a_new_song_starts_from_a_tune() {
    if !has("python3") {
        return;
    }
    let (project, data) = (folder("music", "new"), folder("music", "new-data"));
    let mut session = Session::start(&plugin_folder(), &project, &data);
    session.until_shown("player", "No song yet. Type a name above and press Enter.");

    // A name typed at the top makes a song that can be played as it is.
    session.tell(&ToPlugin::Input { id: Id::text("new"), text: "First try".into() });
    session.until("the new song to be opened", |said| opened(said).len() == 1);
    let made = project.join("First-try.song");
    assert_eq!(opened(&session.said), [(made.to_string_lossy().into_owned(), Some(5))]);
    assert!(std::fs::read_to_string(&made).unwrap().starts_with("// First try\ntempo 110\nwave triangle\n\nlead: c4 c4 g4 g4"));
    session.until_shown("player", "First-try.song  ·  16 beats  ·  8.7 s");

    // Saving it with a mistake: the line is named, in the block and in the status bar, and
    // Play does nothing.
    std::fs::write(&made, "tempo 100\nlead: c4 d4\nlead: e4 h4 g4\n").unwrap();
    session.save(&made);
    let problem = "Line 3: \"h4\" is not a note. A note is a letter from a to g with its octave, like c4, f#3 or bb2. A rest is -.";
    session.until_shown("player", problem);
    session.until("the mistake in the status bar", |said| status(said) == problem);
    let heard = session.said.len();
    session.click("play");
    // The plugin answers every click by saying what it shows: two messages, block and status bar.
    session.until("an answer to Play", |said| said.len() >= heard + 2);
    assert!(!shown(&session.said, "player").contains(&"[Stop]".to_string()));
    // Put right and saved again, it is a song once more.
    std::fs::write(&made, "tempo 100\nlead: c4 d4\nlead: e4 f4 g4\n").unwrap();
    session.save(&made);
    session.until_shown("player", "First-try.song  ·  5 beats  ·  3.0 s");
    let said = session.finish();
    assert_eq!(status(&said), "");
}
