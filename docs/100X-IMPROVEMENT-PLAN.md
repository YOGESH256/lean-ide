# Lean IDE: the Linear of IDEs

> **Status: superseded planning draft.** [Brief v2](BRIEF-v2.md) is the current product contract. Use the [Brief v2 product review](BRIEF-v2-REVIEW.md) for the current implementation gaps and next steps. This older proposal includes capabilities deferred by v2, obsolete gates, and findings from an earlier source snapshot; it is retained as review history, including the findings referenced by regression tests.

Revised: 26 September 2026. Direction: a complete, focused IDE for everyday development, with optional learning paths. Source review and initial verification are preserved at the end.

**Build an IDE where a developer can open a real project, understand it, change it, run it, debug it, test it, and commit confidently—with a calm interface and very little setup.**

The current implementation is a promising teaching editor. It does not yet support that complete development workflow. The largest product gap is basic IDE capability; visual refinement and stronger lessons cannot close it on their own.

“100X” describes the ambition. Success should be measured through complete tasks, reliability, setup time, and responsiveness rather than an unsupported numerical claim.

## 1. What “the Linear of IDEs” means here

Linear's published principles emphasize purpose-built workflows, clarity, reducing busy work, and a product that grows more powerful with its users. The interpretation for Lean IDE is a coherent development workflow with carefully chosen defaults and depth available when needed. [Linear Method](https://linear.app/method/introduction).

| Product commitment | What we should build |
| --- | --- |
| Complete everyday workflow | Project navigation, multiple documents, code intelligence, terminal/tasks, tests, debugging, and Git changes. |
| Low visual noise | A stable workspace, contextual controls, restrained styling, and secondary tools that open when requested. |
| Fast interaction | Editing and navigation stay responsive while tools initialize, projects index, tests run, or output streams. |
| Opinionated defaults | Detect the project and select sensible tools; provide focused overrides for legitimate project needs. |
| Consistent behavior | One command model, one document model, predictable shortcuts, clear state, and reliable undo/recovery. |
| Room to grow | Beginners can follow a learning path; experienced developers can immediately work on an existing repository. |

The main user is someone building and maintaining software. Learning is a valuable additional route into that same workspace. No development capability should require completing a lesson or discovering an “unlock everything” command.

The existing README's speed, simplicity, and language-independent core remain useful goals. Its constraints of exactly five features, no tabs, one active language pack, and no settings need to evolve to support real projects. The scope of a complete workflow should determine the feature set.

Use Visual Studio and VS Code's common development workflow as a baseline. VS Code documents editing, project navigation, terminal, source control, and run/debug surfaces; full Visual Studio also spans richer project/build systems and specialized tooling. This plan targets that shared foundation first. It does not claim parity with every Visual Studio designer, profiler, workload, or enterprise integration. [VS Code editor overview](https://code.visualstudio.com/docs/editing/getting-started/overview), [Visual Studio development features](https://learn.microsoft.com/en-us/visualstudio/ide/advanced-feature-overview?view=visualstudio).

## 2. The basic IDE capabilities currently missing

“Missing” below means no implementation was found in the reviewed application source. “Partial” means a narrower implementation exists; it should not be advertised as the complete capability.

| Everyday need | Current implementation | Required baseline |
| --- | --- | --- |
| Open and manage a project | Partial: open a folder and navigate a flat directory listing | Stable workspace root, recursive explorer, create/rename/move/delete, file watching, recent projects, and session restoration. |
| Work across several files | One current document; no independent open-document sessions or tabs | Multiple buffers with independent undo/cursor state, preview and pinned tabs, recent-file switching, and one optional split. |
| Find code anywhere | Find/replace in the current editor; palette lists current directory entries | Workspace file search, text search with exclusions, grouped results, and replace preview across files. |
| Understand unfamiliar code | Highlighting, static completions, regex-derived local names, syntax checking | Definition, references, hover, symbols, semantic completion, rename, and actionable diagnostics. |
| Run a project | Executes the current file with pack argv | Detected project tasks, selectable run target, arguments, working directory, environment, and supervised concurrent tasks. |
| Use ordinary developer tools | Program stdin/stdout exists | A real terminal with a PTY, shell behavior, resizing, signals, and workspace-aware sessions. |
| Debug a failure | Error explanations and source-line links | Breakpoints, launch/attach where supported, stepping, stack, variables, and evaluation. |
| Test a change | Lessons check output/code patterns | Discover project tests, run a test/file/suite, rerun failures, and jump to failures in code. |
| Review and commit | No Git workflow | Changed files, diffs, file staging, commit, branch status/switching, and visible conflict states. |
| Use project dependencies | PATH runtime discovery; pack commands invoke package tools | Respect existing environments and manifests, identify missing tools, and offer an isolated managed environment when needed. |
| Edit a mixed-language project | One active pack controls language behavior and runtime | Resolve language per document; keep project tasks independent of the selected editor file. |
| Trust saved work | Autosave and scratch execution exist, with identified correctness gaps | Revision-aware saves, crash recovery, external-change handling, and safe document transitions. |

