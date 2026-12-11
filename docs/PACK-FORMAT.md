# Pack format

A pack is a folder with three JSON files. No code. The core turns them into seven slots
(language, runtime, diagnostics, output renderer, commands, lessons, tooling). Add one from the Packs
panel with "Add pack from folder…", or drop the folder into
`~/Library/Application Support/com.leanide.app/packs/<id>/` with an empty file named `installed`.

The bundled Python pack uses exactly this format: `src/packs/python-basics/`. A second example
lives in `examples/js-basics/`.

## pack.json

| Field | Meaning |
| --- | --- |
| `id` | lowercase letters, digits, dashes. Folder name on install. |
| `name`, `version`, `description` | shown in the Packs panel |
| `language.grammar` | `python`, `javascript`, `typescript`, `jsx`, `tsx` or `plain`. Highlighting is loaded by name from the core's registry. |
| `language.extensions` | files the pack owns, e.g. `[".py"]`. Others open as plain text. |
| `language.keywords`, `builtins`, `snippets` | completion source |
| `runtime.command` | argv to run the current file. `{file}` and `{dir}` are substituted. `argv[0]` resolves to `packs/<id>/runtime/bin/<name>` first, then PATH. |
| `runtime.syntaxCheck` | optional argv; gets the source on stdin, prints a JSON list of `{line, col, message, kind}` |
| `runtime.env` | optional map of environment variables set on every process the pack starts (run, syntax check, language server, tests, debugger), e.g. `{"PYTHONUNBUFFERED": "1"}` |
| `commands[]` | palette entries: `id`, `title`, `argv`, optional `feature` gate, `shortcut`, `needsFile`, `prompt` (value replaces `{input}`), `ifMissing` (`message` + `installArgv` for a one-click install) |
| `features[]` | gates that lessons unlock: `{id, title}` |

## pack.json › tooling (optional)

Everything is argv. The core runs the processes and speaks the protocols itself. Placeholders:
`{env}` the selected interpreter, `{home}` its environment folder, `{root}` the project, `{dir}` the
current file's folder, `{file}`, `{report}` (tests), `{tests}` (expands to the selected test ids).

| Key | Meaning |
| --- | --- |
| `environments` | how to find interpreters: `folders` inside the project (`[".venv", "venv"]`), `binary` inside such a folder (`bin/python`), `windowsBinary`, `versionArgv`, `globalCandidates` on PATH, `extraRoots` (conda, pyenv), `createArgv` to make one, `binDir` and `activateEnv` for terminals |
| `languageServer` | `argv` of a Language Server Protocol server over stdio, `languageId`, optional `initializationOptions` and `settings`, `ifMissing` |
| `formatter` | `argv` that rewrites `{file}` in place; `onSave` |
| `tests` | `discoverArgv` printing one id per line, `discoverFormat` (`pytest` or `lines`), `runArgv` writing a junit XML report to `{report}`, `filePatterns` |
| `debugger` | `adapterArgv` of a Debug Adapter Protocol adapter over stdio, `launch` request template |

`ifMissing` on any tool is `{ message, installArgv }`: the app shows the message with an
"Install now" button that runs the argv in the chosen environment.

## lessons.json

`lessons[]` with `id`, `title`, `unlocks[]` (feature ids) and `steps[]`. Each step has `title`,
`text` (paragraphs separated by blank lines, `code` in backticks), optional `starterCode`, `hint`,
and a `check` with any of `stdoutMatches` (regex on the last run's output), `codeMatches` (regex on
the editor), `noError` (last run exited 0). Steps check automatically after every run.

## errors.json

`parse.lastLine`: regex over the last non-empty stderr line, group 1 = error class, group 2 = message.
`parse.fileLine`: regex that finds `path` (group 1) and `line` (group 2) in a traceback frame. Frames
under `parse.ignorePaths` are skipped.
`parse.frame`: which remaining frame is the failing line. `"last"` (default) for runtimes that print
the deepest frame last, like Python; `"first"` for those that print it first, like Node.
`explanations`: keyed by error class, each `{summary, why, fix}`. Templates take `{message}` and
`{name}` (the first quoted token in the message). `fallback` covers everything else.

## What a pack cannot do

Add UI, settings, or panels. Ship code that runs inside the app. Only `runtime.command` and
`commands[].argv` touch the machine, and the install dialog shows the program they run.
