//! Lean IDE backend. The core knows no language: it reads and writes files, runs programs
//! and streams their output, keeps track of which packs are installed, and nothing else.

mod git;
mod envs;
mod packs;
mod paths;
mod proc;
mod run;
mod stream;
mod workspace;
mod terminal;

use std::sync::OnceLock;
use std::time::Instant;
use tauri::Manager;

static STARTED: OnceLock<Instant> = OnceLock::new();

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirEntry {
    name: String,
    path: String,
    is_dir: bool,
}

#[tauri::command(async)]
fn read_file(path: String) -> Result<String, String> {
    std::fs::read_to_string(&path).map_err(|e| format!("Could not read {path}: {e}"))
}

#[tauri::command(async)]
fn write_file(path: String, contents: String) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, contents).map_err(|e| format!("Could not write {path}: {e}"))
}

#[tauri::command(async)]
fn list_dir(path: String) -> Result<Vec<DirEntry>, String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&path).map_err(|e| format!("Could not open {path}: {e}"))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".DS_Store" {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        out.push(DirEntry { name, path: entry.path().to_string_lossy().to_string(), is_dir });
    }
    Ok(out)
}

#[tauri::command]
fn scratch_path(app: tauri::AppHandle) -> Result<String, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("scratch");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().to_string())
}

/// Dev builds forward webview errors here so they show in the terminal running `tauri dev`.
#[tauri::command]
fn debug_log(level: String, message: String) {
    eprintln!("webview {level}: {message}");
}

/// Dev builds only: a folder to open at startup, so the open-folder path can be exercised end to
/// end without clicking through the native dialog. Read from LEAN_DEV_OPEN, or once from the file
/// $TMPDIR/lean-ide-dev-open (deleted after reading).
#[tauri::command]
fn dev_open_folder() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    if let Some(v) = std::env::var("LEAN_DEV_OPEN").ok().filter(|s| !s.is_empty()) {
        return Some(v);
    }
    let marker = std::env::temp_dir().join("lean-ide-dev-open");
    let v = std::fs::read_to_string(&marker).ok()?;
    let _ = std::fs::remove_file(&marker);
    Some(v.trim().to_string()).filter(|s| !s.is_empty())
}

fn mark(label: &str) -> u128 {
    let ms = STARTED.get().map(|t| t.elapsed().as_millis()).unwrap_or(0);
    // Printed so scripts/gates.sh can read it without a webview console.
    eprintln!("lean-ide: startup {label} {ms} ms");
    ms
}

#[tauri::command]
fn startup_ms(label: String) -> u128 {
    mark(&label)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    STARTED.get_or_init(Instant::now);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(run::Runs::default())
        .manage(workspace::Watch::default())
        .manage(proc::Procs::default())
        .manage(terminal::Terminals::default())
        .setup(|app| {
            mark("setup");
            paths::warm();
            // The page reveals the window after its first painted frame (no white or dark flash).
            // If the page never gets there, show it anyway so the app is not invisible.
            if let Some(win) = app.get_webview_window("main") {
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(2500));
                    if !win.is_visible().unwrap_or(true) {
                        let _ = win.show();
                        mark("window-shown-fallback");
                    }
                });
            }
            Ok(())
        })
        .on_page_load(|_w, payload| {
            match payload.event() {
                tauri::webview::PageLoadEvent::Started => mark("page-load-started"),
                tauri::webview::PageLoadEvent::Finished => mark("page-load-finished"),
            };
        })
        .invoke_handler(tauri::generate_handler![
            read_file,
            write_file,
            list_dir,
            scratch_path,
            startup_ms,
            debug_log,
            dev_open_folder,
            run::run_program,
            run::kill_run,
            run::run_ack,
            run::write_stdin,
            run::close_stdin,
            run::check_syntax,
            packs::installed_packs,
            packs::install_pack,
            packs::remove_pack,
            packs::resolve_runtime,
            packs::read_pack,
            packs::read_pack_dir_cmd,
            packs::external_packs,
            packs::install_pack_from_dir,
            git::git_status,
            git::git_diff,
            git::git_show_head,
            git::git_stage,
            git::git_unstage,
            git::git_discard,
            git::git_commit,
            git::git_branches,
            git::git_checkout,
            git::git_init,
            workspace::index_files,
            workspace::search_text,
            workspace::create_file,
            workspace::create_dir,
            workspace::rename_path,
            workspace::delete_path,
            workspace::stat_mtime,
            workspace::watch_dir,
            workspace::unwatch_dir,
            proc::proc_spawn,
            proc::proc_write,
            proc::proc_kill,
            proc::proc_running,
            envs::discover_envs,
            envs::read_text_file,
            envs::path_exists,
            terminal::term_open,
            terminal::term_write,
            terminal::term_resize,
            terminal::term_close,
            terminal::term_ack,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Lean IDE");
}