Evidence for the current baseline: [files.ts](../src/core/files.ts), [editor.ts](../src/core/editor.ts), [main.ts](../src/main.ts), [packformat.ts](../src/core/packformat.ts), and [native runner](../src-tauri/src/run.rs). The original correctness review remains in section 9.

These gaps explain why someone would need to leave Lean IDE during an ordinary coding session. Closing them is the main roadmap.

## 3. A complete first release for a deliberate audience

Start with Python projects because the current pack and runtime path provide a base. Support ordinary text, JSON, configuration files, and Markdown alongside Python immediately. Use JavaScript/TypeScript projects as the second full workflow to prove the architecture handles more than one language and task system.

This is a proposed delivery sequence, not a permanent restriction on supported languages. Each advertised language should have an honest capability matrix: editing, intelligence, run, test, debug, and setup. A grammar alone does not constitute complete IDE support.

### The release-defining scenario

A developer opens an existing Python repository and:

1. Sees its folders and restored working files without a setup wizard.
2. Uses project search to locate a function, follows a definition, and inspects references.
3. Edits two files, renames a symbol with a preview, and applies a suggested fix.
4. Uses the detected environment and runs the relevant test.
5. Sets a breakpoint, reruns under the debugger, and inspects a value.
6. Uses the terminal for a command the UI does not model.
7. Reviews the diff, stages the intended files, and creates a commit.
8. Closes and reopens the app with work and context intact.

A credible first IDE release completes this scenario. Partial milestones can ship earlier, but the product should be described accurately at each stage.

### How it should feel different

The product should remove repeated setup and navigation decisions. A failing test links directly to its source and a debug action. A renamed symbol previews every affected file through the same diff interface used for Git and search/replace. A detected environment powers completion, Run, Test, and Debug consistently. A stopped task actually stops its owned processes.

These connections make the product feel polished because separate capabilities behave as one application.

## 4. One workspace, several useful paths

Allow people to enter through **Open project**, **New project**, **Open file**, or **Learn**. Each leads into the same underlying editor and project tools. The start screen can prioritize recent work while keeping those actions visible.

A restrained default layout:

```text
┌────────────────────────────────────────────────────────────────────┐
│ Project ▾          Search / Commands           Run target ▾   Run  │
├───────────────────┬────────────────────────────────────────────────┤
│ Files             │ main.py   service.py   +                       │
│ Search            ├────────────────────────────────────────────────┤
│ Changes           │                                                │
│                   │ Editor                                         │
│ Contextual list   │ Optional second editor when requested          │
│                   │                                                │
├───────────────────┼────────────────────────────────────────────────┤
│                   │ Terminal / Output / Problems / Tests / Debug    │
│                   │ One selected tool; collapsible panel           │
├───────────────────┴────────────────────────────────────────────────┤
│ Branch / changes         Environment / task state      Diagnostics │
└────────────────────────────────────────────────────────────────────┘
```

This is an information-layout proposal, not a final visual specification. Keep the lower panel collapsed when it is unnecessary. Expose Debug when debugging and Tests when requested or relevant to a result. Learning content can occupy the navigation area or a contextual pane when a learning path is active.

The palette provides a fast route to every action. It should coexist with obvious buttons, menus, context menus, and accessible navigation. Common tasks must be discoverable without knowing command names.

Use a small set of repeated interaction patterns: searchable selection, file list, result list, detail/inspection, diff, and inline status. Preserve focus when tools update. Reuse those patterns across search, tests, diagnostics, tasks, and Git instead of designing each as a separate application.

