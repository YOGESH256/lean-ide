"""A to-do list, as a plugin for the Lean editor.

A plugin is an ordinary program. It never draws anything. It reads one JSON message per line
from its input (what the person did) and writes one JSON message per line to its output (what
to show). The editor does the drawing.

The tasks are kept in a plain text file, todo.txt, in the project folder (or next to this
program when no folder is open):

    [ ] Buy milk
    [x] Call Ravi
"""

import json
import os
import sys

tasks = []  # each task is {"text": "Buy milk", "done": False}
file = None  # where the tasks are kept; None until the editor says which project is open


def say(message):
    """Sends one message to the editor: one line of JSON."""
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def load():
    tasks.clear()
    if file and os.path.exists(file):
        with open(file, encoding="utf-8") as lines:
            for line in lines:
                line = line.rstrip("\n")
                if line.startswith("[x] "):
                    tasks.append({"text": line[4:], "done": True})
                elif line.startswith("[ ] "):
                    tasks.append({"text": line[4:], "done": False})


def save():
    if not file:
        return
    # Written next to the file and then moved over it, so the file is never half written.
    with open(file + ".tmp", "w", encoding="utf-8") as out:
        for task in tasks:
            out.write(("[x] " if task["done"] else "[ ] ") + task["text"] + "\n")
    os.replace(file + ".tmp", file)


def show(empty_the_input=False):
    """Says what the block shows now. It replaces whatever it showed before."""
    left = sum(1 for task in tasks if not task["done"])
    new = {"input": "Add a task...", "id": "new"}
    if empty_the_input:
        new["value"] = ""  # without "value", what the person has typed so far stays
    shapes = [
        {"row": [new, {"button": "Add", "id": "add"}]},
        {"list": [{"checkbox": task["text"], "id": number, "done": task["done"]} for number, task in enumerate(tasks)]},
    ]
    if len(tasks) > left:
        shapes.append({"button": "Clear finished", "id": "clear"})
    if not tasks:
        shapes.append({"text": "Nothing to do. Type a task above and press Enter.", "quiet": True})
    say({"show": shapes})
    say({"status": "%d task%s left" % (left, "" if left == 1 else "s") if tasks else ""})


def add(text):
    text = text.strip()
    if text:
        tasks.append({"text": text, "done": False})
    return bool(text)


for line in sys.stdin:
    try:
        event = json.loads(line)
    except ValueError:
        continue
    kind = event.get("event")
    added = False
    if kind == "start":
        project = event.get("project")
        file = os.path.join(project or os.path.dirname(os.path.abspath(__file__)), "todo.txt")
        load()
    elif kind == "input" and event.get("id") == "new":
        added = add(event.get("text", ""))
    elif kind == "click" and event.get("id") == "add":
        added = add(event.get("inputs", {}).get("new", ""))
    elif kind == "click" and event.get("id") == "clear":
        tasks[:] = [task for task in tasks if not task["done"]]
    elif kind == "check":
        number = event.get("id")
        if isinstance(number, int) and 0 <= number < len(tasks):
            tasks[number]["done"] = bool(event.get("done"))
    elif kind == "save" and file and os.path.realpath(event.get("file", "")) == os.path.realpath(file):
        # Someone edited todo.txt itself and saved it: that is the list now.
        load()
        show()
        continue
    else:
        continue  # an event this plugin has no use for, such as another file being saved
    save()
    show(empty_the_input=added)
