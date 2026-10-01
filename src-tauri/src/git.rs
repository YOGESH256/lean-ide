//! Git integration by shelling out to the `git` CLI. No libgit2: keeps the binary small and
//! respects the user's own git configuration, hooks and credential helpers.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GitFile {
    pub path: String,
    /// "M" modified, "A" added, "D" deleted, "R" renamed, "?" untracked, "C" conflict.
    pub status: String,
    pub staged: bool,
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub root: String,
    pub branch: String,
    pub ahead: u32,
    pub behind: u32,
    pub files: Vec<GitFile>,
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GitBranches {
    pub current: String,
    pub branches: Vec<String>,
}

fn git_command(cwd: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(cwd);
    cmd.env_clear();
    for key in ["PATH", "HOME", "USER", "LANG", "TMPDIR", "SystemRoot", "USERPROFILE", "TEMP"] {
        if let Ok(v) = std::env::var(key) {
            cmd.env(key, v);
        }
    }
    // GUI apps on macOS get a minimal PATH; add the usual install locations.
    let path = std::env::var("PATH").unwrap_or_default();
    cmd.env("PATH", format!("{path}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"));
    // Never hang on a credential prompt; the terminal is the place for that.
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("LC_ALL", "C");
    cmd
}

fn run_git(cwd: &Path, args: &[&str]) -> Result<Output, String> {
    git_command(cwd).args(args).output().map_err(|e| format!("Could not start git: {e}"))
}

/// Runs git and returns stdout, or Err with git's stderr (trimmed) on a non-zero exit.
fn git_ok(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let out = run_git(cwd, args)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if err.contains("not a git repository") {
            Err("not a git repository".into())
        } else {
            Err(if err.is_empty() { format!("git {} failed", args.join(" ")) } else { err })
        }
    }
}

fn repo_root(repo: &str) -> Result<PathBuf, String> {
    let p = Path::new(repo);
    let dir = if p.is_dir() { p.to_path_buf() } else { p.parent().map(|x| x.to_path_buf()).unwrap_or_else(|| p.to_path_buf()) };
    let root = git_ok(&dir, &["rev-parse", "--show-toplevel"])?;
    Ok(PathBuf::from(root.trim()))
}

/// Maps one porcelain v2 XY code to (index status, worktree status) file entries.
fn status_letter(c: char) -> Option<String> {
    match c {
        '.' => None,
        'M' | 'T' => Some("M".into()),
        'A' => Some("A".into()),
        'D' => Some("D".into()),
        'R' | 'C' => Some("R".into()),
        'U' => Some("C".into()),
        other => Some(other.to_string()),
    }
}

