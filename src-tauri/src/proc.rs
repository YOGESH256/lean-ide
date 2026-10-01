//! Long-lived helper processes: language servers, debug adapters, test runners. Raw stdout and
//! stderr stream to the webview as `proc-out` events; framing (JSON-RPC Content-Length, DAP) is
//! done in TypeScript so this stays protocol-agnostic. One process group per child so kill takes
//! the whole tree.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
pub struct Procs {
    children: Mutex<HashMap<String, Arc<Mutex<Child>>>>,
    stdins: Mutex<HashMap<String, ChildStdin>>,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProcOut {
    id: String,
    stream: &'static str,
    data: String,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProcExit {
    id: String,
    code: Option<i32>,
}

fn pump<R: Read + Send + 'static>(mut reader: R, id: String, stream: &'static str, app: AppHandle) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 16384];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    let data = crate::run::take_utf8(&mut pending);
                    if !data.is_empty() {
                        let _ = app.emit("proc-out", ProcOut { id: id.clone(), stream, data });
                    }
                }
            }
        }
        if !pending.is_empty() {
            let data = String::from_utf8_lossy(&pending).to_string();
            let _ = app.emit("proc-out", ProcOut { id: id.clone(), stream, data });
        }
    });
}

/// Starts a helper. `env` entries are added on top of a minimal environment; PATH gets the
/// usual extra bins so tools installed by Homebrew or pip resolve for a GUI app.
#[tauri::command(async)]
pub fn proc_spawn(app: AppHandle, procs: State<'_, Procs>, id: String, argv: Vec<String>, cwd: Option<String>, env: Option<HashMap<String, String>>) -> Result<u32, String> {
    if procs.children.lock().unwrap().contains_key(&id) {
        return Err(format!("process {id} already running"));
    }
    let (program, args) = argv.split_first().ok_or("Empty command")?;
    let mut cmd = Command::new(program);
    cmd.args(args);
    if let Some(dir) = cwd.as_deref() {
        cmd.current_dir(dir);
    }
    cmd.env_clear();
    for key in ["HOME", "USER", "LANG", "TMPDIR", "SystemRoot", "USERPROFILE", "TEMP", "LC_ALL"] {
        if let Ok(v) = std::env::var(key) {
            cmd.env(key, v);
        }
    }
    let base_path = std::env::var("PATH").unwrap_or_default();
    let mut path = format!("/opt/homebrew/bin:/usr/local/bin:{base_path}");
    if let Some(e) = &env {
        if let Some(extra) = e.get("PATH_PREPEND") {
            path = format!("{extra}:{path}");
        }
    }
    cmd.env("PATH", path);
    cmd.env("PYTHONIOENCODING", "utf-8");
    cmd.env("PYTHONUNBUFFERED", "1");
    if let Some(e) = env {
        for (k, v) in e {
            if k != "PATH_PREPEND" {
                cmd.env(k, v);
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("Could not start {program}: {e}"))?;
    let pid = child.id();
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let stderr = child.stderr.take().ok_or("no stderr")?;
    if let Some(stdin) = child.stdin.take() {
        procs.stdins.lock().unwrap().insert(id.clone(), stdin);
    }
    pump(stdout, id.clone(), "stdout", app.clone());
    pump(stderr, id.clone(), "stderr", app.clone());
    let slot = Arc::new(Mutex::new(child));
    procs.children.lock().unwrap().insert(id.clone(), slot.clone());

    // Exit watcher: polls so the mutex stays available to proc_kill.
    let app2 = app.clone();
    let id2 = id.clone();
    std::thread::spawn(move || loop {
        let done = {
            let mut guard = slot.lock().unwrap();
            match guard.try_wait() {
                Ok(Some(status)) => Some(status.code()),
                Ok(None) => None,
                Err(_) => Some(None),
            }
        };
        if let Some(code) = done {
            if let Some(state) = app2.try_state::<Procs>() {
                state.children.lock().unwrap().remove(&id2);
                state.stdins.lock().unwrap().remove(&id2);
            }
            let _ = app2.emit("proc-exit", ProcExit { id: id2, code });
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    });
    Ok(pid)
}

#[tauri::command(async)]
pub fn proc_write(procs: State<'_, Procs>, id: String, data: String) -> Result<(), String> {
    let mut map = procs.stdins.lock().unwrap();
    let stdin = map.get_mut(&id).ok_or_else(|| format!("process {id} is not running"))?;
    stdin.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
    stdin.flush().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn proc_kill(procs: State<'_, Procs>, id: String) -> Result<(), String> {
    procs.stdins.lock().unwrap().remove(&id);
    let slot = procs.children.lock().unwrap().get(&id).cloned();
    if let Some(slot) = slot {
        let mut child = slot.lock().unwrap();
        #[cfg(unix)]
        {
            let _ = Command::new("kill").args(["-TERM", &format!("-{}", child.id())]).status();
        }
        let _ = child.kill();
    }
    Ok(())
}

#[tauri::command(async)]
pub fn proc_running(procs: State<'_, Procs>, id: String) -> bool {
    procs.children.lock().unwrap().contains_key(&id)
}
