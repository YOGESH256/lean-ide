//! Takes the frames out of a video file with macOS's own decoder (AVFoundation).
//!
//! Only the track with the pictures is ever read. The sound in the file, if there is any, is
//! not opened at all, so a film cannot make a noise.

use crate::player::{Source, Taken};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::AnyThread;
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderOutput, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetReaderVideoCompositionOutput, AVAssetTrack, AVMediaTypeVideo,
    AVMutableVideoComposition, AVURLAsset, AVVideoColorPrimariesKey, AVVideoColorPrimaries_ITU_R_709_2, AVVideoColorPropertiesKey, AVVideoTransferFunctionKey,
    AVVideoTransferFunction_ITU_R_709_2, AVVideoYCbCrMatrixKey, AVVideoYCbCrMatrix_ITU_R_601_4,
};
use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_video::{
    CVPixelBuffer, kCVPixelBufferHeightKey, kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};
use std::path::Path;

/// The longest side a frame is decoded to, in pixels. A larger film is made smaller while it
/// is decoded: behind text nobody sees the difference, and a frame of 3840 by 2160 pixels
/// takes 12 MB where one of 2560 by 1440 takes 5.
const LONGEST_SIDE: f64 = 2560.0;

/// One decoded frame, in the memory it shares with the graphics card.
#[derive(Clone)]
pub struct Frame(pub CFRetained<CVPixelBuffer>);

// SAFETY: a frame is made on the film's thread and drawn on the window's. Nobody writes into
// it once it is decoded, and the system counts who holds it in a way that is safe from any
// thread, so it may be handed over and let go of anywhere.
unsafe impl Send for Frame {}

/// Opens the film in a file. The error says in a few words why it cannot be played.
pub fn open(path: &Path) -> Result<impl Source<Frame = Frame> + use<>, String> {
    autoreleasepool(|_| {
        let path = path.to_str().ok_or("its name cannot be read")?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        // SAFETY: the address is a file's and there are no options that could be wrong.
        let asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
        let track = picture_track(&asset).ok_or("there is no film in it that macOS can play")?;
        // SAFETY: both only read what the track says about itself.
        let (stored, turn) = unsafe { (track.naturalSize(), track.preferredTransform()) };
        // A phone held upright films lying down and notes that the film has to be turned.
        let is_turned = turn.b != 0.0 || turn.c != 0.0 || turn.a < 0.0 || turn.d < 0.0;
        let (width, height) = if is_turned {
            ((turn.a * stored.width + turn.c * stored.height).abs(), (turn.b * stored.width + turn.d * stored.height).abs())
        } else {
            (stored.width, stored.height)
        };
        let size = fitting(width, height).ok_or("its pictures have no size")?;
        Ok(FileSource { asset, track, is_turned, size, reading: None })
    })
}

/// The track with the pictures; None when the file has none (or is no film at all).
fn picture_track(asset: &AVURLAsset) -> Option<Retained<AVAssetTrack>> {
    // SAFETY: a name the system defines; it is there on every macOS this program runs on.
    let video = unsafe { AVMediaTypeVideo }?;
    // This waits until the start of the file is read. It is called on the film's own thread,
    // which may wait. (The newer way calls back later, which would only be more to follow.)
    // SAFETY: the asset is alive and the kind of track is one the system knows.
    #[allow(deprecated)]
    let tracks = unsafe { asset.tracksWithMediaType(video) };
    tracks.firstObject()
}

/// The size to decode frames of the given size to: the same shape, no side longer than
/// `LONGEST_SIDE`, and even numbers (the colours are kept for squares of two by two pixels).
fn fitting(width: f64, height: f64) -> Option<(usize, usize)> {
    let longest = width.max(height);
    // Written so that a size that is no number at all is refused too.
    if !(width >= 1.0 && height >= 1.0 && longest.is_finite()) {
        return None;
    }
    let scale = (LONGEST_SIDE / longest).min(1.0);
    let even = |side: f64| ((side * scale / 2.0).round() as usize * 2).max(2);
    Some((even(width), even(height)))
}

/// A film in a file.
struct FileSource {
    asset: Retained<AVURLAsset>,
    track: Retained<AVAssetTrack>,
    /// The film has to be turned (or mirrored) to be shown the right way up.
    is_turned: bool,
    /// Width and height of the frames that come out.
    size: (usize, usize),
    /// The pass through the film that is under way. A reader goes through a film once; for
    /// every new start there is a new one.
    reading: Option<Reading>,
}

struct Reading {
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderOutput>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        // SAFETY: frames are only asked for on this same thread, so never at the same time.
        unsafe { self.reader.cancelReading() };
    }
}

impl FileSource {
    /// Where the frames come out. The common way hands on what the decoder gives; a film that
    /// has to be turned goes through the system's way of putting films together, which turns it.
    fn output(&self) -> Result<Retained<AVAssetReaderOutput>, String> {
        let settings = wanted(self.size)?;
        if !self.is_turned {
            // SAFETY: the settings are of the kinds the system documents (see `wanted`).
            let output = unsafe { AVAssetReaderTrackOutput::initWithTrack_outputSettings(AVAssetReaderTrackOutput::alloc(), &self.track, Some(&settings)) };
            return Ok(output.into_super());
        }
        let tracks = NSArray::from_slice(&[&*self.track]);
        // SAFETY: the settings are as above, and the track belongs to the asset the
        // composition is made for.
        unsafe {
            let output = AVAssetReaderVideoCompositionOutput::initWithVideoTracks_videoSettings(AVAssetReaderVideoCompositionOutput::alloc(), &tracks, Some(&settings));
            #[allow(deprecated)]
            let composition = AVMutableVideoComposition::videoCompositionWithPropertiesOfAsset(&self.asset);
            output.setVideoComposition(Some(&composition));
            Ok(output.into_super())
        }
    }
}

