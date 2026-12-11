//! One search path for every program the app looks up or starts.
//!
//! A desktop app opened from the Finder or a launcher inherits a minimal PATH, not the one the
//! user's shell builds (nvm, pyenv, Homebrew, ~/.bun/bin…). So the user's login shell is asked
//! once for its PATH; that comes first, then the inherited PATH, then the usual install folders.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::OnceLock;

static DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();

#[cfg(unix)]
const USUAL: [&str; 7] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin", "/Library/Frameworks/Python.framework/Versions/Current/bin"];
#[cfg(not(unix))]
const USUAL: [&str; 0] = [];

/// Directories to search, most specific first, without duplicates.
pub fn dirs() -> &'static [PathBuf] {
    DIRS.get_or_init(|| {
        let mut out: Vec<PathBuf> = Vec::new();
        let mut add = |p: PathBuf| {
            if !p.as_os_str().is_empty() && !out.contains(&p) {
                out.push(p);
            }
        };
        if let Some(shell) = login_shell_path() {
            std::env::split_paths(&shell).for_each(&mut add);
        }
        if let Some(inherited) = std::env::var_os("PATH") {
            std::env::split_paths(&inherited).for_each(&mut add);
        }
        USUAL.iter().map(PathBuf::from).for_each(&mut add);
        out
    })
}

/// The value for a child's PATH, with `prepend` (an environment's bin folder) in front.
pub fn path_env(prepend: Option<&str>) -> OsString {
    let front = prepend.filter(|p| !p.is_empty()).map(PathBuf::from);
    std::env::join_paths(front.iter().chain(dirs().iter())).unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
}

/// Absolute path of `program` on the search path.
pub fn find_program(program: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) { vec![format!("{program}.exe"), format!("{program}.cmd"), program.to_string()] } else { vec![program.to_string()] };
    dirs().iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|c| c.is_file())
}

/// Resolves the search path on a background thread so the first lookup does not wait for the shell.
pub fn warm() {
    std::thread::spawn(|| {
        dirs();
    });
}

const MARK: &str = "__LEAN_IDE_PATH__";

/// Text between the two markers; shells may print a banner or a prompt around it.
fn between_marks(output: &str) -> Option<&str> {
    let start = output.find(MARK)? + MARK.len();
    let end = output[start..].find(MARK)? + start;
    Some(&output[start..end]).filter(|s| !s.is_empty())
}

#[cfg(unix)]
fn login_shell_path() -> Option<String> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty())?;
    let mut cmd = Command::new(&shell);
    // Login and interactive: version managers are usually set up in the interactive rc file.
    cmd.args(["-ilc", &format!("printf '%s%s%s' {MARK} \"$PATH\" {MARK}")]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    // Its own session: an interactive shell must not reach for the terminal the app was started from.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    // A slow or broken rc file must not hold the app up.
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > Duration::from_secs(3) => {
                let _ = Command::new("kill").args(["-9", &format!("-{}", child.id())]).status();
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return None,
        }
    }
    let text = reader.join().ok()?;
    between_marks(&text).map(str::to_string)
}

#[cfg(not(unix))]
fn login_shell_path() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_is_read_from_between_the_markers() {
        let out = format!("Welcome!\n{MARK}/a/bin:/b/bin{MARK}\n% ");
        assert_eq!(between_marks(&out), Some("/a/bin:/b/bin"));
        assert_eq!(between_marks("no markers here"), None);
        assert_eq!(between_marks(&format!("{MARK}{MARK}")), None);
    }

    #[test]
    fn prepend_goes_first_and_duplicates_are_dropped() {
        let joined = path_env(Some("/project/.venv/bin"));
        let parts: Vec<PathBuf> = std::env::split_paths(&joined).collect();
        assert_eq!(parts[0], PathBuf::from("/project/.venv/bin"));
        let mut seen = std::collections::HashSet::new();
        assert!(parts[1..].iter().all(|p| seen.insert(p.clone())));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_every_unix_has_is_found() {
        assert!(find_program("sh").is_some());
        assert!(find_program("no-such-program-lean-ide").is_none());
    }

    /// Run by hand with a bare PATH to see what a Finder launch would find:
    /// `PATH=/usr/bin:/bin cargo test shell_path_report -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn shell_path_report() {
        for program in ["python3", "node", "bun", "git"] {
            println!("{program}: {:?}", find_program(program));
        }
    }
}
