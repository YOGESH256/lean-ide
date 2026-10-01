# Brief v2: product review and completion plan

Reviewed: 26 September 2026. Authority: [BRIEF-v2.md](BRIEF-v2.md). This review compares that brief with the current local source, tests, and frontend production build.

**The direction is coherent: a small IDE for one domain and one project at a time. Most of its proposed surfaces now exist. The next priority is completing the connections between them so the brief's workflow works reliably.**

## 1. The product decision has already been made in v2

Brief v2 explicitly supersedes v1's scope. It includes multiple documents with tabs, a real terminal, and Git changes. Learners, teachers, hobbyists, scientists, domain practitioners, and developers wanting a focused project tool are in the audience. Lessons are an entry path and must not block capabilities.

It also explicitly defers language services, debugging, a test explorer, and split editing. These are not requirements for this release. A public extension ecosystem, remote/container development, collaboration, and AI code writing remain outside the brief.

The earlier roadmap exceeded this scope by requiring debugging, tests, and language services for the first IDE release. Reverting to v1 would also contradict v2. Use v2 as the single product contract.

“Linear of IDEs” can guide interaction quality here: consistent commands, clear state, fast navigation, good defaults, and dependable transitions. It does not need to imply feature parity with a general-purpose engineering environment.

## 2. What the product now contains

“Present” means implemented and wired in source; it does not mean the complete native user journey has been verified.

| v2 capability | Current evidence | Assessment |
| --- | --- | --- |
| Recursive project explorer, file operations, recent projects | [files.ts](../src/core/files.ts), [workspace.rs](../src-tauri/src/workspace.rs) | Present, including create/rename/trash and change watching. Open-document handling around folder rename/delete needs completion. |
| Several documents, tabs, independent editor state | [documents.ts](../src/core/documents.ts), [tabs.ts](../src/core/tabs.ts), [editor.ts](../src/core/editor.ts) | Present. Startup restoration and recent-file shortcut have reproduced defects. |
| Quick open and project text search | [search.ts](../src/core/search.ts), [workspace.rs](../src-tauri/src/workspace.rs) | Present, with exclusions, bounded result counts, and source-line navigation. Full quick-open latency is not yet measured by the gate script. |
| Current-file execution with input | [main.ts](../src/main.ts), [runner.ts](../src/core/runner.ts), [run.rs](../src-tauri/src/run.rs) | Present. Detected project tasks are not implemented in the inspected run path. |
| Real terminal, additional sessions on demand | [terminal.ts](../src/core/terminal.ts), [terminal.rs](../src-tauri/src/terminal.rs) | Present: lazy xterm loading, native PTY, resize/input/close APIs. Native interaction and lifecycle need smoke testing. |
| Git status, diff, stage, commit, branch switching | [git.ts](../src/core/git.ts), [git.rs](../src-tauri/src/git.rs) | Present and registered in native IPC. Rust tests exercise parsing and several real-repository operations. |
| Lessons in separate drafts | [documents.ts](../src/core/documents.ts), [lessons.ts](../src/core/lessons.ts) | Present. Formatting and package installation are still lesson-gated, contrary to v2. |
| Data-only packs from folders | [packs.ts](../src/core/packs.ts), [packformat.ts](../src/core/packformat.ts) | Present. Command ownership and regex/reference validation have improvements since the first review. |

This is materially beyond the initial single-file teaching editor. Treating terminal, Git, or tabs as merely future proposals is now inaccurate.

## 3. Highest-priority gaps

### 1. Startup erases the saved document session — reproduced

`Documents` loads `lean.session`, then its constructor calls `newUntitled()`. That calls `activate()`, which calls `persist()`, replacing the stored list of open files with an empty list before `restore()` reads it.

An in-memory probe seeded a two-file session. Immediately after constructing `Documents`, storage contained `open: []` and `active: null`; `restore()` returned `false`. No real user storage was changed by the probe.

This directly fails v2's close-and-reopen requirement. Separate initial restoration from persistence and create the fallback untitled document only after restoration has been attempted. The current session schema also omits cursor positions and untitled contents; define and implement the promised restored state explicitly. [Source](../src/core/documents.ts).

**Acceptance:** open three files, move their cursors, leave a draft, close/reopen, and verify the intended files, active document, locations, and recoverable contents.

### 2. Recent-file switching has an incorrect shortcut — reproduced

The command registers `Ctrl-Tab`, but `matchesShortcut` recognizes `Mod`, `Shift`, and `Alt` only. A direct probe returned `false` for actual Ctrl+Tab and `true` for plain Tab. The global handler can therefore intercept ordinary Tab when multiple documents are open.

Handle explicit Ctrl and Meta modifiers consistently, and verify focused editor, palette, and terminal behavior. [Command parser](../src/core/commands.ts), [registration and dispatch](../src/main.ts).

**Acceptance:** Ctrl+Tab switches recent documents; plain Tab continues to indent or move focus as appropriate; terminal input remains correct.

### 3. Autosave can target the wrong document after a switch — source-confirmed

The 800 ms autosave callback calls `docs.saveQuiet()` without capturing the edited document. If the user edits A and switches to B before it fires, it evaluates B as the active document. A can remain dirty until another explicit save or the close workflow.

Capture document identity when scheduling saves, and serialize writes per document. Before running a program that imports another open file, make the save policy explicit so execution does not silently use older dependency contents. [Autosave wiring](../src/main.ts), [save methods](../src/core/documents.ts).

**Acceptance:** rapidly edit and switch among three files, run, and inspect disk contents; each saved revision belongs to the intended document.

### 4. Run can proceed with an unresolved disk conflict — reproduced preparation path

