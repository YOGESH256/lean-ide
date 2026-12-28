# Design: a shell that becomes anything

Agreed on 2026-12-24. This replaces the "Rules" in PLAN.md; the code built in rounds 1 and 2 stays
and is reshaped step by step (see "From today's code to this design").

## In one line

Kits are installed, not apps. One native shell; each kit turns it into another working app.

## In one sentence

A small native program that opens as an empty window and becomes a working app (a code editor
first) from parts that anyone can add and a template that anyone can make.

## Who it is for

Everyone. It runs on Mac, Windows and Linux. It is native: it draws its own window through GPUI
and contains no browser.

## The five words

| Word | Lego picture | What it is | Who makes it |
|---|---|---|---|
| Block | a brick | A part of the window that does something: editor, file tree, terminal | We build the first ones |
| Plugin | a brick someone else made | Adds a block we did not build | Anyone |
| Pack | a sticker set for the editor brick | Teaches the editor block one language | Anyone |
| Template | the building instructions | Which blocks, where, how they look, which keys, what runs on which event | Anyone, by dragging and clicking |
| Kit | the box on the shop shelf | What a person installs to get an app: a folder with a template, plugins and packs | Anyone |

A template contains nothing itself; it points at blocks and packs. The same block can be used by
many templates. Open the program with one template and it is a code editor; with another, a
writing app. Same program, different instructions.

Each word has one meaning. A pack is always one language. A kit is always the whole installable
thing; people who only use kits never need the other four words.

## Kit (what you install)

A kit is a folder:

```
todo/
  kit.json          { "name": "To do", "about": "A list of things to do" }
  template.json     which blocks the window shows, where, and how it looks
  packs/            the languages it needs (optional)
  plugins/          the blocks it brings, one plugin folder each (optional)
```

- Installing a kit is putting that folder into `~/.lean/kits/`. Removing the folder removes it.
- **Five kits come with the program**: To do, Database explorer, API tester, Music by code
  and Notion, the kits whose blocks are the project's own. The program carries their files
  as text; it never runs a kit from inside itself. Each has a line in the Kit menu, `Add
  "To do"`, as long as nothing of its folder's name is in the kits folder. Choosing the line
  writes the kit's folder into `~/.lean/kits/` and then chooses it like any other kit, so
  the question about its programs is asked as for a kit from anywhere (see Safety). From
  then on the folder is the person's: they can read it, change it, or delete it, which
  brings the "Add" line back. A folder that is there is never written over, also not by a
  newer version of the program. The files are written into a folder with a dot in front of
  its name, inside the kits folder (which may be a link to another disk), and moved into
  place with one step; a folder with a dot in front is never listed as a kit, so a
  half-written kit is never shown or started. A kit put into the folder by hand while its
  "Add" line was still in the menu is simply chosen by that line.
  The kits that only show someone else's terminal program (lazygit, lazysql, atac, the
  workbench) do not come along: without that program installed they are empty. They are
  in the repository's `kits/` folder for whoever wants them.
