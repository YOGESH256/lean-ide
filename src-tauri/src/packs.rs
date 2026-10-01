//! Pack storage. v1 packs are first-party. Installing a pack creates `<app data>/packs/<id>/`
//! and records it; a pack's runtime is looked up there first (a bundled interpreter), then on PATH.

use std::path::PathBuf;
use tauri::{AppHandle, Manager};

fn packs_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("packs");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn valid_id(id: &str) -> Result<(), String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("Invalid pack id: {id}"));
    }
    Ok(())
}

#[tauri::command(async)]
pub fn installed_packs(app: AppHandle) -> Result<Vec<String>, String> {
    let dir = packs_dir(&app)?;
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.path().join("installed").exists() {
            out.push(entry.file_name().to_string_lossy().to_string());
        }
    }
    out.sort();
    Ok(out)
}

#[tauri::command(async)]
pub fn install_pack(app: AppHandle, pack_id: String) -> Result<(), String> {
    valid_id(&pack_id)?;
    let dir = packs_dir(&app)?.join(&pack_id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // A bundled runtime would be downloaded and unpacked into `dir/runtime` here.
    // Until the registry exists, the pack uses a runtime found on PATH, and install verifies one exists.
    if pack_id == "python-basics" && find_on_path("python3").is_none() && !dir.join("runtime/bin/python3").exists() {
        return Err("No Python 3 found on this machine. Install Python from python.org, then try again.".into());
    }
    std::fs::write(dir.join("installed"), b"1").map_err(|e| e.to_string())
}

const PACK_FILES: [&str; 3] = ["pack.json", "lessons.json", "errors.json"];

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFiles {
    pack: serde_json::Value,
    lessons: serde_json::Value,
    errors: serde_json::Value,
}

fn read_pack_dir(dir: &std::path::Path) -> Result<PackFiles, String> {
    let read = |name: &str| -> Result<serde_json::Value, String> {
        let path = dir.join(name);
        let text = std::fs::read_to_string(&path).map_err(|_| format!("Missing {name} in {}", dir.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{name} is not valid JSON: {e}"))
    };
    Ok(PackFiles { pack: read("pack.json")?, lessons: read("lessons.json")?, errors: read("errors.json")? })
}

/// Reads an installed pack's files by id.
#[tauri::command(async)]
pub fn read_pack(app: AppHandle, pack_id: String) -> Result<PackFiles, String> {
    valid_id(&pack_id)?;
    read_pack_dir(&packs_dir(&app)?.join(&pack_id))
}

/// Reads a pack folder anywhere on disk, without installing it (preview before install).
#[tauri::command(async)]
pub fn read_pack_dir_cmd(dir: String) -> Result<PackFiles, String> {
    read_pack_dir(std::path::Path::new(&dir))
}

/// Installed packs that carry their own files (data-only packs added from a folder).
#[tauri::command(async)]
pub fn external_packs(app: AppHandle) -> Result<Vec<serde_json::Value>, String> {
    let dir = packs_dir(&app)?;
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.join("installed").exists() && path.join("pack.json").exists() {
            if let Ok(text) = std::fs::read_to_string(path.join("pack.json")) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                    out.push(v);
                }
            }
        }
    }
    Ok(out)
}

/// Copies a pack folder's three data files into the packs dir. Only JSON is copied; nothing executable.
#[tauri::command(async)]
pub fn install_pack_from_dir(app: AppHandle, dir: String) -> Result<String, String> {
    let src = std::path::Path::new(&dir);
    let files = read_pack_dir(src)?;
    let id = files.pack.get("id").and_then(|v| v.as_str()).ok_or("pack.json has no id")?.to_string();
    valid_id(&id)?;
    let dest = packs_dir(&app)?.join(&id);
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    for name in PACK_FILES {
        std::fs::copy(src.join(name), dest.join(name)).map_err(|e| format!("Could not copy {name}: {e}"))?;
    }
    std::fs::write(dest.join("installed"), b"1").map_err(|e| e.to_string())?;
    Ok(id)
}

#[tauri::command(async)]
pub fn remove_pack(app: AppHandle, pack_id: String) -> Result<(), String> {
    valid_id(&pack_id)?;
    let dir = packs_dir(&app)?.join(&pack_id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Absolute path to the pack's program: bundled copy first, then PATH.
#[tauri::command(async)]
pub fn resolve_runtime(app: AppHandle, pack_id: String, program: String) -> Result<Option<String>, String> {
    valid_id(&pack_id)?;
    let bundled = packs_dir(&app)?.join(&pack_id).join("runtime").join("bin").join(&program);
    if bundled.exists() {
        return Ok(Some(bundled.to_string_lossy().to_string()));
    }
    Ok(find_on_path(&program).map(|p| p.to_string_lossy().to_string()))
}

fn find_on_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    // GUI apps on macOS get a minimal PATH; add the usual install locations.
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    for extra in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/Library/Frameworks/Python.framework/Versions/Current/bin"] {
        dirs.push(PathBuf::from(extra));
    }
    let names: Vec<String> = if cfg!(windows) { vec![format!("{program}.exe"), program.to_string()] } else { vec![program.to_string()] };
    for dir in dirs {
        for name in &names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