### Defaults with practical overrides

Follow project conventions before app defaults: indentation, formatter configuration, interpreter, test framework, and scripts. Offer focused controls for font size, accessibility, key bindings, environment, and task arguments. Keep advanced project configuration in a documented, versioned file when the UI cannot express it clearly.

“Opinionated” should make the common case effortless while letting an unusual existing project work. Requiring users to restructure their repository to fit the IDE would defeat the goal.

## 5. The capability workstreams

### A. A real project and document model

Make the workspace root independent of the folder currently selected in the explorer. Index filenames in the background with project exclusions. Watch for external changes, moves, and deletions. Include relevant configuration files in project navigation; the current native listing hides every dot-prefixed entry.

Maintain one document session per open resource: stable identity, URI/path, language, content revision, saved revision, undo state, cursor, and selections. Provide preview tabs that become pinned when edited, normal close/reopen behavior, a recent-file switcher, and an optional two-editor layout.

Save captured revisions, serialize writes, use safe file replacement, and restore drafts after interruption. A pending save must not mark later edits clean. Lesson starters, formatting, refactors, and file switching must all use the same safe edit/transition mechanism.

**Acceptance:** a developer can work across ten files, search nested folders, switch repeatedly, undo independently, rename an open file, encounter an external edit, and restart without lost work or misplaced saves.

### B. Search and code intelligence

Implement workspace file search and text search first, with cancellation, sensible exclusions, result previews, and keyboard navigation. Workspace replacement must show a diff before writing and recheck files changed since the preview.