`saveQuiet()` returns without writing when `doc.conflict` is true. `ensureOnDisk()` nevertheless returns that document's path. A probe confirmed the path was returned with zero writes. The run pipeline then records a snapshot from the editor, which may differ from the contents the interpreter reads from disk.

Run must resolve or clearly reject this state, and assessment/error locations must use the source actually executed. This finding concerns preparation for execution; the probe did not launch an interpreter. [Documents](../src/core/documents.ts), [run pipeline](../src/main.ts).

**Acceptance:** externally modify a dirty open file, then invoke Run. The app must not silently execute one version while assessing or displaying another.

### 5. Lesson gating still contradicts the brief — source-confirmed

The Python pack declares `format` and `packages` feature gates. `Lessons.isUnlocked` and the palette/global shortcut filters still enforce them. An “unlock everything” escape hatch does not satisfy “never blocking a capability.”

Keep lessons as guidance and progress. Make supported actions available independently of completion, with only genuine operational prerequisites such as an installed runtime or saved file. [Python pack](../src/packs/python-basics/pack.json), [lessons](../src/core/lessons.ts), [main wiring](../src/main.ts).

### 6. The run surface does not detect project tasks — source-confirmed

`runFile()` obtains the active file and resolves `pack.runtime.command`; setting the working directory to the project root does not constitute task detection. The terminal provides an alternative execution route, but the brief separately includes a detected project task.

Implement one pack-defined, bounded detection rule for the first supported domain, with the selected target visible beside Run. Avoid broad build-system machinery. Keep current-file execution available when no project target is detected. [Run implementation](../src/main.ts), [pack contract](../src/core/types.ts).

### 7. File operations do not fully reconcile open documents — source-confirmed

The rename callback only updates an exact `docs.find(from)` match. Renaming a folder leaves documents inside it pointing at their old paths. Deletion moves a path to the trash without transitioning open documents, and external-change checking skips a missing file when its mtime is null. A subsequent save can recreate a deleted file or old folder path.

Update descendant paths on directory rename, persist the change, and give deleted open files an explicit state. Preserve unsaved edits without automatically recreating deleted paths. [Explorer operations](../src/core/files.ts), [rename callback](../src/main.ts), [external changes](../src/core/documents.ts).

### 8. Release verification still implements v1 — source-confirmed

The current script uses 15 MB / 100 MB / 500 ms, does not open a terminal before measuring idle memory, and does not measure the complete quick-open interaction. It builds with `--no-bundle` and can read an older DMG when checking installer size. Passing or failing that script is not a complete verdict on v2.

Update the harness to v2's actual thresholds and scenarios, build fresh artifacts, and report the measured footprint and readiness conditions. [Gate script](../scripts/gates.sh).

## 4. The actual release gates

These values come from v2; they are current requirements rather than estimates or optional aspirations.

| Gate | Requirement | Required measurement |
| --- | --- | --- |
| Installer | Under 20 MB excluding packs | Fresh installer from the evaluated release build; list pack downloads separately. |
| Idle memory | Under 150 MB with a terminal open | Open and settle a PTY session; document whether the metric includes the webview and shell processes. Report process components so omitted costs remain visible. |
| Cold start | Under 1 second to interactive | A usable release app, with cold/warm conditions and restored-session size stated. A visible frame alone is insufficient. |
| Palette and quick open | Under 50 ms after indexing | Measure the complete interaction on a declared file/candidate corpus, not just the fuzzy matching helper. |

The brief leaves memory accounting, reference hardware/corpus, and the sampling statistic unspecified. Define those once in the harness and report them consistently. Existing v1 measurements cannot establish that this larger build passes v2. No native performance gate was rerun during this review.

## 5. What to do next

1. Fix restoration, shortcut parsing, autosave identity, and conflicted-run behavior, with targeted regression tests.
2. Complete open-document handling for rename/delete and remove lesson-based capability restrictions.
3. Add the narrow project-task detection promised for the initial domain.
4. Run the brief's exact journey in the packaged app: open folder → find text → edit three files → run → shell command → diff/stage/commit → close/reopen.
5. Measure all four v2 gates against fresh artifacts, including a terminal-open memory run.
6. Align the README with v2: its opening, “five features, nothing else,” old gate table, and missing-input claims currently conflict with the implemented scope.

During the native journey, exercise PTY startup/output/input, resize, close/reopen, branch switching with open dirty documents, and recovery after failed commands. Verify keyboard and focus behavior across tabs, search, Changes, editor, and terminal. These are completion checks for existing features.

Do not add language services, debugging, a test explorer, or split editing to solve this release's completeness problems. They remain the next round, as the brief states. Keep the current pack boundary until a deliberate future language-service contract is designed.

## 6. Verification performed

| Check | Result |
| --- | --- |
| `pnpm test` | 17 tests passed. |
| `pnpm build` | TypeScript checking and Vite production build passed. |
| `cargo test --offline --manifest-path src-tauri/Cargo.toml` | Three Rust tests passed, including Git operations in a temporary repository. |
| Targeted in-memory probes | Reproduced session erasure, incorrect Ctrl+Tab matching, and preparation of a run despite an unresolved file conflict. |
| Native GUI journey and release benchmarks | Not performed. No claim of end-to-end product readiness or gate compliance. |

The build emitted a 478.85 kB main JavaScript chunk and a separate 288.79 kB xterm chunk, consistent with the lazy terminal import in source. These are frontend artifact sizes, not installer or resident-memory measurements.

The earlier review's command-ownership and invalid-regex findings now have fixes and regression coverage. Other code has also changed substantially. The old roadmap is retained as history and must not be treated as a current inventory of defects.

**Recommendation: keep Brief v2 and finish its current workflow. The product direction is settled enough to focus on reliability, interaction quality, and measured release readiness.**
