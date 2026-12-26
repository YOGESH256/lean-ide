#!/usr/bin/env python3
"""Writes the script for the SHORT second take: only the shots the clean take lost.
Usage: make_short.py <project folder> <unused> <out.json>
No captions, no titles, no drawn pointer. Marks say where each shot starts."""
import json, sys
out = sys.argv[3]
S = []
def add(**step): S.append(step)
def wait(s): add(wait=s)
def mark(t): add(mark=t)
def click(at, count=1): add(click=list(at), count=count)
ORDERS = "src/orders.py"
def outline_row(n): return (1075, 92 + 26 * (n - 1))        # in the Mine look
P = {"output": (111, 557), "terminal": (33, 557)}             # tabs in the plain look
PCODE = (600, 300)

add(pointer=False)
wait(2.5)
mark("start")

# 1. The plain look: the file is run, the receipt is in Output. (Nothing that can fail is
# run: a traceback would print the full path of the home folder.)
add(template="plain15.json"); add(open=ORDERS, line=1); wait(1.2)
click(PCODE); add(key="cmd-down")
add(type='\n\norder = Order("Meera").add("Notebook", "120", 2)\nprint(receipt(order))\n', every=0.03)
add(key="cmd-s"); wait(0.5)
add(key="cmd-r"); wait(0.8)
click(P["output"]); mark("plain output"); wait(3.0)
add(open=ORDERS, line=1); click(P["terminal"]); wait(0.5)

# 2. The film: behind one Block (no ghost), then behind the whole window.
add(template="film-block.json"); add(open=ORDERS, line=1); mark("film in block"); wait(8.0)
add(template="film-window.json"); add(open=ORDERS, line=1); mark("film behind window"); wait(8.0)

# 3. The Mine look: two Outline jumps a second apart.
add(template="mine2.json"); add(open=ORDERS, line=1); mark("mine again"); wait(2.5)
click(outline_row(15)); mark("outline jump 1"); wait(1.0)
click(outline_row(8)); mark("outline jump 2"); wait(1.5)

# 4. A language is a file too: the SQL file is plain until its pack is put into the packs
# folder (the take's own script does that when it sees the mark).
add(open="data/query.sql", line=1); mark("sql plain"); wait(3.5)
mark("pack now"); wait(5.0)
mark("sql coloured"); wait(1.5)

# 5. Six Shuffles, one a second.
click((1181, 66)); wait(1.2)                                 # the Look tab
for n in range(6):
    click((1045, 92)); mark(f"shuffle {n + 1}"); wait(1.0)
wait(1.0)
mark("stop")
wait(1.0)
json.dump(S, open(out, "w"), indent=1)
total = sum(s.get("wait", 0) for s in S)
print(len(S), "steps; waits alone:", round(total, 1), "s")
