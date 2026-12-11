//! Running programs. Output is streamed to the webview as `run-output` events so the editor
//! never waits on a process; a run can be killed by id. Output travels in bundles, and the webview
//! confirms each one (`run_ack`), so a program that prints without end cannot bury the UI.

use std::collections::HashMap;
use crate::stream::Gate;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Collected output is capped; the UI streams everything, this is only what the final result carries.
const MAX_COLLECT: usize = 1_000_000;
const SYNTAX_CHECK_DEADLINE: Duration = Duration::from_secs(5);
use tauri::{AppHandle, Emitter, State};

#[derive(Default)]
pub struct Runs {
    children: Mutex<HashMap<u64, Arc<Mutex<Option<Child>>>>>,
    /// Open stdin pipes, so the learner can answer `input()` from the output panel.
    stdins: Mutex<HashMap<u64, ChildStdin>>,
    /// The brake on each run's output; see stream.rs.
    gates: Mutex<HashMap<u64, Arc<Gate>>>,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    exit_code: Option<i32>,
    stdout: String,
    stderr: String,
    duration_ms: u128,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase", untagged)]
enum Chunk {
    Text { stream: &'static str, text: String },
    Done { done: bool, exit_code: Option<i32>, duration_ms: u128 },
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct RunEvent {
    run_id: u64,
    chunk: Chunk,
}

#[derive(serde::Deserialize, serde::Serialize, Clone)]
pub struct SyntaxIssue {
    line: u32,
    col: u32,
    message: String,
    kind: String,
}

fn base_command(argv: &[String], cwd: Option<&str>, env: Option<&HashMap<String, String>>) -> Result<Command, String> {
    let (program, args) = argv.split_first().ok_or("Empty command")?;
    let mut cmd = Command::new(program);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    // A minimal, predictable environment: the pack's runtime should not pick up the user's
    // shell customisations. PATH is the app's search path so runtimes resolve their own helpers;
    // anything language-specific comes from the pack (`runtime.env`).
    cmd.env_clear();
    for key in ["HOME", "USER", "LANG", "TMPDIR", "SystemRoot", "USERPROFILE", "TEMP"] {
        if let Ok(v) = std::env::var(key) {
            cmd.env(key, v);
        }
    }
    cmd.env("PATH", crate::paths::path_env(None));
    for (k, v) in env.into_iter().flatten() {
        cmd.env(k, v);
    }
    // Own process group, so Stop can take the whole tree (a script that spawned helpers) with it.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    Ok(cmd)
}

fn pump<R: Read + Send + 'static>(reader: R, stream: &'static str, run_id: u64, app: AppHandle, collect: Arc<Mutex<String>>, gate: Arc<Gate>) -> std::thread::JoinHandle<()> {
    crate::stream::batches(reader, Some(gate), move |text| {
        push_bounded(&collect, &text);
        let _ = app.emit("run-output", RunEvent { run_id, chunk: Chunk::Text { stream, text } });
    })
}

/// Takes all decodable text out of `pending`. Invalid bytes become U+FFFD and are consumed;
/// only a genuinely incomplete multibyte tail is kept for the next read.
pub fn take_utf8(pending: &mut Vec<u8>) -> String {
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(s) => {
                out.push_str(s);
                pending.clear();
                return out;
            }
            Err(e) => {
                let good = e.valid_up_to();
                out.push_str(std::str::from_utf8(&pending[..good]).unwrap_or(""));
                match e.error_len() {
                    Some(bad) => {
                        out.push('\u{FFFD}');
                        pending.drain(..good + bad);
                    }
                    None => {
                        pending.drain(..good);
                        return out; // incomplete tail stays
                    }
                }
            }
        }
    }
}

fn push_bounded(collect: &Arc<Mutex<String>>, text: &str) {
    let mut buf = collect.lock().unwrap();
    buf.push_str(text);
    if buf.len() > MAX_COLLECT {
        // Keep the tail: the error is at the end.
        let cut = buf.len() - MAX_COLLECT / 2;
        let cut = buf.char_indices().map(|(i, _)| i).find(|&i| i >= cut).unwrap_or(0);
        buf.drain(..cut);
    }
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        // Negative pid = the process group we created at spawn.
        let _ = Command::new("kill").args(["-9", &format!("-{}", child.id())]).status();
    }
    let _ = child.kill();
}

