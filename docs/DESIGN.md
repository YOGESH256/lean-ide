# Design system

One theme, two appearances that follow the OS. Everything is defined in `src/styles/tokens.css`;
components never use raw colours.

## Structure

- **Canvas** is the window chrome: sidebar, title bar, status bar. On macOS the title bar is
  transparent and the traffic lights sit inside the sidebar (`titleBarStyle: Overlay`).
- **Sheet** is the working area: a rounded panel inset from the canvas, holding tabs, the editor and
  the bottom panel. Depth comes from the surface ladder `canvas < sheet < raised < overlay` plus
  hairlines, not from shadows.
- **Sidebar** has a pack switcher, a four-way segmented nav (Learn, Files, Search, Changes) with a
  sliding indicator, and one pane at a time. It resizes, collapses (`⌘B`), and remembers its width.
- **Bottom panel** holds Output and Terminal; each tab contributes its own tools to the panel bar.
  It resizes, collapses (`⌘J`), and remembers its height.
- **Welcome** replaces the editor while nothing is open: continue learning, open a folder, new file,
  recent projects and files.

## Tokens

| Group | Tokens |
| --- | --- |
| Surfaces | `--canvas --sheet --panel --raised --sunken --overlay` |
| Ink | `--ink --ink-2 --ink-3 --ink-4` (primary to disabled) |
| Lines and states | `--line --line-strong --hover --active --guide` (translucent, so they work on any surface) |
| Accent | `--accent --accent-hover --accent-press --accent-ink --accent-soft --accent-soft-2 --accent-line` |
| Status | `--ok --warn --err --info` and `-soft` fills |
| Focus | `--ring` (outer) and `--ring-inset` (fields) |
| Elevation | `--shadow-sheet --shadow-raised --shadow-pop --shadow-palette --edge` |
| Editor | `--sel --sel-match --line-hl --caret --indent-guide --indent-guide-active` |
| Syntax | `--syn-*` (keyword, control, string, escape, number, comment, function, type, property, variable, operator, punct, meta, self) |
| File types | `--ft-*` (py, js, ts, json, md, web, css, shell, config, image, data, rust, go, git, muted) |
| Motion | `--ease --ease-out --ease-spring --t-fast --t --t-slow`; all zeroed under `prefers-reduced-motion` |

## Type

Inter (variable, optical sizing) for UI at 13px base with weights 420/520/600; JetBrains Mono for
code at 13px, ligatures off. Only Latin subsets ship (`src/core/fonts.ts`); the window is revealed
after they load so text never reflows.

## Components

Buttons (`primary`, default, `ghost`, `danger`, `link`, sizes `sm`/`lg`, `.icon-btn`), keycaps
(`kbd`), fields (`.field`, `textarea.field-area`), `.badge`, `.pill`, `.toggle-chip`, menus
(`src/core/menu.ts`, keyboard-complete), tooltips with shortcuts (`data-tip`, `data-kbd`, see
`src/core/tooltip.ts`), toasts, empty states (`.empty`), resize handles (`src/core/resize.ts`).

Icons are Lucide (ISC), imported individually in `src/core/icons.ts`; file icons are tinted by type.

## Rules

- Sentence case everywhere; no uppercase section labels.
- Every control with an icon only has a `data-tip`; every command with a shortcut shows it.
- Every pane has an empty state that says what to do next.
- Nothing flashes: the window starts hidden and is revealed with a matching native background.

## References

Linear (surface ladder, inset sheet, workspace switcher, restraint), Raycast (keycaps, palette
rows), Zed and Xcode (navigator segments, editor chrome), Codecademy and Brilliant (narration
beside the code, one step at a time), friendly-traceback (what, why, where, try).
