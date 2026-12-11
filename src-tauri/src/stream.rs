//! Output of child processes on its way to the webview. The webview has one thread for drawing,
//! typing and our TypeScript, so what crosses over must be few, finished pieces:
//!
//! - `batches` hands text over in bundles: at once when output is slow, at most one bundle per
//!   `WINDOW` (or per `MAX_BATCH` bytes) when it pours.
//! - `Gate` is the brake. Each bundle must be confirmed by the webview; with `MAX_UNCONFIRMED`
//!   outstanding we stop reading the pipe, so the program blocks on its own write instead of
//!   burying the UI.
//! - `frames` assembles Content-Length messages (LSP, DAP) and hands over whole bodies.

use crate::run::take_utf8;
use std::io::Read;
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_millis(8);
/// Bundles are small on purpose: the webview needs about a millisecond per kilobyte to lay text
/// out, and a click waits behind whatever bundle is being drawn.
const MAX_BATCH: usize = 8 * 1024;
const READ: usize = 8 * 1024;
const MAX_UNCONFIRMED: usize = 2;
/// A webview that confirms nothing for this long (reloading, gone) no longer holds the pipe.
const STALL: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    unconfirmed: usize,
    closed: bool,
}

impl Gate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Waits until the webview has room for one more bundle, then counts it.
    fn enter(&self) {
        let mut s = self.state.lock().unwrap();
        while s.unconfirmed >= MAX_UNCONFIRMED && !s.closed {
            let (next, wait) = self.changed.wait_timeout(s, STALL).unwrap();
            s = next;
            if wait.timed_out() {
                s.unconfirmed = 0;
            }
        }
        s.unconfirmed += 1;
    }

    /// The webview has shown one bundle.
    pub fn confirm(&self) {
        let mut s = self.state.lock().unwrap();
        s.unconfirmed = s.unconfirmed.saturating_sub(1);
        self.changed.notify_all();
    }

    /// The process was stopped: nothing waits for the webview any more.
    pub fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.changed.notify_all();
    }
}

/// Reads `reader` to its end and passes the text to `deliver` in bundles. The returned handle
/// finishes after the last bundle. With a gate, delivery waits for the webview's confirmations.
pub fn batches<R, F>(mut reader: R, gate: Option<Arc<Gate>>, mut deliver: F) -> JoinHandle<()>
where
    R: Read + Send + 'static,
    F: FnMut(String) + Send + 'static,
{
    // Bounded, so a held-up delivery holds up the reads, and through them the program.
    let (tx, rx) = sync_channel::<Vec<u8>>(8);
    std::thread::spawn(move || {
        let mut buf = vec![0u8; READ];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    std::thread::spawn(move || {
        let mut pending: Vec<u8> = Vec::new();
        let mut last: Option<Instant> = None;
        let mut open = true;
        while open {
            match rx.recv() {
                Ok(bytes) => pending.extend_from_slice(&bytes),
                Err(_) => break,
            }
            // A bundle went out moments ago: collect what else arrives until the window ends.
            if let Some(deadline) = last.map(|t| t + WINDOW) {
                while pending.len() < MAX_BATCH {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    match rx.recv_timeout(left) {
                        Ok(bytes) => pending.extend_from_slice(&bytes),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => {
                            open = false;
                            break;
                        }
                    }
                }
            }
            let text = take_utf8(&mut pending);
            if text.is_empty() {
                continue;
            }
            if let Some(gate) = &gate {
                gate.enter();
            }
            deliver(text);
            last = Some(Instant::now());
        }
        if !pending.is_empty() {
            deliver(String::from_utf8_lossy(&pending).into_owned());
        }
    })
}

/// Reads `reader` to its end and passes each complete Content-Length framed body to `deliver`.
pub fn frames<R, F>(mut reader: R, mut deliver: F) -> JoinHandle<()>
where
    R: Read + Send + 'static,
    F: FnMut(String) + Send + 'static,
{
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    for body in take_frames(&mut pending) {
                        deliver(body);
                    }
                }
            }
        }
    })
}

/// Takes every complete framed body out of `buf`; an unfinished message stays for the next read.
/// Lengths are bytes, as the protocols define them.
pub fn take_frames(buf: &mut Vec<u8>) -> Vec<String> {
    const SEP: &[u8] = b"\r\n\r\n";
    let mut bodies = Vec::new();
    let mut pos = 0;
    while let Some(found) = buf[pos..].windows(SEP.len()).position(|w| w == SEP) {
        let header_end = pos + found;
        let body_start = header_end + SEP.len();
        let Some(len) = content_length(&buf[pos..header_end]) else {
            // A header block without a length: skip it, so one bad line cannot wedge the stream.
            pos = body_start;
            continue;
        };
        if buf.len() < body_start + len {
            break;
        }
        bodies.push(String::from_utf8_lossy(&buf[body_start..body_start + len]).into_owned());
        pos = body_start + len;
    }
    buf.drain(..pos);
    bodies
}

