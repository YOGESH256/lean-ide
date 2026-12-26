#!/usr/bin/env python3
"""Writes the showcase script for demo mode.

The film's spine: one template file is typed line by line, and every save makes something
appear: a Block, then the look. After that every Block is used once, blocks are dragged, and
the ready-made looks go by.

Usage: make_script.py <project folder> <the template file that is typed into> <out.json> [upto]
  upto: "typing" stops after the typed part (for a dry run without a screen).
The text the template file should hold after the typed part is written to <out.json>.expected.
"""
import json, sys

proj, mine, out = sys.argv[1], sys.argv[2], sys.argv[3]
upto = sys.argv[4] if len(sys.argv) > 4 else "all"
S = []
def add(**step): S.append(step)
def wait(s): add(wait=s)
def say(t): add(say=t)
def mark(t): add(mark=t)

# ---- a model of the template file, so that every place typed at is known beforehand ----
lines = open(mine).read().rstrip("\n").split("\n")
FAST = 0.028          # seconds a letter while typing the template

def save(pause):
    add(key="cmd-s"); wait(pause)

def line_of(text):
    """The number (from 1) of the only line that holds `text`."""
    found = [i for i, line in enumerate(lines) if text in line]
    assert len(found) == 1, (text, found)
    return found[0] + 1

def after(holds, text):
    """Types `text` at the end of the line that holds `holds`. The text has one line end in
    it; the editor indents the new line like the old one, one step more after { or [."""
    n = line_of(holds)
    head, new = text.split("\n")
    add(open=mine, line=n); add(key="cmd-right"); add(type=text, every=FAST)
    old = lines[n - 1] + head
    indent = len(old) - len(old.lstrip(" "))
    if old.rstrip().endswith(("{", "[")):
        indent += 2
    lines[n - 1] = old
    lines.insert(n, " " * indent + new)

def inside(holds, behind, text):
    """Types `text` right behind the words `behind` in the line that holds `holds`."""
    n = line_of(holds)
    col = lines[n - 1].index(behind) + len(behind)
    add(open=mine, line=n); add(keys=["right"] * col, every=0.004); add(type=text, every=FAST)
    lines[n - 1] = lines[n - 1][:col] + text + lines[n - 1][col:]

def broken(holds, behind, first, second):
    """Like `inside`, but the line is broken behind `first`: `second` starts a new line, and
    what stood behind the cursor follows it there. For a list too long for one line."""
    n = line_of(holds)
    col = lines[n - 1].index(behind) + len(behind)
    add(open=mine, line=n); add(keys=["right"] * col, every=0.004); add(type=first + "\n" + second, every=FAST)
    old, rest = lines[n - 1][:col] + first, lines[n - 1][col:]
    indent = len(old) - len(old.lstrip(" "))
    lines[n - 1] = old
    lines.insert(n, " " * indent + second + rest)

# ---- 0. Title ----
add(pointer=False)
add(open=mine, line=1)
wait(2.5)                     # the screen settles after the app comes to the front
mark("start")
add(title="Lean", sub="A code editor you write yourself, in one file.")
wait(3.2)
add(title="")
wait(0.7)

# ---- 1. Write a Block's name, and it is there ----
mark("blocks appear")
say("This file is the whole editor. So far it has one Block: the editor.")
wait(3.0)
say("Write a Block's name ...")
after('"split": "row"', '\n{ "tabs": ["files"], "size": 200 },')
say("... save. It is there.")
save(2.0)
say("A terminal under it all")
after('    ] }', ',\n{ "tabs": ["terminal"], "size": 190 }')
save(1.8)
say("An outline beside the code")
after('"tabs": ["editor"]', ',\n{ "tabs": ["outline"], "size": 250 }')
save(1.8)
say("A minimap")
after('"tabs": ["outline"]', ',\n{ "tabs": ["minimap"], "size": 84 }')
save(1.8)
say("More names in one place become tabs")
inside('"tabs": ["files"]', '"files"', ', "search", "history"')
save(1.4)
inside('"tabs": ["outline"]', '"outline"', ', "preview", "look"')
save(1.4)
broken('"tabs": ["terminal"]', '"terminal"', ',', '  "output", "problems", "docs", "changes", "notes", "open"')
save(2.0)
say("Fifteen Blocks. Nothing was installed.")
wait(2.2)

