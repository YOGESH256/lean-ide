//! Project environments (interpreters, toolchains). The pack says what to look for; this module
//! only walks folders and asks each candidate for its version. Nothing here knows Python.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvSpec {
    /// Folder names inside the project that may hold an environment, e.g. [".venv", "venv"].
    pub folders: Vec<String>,
    /// Path of the interpreter inside such a folder, e.g. "bin/python".
    pub binary: String,
    #[serde(default)]
    pub windows_binary: Option<String>,
    /// argv (after the binary) that prints a version, e.g. ["--version"].
    #[serde(default)]
    pub version_argv: Vec<String>,
    /// Programs to look for on PATH as global fallbacks, e.g. ["python3", "python"].
    #[serde(default)]
    pub global_candidates: Vec<String>,
    /// Extra absolute directories whose children are environments (conda envs, pyenv versions).
    #[serde(default)]
    pub extra_roots: Vec<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EnvInfo {
    /// Absolute path to the interpreter binary.
    pub binary: String,
    /// Where it lives: the env folder, or the binary's folder for globals.
    pub home: String,
    pub label: String,
    pub version: String,
    /// "project" (inside the folder), "user" (extra roots), or "global" (on PATH).
    pub kind: String,
}

fn version_of(binary: &Path, argv: &[String]) -> Option<String> {
    let mut cmd = Command::new(binary);
    cmd.args(argv);
    cmd.env("PYTHONIOENCODING", "utf-8");
    let child = cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().ok()?;
    // Bounded: a hung interpreter must not freeze discovery.
    let start = std::time::Instant::now();
    let mut child = child;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > Duration::from_secs(4) => {
                let _ = child.kill();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => return None,
        }
    }
    let out = child.wait_with_output().ok()?;
    let text = String::from_utf8_lossy(if out.stdout.is_empty() { &out.stderr } else { &out.stdout });
    let line = text.lines().next()?.trim().to_string();
    if line.is_empty() {
        None
    } else {
        Some(line)
    }
}

fn binary_in(home: &Path, spec: &EnvSpec) -> PathBuf {
    if cfg!(windows) {
        home.join(spec.windows_binary.as_deref().unwrap_or(&spec.binary))
    } else {
        home.join(&spec.binary)
    }
}

fn expand_home(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(home) = dirs_home() {
            return home.join(rest);
        }
    }
    PathBuf::from(p)
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
}

/// Finds environments for a project root. Order: inside the project, user roots, globals.
#[tauri::command(async)]
pub fn discover_envs(root: Option<String>, spec: EnvSpec) -> Vec<EnvInfo> {
    let mut out: Vec<EnvInfo> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |binary: PathBuf, home: PathBuf, kind: &str, label: String| {
        let Ok(canon) = binary.canonicalize() else { return };
        if !seen.insert(canon.clone()) {
            return;
        }
        if let Some(version) = version_of(&binary, &spec.version_argv) {
            out.push(EnvInfo { binary: binary.to_string_lossy().to_string(), home: home.to_string_lossy().to_string(), label, version, kind: kind.into() });
        }
    };
    if let Some(root) = root.as_deref() {
        let root = Path::new(root);
        for f in &spec.folders {
            let home = root.join(f);
            let bin = binary_in(&home, &spec);
            if bin.is_file() {
                push(bin, home.clone(), "project", f.clone());
            }
        }
    }
    for r in &spec.extra_roots {
        let dir = expand_home(r);
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut names: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        names.sort();
        for home in names.into_iter().take(40) {
            let bin = binary_in(&home, &spec);
            if bin.is_file() {
                let label = home.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                push(bin, home.clone(), "user", label);
            }
        }
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    for extra in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/Library/Frameworks/Python.framework/Versions/Current/bin"] {
        dirs.push(PathBuf::from(extra));
    }
    for name in &spec.global_candidates {
        for d in &dirs {
            let bin = d.join(name);
            if bin.is_file() {
                push(bin, d.clone(), "global", name.clone());
            }
        }
    }
    out
}

/// Reads a junit-style XML test report and returns the raw text (parsed in TypeScript).
#[tauri::command(async)]
pub fn read_text_file(path: String) -> Result<String, String> {
    std::fs::read_to_string(&path).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn path_exists(path: String) -> bool {
    Path::new(&path).exists()
}
