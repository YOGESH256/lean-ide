"""A bar chart, as a plugin for the Lean editor.

A plugin never draws by itself, but it can ask for a drawing: a surface with a size of its own
(here 400 by 200) and marks on it, each a box, a line, a path, a circle or a text. Every number
is counted in the drawing's own size. The editor scales the whole drawing to the room the block
has, so the chart looks the same in a narrow block and in a wide one.

Click a bar to pick it. The button makes new numbers.
"""

import json
import random
import sys

WIDTH, HEIGHT = 400, 200  # the drawing's own size; no mark needs to know the size on screen
LEFT, RIGHT, TOP, BOTTOM = 40, 390, 20, 170  # the part of it the bars stand in
MOST = 100  # the value a bar of the full height stands for
DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]

values = []  # one number for each day
picked = None  # which bar was clicked: its number, or None


def say(message):
    """Sends one message to the editor: one line of JSON."""
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def new_values():
    values[:] = [random.randint(5, MOST) for _ in DAYS]


def bars():
    """Where each bar stands in the drawing: (left, top, width, height)."""
    room = (RIGHT - LEFT) / len(values)  # the width one bar has, with the gap beside it
    unit = (BOTTOM - TOP) / MOST  # the height the value 1 has
    return [(LEFT + number * room + room * 0.15, BOTTOM - value * unit, room * 0.7, value * unit) for number, value in enumerate(values)]


def show():
    """Says what the block shows now. It replaces whatever it showed before."""
    marks = []
    # Lines across at 0, 50 and 100, each with its number to the left of it.
    for level in (0, 50, 100):
        y = BOTTOM - level * (BOTTOM - TOP) / MOST
        # Colours are names from the template's look, so the chart follows the theme.
        marks.append({"line": [LEFT, y, RIGHT, y], "stroke": "line"})
        # "at" is the top of a text, and with "align": "right" its right end. A text of
        # size 10 is 10 high, so 5 further up puts its middle on the line.
        marks.append({"text": str(level), "at": [LEFT - 6, y - 5], "size": 10, "color": "faint", "align": "right"})
    for number, (left, top, width, height) in enumerate(bars()):
        chosen = number == picked
        middle = left + width / 2
        # The bar that was clicked is solid; the others are fainter.
        marks.append({"rect": [left, top, width, height], "fill": "accent", "radius": 3, "opacity": 1 if chosen else 0.45})
        marks.append({"text": DAYS[number], "at": [middle, BOTTOM + 8], "size": 10, "color": "ink" if chosen else "quiet", "align": "center"})
        if chosen:
            marks.append({"text": str(values[number]), "at": [middle, top - 14], "size": 10, "align": "center"})
    say({"show": [
        {"row": [{"button": "New numbers", "id": "new"}, {"text": "Click a bar to pick it.", "quiet": True}]},
        # With an "id", a click on the drawing is told to this program, with where it was.
        {"draw": marks, "width": WIDTH, "height": HEIGHT, "id": "chart"},
    ]})
    say({"status": "" if picked is None else "%s: %d" % (DAYS[picked], values[picked])})


for line in sys.stdin:
    try:
        event = json.loads(line)
    except ValueError:
        continue
    kind = event.get("event")
    if kind == "start":
        new_values()
    elif kind == "click" and event.get("id") == "new":
        new_values()
        picked = None
    elif kind == "click" and event.get("id") == "chart":
        # "at" is where the click was, counted in the drawing's own size like everything else.
        x, y = event.get("at", [-1, -1])
        # A short bar is hard to hit, so the whole height above it counts as the bar.
        hit = [number for number, (left, _, width, _) in enumerate(bars()) if left <= x <= left + width and TOP <= y <= BOTTOM]
        picked = hit[0] if hit else None
    else:
        continue  # an event this plugin has no use for, such as a file being saved
    show()