#[tauri::command]
pub async fn run_program(app: AppHandle, runs: State<'_, Runs>, run_id: u64, argv: Vec<String>, cwd: Option<String>, pack_id: String, env: Option<HashMap<String, String>>) -> Result<RunResult, String> {
    let _ = pack_id; // Reserved: per-pack sandbox policy lands with third-party packs.
    let start = Instant::now();
    let mut cmd = base_command(&argv, cwd.as_deref(), env.as_ref())?;
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("Could not start {}: {e}", argv[0]))?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let stderr = child.stderr.take().ok_or("no stderr")?;
    if let Some(stdin) = child.stdin.take() {
        runs.stdins.lock().unwrap().insert(run_id, stdin);
    }

    let slot = Arc::new(Mutex::new(Some(child)));
    runs.children.lock().unwrap().insert(run_id, slot.clone());

    let out_buf = Arc::new(Mutex::new(String::new()));
    let err_buf = Arc::new(Mutex::new(String::new()));
    let gate = Gate::new();
    runs.gates.lock().unwrap().insert(run_id, gate.clone());
    let t_out = pump(stdout, "stdout", run_id, app.clone(), out_buf.clone(), gate.clone());
    let t_err = pump(stderr, "stderr", run_id, app.clone(), err_buf.clone(), gate);

    let status = tauri::async_runtime::spawn_blocking(move || {
        let _ = t_out.join();
        let _ = t_err.join();
        // Poll instead of a blocking wait, so the mutex is free for kill_run between polls.
        loop {
            {
                let mut guard = slot.lock().unwrap();
                match guard.as_mut() {
                    Some(child) => match child.try_wait() {
                        Ok(Some(status)) => return status.code(),
                        Ok(None) => {}
                        Err(_) => return None,
                    },
                    None => return None,
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    })
    .await
    .map_err(|e| e.to_string())?;

    runs.children.lock().unwrap().remove(&run_id);
    runs.stdins.lock().unwrap().remove(&run_id);
    runs.gates.lock().unwrap().remove(&run_id);
    let duration_ms = start.elapsed().as_millis();
    let _ = app.emit("run-output", RunEvent { run_id, chunk: Chunk::Done { done: true, exit_code: status, duration_ms } });
    let stdout = out_buf.lock().unwrap().clone();
    let stderr = err_buf.lock().unwrap().clone();
    Ok(RunResult { exit_code: status, stdout, stderr, duration_ms })
}

/// Sends one line to the running program's stdin.
#[tauri::command]
pub fn write_stdin(runs: State<'_, Runs>, run_id: u64, text: String) -> Result<(), String> {
    let mut map = runs.stdins.lock().unwrap();
    let stdin = map.get_mut(&run_id).ok_or("Program is not waiting for input")?;
    stdin.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    stdin.flush().map_err(|e| e.to_string())
}

/// Closes stdin so a program reading until EOF can finish.
#[tauri::command]
pub fn close_stdin(runs: State<'_, Runs>, run_id: u64) -> Result<(), String> {
    runs.stdins.lock().unwrap().remove(&run_id);
    Ok(())
}

/// The webview has shown one bundle of this run's output.
#[tauri::command]
pub fn run_ack(runs: State<'_, Runs>, run_id: u64) {
    if let Some(gate) = runs.gates.lock().unwrap().get(&run_id) {
        gate.confirm();
    }
}

#[tauri::command]
pub fn kill_run(runs: State<'_, Runs>, run_id: u64) -> Result<(), String> {
    runs.stdins.lock().unwrap().remove(&run_id);
    if let Some(gate) = runs.gates.lock().unwrap().get(&run_id) {
        gate.close();
    }
    let slot = runs.children.lock().unwrap().get(&run_id).cloned();
    if let Some(slot) = slot {
        if let Some(child) = slot.lock().unwrap().as_mut() {
            kill_tree(child);
        }
    }
    Ok(())
}

/// Runs a pack's syntax checker with the code on stdin. The checker prints a JSON list of issues.
#[tauri::command]
pub async fn check_syntax(argv: Vec<String>, code: String, pack_id: String, env: Option<HashMap<String, String>>) -> Result<Vec<SyntaxIssue>, String> {
    let _ = pack_id;
    tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = base_command(&argv, None, env.as_ref())?;
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(code.as_bytes());
        }
        // A checker that hangs must not pile up: give it a deadline, then kill it.
        let mut stdout = child.stdout.take().ok_or("no stdout")?;
        let reader = std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = stdout.read_to_string(&mut buf);
            buf
        });
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if start.elapsed() > SYNTAX_CHECK_DEADLINE => {
                    kill_tree(&mut child);
                    return Ok(Vec::new());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(15)),
                Err(e) => return Err(e.to_string()),
            }
        }
        let text = reader.join().unwrap_or_default();
        let issues: Vec<SyntaxIssue> = serde_json::from_str(text.trim()).unwrap_or_default();
        Ok(issues)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::take_utf8;

    #[test]
    fn invalid_byte_is_replaced_and_later_text_flows() {
        let mut pending = vec![0xFF, b'o', b'k'];
        assert_eq!(take_utf8(&mut pending), "\u{FFFD}ok");
        assert!(pending.is_empty());
    }

    #[test]
    fn incomplete_tail_is_kept_until_completed() {
        let mut pending = vec![b'a', 0xE2, 0x82]; // start of "€"
        assert_eq!(take_utf8(&mut pending), "a");
        assert_eq!(pending, vec![0xE2, 0x82]);
        pending.push(0xAC);
        assert_eq!(take_utf8(&mut pending), "€");
    }
}
