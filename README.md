# Lean IDE

A small, fast, opinionated desktop IDE that teaches by doing. One install, one domain pack,
and a learner is running real code in under a minute.

## Run it

```sh
pnpm install
pnpm tauri dev        # desktop app with hot reload
pnpm test             # unit tests (fuzzy matcher, diagnostics, lessons, store)
pnpm tauri build      # release bundle in src-tauri/target/release/bundle
scripts/gates.sh      # release gates: installer size, idle memory
```

Requires Node 20+, pnpm, Rust stable, and (for the Python pack) a `python3` on PATH until
runtimes are bundled.

## Scope

Brief v2 (`docs/BRIEF-v2.md`): a small, fast IDE for one domain at a time that holds a real project.
Project explorer with file ops and change watching, several open files with tabs and session restore,
quick open and project text search, run with program input, a PTY terminal, git status/diff/stage/commit,
lessons as an entry path, data-only packs. Deferred: language server, debugger, test explorer, split editor.

## Layout

```
src/core/        the shell: editor, palette, runner, output, files, packs, lessons. Knows no language.
src/packs/       bundled packs in the data-only format (src/core/packformat.ts builds the six slots).
examples/        js-basics: a second pack to try "Add pack from folder…" with.
docs/            PACK-FORMAT.md
src-tauri/       Rust backend: files, process running with streamed output, pack storage.
tests/           node:test unit tests.
scripts/gates.sh release gates from the product brief.
```

## The five principles, in code

1. **Opinionated over configurable.** One theme (`src/styles.css`, follows OS light/dark), one keymap, no settings screen.
2. **Instant, always.** Runs stream from Rust as events; syntax checks are debounced short-lived processes; packs load lazily.
3. **The palette is the interface.** Every action is a `Command` in `src/core/commands.ts`. Buttons call the same commands.
4. **Few features, each finished.** Editor, Run & output, Command palette, Pack switcher, Lesson panel. Nothing else.
5. **The core knows no language.** `Pack` in `src/core/types.ts` is the whole contract: Language, Runtime, Diagnostics, Output renderer, Commands, Lessons.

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

| Gate | Target | Measured | Status |
| --- | --- | --- | --- |
| Installer, excluding packs | under 15 MB | dmg 1.6 MB, .app 3.3 MB, binary 3.4 MB | pass |
| Idle memory, main process | under 100 MB | 87–88 MB | pass, tight |
| Cold start to interactive | under 500 ms | 935–1054 ms | **miss** |
| Cold start to first visible frame | under 500 ms | 316–365 ms | pass |

Cold-start breakdown (stderr marks, `scripts/gates.sh` prints them): process start to window + WKWebView
created ~310 ms; WebKit content process spawn and first navigation a further ~300–500 ms with high variance;
our HTML/CSS/JS fetch and parse ~110 ms; app init ~65 ms. About 750 ms of the total is platform cost that
happens before any of our bytes load. The interactive gate is not reachable with a webview shell on this
machine; the visible-frame gate is. This needs a product decision: redefine the gate as first frame, or
accept the miss.

## Not yet done (v1 gaps)

- Runtimes are found on PATH. Bundling CPython per pack (python-build-standalone into
  `<app data>/packs/<id>/runtime`) is the remaining install step; `resolve_runtime` already prefers it.
- Packs are data-only folders (`pack.json`, `lessons.json`, `errors.json`; see `docs/PACK-FORMAT.md`),
  not WASM. Add one from the Packs panel. Grammars load by name from a small registry in the core
  (`python`, `javascript`, `plain`); a pack needing another grammar needs a core release.
- `input()` in learner programs is not fed; the EOFError explanation says so.
- Output renderer handles text; inline matplotlib figures need a small pack-side hook.
- Cold-start timing is logged to the webview console, not yet asserted by `scripts/gates.sh`.
