# Lean IDE — Brief v2

Revised 26 Sep 2026. Supersedes the scope section of the original product brief; the principles stand.

## What changed and why

v1 was a teaching editor: one file, one pack, five features. Testing showed it could not hold a real
project, so nobody would keep it open. Lessons are an entry path, not the product. The product is a
small, fast, opinionated IDE for one domain at a time that a person can actually work in.

## Who it's for

People who code in one domain: learners, teachers, hobbyists, scientists, embedded and data folks,
and developers who want a calm tool for a single project. Not for people who need every VS Code
extension. If a request only makes sense for a 50-repo polyglot monorepo, it is out.

## The test

Open an existing project folder. Move between its files. Find a string across the project. Edit
three files. Run the project. Use a shell for a command the UI does not model. Review the diff,
stage, commit. Close and reopen with everything where it was. All without leaving the app.

## Principles (unchanged)

Opinionated over configurable. Instant, always. The palette is the interface. Few features, each
finished. The core knows no language.

## Scope, v2

In:
- Project: workspace root, recursive explorer, create/rename/delete, external change detection, recent projects, session restore.
- Documents: several open files, tabs, independent undo and cursor, recent-file switcher.
- Search: quick open by name, text search with exclusions, results that jump to the line.
- Run: current file or a detected project task, with program input.
- Terminal: one real PTY-backed shell in the bottom panel, more on demand.
- Changes: git status, diff, stage/unstage, commit, branch name and switch.
- Learn: lessons as before, in their own drafts, never blocking a capability.
- Packs: data-only, add from folder.

Next round, not now: language server per pack (definitions, references, rename), debugger, test explorer, split editor.

Still out: extension marketplace, themes and keymap editors, settings screen beyond a small list, remote/containers, collaboration, AI code writing.

## Gates

Installer under 20 MB excluding packs. Idle memory under 150 MB with a terminal open. Cold start to
interactive under 1 s. Palette and quick open under 50 ms after index. Measured on the release build.
