# Pack format

A pack is a folder with three JSON files. No code. The core turns them into the six slots
(language, runtime, diagnostics, output renderer, commands, lessons). Add one from the Packs
panel with "Add pack from folder…", or drop the folder into
`~/Library/Application Support/com.leanide.app/packs/<id>/` with an empty file named `installed`.

The bundled Python pack uses exactly this format: `src/packs/python-basics/`. A second example
lives in `examples/js-basics/`.

## pack.json

| Field | Meaning |
| --- | --- |
| `id` | lowercase letters, digits, dashes. Folder name on install. |
| `name`, `version`, `description` | shown in the Packs panel |
| `language.grammar` | `python`, `javascript` or `plain`. Highlighting is loaded by name from the core's registry. |
| `language.extensions` | files the pack owns, e.g. `[".py"]`. Others open as plain text. |
| `language.keywords`, `builtins`, `snippets` | completion source |
| `runtime.command` | argv to run the current file. `{file}` and `{dir}` are substituted. `argv[0]` resolves to `packs/<id>/runtime/bin/<name>` first, then PATH. |
| `runtime.syntaxCheck` | optional argv; gets the source on stdin, prints a JSON list of `{line, col, message, kind}` |
| `commands[]` | palette entries: `id`, `title`, `argv`, optional `feature` gate, `shortcut`, `needsFile`, `prompt` (value replaces `{input}`), `ifMissing` (`message` + `installArgv` for a one-click install) |
| `features[]` | gates that lessons unlock: `{id, title}` |

## lessons.json

`lessons[]` with `id`, `title`, `unlocks[]` (feature ids) and `steps[]`. Each step has `title`,
`text` (paragraphs separated by blank lines, `code` in backticks), optional `starterCode`, `hint`,
and a `check` with any of `stdoutMatches` (regex on the last run's output), `codeMatches` (regex on
the editor), `noError` (last run exited 0). Steps check automatically after every run.

## errors.json

`parse.lastLine`: regex over the last non-empty stderr line, group 1 = error class, group 2 = message.
`parse.fileLine`: regex that finds `path` (group 1) and `line` (group 2) in a traceback frame; the last
match not under `parse.ignorePaths` is the learner's line.
`explanations`: keyed by error class, each `{summary, why, fix}`. Templates take `{message}` and
`{name}` (the first quoted token in the message). `fallback` covers everything else.

## What a pack cannot do

Add UI, settings, or panels. Ship code that runs inside the app. Only `runtime.command` and
`commands[].argv` touch the machine, and the install dialog shows the program they run.