# ---- 2. The look, in the same file ----
mark("look")
say("The look is in the same file")
wait(1.6)
say("A night sky")
after('"accent"', ',\n"gradient": ["#1b1440", "#070b1f"]')
save(1.8)
say("Blocks become floating panes")
after('"gradient"', ',\n"gap": 12, "radius": 14, "block_opacity": 0.45, "tabs": "pill"')
save(2.0)
say("Stars that drift")
after('"gap"', ',\n"motion": { "kind": "stars" }')
save(2.0)
say("A ghost for company, sparks while you type")
after('"motion"', ',\n"pet": "ghost", "cursor_trail": true, "typing_sparks": true')
save(2.2)
say("A film inside one Block. No sound, it only plays.")
after('"pet"', ',\n"blocks": { "terminal": { "image": "waves.mp4", "image_opacity": 0.5 } }')
save(2.6)
say("Your fonts, your cursor")
after('"blocks"', ',\n"font": "Monaco", "ui_font": "Avenir Next", "cursor": "block"')
save(2.4)
say("")

open(out + ".expected", "w").write("\n".join(lines) + "\n")

if upto == "typing":
    mark("stop")
    add(quit=True)
    json.dump(S, open(out, "w"), indent=1)
    print(len(S), "steps (typed part only)")
    sys.exit(0)

# ---- 3. Every Block works ----
# Places are in points, measured on a picture of the window at 1352 x 760 with the look typed
# above (gap 12, round corners, Avenir Next in the bars, Monaco 13 in the code).
TAB = {"files": (45, 66), "search": (112, 66), "history": (184, 66),
       "outline": (1034, 66), "preview": (1111, 66), "look": (1181, 66),
       "terminal": (55, 552), "output": (133, 552), "problems": (213, 552), "docs": (288, 552),
       "changes": (362, 552), "notes": (437, 552), "open": (517, 552)}
CODE = (600, 330)             # a place in the code
BELOW = (640, 660)            # a place in the block at the bottom
def click(at, count=1, **more): add(click=list(at), count=count, **more)
def tab(name, pause=0.5): click(TAB[name]); wait(pause)
def tree_row(n): return (80, 92 + 26 * (n - 1))        # rows of the file tree; 1 is the folder
def outline_row(n): return (1075, 92 + 26 * (n - 1))   # rows of the outline
def code_at(line, col): return (286 + 7.93 * col, 124 + 21 * (line - 1))   # with the file scrolled to its top

mark("blocks work")
add(pointer=False); say("")
add(title="Every Block works", sub="Each one, once.")
wait(2.4)
add(title="")
add(open="src/orders.py", line=1); wait(1.0)
add(pointer=True)

say("Outline: click a name, the code jumps there")
click(outline_row(15)); wait(1.3)          # receipt
click(outline_row(13)); wait(1.3)          # shipping

say("Minimap: the whole file, small")
add(drag=[1298, 100, 1298, 175], **{"in": 1.1}); wait(0.4)
add(drag=[1298, 175, 1298, 100], **{"in": 0.9}); wait(0.5)

say("Typing throws sparks, the cursor leaves a trail")
click(CODE); add(key="cmd-down")
add(type='\n\norder = Order("Meera").add("Notebook", "120", 2)\nprint(receipt(order))\n', every=0.045)
wait(0.8)

say("Output: Cmd+R runs the file")
add(key="cmd-s"); wait(0.4)
add(key="cmd-r"); wait(0.6)
tab("output", 2.6)

