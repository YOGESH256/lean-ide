//! Real films, decoded by macOS. `films/steps.mp4` is two seconds long, 64 by 48 pixels, ten
//! frames a second, without sound: its left half is always the same red, its right half is a
//! grey that gets lighter with every frame, so that a frame can be told by its brightness.
//! `films/turned.mov` is the same film with the note that it has to be turned by a quarter.
//!
//! They were made once with ffmpeg, which the tests do not need: `geq` for the colours,
//! `-c:v libx264 -crf 2 -bf 0`, and `-display_rotation 90 -c copy` for the turned one.
#![cfg(target_os = "macos")]

use film::{Frame, MOST_WAITING, Player, Source};
use objc2_core_video::{
    CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType, CVPixelBufferGetPlaneCount,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A file of the folder `films` next to this test.
fn film_file(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/films").join(name)
}

fn size_of(frame: &Frame) -> (usize, usize) {
    (CVPixelBufferGetWidth(&frame.0), CVPixelBufferGetHeight(&frame.0))
}

/// The colour of one pixel as red, green and blue, worked out as the toolkit does it on the
/// graphics card (`surface_fragment` in its shaders).
fn colour_at(frame: &Frame, x: usize, y: usize) -> [i32; 3] {
    let byte = |plane: usize, column: usize, row: usize| {
        let at = CVPixelBufferGetBytesPerRowOfPlane(&frame.0, plane) * row + column;
        // SAFETY: the frame is locked below for as long as this is called, and the callers
        // stay inside its size.
        f32::from(unsafe { *CVPixelBufferGetBaseAddressOfPlane(&frame.0, plane).cast::<u8>().add(at) })
    };
    assert!(x < size_of(frame).0 && y < size_of(frame).1);
    // SAFETY: locked before the reading and unlocked after it, on this one thread.
    unsafe { CVPixelBufferLockBaseAddress(&frame.0, CVPixelBufferLockFlags::ReadOnly) };
    let (light, blue_part, red_part) = (byte(0, x, y), byte(1, x / 2 * 2, y / 2) - 128.0, byte(1, x / 2 * 2 + 1, y / 2) - 128.0);
    // SAFETY: as above.
    unsafe { CVPixelBufferUnlockBaseAddress(&frame.0, CVPixelBufferLockFlags::ReadOnly) };
    let colour = [light + 1.402 * red_part, light - 0.3441 * blue_part - 0.7141 * red_part, light + 1.772 * blue_part];
    colour.map(|part| part.round() as i32)
}

/// All frames of one pass through a film, with the moments they are shown at.
fn frames_of(source: &mut impl Source<Frame = Frame>) -> Vec<(f64, Frame)> {
    source.rewind().unwrap();
    let mut frames = Vec::new();
    while let Some(taken) = source.next().unwrap() {
        frames.push((taken.at, taken.frame));
    }
    frames
}

/// Whether two colours are the same but for what the packing of a film loses.
fn is_near(colour: [i32; 3], wanted: [i32; 3]) -> bool {
    colour.iter().zip(wanted).all(|(part, wanted)| (part - wanted).abs() <= 6)
}

#[test]
fn frames_have_the_size_and_the_format_the_toolkit_draws() {
    let mut source = film::open(&film_file("steps.mp4")).unwrap();
    let frames = frames_of(&mut source);
    assert_eq!(frames.len(), 20);
    for (_, frame) in &frames {
        assert_eq!(size_of(frame), (64, 48));
        assert_eq!(CVPixelBufferGetPixelFormatType(&frame.0), kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
        assert_eq!(CVPixelBufferGetPlaneCount(&frame.0), 2);
    }
}

#[test]
fn colours_come_out_as_they_were_filmed() {
    let mut source = film::open(&film_file("steps.mp4")).unwrap();
    let (_, first) = &frames_of(&mut source)[0];
    let (red, grey) = (colour_at(first, 10, 20), colour_at(first, 50, 20));
    assert!(is_near(red, [200, 30, 30]), "{red:?}");
    assert!(is_near(grey, [40, 40, 40]), "{grey:?}");
}

#[test]
fn later_moments_give_other_frames_and_the_film_can_start_again() {
    let mut source = film::open(&film_file("steps.mp4")).unwrap();
    for _ in 0..3 {
        let frames = frames_of(&mut source);
        assert_eq!(frames.len(), 20);
        for (index, (at, frame)) in frames.iter().enumerate() {
            assert!((at - index as f64 * 0.1).abs() < 0.001, "frame {index} is shown at {at}");
            let grey = 40 + index as i32 * 10;
            assert!(is_near(colour_at(frame, 50, 20), [grey; 3]), "frame {index}: {:?}", colour_at(frame, 50, 20));
        }
    }
}

#[test]
fn a_film_that_was_taken_upright_is_turned() {
    let mut source = film::open(&film_file("turned.mov")).unwrap();
    let frames = frames_of(&mut source);
    assert!(frames.len() >= 19, "{}", frames.len());
    let (_, first) = &frames[0];
    assert_eq!(size_of(first), (48, 64));
    assert_eq!(CVPixelBufferGetPixelFormatType(&first.0), kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
    // The red that was on the left is at the bottom now.
    let (top, bottom) = (colour_at(first, 24, 10), colour_at(first, 24, 54));
    assert!(is_near(top, [40, 40, 40]) && is_near(bottom, [200, 30, 30]), "{top:?} {bottom:?}");
}

#[test]
fn a_file_that_is_no_film_says_so() {
    let folder = std::env::temp_dir().join(format!("lean-film-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (words, nothing) = (folder.join("words.mp4"), folder.join("nothing.mov"));
    std::fs::write(&words, "These are only words.").unwrap();
    std::fs::write(&nothing, "").unwrap();
    for file in [&words, &nothing, &folder, &folder.join("missing.mp4")] {
        assert!(film::open(file).is_err(), "{}", file.display());
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Plays the film as the window does it: a look sixty times a second, in real time.
#[test]
fn a_film_plays_past_its_end_with_a_few_frames_in_memory() {
    let file = film_file("steps.mp4");
    let player = Player::start(move || film::open(&file));
    let start = Instant::now();
    let mut shown = Vec::new();
    while start.elapsed() < Duration::from_secs(3) {
        if let Some((number, frame)) = player.look(start.elapsed().as_secs_f64(), true)
            && shown.last().is_none_or(|(last, _)| *last != number)
        {
            shown.push((number, colour_at(&frame, 50, 20)[0]));
        }
        assert!(player.waiting() <= MOST_WAITING);
        std::thread::sleep(Duration::from_millis(16));
    }
    assert_eq!(player.problem(), None);
    // It got lighter up to the end of the film, and then began again with the dark.
    let light: Vec<i32> = shown.iter().map(|(_, light)| *light).collect();
    let again = light.windows(2).position(|pair| pair[1] < pair[0]).expect("the film did not start again");
    assert!(light[again] > 200 && light[again + 1] < 80, "{light:?}");
    assert!(light.len() > again + 3, "{light:?}");
}