- **The window is one thing at a time.** The Kit menu lists everything it can be: the code
  editor (with each of the user's own templates), then the installed kits. Choosing a kit
  turns the window into that app.
- **A kit shows only what its template names.** The To do kit names one block, so the window
  is a to-do list and nothing else: no editor, no file tree. A kit may name the shell's own
  blocks next to its own, if its author wants a code editor with a to-do panel.
- The code editor is the kit that comes built in: Editor, Files and Output.
- A kit's packs and plugins are at hand only while that kit is chosen. Its plugins' programs
  start when their blocks are on screen and stop when the kit is left.
- Changing the kit builds the window anew, so unsaved work stops the change, and so does a
  program that is still running. A kit whose template has a mistake is not opened. Files that
  were open are opened again when a kit with the editor comes back.
- Starting the app with a file is a wish for the code editor: a kit without an editor steps
  aside for that run and stays the noted choice.
- The Blocks menu lists every block there is. Each line opens into the three places a block
  can be in, with a check mark on the one it is in: in the main window, floating in a window
  of its own, or not shown. Choosing another place moves the block there. A line also says
  "(floating)" or "(not shown)" after the block's name when the block is not in the main
  window. The main window always keeps one block, however many float: its last block can
  neither be taken off the screen nor pulled out. A block with unsaved work or a running
  program is not taken off the screen, from the main window or from a floating one (off the
  screen, Save and Stop could not reach it). A block that is put back gets its old place. A
  block that has something to show (Output, when a program is run) puts itself on screen.
- A kit without a `template.json` is not offered yet (one that only adds a language is to
  come).
- The first time a kit that brings programs is chosen, the shell lists what it would start
  and asks (see Safety).

## The core (the shell)

The core knows nothing about code, the same way it knows nothing about Python. It only:

1. opens the window and lets blocks be arranged in it,
2. loads templates, packs and plugins,
3. runs commands when events happen,
4. passes clicks, keys and messages to the right block.

The code editor is a block like any other and gets no special treatment.

### The project: one folder per window

A window works on one folder, the project: the file tree, the terminal, the search, the
history and the language helpers all belong to it.

- `editor <folder>` starts with that folder; `editor <file>` opens the file and takes its
  folder. Started in a terminal without either, it takes the folder the command was typed in.
- **File, Open…** (Cmd+O) takes a file or a folder: a file opens as a tab, a folder
  becomes the project of the window. (Cmd+Shift+O, `open_folder` for a template's keys,
  asks for a folder only.) The window is built anew for it, so the same things
  stand in the way as for another kit: unsaved work, and a program that is still running.
  The status bar says which.
- **File, New Window** (Cmd+Shift+N, `new_window` for a template's keys) opens a second
  window, empty: no folder and one untitled tab; Open… gives it a project. One window is
  one project, and one copy of the app has one window, so the second window is a second
  copy of the app, started beside the first as the `lean` command does for every folder it
  is given. Each has its own icon in the Dock and is quit by itself; neither knows of the
  other. The new one is set off a little from the middle of the screen, so that it does
  not hide the first exactly. Not built: a Window menu that lists the windows, moving a
  tab from one window to another.
- The folder that is open is noted down (`project` in `state.json`). Started from the Dock
  or the Finder, where there is no "folder the command was typed in", the app opens that
  project again; with nothing noted down it opens no folder and one untitled tab.
- A folder dropped on the app's icon (or `open -a Lean <folder>`) becomes the project of
  the window; a file dropped there opens as a tab. The window looks for such requests twice
  a second. A folder that cannot be opened yet (unsaved work, a program still running) is
  kept and opened as soon as nothing stands in the way, and the status bar says so once.
  Files that come together with a folder open in the window of that folder.
- A file named at the start that cannot be a tab of text (a picture, say) does not end the
  app: its folder is opened and the file is handed to the window, which shows it where it
  can (the Preview block) or says why not.
- The notes in `state.json` are shared by every window, and every window is a program of
  its own. So a change to them is made by one program at a time (a lock file is held for the
  moment), and a file that cannot be read as notes is left as it is, never written over.
- On a Mac, `packaging/mac/install.sh` builds the app, makes `Lean.app` with its icon,
  puts it into Applications and installs the command `lean`: `lean .` opens the folder you
  are in, `lean <folder or file>` that one. Each call opens a window of its own. The app is
  signed for the Mac it was built on only; a download for other people needs more (step 4).
  Another program's command of the same name (the Lean theorem prover has one) is never
  replaced: the script says so and leaves it alone.

### The menus that lead to the files

What makes the window what it is are files: a template, and one pack per language. The menu
bar is where a person finds them without knowing where they live.

- **Template**: one line per template (a check mark on the one in use), then **Edit This
  Template** (opens the template's file in the editor; every save shows at once),
  **New Template…** (a copy of the one in use under a name of its own, chosen and opened;
  only from a template of the code editor, not from a kit's)
  and **Show Templates Folder**. A template that comes inside the program has no file until
  someone edits it: its text is then written into the templates folder, and that file counts
  from then on.
- **Language**: one line per pack; choosing one uses that language for the file in front,
  whatever its ending says, until its tab is closed (colours, indentation and commands such
  as Run; the language helper still goes by the ending). Then **Edit This Language** (opens the pack of
  the file in front; a built-in pack is copied into the user's packs folder first, and the
  copy takes its place; a file of that name that is there already is opened as it is, never
  written over), **New Language…** (writes a small pack to start from and opens it;
  when the file in front has an ending no language covers, the new pack is for that
  ending), **Get the Helper for This Language** and **Show Languages Folder**.
- **Get the Helper**: a pack names the program that reports errors (`server`). When that
  program is not on the computer the status bar says so and points here. The line runs the
  pack's `server_install` command in the Output block, on this click only. When the command
  has ended, the helpers that were missing are looked for again, so the file in front gets
  its helper without a restart. It is refused while another program runs (starting one in
  the Output block would end that one). A kit's question before its programs may run lists
  this command too.
- **Blocks**: one line per block, with the three places it can be in.
- **Kit**: the installed kits, and their folder.

## Layout: drag anything anywhere

- Any block can be dragged to any edge of any other block (which splits that area), dropped onto
  another block (they become tabs), or pulled out as its own floating window.
- The title bar and the status bar are part of the window frame and do not move.
  The folder in the title bar is written with `~` for the home folder, as a terminal does.
- The shell saves the arrangement into the template. Nobody has to write it by hand.

Inside the template the arrangement is a tree of splits and tab groups:

```json
"layout": {
  "split": "row",
  "parts": [
    { "tabs": ["files"], "size": 240 },
    { "split": "column", "parts": [
        { "tabs": ["editor"] },
        { "tabs": ["terminal", "output"], "size": 200 }
    ] }
  ]
}
```

### Floating windows

- Any block that is on screen can be pulled out into a window of its own: with the small
  arrow that shows next to the block's name while the pointer is over it, or from the Blocks
  menu. The window opens exactly where the block was. It can be moved and resized freely and
  put on another display.
- A floating window shows that one block under a slim bar with the block's name and "Put
  back". "Put back", or closing the window, returns the block to the main window: to the
  place it came from when the arrangement is still the same, else to where such a block
  belongs.
- A block is in one place only: in the main window, in a window of its own, or not shown.
- A floating window looks like the main window: same colours, fonts, glass and picture.
- Commands and keys work the same whichever window has the keyboard. A floating block takes
  its commands inside its own window. A window takes the keyboard from another only when
  something inside it was given the keyboard: opening a file from the file tree puts the
  cursor into a floating editor; running a program does not move the keyboard to a floating
  Output.
- The main window does not come forward by itself over a floating window that lies on it
  and that the person is working in: a file opened from a floating file tree shows in the
  main window beside it, and a click there brings the main window forward as always.
- A floating block that asks to be in front is brought forward only when no part of its
  window can be seen (it is minimised or wholly covered).
- Closing the main window quits the app, and the floating windows go with it. Choosing
  another kit closes the floating windows of the kit that is left; they open again when it
  comes back.

Floating blocks are part of the template, next to the layout:

```json
"floating": [
  { "block": "output", "x": 1240, "y": 80, "width": 640, "height": 420,
    "display": "37D8832A-2D66-02CA-B9F7-8F30A301B230" }
]
```

- `x`, `y`, `width` and `height` are the window's place and size as the system counts them
  (on a Mac: from the top left corner of the display the window is on). `display` is the
  name the system knows that display by. The shell writes all of these when a window is
  moved. Written by hand, a block's name alone is enough (`"floating": ["output"]`): the
  window then opens over the middle of the main window.
- A template without `floating` has none.
- A window whose display is gone, or whose place is on no display any more, opens wholly on
  a display that is there. A window whose bar can still be reached stays exactly where it
  was, even when the rest of it hangs over an edge.
- As in `look`, a mistake costs only the entry it is in and is named in the status bar: an
  entry that cannot be read is skipped and kept in the file; a block that is also in the
  layout, or twice in the list, is skipped; a place that cannot be read is left out and the
  block still floats. A block that is not installed here is skipped and kept in the file, as
  in the layout.

## Template file

```json
{
  "name": "Python IDE",
  "look": {
    "theme": "system", "background": "solid", "accent": "#3b6bff",
    "font": "Menlo", "size": 13, "line_height": 1.6, "ui_font": "Inter",
    "image": "forest.jpg", "image_opacity": 0.25,
    "colors": { "background": "#1e1e2e", "text": "#cdd6f4", "keyword": "#cba6f7", "string": "#a6e3a1" }
  },
  "layout": { "...": "the tree above" },
  "keys": { "cmd-r": "run", "cmd-shift-f": "format" },
  "on": { "save": ["format"] },
  "programs": [ { "block": "git", "title": "Git", "run": "lazygit" } ]
}
```

- `look`: colours, background (solid or frosted glass), fonts, sizes. Every block, including
  plugin blocks, is drawn with it.
  - `theme` picks the starting point: `system`, `dark` or `light`. Everything else changes
    single things on top of it; whatever is left out stays as built in.
  - `image` is a picture behind everything, cropped to fill the window; `image_opacity` (0 to 1)
    says how strongly it shows. `~/x` is in the home folder; a plain name is looked up next to
    the template file, so a template and its picture can be handed on together (such a name
    cannot contain `..`). The picture's file is followed like the template: put it there
    later, or replace it, and the window shows it. Pictures over 40 MB are not loaded.
  - `colors` sets single colours by name: `background`, `panel`, `text`, and the kinds of
    words in code: `keyword`, `string`, `comment`, `number`, `definition`, `call`, `builtin`.
    A named `background` also picks the starting point: dark for a dark colour, light for a
    light one, whatever `theme` says, so that everything not named still suits it.
  - `line_height` is the height of a line as a multiple of the text size.
  - More of the look (what is behind the blocks, the blocks as pieces, tabs, bars, the
    editor's cursor and lines) is in "The look, further" below.
- `keys`: a key runs a command by name. A key is one key with what is held down in front of
  it: `cmd-shift-f`, `ctrl-enter`, `f5`. The template's keys come on top of the built-in ones
  and win over them. A key that types or moves in text needs `cmd`, `ctrl` or `alt` in front.
- A command's name is either one of the shell's own (`save`, `close_tab`, `next_tab`,
  `prev_tab`, `new_file`, `new_window`, `open_file`, `open_folder`, `find`, `replace`, `find_next`, `find_previous`,
  `find_in_files`, `go_to_definition`, `go_back`, `stop`, `quit`) or the name of a command in the pack of the file in front (`run`, `format`, anything
  a pack defines). So one key does the right thing in every language.
- `on`: when something happens, run these commands of the pack, one after the other and out of
  sight; only a failure is reported, and it stops the rest. Today the one event is `save`
  (`open file` and `open project` are to come). A file whose pack has no such command is left
  alone.
- A change to the file, or a drag in the window, takes effect at once, with no restart.
- A template with a mistake is not applied: the last working one stays and the status bar says
  what is wrong.

### The look, further

A template can change far more than colours. Everything here is optional; a template that
says none of it looks as before.

```json
"look": {
  "gradient": ["#1a4a96", "#0d2f6f"], "gradient_angle": 180,
  "pattern": { "kind": "grid", "size": 16, "major": 5, "color": "#ffffff", "opacity": 0.07 },
  "gap": 12, "radius": 16, "border": 1, "shadow": true, "block_opacity": 0.5, "max_width": 920,
  "tabs": "pill", "headers": "tabs", "title_bar": true, "status_bar": true, "ui_size": 12,
  "cursor": "block", "line_numbers": true, "current_line": false, "bands": 3, "margin": 44,
  "colors": { "window": "#2f3640", "line": "#7f9dd0", "selection": "#fff1a1", "cursor": "#ff0000",
              "band": "#d9ecd5", "error": "#ff7a6b", "warning": "#ffd98a" }
}
```

**What is behind the blocks.** The window is painted in layers, from the back: its own colour
(`colors.window`; the colour of the blocks when left out), a `gradient` between two colours
(`gradient_angle` in degrees: 180 runs from top to bottom, 90 from left to right), the
picture (`image`), a `pattern`, then the bars and blocks.

- `pattern` draws lines or dots over the whole window: `"kind"` is `grid` (squared paper),
  `dots` or `lines` (from left to right only). `size` is the distance from one to the next in
  pixels; in a grid, every `major`-th line is drawn stronger. `color` is the text colour when
  left out, and `opacity` says how strongly it shows. With `"front": true` it lies in front of
  everything, text too (the lines of an old screen); it takes no clicks. A pattern too fine
  for a large window is drawn wider apart rather than slowing the window down.
- A picture can be an SVG file: small, sharp at any size, and it can be read and changed like
  the template. One thing to avoid in it: a blur filter over a large area can take many
  seconds to work out. Soft spots of colour are better made with gradients that fade out.

**The blocks as pieces.** With `gap`, every group of blocks is a piece of its own with room
around it, and what is behind shows between the pieces. `radius` rounds their corners (and,
up to a point, those of buttons and inputs), `border` is the width of the line around each
(its colour is `colors.line`), and `shadow` lets each throw a soft shadow.

- `block_opacity` says how solid the blocks are over what is behind them, from 0 (clear: only
  text and lines) to 1. Left out, the blocks are clear when the template draws something
  behind them (a picture, glass, a gradient, a pattern behind): it was put there to be seen.
  With only a window colour of its own they stay solid, and that colour shows between the
  pieces and beside a narrow page.
- Panels (the file tree, the rows of tabs, the bars) keep their own shade on solid blocks.
  Where something shows through they thin to a light coat; inside a see-through piece with
  round corners they have none, unless the template names `colors.panel`.
- A shadow is only thrown by solid blocks: under a see-through one it would lie as a grey
  cast on everything the block shows. It never reaches further than the room to the next
  piece.
- A piece with round corners keeps what it holds a little away from its edge, so that nothing
  square reaches past the curve. (The toolkit can cut only to straight edges.)
- `max_width` limits how wide the blocks are together, in pixels, and puts them in the middle
  of the window: a page on a desk.

**Tabs, names and bars.** `tabs` says how the tab in front is told from the others, for the
names of blocks and for the editor's files alike: `underline` (a line in the accent colour,
built in), `pill` (a rounded patch), `block` (filled with the accent colour, the name in the
colour of the background) or `plain` (the colour of the name only). `headers` says when a
group of blocks has its row of names: `always`, or `tabs` or `never`, which both leave it out
where a group holds a single block. A group of several blocks always has the row: it is the
only way to the blocks behind the one in front. Without the row a block cannot be dragged by
its name; the file still arranges it. `title_bar: false` leaves only the room for the window's three
buttons, and `status_bar: false` takes the bar at the bottom away; it comes back for as long
as something in it must not go unseen (a mistake in the template, a command that failed, a
file that could not be saved, the problem under the cursor). `ui_size` is the size of
the text in bars, tabs and the file tree; their rows grow with it.

**The editor.** `cursor` is `bar` (a thin upright line, built in), `block` (a box over the
letter, see-through so that the letter can be read) or `underline`. `line_numbers: false`
takes the numbers and their column away. `current_line: false` leaves the line the cursor is
on untinted. `bands` tints every other band of that many lines, like the paper that program
listings used to be printed on; the bands belong to the lines and scroll with them, and their
colour is `colors.band`. `margin` is room to the left and right of the code, in pixels; a narrow editor gets less, at
most a quarter of its width on each side, so that the code is never squeezed out.

**What moves.** `motion` puts something that moves over the whole window, behind the blocks
(which are then clear unless told otherwise, like for a pattern) or, with `"front": true`, in
front of everything:

```json
"motion": { "kind": "stars", "amount": 0.5, "speed": 1, "color": "#ffffff", "opacity": 0.6 },
"cursor_trail": true, "typing_sparks": true
```

- `kind` is `stars` (points of light that flicker), `rain`, `snow`, `matrix` (columns of marks
  running down, each with a bright head and a fading tail), `blobs` (a few large soft patches
  of colour drifting about) or `fireflies`. `amount` (0 to 1) says how much of it there is; a
  larger window gets more, so that it looks as full. `speed` is 1 for the usual pace. `color`
  is the text colour when left out.
- Where each thing is follows from the time alone, nothing is remembered from one picture to
  the next. So it costs no memory, the same moment always gives the same picture, and every
  window of the app shows the same moment.
- While something moves, the window is drawn anew about thirty times a second. That costs
  power, so it happens only while the window is the one being worked in; behind other
  windows the picture stands still.
- `cursor_trail` lets the cursor leave a short fading trail where it came from, and
  `typing_sparks` throws a few sparks from the cursor for every letter typed. Both draw only
  while something is still fading.
- `"pet": "blob"` (or `"ghost"`, or `{ "kind": "ghost", "color": "#7c5cff", "size": 2 }`)
  puts a small creature at the bottom of the main window, in front of everything. It walks
  to and fro on the status bar (on the window's edge when there is no bar), rests now and
  then with its eyes shut, blinks, and looks where it is going. A blob hops and squashes as
  it lands; a ghost floats and bobs. It takes no clicks and changes nothing: it is company.
  Its colour is the accent colour unless it names one.
- Not built: sound, a setting for how often the picture is drawn, things that react to what
  is typed beyond the sparks.

**Pictures that move, and a picture for a single block.**

- The window's `image` may be a picture that moves: a GIF or an animated WebP. It plays by
  itself, in a loop, without sound (these kinds of file carry none). Like everything that
  moves it plays only while the window is the one being worked in, and it stands still when
  the Mac is set to reduce motion.
- `blocks` gives single blocks a picture of their own, by the block's name:

  ```json
  "blocks": {
    "terminal": { "image": "rain.webp", "image_opacity": 0.4 },
    "notes":    { "image": "~/Pictures/paper.png" }
  }
  ```

  The picture fills the block's piece (its row of names too), follows its round corners, and
  lies on the piece's coat, under the block. It shows while that block is the one in front
  of its group, and in the block's own window when it is pulled out. The file is found and
  followed like the window's picture; one that is missing or too big is said in the status
  bar with the block's name. A template that gives a block a picture is drawn in layers, so
  the blocks do not paint over it (as with a picture behind the window); and panels (the
  file tree, a row of names) thin to a light coat everywhere in that template, since a solid
  one would cover the picture whole.
- Every frame of a moving picture is kept ready in memory, so a short loop of a modest size
  is the right thing: 480 by 300 pixels, six seconds, twelve frames a second is about 40 MB.
  For anything longer or larger use a film from a video file.
- **A film from a video file** (`.mp4`, `.mov`, `.m4v`) goes in the same two places, written
  the same way: `"image": "waves.mp4"`, or `"terminal": { "image": "rain.mov" }`. It plays in
  a loop and always without sound: the sound in the file is never opened. It is cropped to
  fill its place, like a picture.
- A film is not kept in memory. A thread of its own takes the frames out of the file as they
  are needed and keeps at most four waiting. So a film may be long and its file of any size:
  the 40 MB limit is for pictures, which are loaded whole. A film with a side longer than 2560
  pixels is made smaller while it is decoded.
- The window is drawn when the film has a new frame, not as often as the screen could, and not
  at all for a film of a single frame or one that has failed. Between two drawings the rest
  of the app always has its turn: on a machine that draws the window more slowly than the film
  runs, the film loses pictures, and typing, timers and scripts go on. While
  no window of the app is being worked in the film stands still, and as nobody takes a frame
  nothing is decoded; it goes on where it was. With the Mac set to reduce motion only the
  first frame shows.
- The toolkit draws a frame as a solid rectangle. For `image_opacity` below 1, the colour under
  the film is laid over it with the strength that is left: the window's gradient or colour,
  and for a block its coat with the window's colour under it. So the desktop behind glass, a
  pattern, or a picture behind the window does not show through a faint film as it does
  through a faint picture. Round corners are made of rows one screen pixel high, so their
  edge is a little less smooth than a picture's.
- A film is followed like a picture: put there later, changed or taken away. One that cannot
  be played is said in the status bar, with the block's name where it belongs to one. That
  comes a moment later than for a picture, because the film is opened on its own thread.
- A film that fails while it plays (the Mac slept, say) is started again from its beginning,
  after one, two and four seconds. When the third try fails too it is given up and said. One
  that is broken in the middle therefore plays its good part four times first. A film that
  comes further than where it failed has all its tries again. A film that was given up gets
  a fresh try when the template is saved again and each time the person comes back to the
  app (once per coming back, so a film that is really broken is not tried over and over).
- What macOS can decode can be played (H.264, HEVC, ProRes; not WebM or VP9). A film taken with
  the phone held upright is turned the right way up. A very bright (HDR) film is brought down
  to ordinary colours.
- How it works: `crates/film` decides which frame is due (`pacing.rs`), runs the thread and
  the queue (`player.rs`) and asks macOS for the frames (`mac.rs`, with AVFoundation);
  `app/src/films.rs` keeps the open films and draws them.
- Not built: films on Windows and Linux (the status bar says so there); how a picture is
  placed (fit, tile, which corner), blurring or dimming it, several pictures in turn.

**More colours by name**, in `colors`: `window` (what is behind the blocks), `line` (the
thin lines between and around blocks), `selection`, `cursor`, `band`, `error`, `warning`.
They are used as written: a line that should be faint is given a faint colour.

### Templates that come inside the program

Besides the default one, a few templates come inside the program to show how far one file
can take the same window. They are in the Template menu from the first start:

| Template | What it is |
|---|---|
| Code editor | the default: files, editor, output and terminal |
| Amber | an amber monitor: one colour in many strengths, the lines of the screen over everything, the terminal first |
| Blueprint | a drawing sheet: white lines on blue, a grid behind clear blocks |
| Console | a window of terminals and nothing else: three shells as panes of frosted glass |
| Greenbar | a program listing: one page of striped paper on a desk, nothing else |
| Lava | panes of dark glass over slow glowing patches of colour; the cursor leaves a trail, and a blob lives at the bottom |
| Matrix | green on black, with columns of marks running down behind the code; typing throws sparks |
| Midnight | a night sky: stars flicker behind clear blocks; the cursor leaves a trail, and a ghost floats along the bottom |
| Sea Glass | panes of frosted glass, round and apart, over a picture of shallow water |
| Studio | everything at once: files, search and history on the left with the open files under them, the editor over problems, terminal and docs, the outline and the minimap on the right |

- Each is used as long as the templates folder has no file of its name. Dragging a block, or
  saving a change, writes the file there, and from then on it is the user's own: theirs to
  change, and it wins over the one inside the program. Deleting that file brings the built-in
  one back.
- A picture such a template brings is put into the templates folder the first time it is
  needed, and is a file like any other from then on. It is never written over.
- They use only blocks the shell brings and run nothing, so they need nothing installed and
  nothing to be allowed. (A test holds each of them to that, and to having no setting this
  version does not understand.)
- They name fonts that come with macOS. Where a font is missing, the system's own stands in.

### Programs: a block that is a tool

There are three ways to get a block. The shell brings some (editor, files, changes, terminal).
A plugin is a small program that says what to show. And the third takes no code at all: any
tool that lives in a terminal can be a block. A git client, a database client, an API client,
a monitor, an AI assistant that runs in a terminal: the template names it, and it is a block
like any other.

```json
"programs": [
  { "block": "git", "title": "Git", "run": "lazygit" },
  { "block": "db",  "title": "Database", "run": "harlequin -a sqlite \"{project}/shop.db\"" }
]
```

- `block` is the name the layout uses for it; `title` is what it is called on screen (the
  name with a capital letter, if left out); `run` is the program and what it is started with,
  as one line. `{project}` is the folder that is open. The line is split into words as for
  commands: no shell reads it, so nothing in it is a `$`, a `*` or a pipe.
- The program runs in a terminal of its own, in the project's folder, from the moment its
  block is first on screen until the window closes. A program named by its name alone is the
  one the user installed: it is found where the user's shell would find it, and never among
  the tools a project brings along (a folder cannot answer to "lazygit" with a program of its
  own). A program written with its folder (`{project}/tools/x`) is taken as written. When it ends, the block says so, and Enter starts it again. A program that is not
  installed is named in its block: tools are not brought along, they are installed as usual.
- The block can be a tab, float in a window of its own, or be taken off the screen, like any
  block. Its colours follow the look, because the terminal's do.
- The tool keeps its own keys and its own ways. The window's own keys (those with Cmd, and
  any the template sets) are the window's.
- A mistake costs only its entry and is named in the status bar. A name that a block of the
  shell or of a plugin has already is left out. A `run` is one line of 120 letters at most
  and a `title` 30: the question that asks about a program shows its whole line, first, so
  nothing of it can be pushed out of sight.
- Programs are asked about before they run, like a kit's: see Safety. A window is built with
  the programs its template had when it was chosen; a template that names others later is
  not followed in that until it is chosen again. That holds for every template, the default
  one too: programs that were not allowed as they are now are not started at the start
  either, and the status bar says how to get to the question.

Kits that are nothing but such lines and a layout come along: `kits/lazygit` (git),
`kits/lazysql` (databases), `kits/atac` (API requests), and `kits/workbench`, which has all
three and a monitor as tabs beside the editor. Each needs its tools installed; they are small
single programs (about 60 MB together).

Seen with these tools: they draw as in any terminal, take keys and mouse clicks, and their
colours follow the look. A tool says so itself when its block is too small for it (the
monitor wants 80 letters across).

## Pack file (one language)

```json
{
  "name": "Python",
  "files": [".py"],
  "comment": "#",
  "strings": ["\"", "'"],
  "multiline_strings": ["\"\"\"", "'''"],
  "keywords": ["def", "class", "return", "if", "for"],
  "builtins": ["print", "len", "range"],
  "defines": ["def", "class"],
  "indent": 4,
  "indent_after": [":"],
  "server": "pyright-langserver --stdio",
  "commands": { "run": "python3 {file}", "format": "ruff format {file}" }
}
```

- The editor block picks the pack whose `files` matches the file's ending. No match means plain
  text.
- Colouring comes from simple word lists and marks. One scanner in the editor reads any pack.
- `server` is the program that reports errors for this language (optional). It is looked for on
  the PATH only, never in the opened folder; see "Where a helper is looked for" below.
- `commands` are the language's own actions; `{file}`, `{dir}` and `{project}` are filled in.

Every field except `name` and `files` may be left out:

| Field | Meaning |
|---|---|
| `name` | Shown to people |
| `id` | What the language server calls the language; the name in small letters if left out |
| `files` | File name endings the pack covers |
| `comment` | Mark that starts a comment to the end of the line |
| `block_comment` | Two marks that open and close a comment over several lines: `["/*", "*/"]` |
| `strings` | Quotes of strings that end with the line |
| `multiline_strings` | Quotes of strings that may run over several lines |
| `string_prefixes` | Letters allowed directly before a quote, as in `f"..."` |
| `decorator` | Mark that starts a decorator at the beginning of a line |
| `keywords`, `builtins` | Words coloured as such |
| `defines` | Words after which the next name is a definition |
| `indent` | Spaces for one level (4 if left out) |
| `indent_after` | A line ending in one of these makes the next line one level deeper |
| `server` | Program and arguments that report errors |
| `server_install` | The command that gets that program onto a computer without it, as a person would type it. The app offers to run it and never runs it by itself |
| `commands` | The language's commands by name |

A misspelled field name, or a wrong kind of value, is reported by name; the pack is then not
used and everything else keeps working.

**Which helper a built-in pack names** was tried on a real Mac for three of them (suggestions
and jump to definition, 2026-12-28): Python with `pyright-langserver`, C with the `clangd`
that comes with Apple's developer tools, and TypeScript with `tsc --lsp --stdio`, the helper
that TypeScript itself brings since version 7. The older `typescript-language-server` does
not work with TypeScript 7 (it ends with "could not find a valid TypeScript installation"),
which is why the TypeScript and JavaScript packs no longer name it. The global `tsc` is used,
whatever version a project has in its own `node_modules`. If the global one is older than 7
it does not know `--lsp`: the helper stops, and the status bar says so. The other packs' helpers (rust-analyzer, gopls, the
vscode-*-language-server family, bash-language-server) were not tried.

**Where a helper is looked for, and when it is started again.** A helper starts by itself
as soon as a file of its language is opened. So it is looked for only where the person's own
shell looks (the PATH), and never in the project's `node_modules/.bin` or `.venv/bin`: opening a
folder somebody downloaded must not run a program that came with it. (Commands a person
starts, such as Run and format, do look in the project first.) A helper that was not found is
looked for again after every program that ends, since that program may have installed it. A
helper that ran and then stopped by itself is not: with a formatter on save, one that is
broken would start and stop on every save. It is tried once more when a file of its language is
opened in a new tab (or saved under a new name), and when the packs change. The files that
were on it go to the new copy with it.

**What a helper is sent while somebody types.** After a pause of 150 thousandths of a second, or
before a question if that comes first, the helper is told what is new. One that says it can
take parts (`textDocumentSync` 2, "incremental") gets only the stretch between the first and
the last letter that are different from the text it was last told. No list of edits is kept
for that: the text it was last told is kept as a snapshot (see "The text buffer") and compared
with the text of now, so what is sent always leads from the one to the other, also after an Undo
or when a formatter changed the file. (Two edits far apart within one pause go as one stretch
that holds what is between them.) The whole text is sent as before when the helper takes
only that or says nothing clear, before it has answered at all, and when a carriage return stands
inside a line, since a helper counts that as a line end and this editor does not. Tried with
`pyright-langserver`, `tsc --lsp --stdio` and `clangd`: a test changes a file all over, sends 110 such
messages, asks where every function is, and jumps and completes at the end
(`app/src/language/real_helpers.rs`); it is passed over for a helper that is not installed.

**Where packs come from, and when.** The packs built into the program are read first
(Python, JavaScript and TypeScript with their JSX variants, Rust, Go, C, C++, JSON, HTML,
CSS, Markdown and Shell; each names its helper and how to get it, and Markdown has none), then every `*.json` in the user's
`~/.lean/packs/`, then those a kit brings in its own `packs/`. A pack with the name of one
read before takes its place. The folders are followed while the app runs, as a template is:
a pack file that is put there, changed or taken away takes effect within half a second,
without a restart. Files that are open pick their pack again, so a file that was plain text
gets its colours, its indentation and its commands at once. A pack with a mistake is left
out and named in the status bar until it is put right (what else the status bar was
saying stays). The notes block's own editor follows too. A language helper (`server`) that
is running keeps running. An open file whose pack now names another helper is closed on
the old one and opened on the new one, and what the old one had found in it is taken off
the screen (in the editor and in the Problems block; what that helper still says about the
file afterwards is not shown); a file whose language only now has a helper is opened on it
at once.

## Plugin (a block from someone else)

A plugin is a folder:

```
todo/
  plugin.json     { "name": "todo", "blocks": [{ "id": "todo", "title": "To do" }],
                    "start": ["python3", "todo.py"] }
  todo.py         the program, in any language
```

- The shell starts the program and talks to it in small JSON messages, one per line, over the
  program's input and output. It is the same plumbing already built for pyright.
- A plugin never draws. It says what to show; the shell draws it natively in the template's look.

Plugin to shell:

```json
{ "show": [ { "checkbox": "Buy milk", "id": 1, "done": false }, { "input": "Add a task...", "id": "new" } ] }
{ "open": "calc.py", "line": 12 }
{ "status": "3 tasks left" }
```

- `show` replaces what the block showed before. A plugin with several blocks adds
  `"block": "<id>"`; without it the first block is meant.

Shell to plugin:

```json
{ "event": "start", "block": "todo", "project": "/path/to/project", "data": "/home/me/.lean/data/todo" }
{ "event": "click", "id": "add", "inputs": { "new": "Call Ravi" } }
{ "event": "click", "id": "chart", "at": [120, 80.5], "inputs": {} }
{ "event": "check", "id": 1, "done": true }
{ "event": "input", "id": "new", "text": "Call Ravi" }
{ "event": "save", "file": "/path/to/project/calc.py" }
```

- `start` names two folders. `project` is the folder open in the window, and only when the
  window is about a folder at all (it shows files or an editor); else it is empty. `data`
  belongs to the plugin, for whatever it wants to keep (`~/.lean/data/<plugin name>`).
- `click` carries what every input of the block holds at that moment, so a button can act on
  a form; a click on a table row adds `"row": <number from 0>`; a click on a drawing adds
  `"at": [x, y]`, the place in the drawing's own coordinates.
- `input` is sent when Enter is pressed in an input.

Shapes a plugin can ask for:

```json
{ "text": "3 tasks left", "quiet": true }
{ "button": "Add", "id": "add" }
{ "checkbox": "Buy milk", "id": 1, "done": false }
{ "input": "Add a task...", "id": "new" }
{ "item": "calc.py", "icon": "file", "id": 7 }
{ "list": [ ...shapes... ] }
{ "table": { "columns": ["Name", "Rows"], "rows": [["users", 12]] }, "id": "tables" }
{ "row": [ ...shapes... ] }
{ "column": [ ...shapes... ] }
{ "draw": [ ...marks... ], "width": 400, "height": 200, "id": "chart" }
```

- An `id` is a number or a short text. It is handed back unchanged, so the plugin knows
  which shape was used. Buttons, checkboxes and inputs need one.
- An input keeps what the person has typed from one `show` to the next. `"value"` replaces
  it: `"value": ""` empties the line.
- A `list` scrolls. A `row` lays shapes side by side, a `column` one under the other.
- One message may hold 5000 shapes at most, 16 deep; every cell of a table counts as one.
  A text longer than 10,000 letters is cut. Two inputs in one `show` may not share an id.
- `open` with a `line` puts the cursor on that line and brings it into view.
- When a plugin's program stops, its block is emptied: nothing is left that looks as if it
  still worked. A plugin that no longer reads what the shell tells it is named in its block.
- No web pages inside blocks.

### Drawing (a surface for anything the shapes cannot say)

A chart, a diagram, a piano roll, a query plan. The plugin still does not draw: it says which
marks lie where, and the shell paints them natively in the template's look.

```json
{ "draw": [
    { "rect": [20, 40, 60, 120], "fill": "accent", "radius": 4 },
    { "line": [0, 160, 400, 160], "stroke": "line" },
    { "path": [[0, 100], [50, 60], [100, 80]], "stroke": "accent", "width": 2 },
    { "circle": [200, 80, 6], "fill": "#ff6a00" },
    { "text": "Sales", "at": [20, 20], "size": 12, "color": "quiet", "align": "left" }
  ],
  "width": 400, "height": 200, "id": "chart" }
```

- `width` and `height` are the drawing's own size. Every number of every mark is counted in
  it, from the top left corner, x to the right and y down. The plugin never learns how large
  the drawing is on screen.
- The drawing is scaled as a whole to the width its block gives it, and its height follows
  from its proportions: a 400 by 200 drawing in room 600 wide is 300 high, and everything on
  it is one and a half times as large. It is never shown taller than 480. From there on, and
  in a block too short for all it holds, it is made smaller, keeps its proportions and sits
  in the middle. In a `list` it keeps its height and the list scrolls; in a `row` it takes
  the width the other shapes leave.
- Marks are painted in the order given: a later one covers an earlier one. What reaches over
  the edge of the drawing is cut off there.

| Mark | Its numbers | What else it takes |
|---|---|---|
| `rect` | `[x, y, width, height]`, from its top left corner | `fill`, `stroke`, `width`, `radius` (round corners), `opacity` |
| `line` | `[x1, y1, x2, y2]` | `stroke`, `width`, `opacity` |
| `path` | `[[x, y], [x, y], ...]`, two points or more, joined by straight lines | `closed` (true adds the line back to the start), `fill`, `stroke`, `width`, `opacity` |
| `circle` | `[x, y, radius]`, around its centre | `fill`, `stroke`, `width`, `opacity` |
| `text` | the text itself, one line; it needs `"at": [x, y]` | `size` (12 if left out), `color`, `align`, `opacity` |

- `fill` is the colour inside. `stroke` is the colour of the outline and `width` how wide it
  is; naming either one draws the outline (the other is then `ink`, or 1). The outline is
  centred on the edge it follows.
- A mark that names no colour at all is drawn in `ink`: a rect or a circle is filled, a line
  or a path is outlined.
- A colour is a name from the template's look, so that the drawing follows the theme: `ink`
  (text), `quiet` and `faint` (quieter text), `accent`, `line` (hairlines), `error`, `warn`,
  `good`, `background`, `panel`. Or it is a fixed colour, `#rrggbb` or `#rgb`, the same in
  every theme.
- `opacity`, from 0 to 1, makes the whole mark see-through.
- A text is one line, `size` high, in the look's font. `at` is its top; `align` says which
  part of it sits there: `left` (its start; this is what it is if left out), `center` or
  `right` (its end).
- With an `id`, a click on the drawing is told to the plugin with its place in the drawing's
  own coordinates, to a thousandth: `"at": [120, 80.5]`. A click beside the drawing is not
  told.
- Limits: every mark counts as one of the 5000 shapes a message may hold, and so does every
  point of a path. Every number must lie between -100000 and 100000, and a drawing's `width`
  and `height` between 1 and 100000. A text cannot be taller than the drawing, and is cut
  after 10,000 letters like any other text.
- A mistake in a mark is named with the mark's number ("mark 3 of the drawing: ..."). Unlike
  the other shapes, a mark refuses a field it does not know: a misspelled one would silently
  give the wrong picture.
- A sample is in `examples/plugins/chart`: a bar chart whose bars can be clicked.

Where plugins come from: every folder with a `plugin.json` in `~/.lean/plugins/` (the user's
own, at hand in every kit) and in the `plugins/` folder of the kit that is chosen. A plugin's
program is started in its own folder, once, when one of its blocks is first on screen. A block id that
is already in use (by the shell or by an earlier plugin) leaves the later plugin out, with a
line in the status bar. A plugin that stops says why in its block, with a button to start it
again.

A crashing or slow plugin cannot freeze the window: it is a separate program.

## Built-in blocks

| Block | State today |
|---|---|
| editor (open files as tabs) | built; find and replace: see "Find and replace in the editor" below |
| file tree | built |
| output (what the last command printed) | built |
| terminal | built: see "The Terminal block" below |
| changes (version control) | built: see "The Changes block" below |
| search (find a text in every file of the project) | built: see "The Search block" below |
| outline (the functions and classes of the file in front) | built: see "The Outline block" below |
| problems (every mistake the language helpers found) | built: see "The Problems block" below |
| minimap (the whole file in front, small) | built: see "The Minimap block" below |
| preview (the file in front as it will look) | built: see "The Preview block" below |
| docs (help for whatever the cursor is on) | built: see "The Docs block" below |
| history (the past of the file in front) | built: see "The History block" below |
| notes (a scratchpad that belongs to the project) | built: see "The Notes block" below |
| open (the open files as a list) | built: see "The Open files block" below |
| look (the look of the window, to change by hand) | built: see "The Look block" below |

### Find and replace in the editor

A slim bar between the tabs and the text, for the file in front. It is a strip as wide as the
block and not a box floating over the text, so it never covers a line that was found.

- Cmd+F opens it. If part of one line is selected, that text becomes what is looked for; it
  stands selected in the input, so typing puts something new in its place. (Not a selection
  with a tab in it: the bar's line would turn the tab into a gap and look for another text
  than the one selected. The bar then opens with what it held before.) The bar takes its
  room from the text below it; the line with the cursor stays in view all the same. If
  another window of the app had the keyboard, the window with the bar comes to the front.
- Places are found while the person types, letter by letter, and again whenever the file's
  text changes. Every place is marked softly in the text. The one gone to is marked more
  strongly and brought into view (to the middle, if it was out of view). The bar counts:
  "3 of 12", "12 results" when the cursor is on none of them, "No results". Past 10,000
  places it stops counting and says "10,000+". Everything else stays as it is: far down such
  a file the next place is still the one below the cursor, places there are marked, and
  Replace reaches them (they are looked for in the text itself, from where the cursor is).
- Enter or Cmd+G goes to the next place, Shift+Enter or Cmd+Shift+G to the previous one;
  after the last comes the first again. Cmd+G and Cmd+Shift+G also work with the keyboard in
  the text, and after the bar was closed: they look for what was looked for last.
- Escape closes the bar (from the text too) and gives the keyboard back to the text. The
  place that was gone to stays selected.
- Two switches: "Aa" (capital letters must be the same; off at first, so `Name` finds
  `name`) and "Word" (whole words only: `cat` is not found in `category`). A word is made of
  letters, digits and the underscore, in any writing; quotes, dashes and other signs stand
  between words, so `cat` is found in `“cat”`. They stay as set for as long as the window
  is open.
- Cmd+Option+F opens the bar with a second line: what to put in the place of what is found.
  The keyboard goes to that line when what to look for is settled already (it came from the
  selection, or was just being typed), else to the first line.
  "Replace" (or Enter in that line) replaces the place the cursor is on and goes to the next.
  A place the cursor is not on is first gone to and replaced on the next press, so nothing is
  replaced unseen. "Replace All" replaces every place in one step, which one Cmd+Z takes
  back, and says how many it replaced where the count was. Tab goes from one line to the
  other. Cmd+Z in the bar takes back the last change of the text, since the bar's lines
  have no undo of their own.
- The four commands are the shell's own (`find`, `replace`, `find_next`, `find_previous`): a
  template can give them other keys, and they are in the Edit menu. Like Save, they act on the
  file in front wherever the keyboard is, also when the editor block is in a window of its
  own. With no file open they do nothing.
- What is looked for is one line: a place never runs over a line end. Places do not overlap
  (`aa` is found twice in `aaaa`). The search goes through the text letter by letter and
  never through a changed copy of it, so the columns are right behind letters of several
  bytes (é, 日本, an emoji) and behind letters whose small form is longer than their capital
  (İ). Without "Aa", two letters are the same when their small forms are; `ß` is not `SS`.
- The text is searched when it changes or when what is looked for changes, never for every
  frame that is drawn. Searching a file of 50,000 lines (some three million letters) took up to
  8 thousandths of a second built for use (`--release`) and 31 as built while
  developing; Replace All of 25,000 places in it took 13 and 80 (measured by two tests in
  `crates/text/src/find.rs` on the Mac this was written on). With the bar closed, typing
  searches nothing.
- Not built: regular expressions; a search text of several lines, or with a tab in it (the
  bar's lines turn a tab into a gap); finding in all files of the project; keeping the
  capitals of what is replaced (`Name` for `name`); a list of what was looked for before;
  Cmd+E (look for what is selected without opening the bar); copying from the bar's lines or
  moving the cursor inside them (they are the simple one-line inputs that plugin blocks use:
  the cursor is always at the end, and the only selection is "everything").

### Suggestions while typing

A small list under the cursor with the names that could stand there, from the file's language
helper (the program the pack names under `server`). It is for files whose helper is running;
without one there is no list. (There is no second-best list made of the words in the file:
it would look the same and know much less.)

- It comes by itself after a "." and the other signs the helper asks for when it starts, and
  from the first letter of a word on. Ctrl+Space asks for it by hand, and the status bar then
  says when there is nothing to suggest or no helper. (macOS may take Ctrl+Space for itself, to
  change the keyboard's language, when more than one is set up in System Settings.)
- A row has the name, what it is (function, class, variable) and, when the helper says so,
  a few words more at the right. At most ten rows are seen; the marked one is always among
  them. A name that is not imported yet says "Auto-import" and where from.
- The list narrows as letters are typed. What begins with them comes first, then what holds
  them further on, then what has them in that order with others between (`sbt` finds
  `subtotal`). Among equals the helper's own order counts. The best one is marked.
- Down and Up move the mark and go round at the ends. Enter or Tab takes the marked one, and so
  does a click on a row. Escape closes the list, and it stays closed for that word. Any other
  key does what it always does.
- When the word is there in full already, taking it would change nothing. Enter is then an
  Enter: `return total` and Enter gives the next line.
- Taking one replaces the word from its start to the cursor, or the part the helper names.
  An import line that belongs to the name is put in with it, above the word or below it. One
  Undo takes back all of it, with the cursor at the word again. (Redo leaves the cursor at an
  import further down.) A change that belongs to the name but overlaps the word or another
  change cannot be made; the status bar then says that it has to be added by hand.
  A snippet that comes although plain text was asked for loses its marks: `foo(${1:x})`
  becomes `foo()` with the cursor between the brackets, `foo(${1:a}, ${2:b})` becomes `foo(a, b)`.
- The helper is asked about the text as it is on screen, and typing never waits for it. One
  question is open at a time. What is typed meanwhile narrows the answer when it comes; if the
  helper had said that there is more, it is asked again. So it is when nothing it said after a
  sign (a "[", a space) fits the word that follows: about a word it can know more. An answer for a word that is no
  longer being typed is dropped.
- With Backspace the word gets shorter than the one the helper was asked about; it is then
  asked again, since it may have picked its names for the longer one. When something behind
  the cursor changes (the Delete key), the list closes.
- When a helper stops by itself, the lists of the files that were on it close; files on other
  helpers are not touched. When it is started again is said under "Pack file".
- The list stays inside the editor: above the line when there is no room below, further left
  at the right edge. It closes when the keyboard goes elsewhere, another tab or program comes
  to the front, the cursor is moved, or the text is scrolled.
- What to ask, show and put in is worked out in `crates/suggest`, the answers are read in
  `crates/lsp`, and the window's part is in `app/src/editor/for_suggestions.rs` and
  `app/src/editor_area/names.rs`.
- Not built: the help text for the marked name, the kinds as small pictures, the matching
  letters marked in the rows, turning the wheel over the list, places to tab through in a
  snippet, the names of a function's arguments while calling it, a switch to turn the list off.

### Jump to definition

From a name to the place where it is defined, and back.

- Cmd+click on a name, F12, or "Go to Definition" in the Edit menu. The file opens (in the tab it
  has, if it is open) with the cursor at the start of the name, in view. A definition outside
  the project, in a library, opens too. With several definitions the first one is taken.
- With Cmd held, the name under the pointer is underlined and the pointer is a hand, while the
  helper is running. The helper is asked on the click, not while the pointer moves.
- Ctrl+- or "Go Back" in the Edit menu returns to where the jump started, and again to where
  the one before started. The window remembers the last fifty. A file that was closed
  meanwhile is opened again.
- The commands are `go_to_definition` and `go_back`; a template can give them other keys. F12
  and Ctrl+- work while the keyboard is in the text, so that a program in the Terminal block
  can have them for itself.
- The status bar says "No definition found for total", "This language has no helper running",
  or, after a second, that the helper is still looking. If the cursor or the text has changed
  when the answer comes, there is no jump.
- Not built: going forward again after going back; a list to choose from when there are
  several definitions; a look at the definition without going there; finding every place
  where a name is used. Jumps from the Outline block and to a line are not remembered.

### The Terminal block

A real terminal inside the window: the person's own shell, started in the project's folder, as
a tab beside Output.

- The shell is the one the person uses (`$SHELL`), started the way a terminal program starts
  it, so the prompt, the PATH and the start-up files are their own. It starts when the block is
  first drawn (only then is it known how many letters fit), not before.
- It is a full terminal, not a box that prints lines: colours, bold and underline, the cursor,
  programs that take over the whole screen (vim, less, htop), wide letters, 10,000 lines to
  scroll back through. The work of reading what programs print is done by a library that
  other editors use too (`alacritty_terminal`); the drawing and the keys are ours.
- Rows are as high as the font, not as the roomier lines of the editor, so that the lines of
  boxes and tables meet from row to row. The sixteen named colours come from the template's
  look and stay readable on its background.
- Copy and paste work as everywhere (Cmd+C on marked text, Cmd+V). Option with a key types
  what the keyboard says (`@` on a German keyboard, `#` on a British one), as in the system's
  own terminal; with an arrow it moves by a word and with Backspace it deletes one. Stop
  (Cmd+.) sends Ctrl+C to a program that runs in it.
- When the block goes, everything it started goes with it: no program is left running.
- When the shell ends (`exit`), the block says so; Enter starts a new one.
- A program that asks for the mouse (a tool with lists and buttons to click) is told of
  clicks and of the wheel. At the shell's prompt the mouse marks text; while a program has
  the mouse, holding Shift marks text all the same.
- There are three more shells besides the first, named `terminal-2`, `terminal-3` and
  `terminal-4` in a template: enough for a window of terminals side by side (the Console
  template that comes inside the program is one). Each starts its shell when it is first on
  screen, so those nobody shows cost nothing.
- Not built: the right and middle mouse buttons for programs, links to click, a scrollbar, a
  blinking cursor, and a setting to make Option send "Meta" for letters too (which some
  people want for Option+B and Option+F in the shell).

### The Changes block

What has changed in the project's git repository, as a tab beside the file tree.

- The branch at the top (and in the status bar), with how far it is ahead of or behind the
  branch it follows. Then the files in groups: Staged, Changes, New files, and Conflicts
  during a merge. Each row has a letter (M changed, A added, D deleted, R renamed, ? new).
- A click on a file shows what changed in it below the list, in the code font: added lines
  green, removed lines red. A double click, or "Open" on the row, opens the file at its first
  changed line.
- `+` on a row stages the file and `−` takes it out of the staged ones again. A file with a
  conflict has no `+`: one click must not call it settled.
- The block asks git itself (the `git` program), never a library: what it shows is what git
  would say in a terminal. It asks only while it is on screen: after a save, after a program
  that was run, when the window comes back to the front, and every few seconds.
- **Looking at a folder never starts a program that the folder names, unless the person said
  yes.** A repository's own settings come along when a folder is unpacked or copied, and they
  can name programs that git starts by itself. Three kinds are always switched off, because
  nothing here needs them: the program that tells git which files changed, "hooks", and
  fetching pieces the repository lacks from another place (with a program the settings may
  name). A fourth kind cannot simply be switched off: "filters", which every file of some kind is run
  through when git compares or stages it. People set those up on purpose (one encrypts
  secret files on their way into the repository; staging without it would store them in the
  clear). So a folder whose own settings name filters is asked about first: the block shows
  what would run and a button, "Allow for This Folder", and git is not asked anything until
  then. The answer is noted for that folder and those very settings; other settings are
  asked about again. Filters the person set up for all their repositories are theirs and
  were never in question. A repository inside the repository is not looked into.
- Limits: 2000 files, 5000 lines of one file's changes. git gets 30 seconds.
- Not built yet: writing a commit, push and pull, discarding changes.

### More blocks of the shell's own

Ten more blocks are in the Blocks menu. None is on screen unless a template names it or the
menu puts it there. Each is one view in a file of its own (`app/src/search.rs` and so on) that
says what it adds to being a block through `BlockView` (`app/src/blocks.rs`); what they may
ask the editor block is in `app/src/editor_area/for_blocks.rs`.

The names of the shell's own blocks are taken: `editor`, `files`, `changes`, `output`,
`terminal`, `terminal-2` to `terminal-4`, `search`, `outline`, `problems`, `minimap`,
`preview`, `docs`, `history`, `notes`, `open` and `look`. A plugin or a template's program
cannot use one of them for a block of its own: the plugin is not loaded (the program is left
out) and the status bar says which name was in the way. Choose another name for it.

#### The Search block (`search`)

Finds a text in every file of the project.

- Cmd+Shift+F (the shell's command `find_in_files`, also in the Edit menu) puts the block on
  screen if it is not, and gives it the keyboard. If part of one line is selected in the file
  in front, that becomes what is looked for. In a window that shows neither the editor nor the
  file tree (a to-do list) the command does nothing.
- "Aa" and "Word" mean what they mean in the find bar: the same code decides what a place is.
- The search starts a quarter of a second after the typing stops, and at once on Enter or on a
  switch. Enter with the same text searches again. It runs in the background; when something
  else is looked for it is told to stop, and the new search does not wait for it.
- The places are grouped by file, in the order of the file tree, with their number above
  ("38 places in 7 files"). Each has its line's number and text, with the found part marked and
  always in view. A click opens the file at that line; a click on a file, at its first place.
- Limits: folders named `.git`, `node_modules`, `target`, `.venv`, `dist`, `build` and hidden
  folders are not looked into; files over 1 MB and files that are not text (UTF-8) are skipped;
  links are not followed; at most 20,000 files are looked at and 2,000 places listed. Whatever
  that left out is said below the list. A line longer than 300 letters is shown cut around the
  place.
- The files are searched as they are on disk: text that is not saved yet is not found, and the
  list does not follow later changes until the next search.
- Not built: replacing in all files; choosing which files to look in, or following
  `.gitignore`; regular expressions; going through the list with the keys; folding a file's
  places away.

#### The Outline block (`outline`)

The functions, classes and other named things of the file in front, as a tree.

- The names come from the file's language server. A letter in front says what each one is
  (C class, F function, M method, and so on). What a function takes and the names it uses
  inside are left out: some servers list every one, and the functions would drown among them.
- A click goes to the line of the name. The entry the cursor is inside is marked and kept in
  view.
- It is made anew when another file comes to the front, and about a third of a second after
  the text stops changing. While the block is not on screen it asks the server nothing.
- Without a server, or when the server names nothing, one quiet line says so and the outline is
  read from the text: lines that begin with `def`, `class`, `function`, `fn`, `interface`,
  `struct`, `enum`, `impl` or `type` (also after `export`, `default`, `async`, `pub` or
  `abstract`), with what is indented further inside what is indented less. This knows no
  language, so a line of prose that begins with "type " is listed too.
- Not built: folding a part of the tree, sorting by name, a box to filter the names, moving
  through the list with the keys.

#### The Problems block (`problems`)

Every problem the language servers reported, for all files they reported on, not only the one
in front.

- Grouped by file. In a file the errors come first, then the warnings, then lesser remarks,
  each with its line and the first line of its message. A click opens the file at that line.
- The status bar says the counts ("2 errors, 1 warning"), in the colour of errors when there
  is one. With no problem it says nothing.
- It listens also while it is not on screen, so it is complete when it is put there. When a
  server stops, the problems of its files go: nobody would ever take them back.
- Which files are looked at is for each server to say. Many look only at the files that are
  open.
- Not built: showing only errors, the rest of a message of several lines, folding a file,
  fixing a problem from the list, problems found by commands such as a linter.

#### The Minimap block (`minimap`)

The whole file in front, small. Elsewhere this is glued to the editor's edge; here it is a block
like any other and can sit on either side, or in a window of its own.

- Every line is a thin row of bars, one for each word, in the colour that text has in the
  editor. The indent is kept, and no letters are drawn. The first 120 columns of a line are
  shown; a tab reaches to the next fourth column.
- A line is at most 3 pixels high, so a short file simply ends. A longer one gets lower lines,
  down to 2 pixels. When even that is too much, several lines share a row, so the whole file is
  always there from top to bottom. In a shared row, in every column, the colour that most of
  the lines have there wins, and the bar is the stronger the more of the lines have text there
  (in four steps). So a dense stretch looks dense, and a single long line is still seen, faintly.
- A soft frame marks the part in view and glides along as the editor scrolls. It is never lower
  than 8 pixels, or it could not be seen in a long file.
- Marks: errors and warnings at the right edge (an error wins where a row has both), the places
  found while the find bar is open, the selection, and the line the cursor is on.
- A click brings the clicked line to the middle of the editor's view; dragging scrolls along with
  the pointer, also when it leaves the block. The cursor stays where it is, and the editor in the
  same window keeps the keyboard.
- With no file open it says "No file is open".
- What it costs: the bars are worked out when the text changes, and then only for the lines that
  changed (and those below them whose colours change with it, when a comment is opened). The
  rows are put together again when the text or the height changes, the marks when the text, the
  problems or the search does. Scrolling works out only the frame. One picture has at most 12,000
  bars; a denser one is drawn more coarsely. While the block is not on screen it does nothing.
- Measured by a test in `crates/minimap/src/picture.rs` on the Mac this was written on, for a file
  of 50,000 lines, built for use (`--release`): 53 thousandths of a second once, when the file
  comes to the front, and about 5 after each letter typed. As built while developing: 480 and 130.
  The painting itself was not measured.
- A file of more than 100,000 lines or 8 MB gets bars without colours, and at most 32 of the lines
  that share a row are looked at: 20 thousandths of a second for a million lines.
- Not built: scrolling with the wheel over the map, showing the text under the pointer, and
  remembering the bars of the files that are not in front (coming back to a file works them out
  again).

#### The Preview block (`preview`)

The file in front as it will look, drawn natively; there is no browser in it. It shows the text
in the editor, saved or not, a fifth of a second after the last key. The text is read in the
background, and only while the block is on screen.

- **Markdown** (`.md`, `.markdown`): headings, paragraphs, bold, italic, struck through, code in
  a line, links, lists (bullets, numbers, tasks) nested by their indent, quotes, code between
  fences or indented, a line across the page, tables, and pictures that are files beside the
  Markdown file. Facts at the top of a file (between two `---`) are shown as code. Whatever is
  half typed or not known stays as plain text; no line is left out.
- A click on a link opens it in the system's browser, but only an `http`, `https` or `mailto`
  address: a file can come from anywhere, and other addresses can start programs. Nothing is ever
  fetched from the internet: for a picture there, its words are shown.
- A picture that a Markdown text names is shown only when its file really lies inside the
  project (inside the text's own folder, when the text is not part of the project). The name
  is judged after its `%xx` signs were read, `..` is worked out and links are followed first:
  a text from somewhere else must not be able to show a picture from anywhere on the disk.
  A picture that is refused shows its words and says why.
- **Pictures** (`.png`, `.jpg`, `.jpeg`, `.gif`, `.webp`, `.svg`, `.bmp`): the file on disk, as
  large as it is or as the block allows, with its size in pixels. The editor cannot open most of
  them. So the block also listens for the note that asks for a file to be opened, and shows the
  picture until something changes in the editor.
- **JSON** (`.json`): a tree. A click folds an object or array, and it stays folded while the
  file is edited elsewhere. Names keep their order and numbers their digits. When the text is not
  valid, a line says what is wrong and where, above the last tree that was valid.
- **Tables** (`.csv`, `.tsv`): the first row as headings, columns as wide as they need up to a
  limit, columns of numbers set to the right. The first 2,000 rows and the first 200 columns are shown, and it
  says so when the file has more (a line with a hundred thousand fields must not freeze the
  window).
- Only what is in view is drawn, so a long file scrolls like a short one.
- Reading the formats is in a crate without screen code (`crates/preview`), written here: no
  library was added for it.
- Not built: HTML inside Markdown, footnotes, links by reference (`[text][name]`), links to
  another file or heading, colours in code blocks, selecting and copying text, scrolling along
  with the editor, a table with semicolons between its fields, and a picture chosen with
  "Open…" in the File menu (the editor refuses it without a note to other blocks).

#### The Docs block (`docs`)

Help for whatever the cursor is on, from the file's language server.

- It is asked for about a fifth of a second after the cursor rests. The help for the place
  before stays until the new help is in, but no longer than about a second.
- Paragraphs are shown in the font of the window, code in the code font. Long lines wrap, and
  the block scrolls. It is plain text: marks such as `**` are taken out, and links are shown as
  their words.
- When the server knows nothing it says "Nothing known about this", and it says so when the
  file has no language helper. While the block is not on screen it asks nothing.
- Help longer than 40,000 bytes is cut, and the block says so.
- Not built: colours in the code, bold words, links to click, copying from the text, keeping
  the help for one thing in place while the cursor moves on.

#### The History block (`history`)

Who changed the file in front, when, and what.

- The file's name at the top, with how many commits changed it. Below, those commits, newest
  first: the first line of the message, and under it the author, how long ago in plain words
  ("3 days ago", "last year"; the full date when the pointer rests on it) and the short id.
  The file is followed back through renames, and through a copy to the file it was copied
  from. When it has changes that are not committed, "Not committed yet" is the first row.
- A click on a row shows below the list what changed in this file, drawn as the Changes block
  draws it (the same code). `×` takes it away again.
- It follows the file in front, and looks again after a save, after a program that was run and
  when the window comes back. It asks git only when it is drawn, so a block that nobody can
  see asks nothing and catches up when it is seen again. One question at a time, never on the
  window's thread; an answer about a file that is no longer in front is dropped.
- The repository is the one the file lies in, whichever folder the window has open.
- **Reading a history never starts a program that the folder names.** Every question goes the
  same guarded way as those of the Changes block (`changes/src/git.rs`). `git log` can be told
  by a repository's settings to start more programs than `git status` can: one that checks
  signatures, one that compares files, one that turns them into text, one that shows the
  answer page by page. Each is switched off in every call.
- A folder whose own settings name filters is asked about first, with the same question as in
  the Changes block. An answer given in either block counts in both, and git is asked nothing
  until then.
- Limits: 300 commits (it says when there are more), 5000 lines of one change. git gets 30
  seconds; in a very large repository that can be too short, and the block then says so.
- Not built yet: opening the file as it was, comparing two commits, the commit's other files
  and the rest of its message, who wrote each line. A merge is not listed, also when it
  settled a conflict in the file. A commit made in the terminal inside the window is seen at
  the next save or when the window comes back, not at once. A file renamed outside git
  has its history back once the rename is staged.

#### The Notes block (`notes`)

A scratchpad that belongs to the project.

- It holds the same text view as the editor, so typing, undo, copy and paste work as there.
- The notes are kept outside the project, so they never show up in git: in
  `~/.lean/data/notes/`, in a file named after the project's folder and a short mark made from
  its full path (`app-46665e97.md`). Two projects named `app` do not share notes, and the same
  project opened again shows the same ones. With no project open the file is `no-project.md`.
- Nobody saves them: they are written a second after the typing stops, and when the keyboard or
  the person leaves the block, the kit is changed or the app is quit. If that fails, the status
  bar says why, and it is tried again every five seconds. A file that cannot be read is
  not opened as an empty page: that would wipe it.
- When a second window wrote the same notes meanwhile, its text is copied aside
  (`app-46665e97.kept-1.md`) before this one's is written, and the status bar says so.
- Not built: finding in the notes (Cmd+F and Cmd+S are for the file in front of the editor);
  more than one page; notes that move along when the project's folder is moved or renamed.

#### The Open files block (`open`)

The open files as a list, one row each, in the order of their tabs.

- A row has the file's name, a dot when it is unsaved, and a mark when it is the one in front.
  When two open files have the same name, as much of their folders as tells them apart stands
  beside it in quiet text.
- A click brings the file to the front. The × that shows under the pointer closes it, and asks
  first about unsaved text exactly as the × on a tab does.
- It follows the editor block as files are opened, closed and changed, and is drawn again only
  when one of its rows is different.
- Not built: dragging rows into another order; closing several at once; going through the list
  with the keys.

#### The Look block (`look`)

Controls for the `look` of the template in use. A change shows in the whole window at once and
is written into the template's file a moment later, once a drag is over.

- The file is the truth. The block keeps no look of its own: each time it is drawn it shows
  what the template says now, also after the file was edited by hand or another template was
  chosen. A setting the file does not have shows what the theme uses, fainter; the × beside a
  setting the file has takes it out again.
- Colours: a square and its `#rrggbb` for the accent and every colour a template can name. A
  click opens three sliders (hue, how strong, how light) and a line to type the code.
- Also: fonts (a list to narrow by typing; for code, the fonts whose letters all have the same
  width come first), sizes, the blocks as pieces, tabs and bars, the editor, dark or light,
  glass, a gradient, a pattern. What belongs to a gradient or a pattern shows only with one.
- Shuffle makes up a whole look: a hue and a dark or light ground by chance, the other colours
  worked out from them so that they can be read, and one of a few sets of the other settings.
  Fonts, sizes and which bars there are stay; a picture and glass go, because nobody can say
  what could be read over them. Undo shuffle goes back one shuffle at a time, until the file
  is edited by hand or another template is chosen. Reset takes the whole look out of the file,
  after asking once.
- While the text cannot be told from the background, the block draws itself in black or white,
  so that the way back can be seen.
- How it works: the block asks with a note on the hub (`ChangeLook`), and the shell makes the
  change (`change_look` in `shell.rs`). One setting is changed in the file's own JSON
  (`crates/config/src/template/change.rs`), so what this version does not understand stays. A
  value that is not allowed changes nothing. A file with a mistake is not written over, and
  the look does not change until it is fixed.
- The sliders, ticks and lists are in `app/src/controls.rs`, for any block to use.

Not built: controls for the picture (`image`, `image_opacity`); undo for anything but a shuffle;
saving the look as a new template. A font the system does not list (Courier, on a Mac) can be
named in the file but not picked here.

## The text buffer

How the text of an open file is kept (`crates/text`), and what a key costs in a large one.
`crates/text/src/rope.rs` tells the same story beside the code, with a change worked out step
by step.

### The rope

The text is cut into pieces of up to 2 KB, about 25 lines each. The pieces are the leaves of a
tree, from left to right. A branch holds no text; it knows how much lies under it: bytes,
line ends, and letters as macOS and language helpers count them (UTF-16 units).

```text
                     38 bytes, 4 line ends
                    /                     \
       20 bytes, 2 line ends               \
          /            \                    \
  "let a = 1⏎"   "let b = 2⏎"    "print(a)⏎print(b)⏎"
```

- **Finding line 900,000** is a walk from the top: is it on the left or on the right? A file of
  a million lines is about 16 such questions deep.
- **A change** never alters a piece. It makes one new piece and new branches above it, up to a
  new top; everything else is used again as it is. So it costs the same wherever it is and
  however long the file is.
- **A snapshot** follows from that: whoever keeps the old top has the old text, whole, for the
  price of one pointer, also on another thread (`Buffer::snapshot`). Undo keeps what was taken
  out and put in the same way. Undoing a paste of 10,000 lines hangs the old pieces back in.
- **What is different between two snapshots** is found by passing over all the pieces they
  share. The colours, the minimap and the language helper use this: each keeps the text it saw
  last and asks what is new.
- **A line is usually in one piece** and is handed out as it lies there. A line longer than a
  piece goes over several, so that typing in a line of 5 MB copies 2 KB and not 5 MB.
  Whoever wants all of such a line as one string (`Buffer::line`) gets it put together, once
  after each change.

### Why this and not something simpler

- **What was there before**, one string per line in one list, is the simplest there is and was
  quick enough up to some 100,000 lines. Its weak spots were a line put in near the top of a
  huge file (all lines behind it move along) and a very long line (every key copies it). And
  whoever wanted to keep the text had to copy all of it.
- **A gap buffer** (one block of text with a hole at the cursor) is quick where one types,
  and has to move the hole for a change elsewhere. It has no cheap snapshot.
- **A piece table** (the file as it was, and a list of which stretches of it and of the added
  text make up the text now) has cheap changes, but finding a line needs a second structure
  over the list, which is this tree again, and with every edit the list gets longer.
- **A flat list of pieces** would be the least code. Measured for five million lines: 55
  millionths of a second to find a line and 220 to put a piece in, which would do. But a
  snapshot copies the list, 0.8 thousandths of a second for a million lines and 4.5 for five
  million, and three parts of the editor take one for every key.
- The rope is some 670 lines with its explanations, without `unsafe` and without a crate from
  outside.

### Measured

Built for use (`--release`), on the Mac this was written on (8 cores, 16 GB), while other
programs were running; lines of 84 bytes. Before → after; a µs is a millionth of a second, a
frame on screen has 8,000 to 16,000 of them.

| | 1,000 lines | 100,000 lines | 1,000,000 lines | 5,000,000 lines | one line of 5 MB |
|---|---:|---:|---:|---:|---:|
| open: build from the text | 106 µs → 180 µs | 5.7 ms → 5.6 ms | 51.0 ms → 48.3 ms | 457 ms → 241 ms | 636 µs → 5.4 ms |
| type a letter at the top | 0.2 µs → 3.8 µs | 0.1 µs → 3.0 µs | 0.1 µs → 3.3 µs | 0.3 µs → 3.9 µs | 535 µs → 2.5 µs |
| type a letter in the middle | 0.2 µs → 9.8 µs | 0.1 µs → 9.8 µs | 0.1 µs → 11 µs | 0.3 µs → 12 µs | 253 µs → 7.3 µs |
| type a letter at the end | 0.1 µs → 6.5 µs | 0.1 µs → 4.1 µs | 0.0 µs → 4.3 µs | 0.2 µs → 4.7 µs | 0.0 µs → 2.8 µs |
| Enter at the top | 0.9 µs → 6.4 µs | 56 µs → 5.1 µs | 630 µs → 5.3 µs | 8.7 ms → 6.0 µs | 712 µs → 4.3 µs |
| delete a line at the top | 1.0 µs → 3.1 µs | 52 µs → 2.3 µs | 589 µs → 2.4 µs | 5.0 ms → 2.8 µs | 475 µs → 1.9 µs |
| paste 10,000 lines in the middle | 880 µs → 1.3 ms | 602 µs → 456 µs | 1.0 ms → 414 µs | 3.0 ms → 427 µs | 992 µs → 414 µs |
| undo the paste | 718 µs → 15 µs | 519 µs → 12 µs | 809 µs → 13 µs | 2.9 ms → 15 µs | 967 µs → 8.0 µs |
| 1,000 small edits all over | 423 µs → 11.4 ms | 6.6 ms → 8.9 ms | 76.9 ms → 10.9 ms | 600 ms → 12.6 ms | 282 ms → 6.8 ms |
| undo all of them | 353 µs → 8.9 ms | 6.4 ms → 7.5 ms | 78.0 ms → 9.2 ms | 818 ms → 10.4 ms | 399 ms → 6.1 ms |
| redo all of them | 366 µs → 7.7 ms | 6.3 ms → 7.2 ms | 99.8 ms → 9.3 ms | 807 ms → 10.1 ms | 419 ms → 6.1 ms |
| read 50 lines in the middle (a repaint) | 3.4 µs → 14 µs | 1.3 µs → 8.0 µs | 1.2 µs → 8.2 µs | 1.2 µs → 8.5 µs | 370 µs → 688 µs |
| find a word that is there once | 139 µs → 186 µs | 7.2 ms → 8.8 ms | 153 ms → 87.5 ms | 428 ms → 477 ms | 3.2 ms → 4.8 ms |
| glue the whole text | 25 µs → 34 µs | 923 µs → 1.4 ms | 10.3 ms → 11.9 ms | 47.3 ms → 97.6 ms | 278 µs → 574 µs |

The memory for the text went from 1.8 to 2.5 times its size to 1.1 to 1.9 times (as the system
counts it, which varies from run to run). To measure again:
`cargo run --release -p text --example measure`, and `--example around` for the table below.

Honestly read: a single letter typed in a usual file was quicker before, and both are far below
what anybody can notice. Reading many lines one by one is slower too, so whoever reads many
takes `lines_from`. What was gained is that nothing grows with the file any more.

**What stood around the buffer cost far more than the buffer.** Per key, before → after:

| | 100,000 lines | 1,000,000 lines |
|---|---:|---:|
| Colours, typing near the end | 47 ms → 0.04 ms | 470 ms → 0.04 ms |
| Places as macOS asks for them, each time | 3.4 ms → 0.001 ms | 35 ms → 0.001 ms |
| Minimap: what changed | 2.1 ms → 0.24 ms | (no colours) |
| Minimap: the picture | 1.3 ms → 1.5 ms | 3.7 ms → 7.2 ms |
| The message to a language helper, after a pause | 4.2 ms → 0.02 ms | 41 ms → 0.02 ms |
| Find bar open: searching again | 4.4 ms → 5.8 ms | 45 ms → 60 ms |

And in the app itself, played by a script (Demo mode) in a window behind others, per letter
typed, before → after:

| | |
|---|---:|
| 100,000 lines, near the top | 2.3 ms → 1.0 ms |
| 100,000 lines, at the end | 54 ms → 1.7 ms |
| 1,000,000 lines, near the top | 13 ms → 0.8 ms |
| 1,000,000 lines, at the end (with the first look there, see below) | 530 ms → 10 ms |
| One line of 5 MB | 13,400 ms → 6 ms |
| Saving the 1,000,000 lines, once | 560 ms → 40 ms |

A line longer than 10 KB is laid out only around the part in view, and one longer than 100 KB
gets no colours (`app/src/editor/drawn_line.rs`, `syntax::LONGEST_COLOURED`). How wide the
letters before that part are is not known then. It is not guessed anew for every drawing: with
Chinese letters, twice as wide as others, the text would jump about and the cursor get lost.
The piece that was drawn last is used again for as long as it covers the view and holds the
cursor. When the view gets to its edge, a new piece is laid out so that the letter in the
middle of the view stays where it was. A guess is made only for a jump to a part of the line
that was not laid out. Two things follow from that. How far one can scroll to the right is only
about right until one gets near the end. And when several long lines are in view, one of them
(the cursor's, or else the first) decides how far the text is scrolled, so the others can shift
sideways once, when it turns out that its guess was wrong.
Tested with made-up letters and, on a Mac, with letters laid out by the system without a window.

### Still slow

- The first look at a place far down a file: the colours are worked out from the top once, 50
  ms for 100,000 lines and half a second for a million. It would take working them out on
  another thread (a snapshot makes that possible) and drawing plain text until then.
- With the find bar open every key searches the whole file again (last row above). It would
  take searching only the changed lines, or on another thread.
- The minimap of a file too long for colours reads up to 32 lines for each of its rows again
  after every key.
- The Outline block without a helper reads the whole text after a pause: 3 ms for 100,000
  lines, 34 ms for a million. The Preview block copies the text (1 and 12 ms) before
  it reads it on another thread.
- Opening a file reads all of it at once, and a helper is sent all of it then.

### How it is known to be right

The old buffer is kept for the tests (`old_buffer.rs`). 13,500 changes thrown by chance, the same
ones on every run, are made to both: typing, deleting, pasting, replacing several places, Undo,
Redo, saving. After each the text, the number of lines, the cursor and places anywhere must
be the same. They start from nine texts: empty, with and without a last line end, with Windows
and mixed line ends, letters of one to four bytes, one line of many pieces.

## Where things live

- Yours: `~/.lean/kits/` for installed kits; `~/.lean/templates/`, `~/.lean/packs/` and
  `~/.lean/plugins/` for single pieces you make or change yourself.
- `~/.lean/state.json` is the shell's own note of what was chosen last (which template). The
  shell writes it; it is not a settings file.
- A project can carry its own in `<project>/.lean/`. Open the folder and the shell becomes what
  that project asks for.
- The program ships with a default template and a few packs built in; a file of the same name in
  `~/.lean/` replaces the built-in one.

## How it is handed out

- `packaging/mac/install.sh` builds Lean and installs it on the Mac it runs on: the app, and
  the command `lean`.
- `packaging/mac/package.sh` makes the download, one zip with `Lean.app` inside. It builds
  the program apart from the everyday build, with the paths of the building Mac replaced by
  made-up ones (`/home`, `/crates`, `/lean`): a plain build names the builder's home folder
  hundreds of times, in the messages a crash would print. The script looks for the home
  folder in the finished program and makes no zip if it finds it.
- The app carries its own licence, the licences of every library built into it
  (`licenses.py` collects them from what cargo has on disk), and the `lean` command.
- The app is signed for no one in particular ("ad hoc"). That is enough to run. It is not
  enough for macOS to open a downloaded copy without the person allowing it once in System
  Settings; that needs an Apple developer certificate, which the project does not have.
- Not built: a download for Intel Macs, Windows or Linux; updates from inside the app.

## Safety

- A plugin, a pack's `server` and every command are ordinary programs running as you. They can
  read your files. The shell does not pretend otherwise.
- So nothing new runs silently. The first time a plugin, or anything from a project's `.lean/`
  folder, wants to run, the shell shows exactly which programs and commands it will start and
  asks. Saying no leaves the block empty with a note; nothing else breaks.
- What you put into `~/.lean/` yourself is trusted, with one exception: a template that
  starts programs in blocks (`programs`). A template is one file and files get passed on, so
  its programs are shown and asked about like a kit's, once, and again when they change.

How it works today, for kits:

- Choosing a kit that would run anything shows the list: the programs its template starts in
  blocks, its plugins' programs, the language servers and commands of its packs, and the
  commands its template runs by itself (`on`).
- The question has three answers. "Not now" changes nothing, and is what Escape answers.
  "Show the Kit's Folder" opens the folder to look inside. "Allow" takes a click: no key says
  yes by accident.
- "Allow" is for the kit as it is at that moment. It is noted in `~/.lean/state.json` with a
  mark: a hash of every file under the kit's `plugins/` and `packs/`, and of what its
  template runs by itself. Replacing the program behind the same command line, adding a tool
  next to it, or naming another command under `on` gives another mark, and the question
  comes again. Where the blocks sit and how the window looks are not part of the mark.
- So a plugin must not write into its own folder: that would change the mark. What it wants
  to keep goes into the folder the shell gives it (`data` in the start message).
- A kit that was the last choice but is not allowed (yet, or any more) does not open by
  itself at the next start; the window opens as the code editor and says so, before anything
  else.
- While a kit is open, a command added under `on` in its template does not run: the kit runs
  by itself only what it ran when it was allowed.
- Names and commands a kit writes cannot reshape the question: line ends in them are shown
  as marks, long lines are cut, and no more than twelve lines are listed.
- The user's own plugins in `~/.lean/plugins/` are not asked about. A project's `.lean/`
  folder is not read yet.

## How we know it works

The design is proven when the same program, with no change to its code, does both of these:

1. **Two more languages through packs alone.** JavaScript and TypeScript each get colouring,
   comment mark, indent, errors from the language's server, run and format from a pack file.
   Python, which is what the editor was first built around, moves into a pack as well, so three
   languages from two families go through the same path.
2. **Three real pieces of software besides the code editor.** Each is a kit (a template plus a plugin),
   and each is something people use a separate program for today:
   - **API tester** (like Postman): write a request, send it, read the reply, keep saved requests.
   - **Database explorer** (like pgAdmin): list tables, write SQL in the editor block, see the
     result in a table.
   - **Music by code**: type a few lines, hear them played, see the sound wave move.

The code editor itself is the fourth: file tree, editor, terminal, output, changes.

If any of these needs a change inside the core, the core is not generic yet.

Each of the three gets its own short design when its turn comes. They are built last, after the
plugin system, and music by code after the drawing surface, which it needs.

## The API tester kit

The first of the three pieces of software that are not a code editor. It lives in
`kits/api-tester/` and is made of what any kit is made of:

```
api-tester/
  kit.json
  template.json          three blocks side by side: requests, editor, reply
  packs/http.json        colours for request files
  packs/json.json        colours for a reply opened as a file
  plugins/api/
    plugin.json          two blocks, "requests" and "reply"; started with: node api.cjs
    api.cjs              the program (JavaScript, nothing to install besides Node 18 or newer)
```

- **A request is text**, written in the editor block, in the `.http` format other tools use
  too. One file may hold several requests, parted by a line that starts with `###`:

  ```
  @host = https://api.example.com

  ### Make a user
  POST {{host}}/users
  Content-Type: application/json

  { "name": "Ravi" }
  ```

- **Saved requests are those files.** They are in the folder that is open, so they can sit next
  to the code they test. Opened on no folder in particular, the tester keeps them in the
  plugin's own folder. Keys and tokens go into a `.env` file next to them (`TOKEN=abc`), and
  are used as `{{TOKEN}}`.
- **The requests block** lists every request of every `.http` file. A click picks one and opens
  its file at that line. A name typed at the top makes a new file.
- **The reply block** has Send. It sends the picked request as it is in its file on disk, and
  shows the status, the time it took, the size, and the body or the headers. JSON is laid out
  one field per line by adding spaces only: every number and every name stays as the server
  wrote it. "Open in the editor" puts the whole reply into the editor block, each reply in a
  file of its own.
- Nothing is sent until Send is pressed. A server gets 30 seconds; a reply is read up to 10 MB.
- **Send never sends a request nobody picked.** When a file changes, the picked request is
  looked for again (it may have moved down because one was pasted above it). If it cannot be
  found, nothing is picked and the block asks for a pick; the first request of the file is
  not taken in its place.
- After the empty line, everything up to the next `###` is the body and is sent as written,
  also a line that begins with `#` (it may be the heading of a text). Notes belong above a
  request. Under a request that only asks (GET, HEAD), notes are not a body. An address is
  taken whole up to the end of its line, also with a space in it.

What it showed about the core. Nothing had to change, but four things were worked around, and
each is a possible addition to the plugin messages, to be decided when a second kit wants it:

1. A plugin is not told which file is in front or where the cursor is. So the request is
   picked in the plugin's own list and not "the one the cursor is in".
2. A key cannot press a plugin's button. Send is a click.
3. A plugin reads the file from disk. Text that is not saved yet is not sent.
4. Text in a plugin's block is in the window's font, in one colour. A reply would read better
   in the code font, with a colour for the status.

Not in this kit yet: a history of replies, switching between sets of values (test, live),
sending files, cookies kept between requests.

## The database explorer kit

The second piece of software that is not a code editor. It lives in `kits/database/`:

```
database/
  kit.json
  template.json          tables on the left; the editor, and the result under it
  packs/sql.json         colours for .sql files
  plugins/db/
    plugin.json          two blocks, "tables" and "result"; started with: python3 -u db.py
    db.py                the program (Python, nothing to install)
```

- **The databases are SQLite files** (`.sqlite`, `.sqlite3`, `.db`) in the folder that is
  open: a whole database in one file, which Python reads by itself. Other databases (Postgres,
  MySQL) need a program installed and a password kept somewhere; they are for later.
- **The tables block** lists each database with its tables and views. A click on a table shows
  its first rows in the result block, and its columns under its name. Looking only reads: the
  database is opened so that nothing can be changed.
- **A query is a `.sql` file**, written in the editor block. Saved queries are those files,
  listed under the tables. A name typed at the top makes a new one.
- **The result block** has Run. It does what the picked file says to the picked database,
  statement by statement, and shows the rows of the last statement that gave any, as a table.
  A click on a row shows that row field by field, where a long value can be read whole.
- **Which database, and which file, is never a guess.** Both are named next to the Run
  button. A database is only picked unasked when the folder holds exactly one.
- Statements count as soon as they have run, as in SQLite's own command line tool. A mistake
  names its line and says how many statements before it were done.
- A result shows 200 rows at the most, and fewer when it is wide. Stop ends a statement that
  takes long.

It ran into the same four walls as the API tester (the plugin does not know the file in front
or the cursor, a key cannot press Run, unsaved text is not seen, plugin text has one font),
and one more: a table's columns all get the same width, whatever is in them.

## The music by code kit

The third piece of software that is not a code editor, and the one that needs the drawing
surface. It lives in `kits/music/`:

```
music/
  kit.json
  template.json          the editor on the left, the player on the right
  packs/song.json        colours for .song files
  plugins/music/
    plugin.json          one block, "player"; started with: python3 -u music.py
    music.py             the program (Python, nothing to install)
```

- **A song is a few lines of text** in a `.song` file:

  ```
  // Twinkle, twinkle
  tempo 110
  wave triangle

  lead: c4 c4 g4 g4 | a4 a4 g4:2
  bass: c3:2 e3:2   | f3:2 e3:2
  ```

  A line that begins with a name and a colon is a voice; lines with the same name follow one
  another, and different voices sound together. A note is a letter from a to g with its octave
  (`c4` is the middle c), `#` raises it and `b` lowers it, `:2` makes it two beats long, `-` is
  a rest, `[c4 e4 g4]` is a chord. `tempo`, `volume` and `wave` (sine, square, saw, triangle)
  are the settings.
- **The player block** draws the song: every note a bar, later notes further right, higher
  notes higher up, each voice in a colour of the look. Under them, the sound itself.
- **Play makes the sound.** The plugin works out every moment of it (22,050 numbers for each
  second), writes them to a sound file, and hands the file to the program the system has for
  playing sound (`afplay` on a Mac, `paplay` or `aplay` on Linux). While it plays, a line
  moves through the notes and the wave under them is the sound of that very moment. A click
  into the picture plays from there.
- A mistake names its line and what would be right ("h4" is not a note...). A song may be up
  to three minutes long.
- The plugin never plays anything by itself: only Play and a click into the picture do.

It is the first kit to use a drawing and a click with its place in it. It met the same walls
as the other two, and one of its own: the picture moves because the plugin sends it anew eight
times a second, all of it. A way to move one mark of a drawing would be lighter.

## The Notion kit

Tasks next to the code they are about. It lives in `kits/notion/`:

```
notion/
  kit.json
  README.md              how to set it up
  template.json          files, editor and output as in the code editor; the tasks on the right
  plugins/notion/
    plugin.json          one block, "notion"; started with: python3 -u notion.py
    notion.py            the program (Python, nothing to install)
```

- **The block shows one Notion database as a list**: how many tasks there are, a line to filter
  them by title, "Look again", and the tasks. Each has its title, a checkbox when the database
  has one, and its status and date in quiet text.
- **A tick is shown when Notion has said yes**, not before. If Notion refuses, the box stays as
  it was and the block says why. If no answer came, it says that the tick may or may not have
  been saved. Which property a tick changes is written above the list.
- A click on a title opens the page in the browser. Only `https` addresses of notion.so and
  notion.site are opened. Notion's answers name app.notion.com since July 2026; such a page is
  opened by its id at notion.so.
- Up to 500 tasks are read, a hundred to a request, and the block says when there are more. A
  request gets 15 seconds and runs beside the reading of messages, so the block never waits
  for it. An answer to an older look is dropped.

How the secret is kept out of the window:

- The token is read from the environment (`NOTION_TOKEN`) or from the file `token` in the
  plugin's data folder. The block never asks for it: a line to type in would be a place to
  paste a secret into. When something is missing, the block says step by step where to put it.
- It is sent to the API's address only, over `https`; plain `http` is taken for a server on the
  same machine alone. A redirect is not followed, because the token would go along.
- Mistakes are told in the plugin's own words, never in Python's, which can hold the request.
  Every line for the window is looked through for the token once more before it is written.
- The browser is started without the token in its environment.
- This guards the window, not the file: any program running as you can read it (see Safety).

It met one wall of its own: a plugin can open a file in the editor but not an address in the
browser, so it starts the system's `open` (`xdg-open` on Linux) itself. And a checkbox takes a
click anywhere on its label as a tick, so the title is an item beside a checkbox without one.

Not in this kit: making tasks, changing a status or a date, several databases, following changes
by itself, signing in to Notion through the browser.

### A helper works on the folder it is given

A language helper is looked for on the PATH only, never inside the project, so opening a file
does not start a program that a downloaded folder brought along. That is not the whole of it:
some helpers, once running, carry out parts of the project they look at. rust-analyzer, as
far as is known and not tried here, runs a project's build scripts and its macros. Lean
does not ask "do you trust this folder?" before a helper starts on it; other editors do.
Until it does, a folder from an unknown source is better looked at with the helper of its
language not installed, or as plain text (Language menu).

## Not in this design

- Tickets and agents. They come later and need only what is already here: a terminal block,
  commands a template can start, and the changes block.
- The one unique feature. Decided later.
- AI features of our own, lessons, web pages inside blocks.

## From today's code to this design

What exists (rounds 1 and 2): text storage with undo, cursor movement, Python colouring, file
tree, tabs, pyright errors underlined, a Linear-style look. 98 tests.

What has to change:

| Today | Becomes |
|---|---|
| Python colouring built into the editor | A scanner driven by pack files |
| pyright started by fixed code | The `server` line of a pack |
| Window layout written in code (`shell.rs`) | A layout tree that can be dragged and is saved in the template |
| Colours and sizes fixed in `theme.rs` | Filled from the template's `look` |
| Editor and file tree wired in directly | Blocks behind one small interface |

New parts, each without screen code where possible so it can be tested alone:

- `config`: reads and checks pack, template and plugin files; gives clear error messages.
- `dock`: the layout tree: split, move, tab, remove, float.
- `commands`: fills in `{file}` and friends, runs commands, collects output.
- `plugin`: starts plugin programs and passes messages.

## Build order

Small steps. Each one leaves a working program, is explained in plain words with the few lines
that matter, and is tried by hand before the next begins.

1. Packs: colouring and the language server come from pack files. Files without a pack are plain.
   **Done** (the Python pack is `packs/python.json`; yours go in `~/.lean/packs/`).
2. Block interface: editor and file tree become blocks. Nothing looks different.
   **Done** (`app/src/blocks.rs` is the list of questions the shell asks a block; `app/src/hub.rs`
   is the board where blocks leave notes for each other).
3. Layout: drag blocks between areas, tabs, splits; the arrangement is saved in the template.
   **Done** (floating windows are step 9). The line between two blocks can be dragged to
   make one larger and the other smaller: only those two change, neither goes below 80
   pixels, and the new sizes are written into the template when the pointer lets go. Between
   pieces the room itself is the line; around a hairline a few pixels to either side catch
   the pointer. (Lines cannot be dragged while a block the template names is missing, since
   the arrangement drawn is then not the one in the file.) Drag a block by its name; while dragging,
   each group lights up where the block would land (left, right, top, bottom, or the middle
   for "become a tab here"). The arrangement is kept in `~/.lean/templates/default.json`.
4. Look: colours, fonts and background from the template; changes apply at once; switch templates
   from a menu.
   **Done.** The template's `look` sets
   `theme` (system, dark, light), `background` (solid, glass), `accent`, `font`, `size` and
   `ui_font`. The shell looks at the template file twice a second, so saving an edit to it
   changes the window while you work; a file with a mistake changes nothing and is named in the
   status bar. A `look` setting this version does not know or cannot read is skipped, named in
   the status bar and kept in the file; everything else in the template applies. With a glass
   background the window gets one see-through coat, and bars a thin one on top of it.
   The Template menu has one line per `*.json` file in `~/.lean/templates/`, shown under the
   name the file gives itself, with a check mark on the one in use; the list follows the folder
   while the app runs. Choosing a line makes the window follow that file: its look and
   arrangement apply at once, drags are saved to it, and edits to it are followed. The choice
   is noted in `~/.lean/state.json`, so the next start opens with it. A template that cannot
   be read changes nothing when chosen. When the file in use is deleted, the default template
   takes over.
5. Commands: `run` and `format`, keys, `on save`; the output block.
   **Done.** Run (Cmd+R) starts the `run` command of the pack that
   covers the file in front, after saving it; the output block shows what the program prints
   while it prints it, with its error stream in the error colour, and how it ended. Stop
   (Cmd+.) ends the program and everything it started; so does running again, and quitting.
   A command is started directly, without a shell: its text is split into words and the places
   are filled in afterwards, so a path with spaces or odd characters is always one argument.
   Only `{file}`, `{dir}` and `{project}` are places; any other braces are ordinary text. A
   pipe is written by starting a shell and handing it the file as an argument of its own:
   `sh -c 'python3 "$1" | sort' sh {file}`.
   Programs are looked up in the project's own tools (`.venv`, `node_modules`) before the PATH.
   (Language helpers are not: they start without being asked for, so only the PATH counts.)
   An app started from the Dock is given only a short list of folders to look in, so at the
   start the user's shell is asked for its own list (on a thread of its own; a shell that does
   not answer in five seconds is given up on), and programs that are started get the same
   list. An app started from a terminal already has the user's list, with whatever was
   switched on there (a Python environment, another Node): that list is left alone. Until it
   is settled where programs are, a language server is neither started nor given up on.
   A program that prints faster than its output is taken is held back, as in a terminal, and a
   line or a whole output that grows without end is cut; memory stays bounded.
   Most programs hold their output back when it does not go to a terminal. The pack says how
   to stop that (`python3 -u {file}`); the terminal block is the general answer.
   The template's `keys` are bound on top of the built-in keys, and bound again whenever the
   template changes; a key that cannot be used is named in the status bar. The template's
   `on` runs commands out of sight after a save. When a command has ended, and when the
   window comes back to the front, open files are looked at again: one that another program
   changed is shown anew (one Undo brings the old text back), unless there is unsaved text
   here, which is never thrown away. All commands of the menus and keys are answered by the
   app and passed to the window, so they work wherever the keyboard focus is.
   Saving, the commands that run on save, and a run never work on one file at the same time.
   While those commands are at work on a file, another save of it waits and is made as soon
   as they are done (they then run again, on the newer text); a run that was asked for starts
   after them. Commands waiting for other files keep their place. A command that runs out of
   sight is named in the status bar while it runs, Stop reaches it, and one that takes longer
   than 30 seconds is stopped and reported. A file changed by a program that is still
   writing is believed only when two looks, a moment apart, find the same file.
6. Plugins: plugin folder, messages, the first shapes; a sample to-do plugin written in Python.
   **Done.** Plugins are started and talked to, and their shapes are drawn natively in the
   template's look. Kits are read from `~/.lean/kits/`, chosen from the Kit menu, and show
   only the blocks their template names. Before a kit's programs run for the first time, the
   shell lists them and asks. The sample is the To do kit (`native/kits/todo`): a template
   naming one block, and a plugin of about 100 lines of Python.
   Kits come with this step: a kit folder is read, and its template, packs and plugins are used.
7. Terminal block.
   **Done**: see "The Terminal block" above.
8. Changes block.
   **Done**, without a commit box yet: see "The Changes block" above.
9. Floating windows; the drawing surface for plugins.
   **Done.** A block is pulled out with the arrow next to its name or from the Blocks menu,
   and put back with "Put back" or by closing its window; which blocks float, and where, is
   kept in the template's `floating` list. A plugin can ask for a drawing: see "Drawing"
   above. Not built: dragging a block out of the window to float it, and back in.
10. Windows and Linux builds checked automatically.
11. JavaScript and TypeScript packs.
    **Done.** Four packs come built in next to Python: JavaScript (`.js`, `.mjs`, `.cjs`),
    JavaScript JSX (`.jsx`), TypeScript (`.ts`, `.mts`, `.cts`) and TypeScript TSX (`.tsx`).
    They are four because the language server wants to be told which of the four a file is.
    All name the same server (`tsc --lsp --stdio`), and packs that name the
    same program share one running copy of it. Run is `node {file}` for plain JavaScript and
    `tsx {file}` for the other three; format is `prettier --write {file}`. The tools of these
    commands are looked for in the project's `node_modules/.bin` first.
12. API tester kit.
    **Done**, with no change inside the core: see "The API tester kit" above.
13. Database explorer kit.
    **Done** for SQLite, with no change inside the core: see "The database explorer kit" above.
14. Music by code kit.
    **Done**, with no change inside the core: see "The music by code kit" above.
15. Find and replace in the editor.
    **Done**: see "Find and replace in the editor" above.
16. The look, further; templates that come inside the program.
    **Done.** A template can put a gradient, a picture or a pattern behind the blocks, make
    pieces of the blocks (room between them, round corners, a line, a shadow, see-through),
    choose how tabs are marked and which bars there are, and shape the editor's cursor, its
    line numbers, bands across the code and room beside it. Four templates that show the
    range come inside the program next to the default one: Amber, Blueprint, Greenbar and
    Sea Glass. See "The look, further" and "Templates that come inside the program" above.
    Seen in the real window: each of the four, the default look in the dark (unchanged), a
    block's own window with the same layers, a font that does not exist (the system's stands
    in), and the find bar in the default look and in Blueprint. Not built: fonts that a
    template brings along, soft wrapping of long lines (so a look for writing prose has to
    wait), a blur of what is behind a see-through block.
17. Suggestions while typing, and jump to definition.
    **Done** (step 2 of the plan that decides whether a programmer stays): see "Suggestions
    while typing" and "Jump to definition" above. Tried against pyright, by a script in a
    window behind the others; the look of the list, the underline and the hand have still to
    be seen on screen.

Missing basics are fitted in beside steps 1 to 5: scrollbar, new/rename/delete in the file
tree, noticing files changed outside the editor. Find in file is built: see "Find and replace
in the editor" above.

## Demo mode: the app plays a script

Started with `LEAN_DEMO=<file>` in its environment, the window reads a list of steps from
that file and carries them out by itself, with the timing the file gives. It is for showing
the app (a film of it can be made again whenever something was added) and for trying by
machine what otherwise only a hand can try.

```json
[
  { "title": "Lean", "sub": "A code editor that is one file." },
  { "wait": 2 }, { "title": "" },
  { "template": "matrix.json" },
  { "open": "src/orders.py", "line": 12 },
  { "say": "Typing throws sparks" },
  { "type": "print(order)\n", "every": 0.05 },
  { "key": "cmd-f" }, { "keys": ["down", "down", "enter"] },
  { "click": [120, 48] }, { "click": [410, 220], "hold": "cmd" },
  { "drag": [240, 300, 340, 300], "in": 0.8 },
  { "scroll": [600, 300], "by": [0, -400] }, { "move": [600, 300] },
  { "mark": "end of part one" }, { "quit": true }
]
```

- Every step goes the way a person's input goes: the window is handed a key or a mouse event
  and does with it what it always does. Nothing is faked on screen except the pointer, which
  is drawn (an arrow, with a ring while the button is held), because the real one stays where
  the person left it. `say` puts a line of words near the bottom, `title` large words over
  the whole window; an empty text takes them away. `mark` writes the time and its words to
  the error stream, to find a place again in a film.
- Places are in pixels from the window's top left corner, times in seconds. The pointer
  glides (slowly away, quickly across, slowly in) and tells the window of every place on its
  way, so that what lies under it reacts.
- A script with a step that cannot be read is not played at all, and the error stream says
  which step and why: a film with a step silently left out would be a puzzle.
- A click or a move can have keys held down with it: `"hold": "cmd"`, or `"cmd-shift"`.
- The window has to be on screen for the steps that go by place: a window that is not drawn
  keeps the places of its last picture. Behind other windows it is drawn anew only for a key
  that is pressed, so there a key goes before a click on something that has just appeared.
- `{ "folder": "/Users/meera/other-project" }` makes another folder the project, without
  the panel that asks. `{ "menu": "new_language" }` chooses a line of the Template, the
  Language or the Kit menu, or File, New Window (`edit_template`, `new_template`,
  `edit_language`, `new_language`, `get_helper`, `new_window`, `language:<name>`,
  `add_kit:<folder>`).
- `LEAN_WINDOW=1240x760` opens the window in that size (in points), for a film that is cut
  to the window.
- The script is started once for the whole run of the app and plays to whatever is in the
  window at that moment: choosing a kit gives the window a new shell, and the script goes on
  with that one (it does not start again from the top).
- `quit` first writes what was still waiting to be written (sizes dragged a moment ago, where
  the floating windows are), as Cmd+Q does; it does not ask about unsaved text.
- A question the app asks in a dialog (may this kit run its programs?) cannot be answered by
  a script: it waits for a person. A film that uses a kit is made with the kit allowed
  beforehand.

## How it is checked

- Every part without screen code has unit tests (pack reading, the layout tree, command filling,
  plugin messages).
- Screen parts are looked at in the running window, in dark and in light.
- Each step is committed on its own.