say("Problems: mistakes show while you type")
tab("problems", 0.4)
click(CODE); add(key="cmd-down")
add(type="print(undefined_name)\n", every=0.05)
wait(3.0)
add(keys=["shift-up", "backspace"], every=0.15); wait(0.9)
add(key="cmd-s")

say("Docs: help for the word under the cursor")
tab("docs", 0.4)
add(open="src/orders.py", line=1); wait(0.5)
click(code_at(6, 14), count=2); wait(2.8)   # the word Decimal on line 6

say("Terminal: a real shell, with the film behind it")
tab("terminal", 0.4)
click(BELOW); wait(0.3)
add(type="git log --oneline\n", every=0.06); wait(2.2)

say("Changes: what you touched since the last commit")
tab("changes", 2.4)

say("Search: every file of the project")
click(CODE); add(key="cmd-shift-f"); wait(0.5)
add(type="shipping", every=0.07); wait(2.2)

say("History: the past of the project")
tab("history", 1.2)
click(tree_row(3)); wait(2.2)               # a commit in the list

say("Files, and Preview: Markdown drawn natively, no browser inside")
tab("files", 0.6)
click(tree_row(7)); wait(1.0)               # README.md (the src folder is open above it)
tab("preview", 1.6)
click(CODE); add(key="cmd-down")
add(type="\n- [x] Ship it\n", every=0.06); wait(1.6)
add(key="cmd-s")

say("Notes: a scratchpad that belongs to the project")
tab("notes", 0.4)
click(BELOW); wait(0.3)
add(type="Ask Meera about the tax rates.", every=0.05); wait(1.4)

say("Open files: everything that is open")
tab("open", 1.8)

say("Find and replace")
tab("outline", 0.2)
add(open="src/orders.py", line=1); wait(0.4)
click(CODE); add(key="cmd-f"); wait(0.4)
add(type="total", every=0.07); wait(0.8)
add(keys=["enter", "enter", "enter"], every=0.45)
add(key="escape"); wait(0.5)

# ---- 4. Or use the mouse ----
mark("drag")
say("Or use the mouse: drag a line to resize ...")
add(drag=[988, 300, 900, 300], **{"in": 1.0}); wait(0.8)
say("... drag a Block by its name to move it. The file is rewritten for you.")
add(drag=[437, 552, 850, 300], **{"in": 1.4}); wait(2.0)

say("Look: every setting has a control. Or shuffle.")
click((1093, 66)); wait(1.2)                # the Look tab, which moved with the line
for _ in range(3):
    click((957, 92)); wait(1.3)             # Shuffle

# ---- 5. Looks that come with it ----
mark("ready looks")
add(pointer=False); say("")
add(title="Ten looks come with it", sub="Each is one small file.")
wait(2.2)
add(title="")
add(open="src/orders.py", line=1)
for file, name in [("blueprint.json", "Blueprint"), ("greenbar.json", "Greenbar"), ("matrix.json", "Matrix"), ("lava.json", "Lava"), ("sea-glass.json", "Sea Glass"), ("console.json", "Console")]:
    add(template=file); say(name); wait(1.7)

