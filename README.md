# Lean

A code editor you write yourself.

One small file says which Blocks are in the window, where they sit and how everything looks.
Save the file and the window changes while you watch. No settings screen, no extension store,
no restart.

[![The first seconds of the film: a template file is typed, and with every save a Block appears](assets/lean-preview.webp)](https://drive.google.com/file/d/1deEK83iDlktYQf_wakf9h4y9qoiObSRG/view)

**[Watch the film (60 seconds, with sound)](https://drive.google.com/file/d/1deEK83iDlktYQf_wakf9h4y9qoiObSRG/view)**

Lean is native. It draws its own window with [GPUI](https://www.gpui.rs/), the toolkit of the
Zed editor, and has no browser inside. The download is 8 MB and the app takes 22 MB on disk.
It is early: it runs on Macs with Apple silicon, and
[a number of things an editor should have are not built yet](#what-is-missing).

## The idea in one file

This is a whole template. It makes a window with a file tree on the left, the editor in the
middle and a terminal below:

```json
{
  "name": "Mine",
  "layout": { "split": "column", "parts": [
    { "split": "row", "parts": [
      { "tabs": ["files"], "size": 200 },
      { "tabs": ["editor"] }
    ] },
    { "tabs": ["terminal"], "size": 190 }
  ] },
  "look": { "accent": "#3b6bff" }
}
```

Add `"search"` next to `"files"` and save: a Search Block is there. Add
`"gradient": ["#1b1440", "#070b1f"]` to `look` and save: the window has a new background.
Dragging a Block in the window writes the same file, so the file and the window never disagree.

![Lean with a template of the user's own: files, editor, outline and minimap in one row, a terminal with a silent film behind it below, stars drifting in the background](assets/screenshot.png)

Everything in this picture is lines in one template: the floating Blocks, the night sky, the
film behind the terminal, the small ghost on the status bar.

## Four words

| Word | What it is |
| --- | --- |
| Block | A part of the window that does something: the editor, the file tree, a terminal. |
| Template | One JSON file: which Blocks, where, the look, the keys, what runs on save. |
| Pack | One JSON file that teaches the editor one language. |
| Kit | A folder with a template, its packs and its own Blocks. Choosing a kit turns the window into another tool. |

## What is in it

**Blocks.** Editor, Files, Search (in all files), Outline, Problems, Minimap, Preview
(Markdown), Docs, Changes (git), History, Notes, Open files, Output, Look, and up to four
Terminals.

**Looks.** Ten templates come built in: Code editor, Studio, Midnight, Amber, Console, Sea
Glass, Lava, Matrix, Greenbar and Blueprint. A look can set colours, fonts, gaps and round
corners, a gradient, a picture or a silent film behind the window or behind a single Block,
moving backgrounds (stars, blobs, rain), a cursor trail, and a small pet that walks along the
status bar. All of it is optional and all of it is lines in the template.

**Languages.** Fourteen packs are built in: Python, JavaScript and TypeScript (with JSX and
TSX), Rust, Go, C, C++, JSON, HTML, CSS, Markdown and shell. A pack gives colours, indenting,
and the commands for Run and Format. If the language's helper program (its language server) is
installed, you also get suggestions while typing, jump to definition, an outline and the
problems in your code. The Language menu installs the helper for you.

**The editor itself.** Tabs, find and replace, run with the output beside the code, format on
save, a real terminal, and git changes with a diff. The text is kept in a rope written for
this project: typing at the end of a file of a million lines takes about 10 milliseconds.

**Kits.** Five come with the app: a to-do list, a SQLite explorer, an API tester, music
written as code, and the tasks of a Notion database. Each is one line in the Kit menu, for
example Add "To do": that puts the kit's folder into `~/.lean/kits/`, where it is yours to
read and change, and turns the window into it. Their Blocks are small programs in Python
(Node for the API tester), so those need to be on your Mac. A kit that wants to run programs
shows the list and asks first. Four more, built around lazygit, lazysql and atac, are in
[`native/kits`](native/kits): copy a folder into `~/.lean/kits/` to try one.

## Try it

### Download

1. Download [Lean-mac-arm64.zip](https://github.com/YOGESH256/lean-ide/releases/latest/download/Lean-mac-arm64.zip)
   and open it. Move `Lean.app` into Applications.
2. Open it. macOS will refuse the first time; see the next section.
3. Choose File, Open… and pick a folder with code in it.

For Macs with Apple silicon (M1 and later). It is built and used on macOS 15; older versions
are not tested.

### Opening a downloaded Lean

Lean is not yet signed with an Apple developer certificate, so macOS does not open it on the
first try. It says that it could not check the app for harmful software.

1. Try to open Lean once, and close the message.
2. Open System Settings, Privacy & Security, and scroll down to Security.
3. Next to "Lean was blocked", choose Open Anyway and confirm.

This is needed once. The button is only there for about an hour after the failed try; if it
is missing, try to open Lean again.

If you prefer a terminal, one line does the same:

```sh
xattr -dr com.apple.quarantine /Applications/Lean.app
```

It takes off the mark macOS puts on everything that was downloaded, and with it macOS's
check of this one app. Nothing else on your Mac changes.

If you would rather not trust a download at all, build it yourself: it is the same program,
and macOS asks nothing about a program built on your own Mac.

### Build it yourself

You need the [Rust toolchain](https://rustup.rs) and Apple's command line tools
(`xcode-select --install`). Full Xcode is not needed.

```sh
git clone https://github.com/YOGESH256/lean-ide.git
cd lean-ide
native/packaging/mac/install.sh
```

The first build takes some minutes. It puts `Lean.app` into Applications and a command named
`lean` on your PATH:

```sh
lean .          # this folder as the project
lean ~/shop     # that folder
lean notes.md   # that file, with its folder as the project
```

Every call opens a window of its own: one window is one project. From inside Lean, File,
New Window (Cmd+Shift+N) opens a second, empty window, and File, Open… (Cmd+O) changes the
project of the window you are in.

With the downloaded app the command is inside it:
`cp /Applications/Lean.app/Contents/Resources/lean ~/.local/bin/lean`. The Lean theorem
prover's command has the same name; if you use it, give this one another name.

## Your first five minutes

1. **Open a project.** File, Open…, a folder. Next time Lean opens the same one.
2. **Try a look.** Template menu, Lava. Then Matrix. Then Sea Glass.
3. **Change it.** Template, Edit This Template. The file opens in the editor. Change `accent`
   to another colour and save.
4. **Add a Block.** In the same file, add `"minimap"` to a `tabs` list and save. Or drag a
   Block by its tab to another edge.
5. **Get suggestions.** Open a Python or TypeScript file. Language, Get the Helper for This
   Language. Type a name and a dot.

What you change lives in `~/.lean/`: `templates/` for templates, `packs/` for languages,
`kits/` for kits. A file there with the name of a built-in one replaces it.

## Language helpers

Lean starts the helper named in the language's pack, if that program is on your PATH.

| Language | Helper | To get it |
| --- | --- | --- |
| Python | pyright | `npm install -g pyright` |
| JavaScript, TypeScript | tsc (TypeScript 7 or later) | `npm install -g typescript` |
| Rust | rust-analyzer | `rustup component add rust-analyzer` |
| Go | gopls | `go install golang.org/x/tools/gopls@latest` |
| C, C++ | clangd | comes with Apple's command line tools |
| HTML, CSS, JSON | vscode-langservers-extracted | `npm install -g vscode-langservers-extracted` |
| Shell | bash-language-server | `npm install -g bash-language-server` |

Python, TypeScript and C have been tried in Lean with real projects. The others are wired the
same way and are checked by tests, but have had less use. A language that is not in the list
takes one file: Language, New Language….

## Safety

- Helpers, Run and Format are ordinary programs that run as you. Lean shows them; it does not
  fence them in.
- A helper is only ever taken from your PATH, never from a folder inside the project you
  opened, so a project cannot bring its own.
- Some helpers run code of the project they look at. rust-analyzer, for one, runs a project's
  build scripts. Lean does not ask "do you trust this folder?" yet, so open projects you trust.
- A kit that would start programs lists every one of them and asks. Allowing it holds for the
  kit as it is; when its files change, the question comes again.

## What is missing

Lean is a few weeks old. Not built yet:

- more than one cursor, soft wrap, Vim keys, brackets that close themselves
- a debugger, a test runner
- replace in all files, regular expressions in search
- an app that macOS opens without the extra step (needs an Apple developer certificate)
- Windows and Linux: GPUI runs there, Lean has only been built and used on a Mac

If one of these stops you from using it, [say so in an issue](https://github.com/YOGESH256/lean-ide/issues):
that decides what is built next.

## How it is made

Everything is in [`native/`](native): a Rust workspace of small crates with no window code in
them (the text rope, syntax colours, the language server client, the terminal, git, search),
and one app crate that draws them with GPUI.

- [`native/DESIGN.md`](native/DESIGN.md) is the whole design in plain words: what each Block
  does, what a template and a pack may contain, what is deliberately not built.
- `cd native && cargo test --workspace` runs about 900 tests.
- [`native/film`](native/film) holds what the films were made with. The app can play a script
  by itself (type, click, save), which is how the film was recorded and how changes are
  checked without a person at the keyboard.

The first version of Lean was a web view in a Tauri shell. It is kept, as it was when work
on it stopped, on the branch [`first-version`](https://github.com/YOGESH256/lean-ide/tree/first-version).

## Licence

[MIT](LICENSE). The libraries Lean is built from have licences of their own; the downloaded
app carries all of them in `Lean.app/Contents/Resources/THIRD-PARTY-LICENSES.txt`.
