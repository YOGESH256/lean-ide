# Lean IDE

A small, fast, opinionated desktop IDE that teaches by doing. One install, one domain pack,
and a learner is running real code in under a minute.

## Run it

```sh
pnpm install
pnpm tauri dev        # desktop app with hot reload
pnpm test             # unit tests, plus the packs run against real Python and Node when installed
pnpm tauri build      # release bundle in src-tauri/target/release/bundle
scripts/gates.sh      # release gates: installer size, cold start, idle memory
```

Requires Node 20+, pnpm, Rust stable, and (for the Python pack) a `python3` on PATH until
runtimes are bundled.

## Scope

Brief v2 (`docs/BRIEF-v2.md`): a small, fast IDE for one domain at a time that holds a real project.
Project explorer with file ops and change watching, several open files with tabs and session restore,
quick open and project text search, run with program input, a PTY terminal, git status/diff/stage/commit,
lessons as an entry path, data-only packs. Each pack can also bring environments, a language server,
format on save, a test explorer and a debugger. Deferred: split editor.

## Layout

```
src/core/        the shell: editor, palette, runner, output, files, packs, lessons. Knows no language.
src/packs/       bundled packs in the data-only format (src/core/packformat.ts builds the seven slots).
examples/        js-basics: a second pack to try "Add pack from folder…" with.
docs/            PACK-FORMAT.md
src-tauri/       Rust backend: files, processes with streamed output, terminal, git, search, pack storage.
tests/           node:test unit tests; tests/packs.test.ts runs each pack through its real runtime.
scripts/gates.sh release gates from docs/BRIEF-v2.md.
```

## The five principles, in code

1. **Opinionated over configurable.** One theme (`src/styles.css`, follows OS light/dark), one keymap, no settings screen.
2. **Instant, always.** Runs stream from Rust as events; syntax checks are debounced short-lived processes; packs load lazily.
3. **The palette is the interface.** Every action is a `Command` in `src/core/commands.ts`. Buttons call the same commands.
4. **Few features, each finished.** The list is Brief v2's scope, and nothing outside it.
5. **The core knows no language.** `Pack` in `src/core/types.ts` is the whole contract: Language, Runtime, Diagnostics, Output renderer, Commands, Lessons, Tooling.

## Design

The visual system (tokens, layout, components, rules) is documented in `docs/DESIGN.md`.

## Design references

Researched, not guessed. What each source contributed:

- Linear (redesign post, public token dumps): three-input theme (base, hue/chroma, accent) derived in oklch; elevation from a surface ladder plus hairlines, almost no shadows; text ladder; 3px accent focus ring; `scale(0.97)` on press; 100 ms transforms, 150 ms colours; the pack switcher sits where Linear's workspace switcher sits.
- Raycast: keycaps with a vertical gradient and hairline, 18–20px tall; compact rows; selected row is the next surface step; recents on empty query; prefix characters (`>` `/` `#`) to scope the palette.
- Codecademy learning environment: narration pane first, code second, result third. Lessons are the left sidebar; editor takes the rest.
- Brilliant: one concept per screen, feedback inline and immediate. Only the current step is expanded; a run writes its verdict into the step card.
- friendly-traceback: what / why / where. The error card shows the class and plain summary, a why expander, the failing source line, and a fix.

## Weight budget

| Layer | Choice | Cost |
| --- | --- | --- |
| Shell | Tauri 2, OS webview | binary in the single-digit MB |
| Editor | CodeMirror 6, only the modules used | inside the ~410 KB core bundle |
| UI | plain TypeScript + a 1 KB signal store | no framework |
| Pack | lazy chunk | Python pack ~90 KB, loaded on switch |
| Runtime | per pack, not in core | 0 bytes in the installer |

## Release gates, measured (macOS arm64, M1, release build, 2026-09-26)

Targets are Brief v2's. The measurements are from before the tooling slot (language server, tests,
debugger) was added and have not been repeated since; run `scripts/gates.sh` for current numbers.

| Gate | Target | Measured | Status |
| --- | --- | --- | --- |
| Installer, excluding packs | under 20 MB | dmg 1.6 MB, .app 3.3 MB, binary 3.4 MB | pass |
| Idle memory, main process | under 150 MB with a terminal open | 87–88 MB without a terminal | not measured with one |
| Cold start to interactive | under 1 s | 935–1054 ms | at the limit |
| Cold start to first visible frame | no gate | 316–365 ms | |

Cold-start breakdown (stderr marks, `scripts/gates.sh` prints them): process start to window + WKWebView
created ~310 ms; WebKit content process spawn and first navigation a further ~300–500 ms with high variance;
our HTML/CSS/JS fetch and parse ~110 ms; app init ~65 ms. About 750 ms of the total is platform cost that
happens before any of our bytes load, so the 1 s gate leaves about 250 ms for everything of ours.

## Not yet done (v1 gaps)

- Runtimes are found on PATH. Bundling CPython per pack (python-build-standalone into
  `<app data>/packs/<id>/runtime`) is the remaining install step; `resolve_runtime` already prefers it.
- Packs are data-only folders (`pack.json`, `lessons.json`, `errors.json`; see `docs/PACK-FORMAT.md`),
  not WASM. Add one from the Packs panel. Grammars load by name from a small registry in the core
  (`python`, `javascript`, `typescript`, `jsx`, `tsx`, `plain`); a pack needing another grammar needs
  a core release.
- A pack's commands are arbitrary argv and the Rust side runs what the window asks for. Fine for
  your own packs; a trust prompt and a Rust-side allowlist are needed before packs are shared.
- Program and terminal output is held back to what the window can draw (see `src-tauri/src/stream.rs`),
  so a program that prints a great deal runs slower than it would in a plain terminal. Showing only
  the newest output and letting the program run at full speed would be the next step.
- Language server and debugger messages are assembled in Rust but still parsed and routed in the
  webview.
- Output renderer handles text; inline matplotlib figures need a small pack-side hook.
- Only macOS has been run. Paths are built with `/` in several places and file URIs assume a POSIX path.