/// Parses `git status --porcelain=v2 --branch` output. Pure, so it can be unit tested.
pub fn parse_porcelain_v2(text: &str) -> (String, u32, u32, Vec<GitFile>) {
    let mut branch = String::from("HEAD");
    let mut ahead = 0;
    let mut behind = 0;
    let mut files = Vec::new();
    // With `-z`, records end in NUL and a rename's original path is the following record.
    // Without it (tests), records end in newline and the original path follows a tab.
    let nul = text.contains('\0');
    let records: Vec<&str> = if nul { text.split('\0').collect() } else { text.lines().collect() };
    let mut skip_next = false;
    for line in records {
        if skip_next {
            skip_next = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("# branch.head ") {
            branch = rest.trim().to_string();
            if branch == "(detached)" {
                branch = "detached".into();
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("# branch.ab ") {
            // "+N -M"
            for part in rest.split_whitespace() {
                if let Some(n) = part.strip_prefix('+') {
                    ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    behind = n.parse().unwrap_or(0);
                }
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, ' ');
        let kind = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("");
        match kind {
            // 1 XY sub mH mI mW hH hI path
            "1" => {
                let fields: Vec<&str> = rest.splitn(8, ' ').collect();
                if fields.len() < 8 {
                    continue;
                }
                let xy: Vec<char> = fields[0].chars().collect();
                let path = fields[7].to_string();
                push_xy(&mut files, &xy, path);
            }
            // 2 XY sub mH mI mW hH hI Xscore path<TAB>origPath
            "2" => {
                let fields: Vec<&str> = rest.splitn(9, ' ').collect();
                if fields.len() < 9 {
                    continue;
                }
                let xy: Vec<char> = fields[0].chars().collect();
                let path = if nul { fields[8].to_string() } else { fields[8].split('\t').next().unwrap_or("").to_string() };
                if nul {
                    skip_next = true;
                }
                push_xy(&mut files, &xy, path);
            }
            // u XY sub m1 m2 m3 mW h1 h2 h3 path
            "u" => {
                let fields: Vec<&str> = rest.splitn(10, ' ').collect();
                if fields.len() < 10 {
                    continue;
                }
                files.push(GitFile { path: fields[9].to_string(), status: "C".into(), staged: false });
            }
            "?" => files.push(GitFile { path: rest.to_string(), status: "?".into(), staged: false }),
            _ => {}
        }
    }
    (branch, ahead, behind, files)
}

fn push_xy(files: &mut Vec<GitFile>, xy: &[char], path: String) {
    let x = xy.first().copied().unwrap_or('.');
    let y = xy.get(1).copied().unwrap_or('.');
    if let Some(s) = status_letter(x) {
        files.push(GitFile { path: path.clone(), status: s, staged: true });
    }
    if let Some(s) = status_letter(y) {
        files.push(GitFile { path, status: s, staged: false });
    }
}

#[tauri::command(async)]
pub fn git_status(repo: String) -> Result<GitStatus, String> {
    let root = repo_root(&repo)?;
    let text = git_ok(&root, &["status", "--porcelain=v2", "--branch", "--untracked-files=all", "-z"])?;
    let (branch, ahead, behind, files) = parse_porcelain_v2(&text);
    Ok(GitStatus { root: root.to_string_lossy().to_string(), branch, ahead, behind, files })
}

#[tauri::command(async)]
pub fn git_diff(repo: String, path: String, staged: bool) -> Result<String, String> {
    let root = repo_root(&repo)?;
    // Untracked: git diff shows nothing, so diff against /dev/null (exit code 1 means "differs").
    let tracked = run_git(&root, &["ls-files", "--error-unmatch", "--", &path])?.status.success();
    if !tracked && !staged {
        let out = run_git(&root, &["diff", "--no-index", "--", "/dev/null", &path])?;
        return Ok(String::from_utf8_lossy(&out.stdout).to_string());
    }
    let mut args = vec!["diff"];
    if staged {
        args.push("--cached");
    }
    args.extend(["--", path.as_str()]);
    git_ok(&root, &args)
}

#[tauri::command(async)]
pub fn git_show_head(repo: String, path: String) -> Result<String, String> {
    let root = repo_root(&repo)?;
    let spec = format!("HEAD:{path}");
    let out = run_git(&root, &["show", &spec])?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Ok(String::new())
    }
}

#[tauri::command(async)]
pub fn git_stage(repo: String, paths: Vec<String>) -> Result<(), String> {
    let root = repo_root(&repo)?;
    let mut args = vec!["add", "-A", "--"];
    args.extend(paths.iter().map(|s| s.as_str()));
    git_ok(&root, &args).map(|_| ())
}

#[tauri::command(async)]
pub fn git_unstage(repo: String, paths: Vec<String>) -> Result<(), String> {
    let root = repo_root(&repo)?;
    // `git restore --staged` works for new files too (unlike `reset` on an unborn HEAD in old git).
    let mut args = vec!["restore", "--staged", "--"];
    args.extend(paths.iter().map(|s| s.as_str()));
    if git_ok(&root, &args).is_ok() {
        return Ok(());
    }
    // Unborn branch fallback: nothing to restore from, remove from the index instead.
    let mut args = vec!["rm", "--cached", "-r", "--quiet", "--"];
    args.extend(paths.iter().map(|s| s.as_str()));
    git_ok(&root, &args).map(|_| ())
}

/// Throws away working-copy changes to one file. The UI must confirm first.
#[tauri::command(async)]
pub fn git_discard(repo: String, path: String) -> Result<(), String> {
    let root = repo_root(&repo)?;
    let tracked = run_git(&root, &["ls-files", "--error-unmatch", "--", &path])?.status.success();
    if tracked {
        git_ok(&root, &["checkout", "--", &path]).map(|_| ())
    } else {
        let full = root.join(&path);
        if full.is_dir() {
            std::fs::remove_dir_all(&full).map_err(|e| e.to_string())
        } else {
            std::fs::remove_file(&full).map_err(|e| e.to_string())
        }
    }
}

#[tauri::command(async)]
pub fn git_commit(repo: String, message: String) -> Result<String, String> {
    let root = repo_root(&repo)?;
    let name = git_ok(&root, &["config", "user.name"]).unwrap_or_default();
    let email = git_ok(&root, &["config", "user.email"]).unwrap_or_default();
    if name.trim().is_empty() || email.trim().is_empty() {
        return Err("Git needs your name and email before committing. In a terminal run:\n  git config --global user.name \"Your Name\"\n  git config --global user.email \"you@example.com\"".into());
    }
    if message.trim().is_empty() {
        return Err("Commit message is empty".into());
    }
    git_ok(&root, &["commit", "-m", &message])?;
    let hash = git_ok(&root, &["rev-parse", "--short", "HEAD"])?;
    Ok(hash.trim().to_string())
}

#[tauri::command(async)]
pub fn git_branches(repo: String) -> Result<GitBranches, String> {
    let root = repo_root(&repo)?;
    let text = git_ok(&root, &["branch", "--list", "--format=%(refname:short)"])?;
    let branches: Vec<String> = text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let current = git_ok(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_else(|_| "HEAD".into());
    Ok(GitBranches { current, branches })
}

#[tauri::command(async)]
pub fn git_checkout(repo: String, branch: String) -> Result<(), String> {
    let root = repo_root(&repo)?;
    git_ok(&root, &["checkout", &branch]).map(|_| ())
}

#[tauri::command(async)]
pub fn git_init(repo: String) -> Result<(), String> {
    let dir = Path::new(&repo);
    let dir = if dir.is_dir() { dir.to_path_buf() } else { dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| dir.to_path_buf()) };
    git_ok(&dir, &["init"]).map(|_| ())
}

#[cfg(test)]
mod tests {
    #[test]
    fn nul_delimited_rename_and_quoted_name() {
        let text = "# branch.head main\01 .M N... 100644 100644 100644 abc def café.py\02 R. N... 100644 100644 100644 abc def R100 new name.py\0old.py\0? untracked é.txt\0";
        let (branch, _, _, files) = super::parse_porcelain_v2(text);
        assert_eq!(branch, "main");
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["café.py", "new name.py", "untracked é.txt"]);
    }

    use super::*;

    #[test]
    fn parses_branch_and_mixed_states() {
        let text = "\
# branch.oid abc
# branch.head main
# branch.upstream origin/main
# branch.ab +2 -1
1 M. N... 100644 100644 100644 aaa bbb staged.txt
1 .M N... 100644 100644 100644 aaa bbb modified.txt
1 MM N... 100644 100644 100644 aaa bbb both.txt
1 A. N... 000000 100644 100644 000 bbb added.txt
1 .D N... 100644 100644 000000 aaa aaa deleted.txt
2 R. N... 100644 100644 100644 aaa bbb R100 new.txt\told.txt
u UU N... 100644 100644 100644 100644 a b c conflict.txt
? untracked.txt
";
        let (branch, ahead, behind, files) = parse_porcelain_v2(text);
        assert_eq!(branch, "main");
        assert_eq!((ahead, behind), (2, 1));
        let f = |p: &str, staged: bool| files.iter().find(|x| x.path == p && x.staged == staged).map(|x| x.status.clone());
        assert_eq!(f("staged.txt", true), Some("M".into()));
        assert_eq!(f("staged.txt", false), None);
        assert_eq!(f("modified.txt", false), Some("M".into()));
        assert_eq!(f("modified.txt", true), None);
        assert_eq!(f("both.txt", true), Some("M".into()));
        assert_eq!(f("both.txt", false), Some("M".into()));
        assert_eq!(f("added.txt", true), Some("A".into()));
        assert_eq!(f("deleted.txt", false), Some("D".into()));
        assert_eq!(f("new.txt", true), Some("R".into()));
        assert_eq!(f("conflict.txt", false), Some("C".into()));
        assert_eq!(f("untracked.txt", false), Some("?".into()));
        assert_eq!(files.len(), 9);
    }

    #[test]
    fn detached_and_unborn() {
        let (branch, a, b, files) = parse_porcelain_v2("# branch.oid (initial)\n# branch.head (detached)\n");
        assert_eq!(branch, "detached");
        assert_eq!((a, b), (0, 0));
        assert!(files.is_empty());
    }

    /// End-to-end against a real temporary repository, when git is available.
    #[test]
    fn status_against_real_repo() {
        let dir = std::env::temp_dir().join(format!("lean-ide-git-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if run_git(&dir, &["init", "-q"]).map(|o| o.status.success()).unwrap_or(false) == false {
            return; // no git on this machine
        }
        let _ = run_git(&dir, &["config", "user.email", "t@example.com"]);
        let _ = run_git(&dir, &["config", "user.name", "t"]);
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        run_git(&dir, &["add", "a.txt"]).unwrap();
        run_git(&dir, &["commit", "-q", "-m", "init"]).unwrap();
        std::fs::write(dir.join("a.txt"), "two\n").unwrap(); // unstaged modification
        std::fs::write(dir.join("b.txt"), "b\n").unwrap();
        run_git(&dir, &["add", "b.txt"]).unwrap(); // staged addition
        std::fs::write(dir.join("c.txt"), "c\n").unwrap(); // untracked

        let st = git_status(dir.to_string_lossy().to_string()).unwrap();
        let find = |p: &str, staged: bool| st.files.iter().find(|f| f.path == p && f.staged == staged).map(|f| f.status.clone());
        assert_eq!(find("a.txt", false), Some("M".into()));
        assert_eq!(find("b.txt", true), Some("A".into()));
        assert_eq!(find("c.txt", false), Some("?".into()));

        let d = git_diff(dir.to_string_lossy().to_string(), "a.txt".into(), false).unwrap();
        assert!(d.contains("-one") && d.contains("+two"));
        let u = git_diff(dir.to_string_lossy().to_string(), "c.txt".into(), false).unwrap();
        assert!(u.contains("+c"));
        assert_eq!(git_show_head(dir.to_string_lossy().to_string(), "a.txt".into()).unwrap(), "one\n");

        git_unstage(dir.to_string_lossy().to_string(), vec!["b.txt".into()]).unwrap();
        let st = git_status(dir.to_string_lossy().to_string()).unwrap();
        assert!(st.files.iter().any(|f| f.path == "b.txt" && f.status == "?"));
        git_stage(dir.to_string_lossy().to_string(), vec!["a.txt".into(), "b.txt".into()]).unwrap();
        let hash = git_commit(dir.to_string_lossy().to_string(), "second".into()).unwrap();
        assert!(!hash.is_empty());
        let br = git_branches(dir.to_string_lossy().to_string()).unwrap();
        assert!(br.branches.contains(&br.current));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
