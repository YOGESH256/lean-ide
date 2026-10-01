# Lean IDE code review

Date: 2026-09-26

This review covers the current implementation in the context of [Brief v2](BRIEF-v2.md). It identifies correctness issues in the existing product; it does not propose a change in product direction.

The biggest risk is document state during asynchronous operations: saving, formatting, and running can act on different versions or different files.

Priority: **P1** means high priority; **P2** means a correctness issue to schedule and fix.

## Findings

### 1. [P1] Formatting can overwrite another file's unsaved buffer

Source: [src/main.ts:153](../src/main.ts#L153).

The active-file check happens before an awaited read. Switch from file A to file B during that read, and A's formatted contents replace B's buffer and mark it clean. Typing while formatting can also lose edits.

**Recommended fix:** Capture the document and revision when formatting starts. Apply the result through the document model only after validating that the target revision is still eligible for replacement. Recheck identity after asynchronous reads.

**Verification:** An isolated reproduction held the read pending, switched to B with unsaved text, then resolved A's formatted contents. B received A's contents and was marked clean.

### 2. [P1] Switching files can silently skip autosave

Source: [src/main.ts:466](../src/main.ts#L466).

Edit A and switch to B within 800 ms: the timer calls `saveQuiet()` against B, which is active when the timer fires. A remains unsaved. If B is clean, the callback saves nothing.

**Recommended fix:** Retain the edited document's identity in the debounce. Track pending saves per document and serialize writes for each document.

**Verification:** An isolated reproduction edited A, switched to B, and fired the timer. The save targeted B.

### 3. [P2] Startup erases the session before restoring it

Source: [src/core/documents.ts:36](../src/core/documents.ts#L36).

The constructor creates an untitled document. Activating it persists an empty file list over the previous session before `restore()` reads that session.

**Recommended fix:** Defer persistence until restoration finishes. Create the fallback untitled document only when restoration leaves no open documents.

**Verification:** With previously stored open files, construction replaced the saved open-file list with an empty list and `restore()` returned `false`.

### 4. [P2] Run can execute different code from what the editor shows

Source: [src/core/documents.ts:164](../src/core/documents.ts#L164).

When a file has an external-change conflict, `saveQuiet()` skips writing, but `ensureOnDisk()` still returns its path. Run executes the disk version while lesson checking receives editor text.

**Recommended fix:** Block execution until the conflict is resolved. Bind the executed path and assessment snapshot to the same successfully written document revision.

**Verification:** An isolated reproduction supplied a conflicted document. `ensureOnDisk()` returned its path while performing zero writes.

### 5. [P2] Stop can block indefinitely

Source: [src-tauri/src/run.rs:152](../src-tauri/src/run.rs#L152).

If a program closes stdout and stderr but keeps running, the output readers finish and the waiter holds the child mutex during `child.wait()`. Stop needs that same mutex to kill the process, so it cannot interrupt the wait.

**Recommended fix:** Keep cancellation available while waiting for process exit. Do not hold the shared child mutex across a blocking wait.

**Verification:** A bounded native reproduction launched a child that closed both output streams before sleeping. The child mutex remained unavailable while the waiter waited for exit.

### 6. [P2] One invalid UTF-8 byte can freeze subsequent output

Sources: [src-tauri/src/run.rs:87](../src-tauri/src/run.rs#L87) and [src-tauri/src/terminal.rs:95](../src-tauri/src/terminal.rs#L95).

Both output readers retain invalid bytes as though they were incomplete characters. Once an invalid byte reaches the start of the pending buffer, subsequent output accumulates until EOF. That buffer can grow without bound while the process remains alive.

**Recommended fix:** Distinguish invalid sequences from incomplete multibyte tails. Consume invalid bytes with replacement characters and retain only incomplete tails for the next read.

**Verification:** A reproduction using the run output pump supplied an invalid byte followed by valid text. No output was emitted before EOF; the buffered text appeared only after EOF. The terminal reader uses the same faulty decoding pattern.

### 7. [P2] Ctrl+Tab fails and plain Tab can match instead

Source: [src/core/commands.ts:57](../src/core/commands.ts#L57).

The shortcut parser understands `Mod`, `Shift`, and `Alt`, but ignores the explicit `Ctrl` modifier used by the recent-file command. Ctrl+Tab fails to match, while plain Tab matches and can be intercepted by the global handler.

**Recommended fix:** Add explicit modifier handling and checks for both the intended shortcut and unintended plain-key matches.

**Verification:** For the registered `Ctrl-Tab` shortcut, the parser returned `false` for Ctrl+Tab and `true` for plain Tab.

### 8. [P2] Git actions break for quoted filenames

Source: [src-tauri/src/git.rs:169](../src-tauri/src/git.rs#L169).

Status parsing treats Git's quoted and escaped filename representation as a literal path. Filenames containing non-ASCII characters or other characters requiring quoting can therefore fail in staging and other path-based actions.

**Recommended fix:** Request NUL-delimited status output and parse its record structure, including rename records, without treating quoted display text as a filesystem path.

**Verification:** In a temporary repository with `core.quotePath=true`, staging `café.py` failed when supplied the quoted, escaped path produced by the current parsing approach.

### 9. [P2] Folder renames and deletions leave open documents pointing at obsolete paths

Sources: [src/main.ts:79](../src/main.ts#L79), [src/core/files.ts:145](../src/core/files.ts#L145), and [src-tauri/src/lib.rs:30](../src-tauri/src/lib.rs#L30).

Rename updates only an exact file match, leaving open descendants of renamed folders unchanged. Deletion never reconciles open buffers, and external-change checking ignores missing files. A later save can recreate a deleted file or the old directory because the write operation creates missing parent directories.

**Recommended fix:** Update open descendant paths when a folder is renamed. Explicitly handle deleted documents and prevent automatic saves from silently recreating them.

**Verification:** Confirmed by tracing the rename, delete, external-change, and write paths. This finding was not exercised through the native GUI.

## Validation and limits

- `pnpm test`: all 17 frontend tests passed.
- `pnpm typecheck`: passed.
- `cargo test --offline --manifest-path src-tauri/Cargo.toml`: all 3 Rust tests passed.
- Isolated reproductions confirmed findings 1–8 as described above; finding 9 follows the source paths.
- Native GUI behavior and Brief v2 performance gates remain unverified.
- The review made no implementation changes.

The passing suites do not cover the failing interactions described here. Prioritize document identity and revision handling, then add focused regression coverage for these scenarios as the fixes land.

## Resolution (2026-09-26, same day)

| # | Fix | Regression test |
| --- | --- | --- |
| 1 | Formatter result goes through `Documents.applyRewrite(doc, text, expected)`: applied only if that document still holds the text the tool was given, regardless of which tab is active. | manual |
| 2 | Autosave timers are keyed by document id and save the edited document; writes serialize per document. | manual |
| 3 | `Documents` no longer creates a document in its constructor; `persist()` is a no-op until `restore()` completes, which creates the untitled fallback only when nothing was restored. | manual |
| 4 | `ensureOnDisk()` refuses to run a conflicted or deleted document, and returns null if the write was refused, so Run never executes stale disk contents. | manual |
| 5 | The waiter polls `try_wait` every 20 ms and releases the child mutex between polls; Stop can always kill. | manual |
| 6 | `run::take_utf8` consumes invalid bytes as U+FFFD and keeps only incomplete tails; used by the run pump and the terminal reader. | `run::tests` (2) |
| 7 | Shortcut parser handles `Ctrl` explicitly, maps `Mod` per platform, and rejects extra modifiers. | `tests/regressions.test.ts` (2) |
| 8 | `git status … -z`, NUL-delimited records, rename original path consumed as the next record. | `git::tests::nul_delimited_rename_and_quoted_name` |
| 9 | `Documents.pathMoved` updates descendants of a renamed folder; `pathDeleted` closes clean buffers and flags dirty ones as deleted so autosave will not recreate them; mtime null on external check is treated as a delete. | manual |

## Second pass (same day)

Three gaps found in the first fixes, all closed:

| Gap | Fix | Test |
| --- | --- | --- |
| Formatting compared against the buffer after the save, so typing during the save was overwritten; it also ran when the save was refused. | The comparison text is now `doc.saved` from the save itself. If the document is still dirty after the save (refused, or edited during), formatting aborts with a notice. | `applyRewrite refuses when the buffer moved on` |
| Autosave fired for a document closed and discarded before its timer ran. | `saveQuiet` refuses documents not in the open list (checked again inside the serialized write). `Documents.onClosed` lets the host cancel the pending timer. | `a closed document is never autosaved` |
| Run graded the active buffer after awaits, so switching tabs during runtime resolution assessed the wrong file. | Run binds the document before any await; `ensureOnDisk(doc)` returns the path and the exact text written, and that text is what lessons grade. | `ensureOnDisk refuses conflicted and deleted documents` |

`tests/documents.test.ts` drives the model with a fake editor and no webview; 23 frontend tests, 6 Rust tests.
