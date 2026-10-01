//! Project-level operations: file index, text search, file management, and change watching.
//! Walks respect .gitignore through the `ignore` crate and skip the usual heavy folders.

use ignore::WalkBuilder;
use notify::{RecursiveMode, Watcher};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

const SKIP_DIRS: [&str; 8] = [".git", "node_modules", "target", "dist", "__pycache__", ".venv", "venv", ".DS_Store"];
const MAX_INDEX: usize = 30_000;
const MAX_FILE_BYTES: u64 = 2_000_000;

fn walker(root: &Path) -> WalkBuilder {
    let mut w = WalkBuilder::new(root);
    w.hidden(false).git_ignore(true).git_global(false).follow_links(false);
    w.filter_entry(|e| !e.file_name().to_str().map(|n| SKIP_DIRS.contains(&n)).unwrap_or(false));
    w
}

/// Relative paths of every file under root, for quick open. Capped so a huge tree stays responsive.
#[tauri::command(async)]
pub fn index_files(root: String) -> Result<Vec<String>, String> {
    let root_path = PathBuf::from(&root);
    let mut out = Vec::new();
    for entry in walker(&root_path).build().flatten() {
        if out.len() >= MAX_INDEX {
            break;
        }
        if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            if let Ok(rel) = entry.path().strip_prefix(&root_path) {
                out.push(rel.to_string_lossy().to_string());
            }
        }
    }
    Ok(out)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    path: String,
    line: u32,
    col: u32,
    text: String,
}

/// Plain-text search across the project. Case-insensitive unless asked. Stops at max_results.
#[tauri::command(async)]
pub fn search_text(root: String, query: String, case_sensitive: bool, max_results: usize) -> Result<Vec<SearchHit>, String> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let root_path = PathBuf::from(&root);
    let needle = if case_sensitive { query.clone() } else { query.to_lowercase() };
    let mut hits = Vec::new();
    let started = Instant::now();
    'files: for entry in walker(&root_path).build().flatten() {
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        if entry.metadata().map(|m| m.len() > MAX_FILE_BYTES).unwrap_or(true) {
            continue;
        }
        let Ok(file) = std::fs::File::open(entry.path()) else { continue };
        let rel = entry.path().strip_prefix(&root_path).map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let mut reader = BufReader::new(file);
        let mut buf = Vec::new();
        let mut line_no = 0u32;
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            line_no += 1;
            // Binary sniff: a NUL byte means skip this file.
            if buf.contains(&0) {
                continue 'files;
            }
            let line = String::from_utf8_lossy(&buf);
            let hay = if case_sensitive { line.to_string() } else { line.to_lowercase() };
            if let Some(idx) = hay.find(&needle) {
                let col = hay[..idx].chars().count() as u32 + 1;
                hits.push(SearchHit { path: rel.clone(), line: line_no, col, text: line.trim_end().chars().take(300).collect() });
                if hits.len() >= max_results || started.elapsed() > Duration::from_secs(8) {
                    break 'files;
                }
            }
        }
    }
    Ok(hits)
}

#[tauri::command(async)]
pub fn create_file(path: String) -> Result<(), String> {
    let p = Path::new(&path);
    if p.exists() {
        return Err("Already exists".into());
    }
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(p, b"").map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn create_dir(path: String) -> Result<(), String> {
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn rename_path(from: String, to: String) -> Result<(), String> {
    if Path::new(&to).exists() {
        return Err("Something with that name already exists".into());
    }
    std::fs::rename(&from, &to).map_err(|e| e.to_string())
}

/// Moves to the system trash, never a hard delete.
#[tauri::command(async)]
pub fn delete_path(path: String) -> Result<(), String> {
    trash::delete(&path).map_err(|e| e.to_string())
}

/// Modification time in ms since epoch, or null when the file is gone.
#[tauri::command(async)]
pub fn stat_mtime(path: String) -> Option<u64> {
    std::fs::metadata(&path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
}

#[derive(Default)]
pub struct Watch {
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
}

/// Watches a project root; emits `fs-changed` with the affected paths, debounced on the frontend.
#[tauri::command]
pub fn watch_dir(app: AppHandle, watch: State<'_, Watch>, root: String) -> Result<(), String> {
    let mut guard = watch.watcher.lock().unwrap();
    *guard = None; // drop the previous watcher first
    let handle = app.clone();
    let mut w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res {
            let paths: Vec<String> = ev
                .paths
                .iter()
                .filter(|p| !p.components().any(|c| SKIP_DIRS.contains(&c.as_os_str().to_str().unwrap_or(""))))
                .map(|p| p.to_string_lossy().to_string())
                .collect();
            if !paths.is_empty() {
                let _ = handle.emit("fs-changed", paths);
            }
        }
    })
    .map_err(|e| e.to_string())?;
    w.watch(Path::new(&root), RecursiveMode::Recursive).map_err(|e| e.to_string())?;
    *guard = Some(w);
    Ok(())
}

#[tauri::command]
pub fn unwatch_dir(watch: State<'_, Watch>) {
    *watch.watcher.lock().unwrap() = None;
}