impl Source for FileSource {
    type Frame = Frame;

    fn rewind(&mut self) -> Result<(), String> {
        // The old reader goes first: there are never two at work for one film.
        self.reading = None;
        autoreleasepool(|_| {
            let output = self.output()?;
            // SAFETY: the reader and its output are new, belong to the same asset, and are
            // used on this thread only; the output is added before the reading starts.
            unsafe {
                let reader = AVAssetReader::assetReaderWithAsset_error(&self.asset).map_err(|why| why.localizedDescription().to_string())?;
                // The frames are not written into, so there is no need for a copy of each.
                output.setAlwaysCopiesSampleData(false);
                if !reader.canAddOutput(&output) {
                    return Err("macOS cannot decode it".into());
                }
                reader.addOutput(&output);
                if !reader.startReading() {
                    return Err(reason(&reader));
                }
                self.reading = Some(Reading { reader, output });
            }
            Ok(())
        })
    }

    fn next(&mut self) -> Result<Option<Taken<Frame>>, String> {
        let Some(reading) = &self.reading else { return Ok(None) };
        // The system puts things aside while it decodes and lets go of them at the end of a
        // "pool". Without one per frame they would pile up for as long as the film plays.
        autoreleasepool(|_| {
            loop {
                // SAFETY: the reader has started, and this thread is the only one that asks.
                let Some(sample) = (unsafe { reading.output.copyNextSampleBuffer() }) else {
                    // SAFETY: only asks how the reading ended.
                    let status = unsafe { reading.reader.status() };
                    return if status == AVAssetReaderStatus::Failed { Err(reason(&reading.reader)) } else { Ok(None) };
                };
                // SAFETY: the sample is alive and complete; these only read from it.
                let (picture, at, lasts) = unsafe { (sample.image_buffer(), sample.presentation_time_stamp().seconds(), sample.duration().seconds()) };
                // Now and then a sample carries no picture (a mark at a cut): on to the next.
                if let Some(picture) = picture.filter(|_| at.is_finite()) {
                    return Ok(Some(Taken { frame: Frame(picture), at, lasts: Some(lasts).filter(|lasts| lasts.is_finite()) }));
                }
            }
        })
    }
}

/// What macOS says is wrong with a film.
fn reason(reader: &AVAssetReader) -> String {
    // SAFETY: only reads the error the reader keeps.
    unsafe { reader.error() }.map_or_else(|| "macOS cannot decode it".into(), |why| why.localizedDescription().to_string())
}

/// How the frames are wanted: exactly as the toolkit draws them.
///
/// - One plane with the brightness and one, half as large, with two colour parts, each value
///   from 0 to 255 ("420 full range"). The toolkit refuses anything else.
/// - The toolkit turns these into red, green and blue by the rule of the older standard, 601.
///   Most films are made by the newer one, 709 (or by the ones for very bright films), and
///   drawn as they are their colours would be off. So the decoder is asked to change them.
/// - In memory the graphics card can read directly.
fn wanted((width, height): (usize, usize)) -> Result<Retained<NSDictionary<NSString, AnyObject>>, String> {
    // SAFETY: all of these are names the system defines and never changes.
    let (format_key, width_key, height_key, metal_key) =
        unsafe { (kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelBufferHeightKey, kCVPixelBufferMetalCompatibilityKey) };
    // SAFETY: as above.
    let colour_names = unsafe {
        [
            AVVideoColorPropertiesKey,
            AVVideoColorPrimariesKey,
            AVVideoColorPrimaries_ITU_R_709_2,
            AVVideoTransferFunctionKey,
            AVVideoTransferFunction_ITU_R_709_2,
            AVVideoYCbCrMatrixKey,
            AVVideoYCbCrMatrix_ITU_R_601_4,
        ]
    };
    let [Some(colours_key), Some(primaries_key), Some(primaries), Some(transfer_key), Some(transfer), Some(matrix_key), Some(matrix)] = colour_names else {
        return Err("this macOS cannot change its colours".into());
    };
    let colours = NSDictionary::<NSString, NSString>::from_slices(&[primaries_key, transfer_key, matrix_key], &[primaries, transfer, matrix]);
    let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
    let (width, height, yes) = (NSNumber::new_usize(width), NSNumber::new_usize(height), NSNumber::new_bool(true));
    let name = |key: &'static CFString| -> &'static NSString { key.as_ref() };
    let keys = [name(format_key), name(width_key), name(height_key), name(metal_key), colours_key];
    let values: [&AnyObject; 5] = [&format, &width, &height, &yes, &colours];
    Ok(NSDictionary::from_slices(&keys, &values))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_film_is_made_smaller_and_keeps_its_shape() {
        assert_eq!(fitting(1920.0, 1080.0), Some((1920, 1080)));
        assert_eq!(fitting(3840.0, 2160.0), Some((2560, 1440)));
        assert_eq!(fitting(2160.0, 3840.0), Some((1440, 2560)));
        // Odd sizes become even ones, and nothing becomes 0.
        assert_eq!(fitting(63.0, 1.0), Some((64, 2)));
        assert_eq!(fitting(100_000.0, 1.0), Some((2560, 2)));
    }

    #[test]
    fn a_size_that_makes_no_sense_is_refused() {
        for (width, height) in [(0.0, 10.0), (10.0, 0.0), (f64::NAN, 10.0), (10.0, f64::NAN), (f64::INFINITY, 10.0)] {
            assert_eq!(fitting(width, height), None);
        }
    }
}
