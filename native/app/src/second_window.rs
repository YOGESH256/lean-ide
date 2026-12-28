//! A second window.
//!
//! One window is one project, and one copy of the app has one window: its menus, its keys
//! and its language helpers all belong to that window. So a second window is a second copy
//! of the app, started beside this one, which is also what the `lean` command does for
//! every folder it is given. The new copy is told to start empty: no folder, one untitled
//! tab. File, Open… then gives it a project.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What the new copy is started with instead of a folder or a file: "open nothing".
pub const EMPTY_WINDOW: &str = "--new-window";

/// The app's folder (`Lean.app`) when the program runs from inside one, as an installed
/// app does: `Lean.app/Contents/MacOS/editor`.
fn bundle_of(exe: &Path) -> Option<&Path> {
    let macos = exe.parent().filter(|dir| dir.file_name() == Some(OsStr::new("MacOS")))?;
    let contents = macos.parent().filter(|dir| dir.file_name() == Some(OsStr::new("Contents")))?;
    contents.parent().filter(|dir| dir.extension() == Some(OsStr::new("app")))
}

/// The program and its arguments that start another copy of the app with an empty window.
///
/// An installed app is started the way the system starts apps (`open -n`), so that the new
/// copy is an app of its own in the Dock and comes to the front. The system starts it
/// without what this copy was told in its environment, so what the new window must share
/// is handed on by name: where the settings are kept (`lean_dir`), and the wish to stay
/// behind other windows (`stay_behind`, see `main.rs`). A program that is not inside an
/// app's folder (a build run by a developer) is simply run again.
pub fn command(exe: &Path, lean_dir: Option<&OsStr>, stay_behind: bool) -> (PathBuf, Vec<OsString>) {
    let Some(bundle) = bundle_of(exe).filter(|_| cfg!(target_os = "macos")) else {
        return (exe.to_path_buf(), vec![EMPTY_WINDOW.into()]);
    };
    let mut args: Vec<OsString> = vec!["-n".into()];
    if stay_behind {
        args.push("-g".into());
    }
    args.push(bundle.into());
    if let Some(dir) = lean_dir {
        let mut told = OsString::from("LEAN_DIR=");
        told.push(dir);
        args.extend(["--env".into(), told]);
    }
    if stay_behind {
        args.extend(["--env".into(), "LEAN_STAY_BEHIND=1".into()]);
    }
    args.extend(["--args".into(), EMPTY_WINDOW.into()]);
    (PathBuf::from("/usr/bin/open"), args)
}

/// Starts another copy of the app with an empty window. The copy lives on its own: closing
/// this window does not close it.
pub fn open() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| format!("Could not find the app's own program: {err}"))?;
    let lean_dir = std::env::var_os("LEAN_DIR").filter(|dir| !dir.is_empty());
    let (program, args) = command(&exe, lean_dir.as_deref(), std::env::var_os("LEAN_STAY_BEHIND").is_some());
    let mut child = Command::new(&program)
        .args(&args)
        // A script that plays in this window (see `demo.rs`) is not played in the new one.
        .env_remove("LEAN_DEMO")
        .stdin(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not open a new window ({}): {err}", program.display()))?;
    // Waited for on a thread of its own, so that nothing of it is left behind when it ends.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[OsString]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect()
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn an_installed_app_is_started_again_the_way_the_system_starts_apps() {
        let exe = Path::new("/Applications/Lean.app/Contents/MacOS/editor");
        let (program, args) = command(exe, None, false);
        assert_eq!(program, Path::new("/usr/bin/open"));
        // A new copy (-n) of this very app, told to open nothing.
        assert_eq!(words(&args), ["-n", "/Applications/Lean.app", "--args", "--new-window"]);

        // What the new copy must share with this one is handed on, also a folder with a
        // space in its name, as one word.
        let (_, args) = command(Path::new("/Users/meera/My Apps/Lean.app/Contents/MacOS/editor"), Some(OsStr::new("/tmp/lean settings")), true);
        assert_eq!(words(&args), ["-n", "-g", "/Users/meera/My Apps/Lean.app", "--env", "LEAN_DIR=/tmp/lean settings", "--env", "LEAN_STAY_BEHIND=1", "--args", "--new-window"]);
    }

    #[test]
    fn a_program_outside_an_apps_folder_is_run_again_as_it_is() {
        // A developer's build, and folders that only look a little like an app's.
        for exe in ["/work/lean/target/debug/editor", "/work/Lean.app/MacOS/editor", "/work/Lean.app/Contents/Resources/editor", "/work/Lean/Contents/MacOS/editor", "editor"] {
            let (program, args) = command(Path::new(exe), Some(OsStr::new("/tmp/settings")), true);
            assert_eq!((program.as_path(), words(&args)), (Path::new(exe), vec!["--new-window".to_string()]), "{exe}");
        }
    }
}
