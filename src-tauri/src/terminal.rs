//! PTY-backed shell sessions. One session per id; output streams to the webview as
//! `term-output` events, and `term-exit` fires when the shell process ends.

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

struct Session {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
}

#[derive(Default)]
pub struct Terminals {
    sessions: Mutex<HashMap<u64, Session>>,
}

#[derive(serde::Serialize, Clone)]
struct TermOutput {
    id: u64,
    data: String,
}

#[derive(serde::Serialize, Clone)]
struct TermExit {
    id: u64,
    code: Option<u32>,
}

fn default_shell() -> String {
    if cfg!(windows) {
        return "powershell.exe".to_string();
    }
    std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".to_string())
}

fn sane_path() -> String {
    let mut parts: Vec<String> = std::env::var("PATH").map(|p| p.split(':').map(String::from).collect()).unwrap_or_default();
    for extra in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        if !parts.iter().any(|p| p == extra) {
            parts.push(extra.to_string());
        }
    }
    parts.join(":")
}

#[tauri::command]
pub fn term_open(app: AppHandle, terms: State<'_, Terminals>, id: u64, cwd: Option<String>, cols: u16, rows: u16, env: Option<std::collections::HashMap<String, String>>) -> Result<(), String> {
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize { rows: rows.max(2), cols: cols.max(2), pixel_width: 0, pixel_height: 0 })
        .map_err(|e| format!("Could not open a terminal: {e}"))?;

    let shell = default_shell();
    let mut cmd = CommandBuilder::new(&shell);
    if !cfg!(windows) {
        // Login shell so the user's PATH and prompt come from their own dotfiles.
        cmd.arg("-l");
    }
    if let Some(dir) = cwd.as_deref().filter(|d| std::path::Path::new(d).is_dir()) {
        cmd.cwd(dir);
    } else if let Some(home) = std::env::var_os("HOME") {
        cmd.cwd(home);
    }
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    // The project's environment (a venv's bin dir, VIRTUAL_ENV) goes in front so the shell starts activated.
    let mut path = sane_path();
    if let Some(e) = &env {
        if let Some(prepend) = e.get("PATH_PREPEND") {
            path = format!("{prepend}:{path}");
        }
        for (k, v) in e {
            if k != "PATH_PREPEND" {
                cmd.env(k, v);
            }
        }
    }
    cmd.env("PATH", path);
    if let Ok(lang) = std::env::var("LANG") {
        cmd.env("LANG", lang);
    } else {
        cmd.env("LANG", "en_US.UTF-8");
    }
    cmd.env("LEAN_IDE", "1");

    let child = pair.slave.spawn_command(cmd).map_err(|e| format!("Could not start {shell}: {e}"))?;
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let child: Arc<Mutex<Box<dyn Child + Send + Sync>>> = Arc::new(Mutex::new(child));

    // Reader thread: stream bytes as they arrive, holding back a partial UTF-8 tail.
    let app_out = app.clone();
    let child_for_wait = child.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    let data = crate::run::take_utf8(&mut pending);
                    if data.is_empty() {
                        continue;
                    }
                    let _ = app_out.emit("term-output", TermOutput { id, data });
                }
            }
        }
        if !pending.is_empty() {
            let data = String::from_utf8_lossy(&pending).to_string();
            let _ = app_out.emit("term-output", TermOutput { id, data });
        }
        let code = child_for_wait.lock().ok().and_then(|mut c| c.wait().ok()).map(|s| s.exit_code());
        let _ = app_out.emit("term-exit", TermExit { id, code });
    });

    terms.sessions.lock().unwrap().insert(id, Session { master: pair.master, writer, child });
    Ok(())
}

#[tauri::command]
pub fn term_write(terms: State<'_, Terminals>, id: u64, data: String) -> Result<(), String> {
    let mut map = terms.sessions.lock().unwrap();
    let s = map.get_mut(&id).ok_or("No such terminal")?;
    s.writer.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
    s.writer.flush().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn term_resize(terms: State<'_, Terminals>, id: u64, cols: u16, rows: u16) -> Result<(), String> {
    let map = terms.sessions.lock().unwrap();
    let s = map.get(&id).ok_or("No such terminal")?;
    s.master
        .resize(PtySize { rows: rows.max(2), cols: cols.max(2), pixel_width: 0, pixel_height: 0 })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn term_close(terms: State<'_, Terminals>, id: u64) -> Result<(), String> {
    if let Some(s) = terms.sessions.lock().unwrap().remove(&id) {
        if let Ok(mut c) = s.child.lock() {
            let _ = c.kill();
        }
        // Dropping master closes the PTY; the reader thread then ends and emits term-exit.
        drop(s);
    }
    Ok(())
}