fn content_length(header: &[u8]) -> Option<usize> {
    let header = String::from_utf8_lossy(header);
    header.split("\r\n").find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn frame(body: &str) -> Vec<u8> {
        format!("Content-Length: {}\r\n\r\n{}", body.len(), body).into_bytes()
    }

    #[test]
    fn two_messages_then_a_partial_one() {
        let (a, b, c) = (frame(r#"{"a":1}"#), frame(r#"{"b":"ü"}"#), frame(r#"{"c":3}"#));
        let all = [a, b, c.clone()].concat();
        let mut buf = all[..all.len() - 3].to_vec();
        assert_eq!(take_frames(&mut buf), vec![r#"{"a":1}"#, r#"{"b":"ü"}"#]);
        assert_eq!(buf.len(), c.len() - 3);
        buf.extend_from_slice(&all[all.len() - 3..]);
        assert_eq!(take_frames(&mut buf), vec![r#"{"c":3}"#]);
        assert!(buf.is_empty());
    }

    #[test]
    fn a_header_split_across_reads_waits_for_the_rest() {
        let f = frame(r#"{"ok":true}"#);
        let mut buf = f[..9].to_vec(); // "Content-L"
        assert!(take_frames(&mut buf).is_empty());
        assert_eq!(buf.len(), 9);
        buf.extend_from_slice(&f[9..]);
        assert_eq!(take_frames(&mut buf), vec![r#"{"ok":true}"#]);
    }

    #[test]
    fn length_counts_bytes_and_a_split_character_decodes_once_complete() {
        let body = r#"{"s":"日本語 héllo ✓"}"#;
        let f = frame(body);
        let mid = f.len() - 4;
        let mut buf = f[..mid].to_vec();
        assert!(take_frames(&mut buf).is_empty());
        buf.extend_from_slice(&f[mid..]);
        buf.extend_from_slice(&f);
        assert_eq!(take_frames(&mut buf), vec![body, body]);
    }

    #[test]
    fn a_header_without_a_length_is_skipped() {
        let mut buf = b"Garbage: x\r\n\r\n".to_vec();
        buf.extend_from_slice(&frame(r#"{"event":"exited"}"#));
        assert_eq!(take_frames(&mut buf), vec![r#"{"event":"exited"}"#]);
    }

    #[test]
    fn other_headers_and_letter_case_are_accepted() {
        let mut buf = b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\ncontent-length: 2\r\n\r\n{}".to_vec();
        assert_eq!(take_frames(&mut buf), vec!["{}"]);
    }

    /// Hands out one small piece per read, like a program printing line by line.
    struct Lines(usize);
    impl Read for Lines {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0 == 0 {
                return Ok(0);
            }
            self.0 -= 1;
            let line = b"hello world\n";
            buf[..line.len()].copy_from_slice(line);
            Ok(line.len())
        }
    }

    #[test]
    fn pouring_output_arrives_in_few_bundles_with_nothing_lost() {
        let (tx, rx) = channel::<String>();
        batches(Lines(20_000), None, move |text| tx.send(text).unwrap()).join().unwrap();
        let bundles: Vec<String> = rx.iter().collect();
        assert_eq!(bundles.concat().len(), 20_000 * 12);
        assert!(bundles.len() < 2_000, "{} bundles for 20000 writes", bundles.len());
        assert!(bundles.iter().all(|b| b.len() <= MAX_BATCH + READ));
    }

    #[test]
    fn the_gate_holds_delivery_until_the_webview_confirms() {
        let gate = Gate::new();
        let (tx, rx) = channel::<String>();
        let done = batches(Lines(200_000), Some(gate.clone()), move |text| tx.send(text).unwrap());
        let wait = Duration::from_millis(300);
        for _ in 0..MAX_UNCONFIRMED {
            rx.recv_timeout(wait).expect("a bundle within the limit");
        }
        assert!(rx.recv_timeout(wait).is_err(), "delivery went past the limit without a confirmation");
        gate.confirm();
        rx.recv_timeout(wait).expect("one more bundle after one confirmation");
        gate.close();
        done.join().unwrap();
    }
}