# ---- 6-8. Extra shots for the launch film (clean takes only) ----
if "clean" in sys.argv[4:]:
    ORDERS = "src/orders.py"
    # 6. Every ready look, four seconds each, with the code in front.
    for file, name in [("default.json", "Code editor"), ("amber.json", "Amber"), ("blueprint.json", "Blueprint"), ("console.json", "Console"),
                       ("greenbar.json", "Greenbar"), ("lava.json", "Lava"), ("matrix.json", "Matrix"), ("midnight.json", "Midnight"),
                       ("sea-glass.json", "Sea Glass"), ("studio.json", "Studio")]:
        add(template=file); add(open=ORDERS, line=1); mark("look " + name); wait(4.2)

    # 7. All fifteen Blocks in the plain look, each in front once with something real in it.
    # Places measured on the plain look at 1352 x 760: panes touch, tabs are underlined.
    P = {"files": (24, 47), "search": (91, 47), "history": (164, 47), "outline": (1047, 47), "preview": (1123, 47), "look": (1192, 47),
         "terminal": (33, 557), "output": (111, 557), "problems": (189, 557), "docs": (264, 557), "changes": (337, 557), "notes": (412, 557), "open": (491, 557)}
    PCODE, PBELOW = (600, 300), (640, 660)
    def ptab(name, pause): click(P[name]); mark("plain " + name); wait(pause)
    add(template="plain15.json"); add(open=ORDERS, line=1); mark("plain start"); wait(2.0)
    click(PBELOW); add(type="git log --oneline\n", every=0.05); mark("plain terminal"); wait(2.0)
    # The file is run BEFORE the mistake is typed: a run with the mistake in it would print
    # a traceback, and that has the full path of the home folder in it.
    add(key="cmd-r"); wait(0.8)
    ptab("output", 2.0)
    click(PCODE); add(key="cmd-down"); add(type="print(undefined_name)\n", every=0.04); wait(0.6)
    ptab("problems", 2.4)
    add(open=ORDERS, line=6); add(keys=["right"] * 14, every=0.004)
    ptab("docs", 2.6)
    ptab("changes", 2.0)
    ptab("notes", 0.3); click(PBELOW); add(type="Ask Meera about the tax rates.", every=0.04); wait(1.2)
    ptab("open", 1.8)
    ptab("history", 2.0)
    click(PCODE); add(key="cmd-shift-f"); wait(0.4); add(type="shipping", every=0.05); mark("plain search"); wait(2.0)
    ptab("files", 1.6)
    add(open="README.md", line=1); ptab("preview", 2.2)
    add(open=ORDERS, line=1); ptab("look", 2.2)
    ptab("outline", 2.0)
    mark("plain minimap"); wait(1.5)
    # The mistake typed above goes away again.
    click(PCODE); add(key="cmd-down"); add(keys=["shift-up", "backspace"], every=0.12); add(key="cmd-s"); wait(0.6)

    # 8. The film: inside one Block (no ghost), then behind the whole window.
    add(template="film-block.json"); add(open=ORDERS, line=1); mark("film in block"); wait(7.0)
    add(template="film-window.json"); add(open=ORDERS, line=1); mark("film behind window"); wait(7.0)

    # 9. The Mine look once more: two Outline jumps a second apart, then six Shuffles.
    add(template="mine2.json"); add(open=ORDERS, line=1); mark("mine again"); wait(2.0)
    click(outline_row(15)); mark("outline jump 1"); wait(1.0)
    click(outline_row(8)); mark("outline jump 2"); wait(1.2)

    # 10. A language is a file too: a SQL file is plain text until a pack for it is put into
    # the packs folder (the take's own script does that when it sees the mark), and then it
    # has its colours, without a restart.
    add(open="data/query.sql", line=1); mark("sql plain"); wait(3.0)
    mark("pack now"); wait(4.5)
    mark("sql coloured"); wait(1.0)

    tab("look", 1.0)
    for n in range(6):
        click((1045, 92)); mark(f"shuffle {n + 1}"); wait(1.0)

# ---- 9. End ----
mark("end")
add(pointer=False); say("")
add(title="Lean", sub="One file. Any Blocks. Any look. No hacks.")
wait(4.0)
mark("stop")
wait(1.0)

if "clean" in sys.argv[4:]:
    clean = []
    for step in S:
        if "say" in step:
            if step["say"]:
                clean.append({"mark": "say: " + step["say"]})
        elif "title" in step:
            if step["title"]:
                clean.append({"mark": "title: " + step["title"]})
        elif "pointer" in step:
            clean.append({"pointer": False})
        else:
            clean.append(step)
    S = clean

json.dump(S, open(out, "w"), indent=1)
total = sum(s.get("wait", 0) for s in S)
print(len(S), "steps; waits alone:", round(total, 1), "s")