Add a language-service client for completion, hover, definitions, references, document/workspace symbols, rename, diagnostics, and code actions. The Language Server Protocol supplies a standard communication boundary for many of these operations; it does not guarantee that every server implements them equally. Select and test capabilities per language pack. [Official LSP documentation](https://microsoft.github.io/language-server-protocol/).

Run services outside the UI process and start them when relevant documents need them. Bind responses and diagnostics to document revisions, cancel obsolete requests, and recover cleanly if a service exits. Support mixed-language files without forcing a global pack switch. Apply multi-file edits through the document model, including unsaved buffers and an understandable undo/recovery path.

**Acceptance:** in a real multi-file project, definition and references work across imports, rename affects the intended symbol, unsaved buffers participate correctly, and a language-service restart does not interrupt editing.

### C. Terminal, project tasks, and environments

The existing program-input field is useful but does not provide terminal behavior. Add a genuine PTY-backed terminal with resize, signals, scrollback limits, selection/copy, links, and a working directory. Start with one terminal and allow additional sessions without changing the workspace layout.

Keep structured tasks alongside it: Run, Build, Test, and project-defined commands, with names, working directories, arguments, environment, and stop/restart. Auto-detect documented project conventions and expose a compact run-target selector. Never silently change what Run means because a configuration file becomes the active editor.

Separate process roles. A language server, dev server, test task, terminal shell, and debugger can run concurrently; the current single-active-run model cannot supervise all of them. Give each an ID, owner, lifecycle, output destination, and process-tree cleanup policy.

Respect a project's existing interpreter and dependencies. If tooling is missing, offer a managed installation with pinned versions, verified artifacts, progress, and rollback. Use isolated project environments; avoid modifying a system interpreter as a convenience. Python's virtual environments are an available basis for project package isolation. [Python venv documentation](https://docs.python.org/3/library/venv.html).

**Acceptance:** run a project task with custom arguments, keep a background server running while tests execute, use an interactive shell command, stop each independently, and identify the exact interpreter/environment in use.

### D. Testing and debugging

Treat tests as project objects with stable IDs and locations. Support discovery, run selected/file/all, result states, rerun failures, and source-linked failure details. Detect the first supported test framework and provide a focused override. Keep lesson assessment separate from project tests even when they share execution infrastructure.

Add a debugger client with breakpoints, continue/pause/stop, step over/into/out, stack frames, variables, and expression evaluation. Use a debug adapter for the first supported language. The Debug Adapter Protocol standardizes communication between tools and debuggers and is a practical boundary for adding further languages. [Official DAP documentation](https://microsoft.github.io/debug-adapter-protocol/).

Make the first launch configuration automatic for supported simple projects. Provide explicit launch/attach configuration for projects that need it. Explain adapter failures with a recovery action; do not present every launch failure as a user-code error.

**Acceptance:** open a failing test, debug it at a breakpoint, inspect a value and stack frame, fix the code, rerun the test, and see the updated result without leaving the workspace.

### E. Changes and Git

Add a Changes view backed by Git: current branch, changed/untracked files, diff, file staging/unstaging, commit, and branch switching with dirty-work handling. Make conflicts visible and editable. Follow with hunk staging and focused fetch/pull/push controls; the terminal is an available path for advanced operations while those controls mature. VS Code's built-in source-control workflow is a useful baseline for review and commit behavior. [Source control documentation](https://code.visualstudio.com/docs/sourcecontrol/overview).

Use one diff component for Git changes, workspace replacements, formatting previews, and refactors. Discarding work should have explicit scope and a recovery strategy. Preserve the user's existing Git configuration and authentication arrangements.

**Acceptance:** inspect two changed files, stage one, commit it, retain the other unstaged change, switch branches safely, and recover from a failed Git command without losing the editing session.

### F. Learning and explanations as optional depth

Keep the strengths of the existing teaching experience: starter projects, plain-language errors, short hints, and feedback close to code. Make Learn an entry path that creates a recoverable project/draft and introduces the real tools incrementally.

An experienced developer opening a repository should land in that repository with all supported tools available. A learner can discover a breakpoint through a lesson and then use the same debugger on their own project.

Repair stale/failed-run lesson passes before expanding content. Assess the exact source revision that ran; require success unless the exercise explicitly expects an error. Add valid and invalid solution fixtures, layered hints, and a small transfer project. Preserve attempts and allow ordinary file export.

**Acceptance:** a user can start in Learn, turn the exercise into a personal project, and continue with the same files and tools. Another user can work entirely without visiting lessons.

## 6. Architecture that supports the product

Keep Tauri, TypeScript, and CodeMirror while validating them against the new workflow. A rewrite is not justified by the current evidence. Extract responsibilities from `main.ts` as features acquire real lifecycle and state requirements.

```mermaid
flowchart TD
    UI[Workspace, editors, palette, contextual tools] --> Commands[Shared command executor]
    Commands --> Documents[Workspace and document sessions]
    Commands --> Tasks[Tasks, tests, terminals, debugging]
    Commands --> Changes[Git and diff review]
    Documents <--> Languages[Language services per document/project]
    Packs[Versioned toolchain and learning packs] --> Languages
    Packs --> Tasks
    Documents <--> Native[Rust files, watchers, process supervision, storage]
    Languages <--> Native
    Tasks <--> Native
    Changes <--> Native
```

### Extend the pack contract deliberately

The current six slots cover teaching and single-file execution. Extend and version the contract to declare toolchain/environment discovery, language services, task providers, test adapters, and debug adapters. Learning content becomes optional. Separate installed toolchains from the active learning path, and resolve language per file.

Keep executable tool integrations trusted and validated. Declarative JSON can select a native process, so it is not a sandbox. Curated adapters can run out of process; the shell retains control of lifecycle and permissions. Defer a public arbitrary-UI extension ecosystem while the first-party workflow is still incomplete.

Provide a capability matrix and contract fixtures. A pack should declare when it lacks rename, test discovery, or debugging; the UI must not imply these are working. Stage and validate upgrades before activation, preserving a known working version and user projects.

### Shared correctness rules

- One command executor handles availability, feature support, errors, and awaited completion for every button, shortcut, and palette action. Command ownership must be independent of display grouping.
- One document model handles saves, formatter edits, language-service edits, lesson resets, and recovery. No tool writes around it without reconciliation.
- Every asynchronous result carries project/document identity and revision where relevant. Late output cannot update a different task, file, or lesson.
- Native supervision owns process trees, deadlines where appropriate, cancellation, bounded output, and shutdown. Long-running servers and interactive shells have different policies from one-shot syntax checks.
- Workspace discovery is read-only by default. Explicit task execution and trust decisions govern project-defined scripts and tool startup; opening a repository should not silently run arbitrary setup commands.
- Persisted state has schema validation and migrations. Project code and local drafts remain local unless the user deliberately shares them.

These are foundations for a dependable IDE and should be tested through complete workflows, not only isolated helpers.

## 7. Delivery sequence and release gates

Deliver vertical slices that someone can use. Maintain reliability and accessibility within each slice rather than leaving them to a final polish phase. Estimates should follow short integration spikes for terminal behavior, language services, and debugging; the earlier learning-app schedule does not cover this expanded scope.

| Milestone | What ships | What proves it works |
| --- | --- | --- |
| 0. Trustworthy core | Fix document identity/save races, stale run completion, pack command cleanup, and draft recovery | Existing reproduced failures gain regression coverage; restart and delayed-write scenarios preserve work. |
| 1. Useful project editor | Workspace root/explorer, multiple buffers, tabs, recent projects, watcher, quick open, workspace search, optional split | Complete an edit across ten files in an existing project with correct undo, save, and restoration. |
| 2. Daily coding preview | Python language service, project environment detection, terminal, task lifecycle, basic Git diff/stage/commit | Locate and change code across files, run a project command, and commit the intended changes. |
| 3. Complete first IDE workflow | Python test discovery, debug adapter, rename/code actions, search/replace preview, task/tool integration | Pass the entire release-defining scenario in section 3. This is the first full IDE claim. |
| 4. Prove generality and craft | JavaScript/TypeScript workflow, mixed-language projects, managed setup/repair, optional Learn integration, further Git convenience | A second ecosystem passes the same workflow; sidecar failures and platform differences have tested recovery. |

Do not wait for every milestone to improve spacing, keyboard behavior, terminology, or error handling. Those are part of completing each feature. Prioritize supporting existing projects before adding many project templates or more course content.

### First implementation tickets

1. Introduce stable workspace/document sessions and fix the reproduced save and lesson-replacement failures.
2. Add independent open buffers, undo/cursor restoration, tab switching, and restart recovery.
3. Implement a recursive project explorer and file watcher, including relevant hidden configuration files.
4. Add workspace quick open and cancellable text search with exclusion support.
5. Fix command ownership and use one awaited execution path everywhere.
6. Split the current runner into a supervisor for concurrent task and tool processes; add output bounds and process-tree cleanup.
7. Integrate the first Python language service with versioned documents and crash recovery.
8. Add a PTY-backed terminal and named project tasks using the selected environment.
9. Add a reusable diff view and Git file staging/commit workflow.
10. Integrate project test discovery and the first debug adapter; pass the complete project scenario.

Managed runtime acquisition, multi-file edits, workspace replace preview, and broader Git controls are follow-on tickets in the milestone they enable. Keep the task list explicit rather than assuming these arrive automatically with an adapter.

### The quality bar

| Area | Proposed acceptance criterion |
| --- | --- |
| Workflow completeness | Developers finish the section 3 scenario without moving to another editor. Collect every reason they still leave. |
| First use | A supported existing project becomes editable immediately; selected tools initialize in the background with visible readiness. Measure time to first successful project run separately. |
| Safe editing | Delayed saves, external edits, renames, multi-file edits, crashes, and restarts preserve or recover work in the declared test matrix. |
| Interaction | Proposed p95 palette/quick-open response below 50 ms after the index is ready on declared reference hardware. Measure large-project behavior and publish the corpus. |
| Isolation of tool failures | Killing a language service, terminal, test process, or adapter leaves editing usable and offers an accurate recovery action. |
| Accessibility | Keyboard-only project workflow, correct focus restoration, screen-reader control names/status, text enlargement, and usable minimum-window layout. |
| Product usefulness | Pilot users can choose Lean IDE for several real work sessions; track task completion, missed capabilities, and setup interruptions rather than visual preference alone. |

Retain the current under-15-MB shell-installer, under-100-MB main-process idle-memory, and under-500-ms interactive-startup targets as historical constraints to measure. Additional services make whole-product costs materially different. Publish shell, webview, active language services, debugger, and tool downloads separately, along with the whole-app footprint for representative workflows. Starting services lazily reduces idle cost; it does not make their memory or download size disappear.

The original README reports 935–1054 ms to interactive, so its 500 ms gate remains unmet in that historical measurement. Do not substitute first-frame timing for interactivity. Fix the release script's use of potentially stale installer artifacts; compare fresh builds and declared cold/warm conditions with median and p95 results. Revisit numerical budgets explicitly when real measurements show a conflict with the accepted product scope.

Start native verification on macOS arm64, where measurements already exist, then test each additional advertised platform. Terminal behavior, process signals, path handling, toolchain layout, key bindings, and packaged updates need platform-specific verification.

## 8. Scope decisions that keep the product focused

### Core capabilities we should commit to

Project navigation, multiple files, project search, semantic code tools, terminal, run/build/test tasks, basic debugging, Git review/commit, and work recovery belong in the core development experience. They should be present for supported project types and revealed through a coherent UI.

### Additional paths that fit

Guided learning, a quick scratch file, opinionated starter projects, optional domain packs, and contextual explanations are compatible with this direction. They should reuse the same document, task, debug, and review tools. Learning should become an advantage of the IDE without limiting who can use it.

### Expansion that can wait

A public extension marketplace, unlimited panel customization, remote containers, collaboration sessions, database administration, specialized visual designers, and a general chat workspace can wait until the complete local workflow is strong. Evaluate each against observed tasks for the chosen audience.

Before accepting a feature, identify the development task it completes, the existing surface where it belongs, the maintained integration behind it, and its reliability/performance acceptance criteria. A feature earns its place by completing useful work with less effort.

The product promise to work toward: **open a project and keep moving, with the tools you need available, understandable, and dependable.**

## 9. Source review: correctness findings still applicable

The findings below were established during the initial review. They remain relevant to the broader IDE direction. The test/build results are from that review; this revision changes the roadmap only and does not claim implementation of the proposed capabilities.


### Existing strengths to retain

- The six-slot [pack contract](../src/core/types.ts) gives the product a useful boundary.
- [Lessons](../src/core/lessons.ts), [output explanations](../src/core/output.ts), and editable starter programs already form a complete basic teaching loop.
- Real subprocess execution, streamed output, stdin, Stop, scratch-file execution, and autosave are already implemented.
- The compact shell uses lazy grammar imports and a small reactive store instead of a UI framework.
- The Python pack has ten lessons, and the JavaScript example provides a useful second implementation to test the abstraction.

### Verification from the initial review and its limits

| Check performed | Result |
| --- | --- |
| `pnpm test` | All 14 existing tests passed. |
| `pnpm build` | TypeScript checking and the Vite production build passed. |
| Current build output | Largest emitted JavaScript chunk: 445.39 kB, or 146.00 kB gzip. These are build-reported sizes, not memory measurements. |
| Small in-memory probes against existing methods | Reproduced false lesson passes, a save revision race, stale pack command registration, and acceptance of an invalid lesson regex. |
| Native app, accessibility, and performance testing | Not performed in this review. Native lifecycle and UI findings below are source-based unless marked reproduced. |

The existing tests cover useful helpers and pack structure. They do not establish that saving, execution, lesson transitions, or pack switching work together correctly. The targeted probes used mocked state and file writes; they did not change learner files or install packs.

The README's historical measurements report a 1.6 MB installer, 87–88 MB main-process idle memory, and 935–1054 ms startup to interactive on an M1. Those measurements were not repeated here. This directory also has no Git metadata, so findings refer to this local snapshot rather than an identified commit.

### Priority findings

P0 means user work can be lost or written to the wrong place. P1 means a core promise or correctness boundary is incomplete. P2 means polish, maintainability, or measurement quality needs improvement.

| Priority | Finding and evidence | User impact | Required outcome |
| --- | --- | --- | --- |
| P0 | **Lesson code shares the current file's identity.** The lesson callback in [main.ts](../src/main.ts) calls `editor.setCode(code, true)`; `Lessons.open`, step advancement, and Reset replace the document without changing `Files.currentFile`. Source-confirmed. | Opening a lesson can replace current edits and mark the replacement clean. A later edit can autosave lesson code into the previously opened personal file. | Lesson drafts have their own document identity. Every replacement preserves a recoverable previous version. |
| P0 | **A save can mark a newer edit clean.** `Files.saveQuiet`, `save`, and `ensureOnDisk` await a write and then call `markClean()` on the current editor contents. Reproduced for `saveQuiet`: disk held revision 1 while the editor held revision 2 with `dirty: false`. [files.ts](../src/core/files.ts), [editor.ts](../src/core/editor.ts). | The app can claim that work is saved when the latest edit has not reached disk; a close or document change can then lose it. | Save acknowledgements apply only to the document and revision actually written. |
| P1 | **First run depends on a preinstalled interpreter.** `install_pack` checks for Python and writes an installed marker; it does not acquire a runtime. [packs.rs](../src-tauri/src/packs.rs). | A fresh machine cannot meet the setup promise. “Reinstall the pack” cannot repair the missing runtime today. | One guided installation supplies and verifies the selected pack runtime. |
| P1 | **Lesson checks can accept failed, stopped, or stale runs.** `Lessons.evaluate` checks exit status only when `noError` is set and combines current code with unversioned `lastRun`. Reproduced failed-run success for the first print step and stopped-run success for the countdown step. [lessons.ts](../src/core/lessons.ts), [Python lessons](../src/packs/python-basics/lessons.json). | Feedback can teach the wrong thing and award progress without a working solution. | Grade the exact source snapshot that ran, with successful completion required unless the lesson explicitly expects an error. |
| P1 | **Run completion is not consistently scoped.** `Runner` filters streamed events by run ID, but callers still invoke `output.done` and `lessons.recordRun` after an old promise resolves; `stdoutBuf` is shared. Source-confirmed race path. [runner.ts](../src/core/runner.ts), [main.ts](../src/main.ts). | An earlier run finishing after Stop, rerun, or pack switching can update the wrong output or lesson. | Carry run, document, pack, and lesson identities through every completion path. |
| P1 | **Pack commands survive pack changes.** `applyPack` registers group `__pack__`, then renames it to the pack name. Later `unregisterGroup('__pack__')` misses those commands. Reproduced using the registry. [main.ts](../src/main.ts), [commands.ts](../src/core/commands.ts). | Old actions remain available and can execute in the new pack's context. | Separate command ownership from its display group and dispose the previous registration. |
| P1 | **JSON packs can direct arbitrary process execution.** Runtime, command, and syntax-check argv reach native process APIs; syntax checks start automatically. The import preview shows only the runtime executable and command count. `pack_id` is unused in native execution policy. [packs.ts](../src/core/packs.ts), [run.rs](../src-tauri/src/run.rs). | “Data-only” describes the file format but does not establish that a pack is safe to run. | Make trust and allowed process actions explicit and enforce them in Rust before third-party distribution. |
| P1 | **Output and child lifetimes have no effective bounds.** Native buffers collect all output; the frontend stores and renders more copies. Stop kills the direct child; reader joins can wait for inherited pipes held by descendants. Syntax checking has no deadline. Source-confirmed. [run.rs](../src-tauri/src/run.rs), [packformat.ts](../src/core/packformat.ts). | The intentionally infinite starter loop in lesson 6 can consume growing memory; descendants or checkers can outlive the expected action. | Bound collection and rendering, supervise child trees, and cancel obsolete checks. |
| P1 | **Pack validation does not establish that a pack can load.** An invalid lesson regex passed `validatePack` and then threw `SyntaxError` in `buildPack`. Imported files are copied into the destination before full activation succeeds. [packformat.ts](../src/core/packformat.ts), [packs.rs](../src-tauri/src/packs.rs). | A malformed update can leave a previously working pack unusable. | Validate complete, versioned schemas and publish installations atomically with rollback. |
| P1 | **The second pack violates the syntax-check protocol.** The [JavaScript example](../examples/js-basics/pack.json) invokes `node --check {file}`, while Rust expects JSON issues on stdout and discards stderr. Source-confirmed. | JavaScript syntax errors can silently appear as an empty issue list; untitled source is not checked through the declared stdin protocol. | Make each pack pass shared protocol fixtures, including invalid unsaved code. |
| P2 | **Formatting changes disk without synchronizing the editor.** The Black command runs against a file, but `runProgram` does not flush pending edits and reload or apply the formatted result. [Python pack](../src/packs/python-basics/pack.json), [main.ts](../src/main.ts). | Formatting may appear ineffective or be overwritten by the next autosave. | Make formatting a revision-aware document edit, with one undo operation. |
| P2 | **Several UI actions bypass the safe command path.** The palette calls `item.run` directly, multiple buttons call methods directly, and the Save registration discards its promise. [palette.ts](../src/core/palette.ts), [main.ts](../src/main.ts). | The same action can report errors differently depending on how it was invoked. | One executor handles availability, errors, and asynchronous completion everywhere. |
