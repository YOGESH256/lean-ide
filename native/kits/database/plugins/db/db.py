"""A database explorer, as a plugin for the Lean editor.

A plugin is an ordinary program. It never draws anything. It reads one JSON message per line
from its input (what the person did) and writes one JSON message per line to its output (what
to show). The editor does the drawing.

This plugin fills two blocks:

    tables   the databases in the folder with their tables, and the saved queries
    result   a Run button and what the database answered, as a table

The databases are SQLite files (.sqlite, .sqlite3, .db): a whole database in one file, which
Python can read without anything being installed. A query is written in the editor block, in
a .sql file. "Saved queries" are simply those files.

A click on a table shows its first rows, and only reads. Nothing in a database is changed
until Run is pressed, and then exactly what the picked file says is done to the picked
database: both are named above the Run button.
"""

import json
import os
import re
import sqlite3
import sys
import threading
import time

MOST_ROWS = 200  # more rows than this are not put on screen
MOST_CELLS = 3000  # nor more cells: a wide table shows fewer rows
MOST_SHOWN = 1024 * 1024  # nor more text than this, in bytes: the editor takes no endless message
LONGEST_CELL = 200  # a longer value is cut in the table; a click on its row shows more
LONGEST_VALUE = 8000  # and this much of it at the most
MOST_FILES = 200  # more databases and queries than this are not listed
MOST_TABLES = 500  # nor more tables of one database
MOST_FOLDERS = 2000  # more folders than this are not looked into
LARGEST_FILE = 5 * 1024 * 1024  # a larger .sql file is not run
DEEPEST = 5  # folders inside folders, this far down
SKIPPED = {"node_modules", "target", "dist", "build", "venv", "__pycache__"}
DATABASE_ENDINGS = (".sqlite", ".sqlite3", ".db")

home = None  # the folder the databases and queries are in; None until the editor has said
started = set()  # the blocks that are on screen
databases = []  # [{"file": path, "tables": [(name, kind)], "problem": text}]
queries = []  # the .sql files
cut_short = False  # not every folder could be looked through
database = None  # the database that Run works on: its file
query = None  # the query that Run runs: its file
table = None  # (database file, table name): the table whose rows and columns are shown
columns_of_table = []  # that table's columns: (name, type, is part of the key)
result = None  # what the last look or run gave; see `answer`
looked_at = None  # the row of the result that is shown field by field: its number
running = None  # {"connection": ..., "stopped": bool} while the database works
trouble = ""
lock = threading.RLock()  # the reader of messages and the worker never speak at once


# ---------------------------------------------------------------- speaking to the editor


def say(message):
    """Sends one message to the editor: one line of JSON."""
    line = json.dumps(message, ensure_ascii=False)
    # A name or a value may hold half a character (a file name the system could not read as
    # text). Written as it is, the editor would refuse the whole message.
    sys.stdout.buffer.write(line.encode("utf-8", "replace") + b"\n")
    sys.stdout.buffer.flush()


def tilde(path):
    user = os.path.expanduser("~")
    return "~" + path[len(user):] if path.startswith(user + os.sep) else path


def name_of(path):
    """A file as it is named in the lists: from the folder that is open."""
    return os.path.relpath(path, home) if home else path


# ---------------------------------------------------------------- reading SQL and values


def has_sql(text):
    """Whether a piece of a file holds anything besides empty lines and `--` notes."""
    return any(line.strip() and not line.strip().startswith("--") for line in text.splitlines())


# What a semicolon can hide in: text in quotes, names in quotes, and notes. Found in one pass
# through the file, so that only a semicolon outside all of these is taken for a possible end.
SKIPPED_OR_END = re.compile(r"""'(?:[^']|'')*'|"(?:[^"]|"")*"|`[^`]*`|\[[^\]]*\]|--[^\n]*|/\*.*?\*/|;""", re.S)


def statements(text, stopped=lambda: False):
    """Parts a .sql file into its statements. Gives (line of its first word, statement).

    `stopped` is asked now and then whether to give up: parting a very long file takes time.
    """
    start, line = 0, 1  # where the statement being read begins, and the line that is on
    for found in SKIPPED_OR_END.finditer(text):
        if found.group() != ";":
            continue
        if stopped():
            return
        piece = text[start:found.end()]
        # SQLite itself has the last word on where a statement ends: the semicolons inside
        # the body of a trigger end nothing. It reads the whole statement to say so, which is
        # why it is only asked at a semicolon that stands outside quotes and notes. (Asked at
        # every line, a statement of fifty thousand lines was read fifty thousand times.)
        if sqlite3.complete_statement(piece):
            if has_sql(piece):
                yield line + lines_before_sql(piece), piece.strip()
            line += piece.count("\n")
            start = found.end()
    rest = text[start:]
    if has_sql(rest):
        yield line + lines_before_sql(rest), rest.strip()


def lines_before_sql(piece):
    """How many lines of a piece stand before its first line of SQL (empty lines and notes)."""
    for number, line in enumerate(piece.splitlines()):
        if line.strip() and not line.strip().startswith("--"):
            return number
    return 0


def cell(value, longest=LONGEST_CELL):
    """A value as it is shown. What is not text says what it is instead."""
    if value is None:
        return "NULL"
    if isinstance(value, bytes):
        return "(%d bytes)" % len(value)
    if isinstance(value, float):
        return repr(value)
    text = str(value)
    if longest == LONGEST_CELL:
        text = text.replace("\r\n", " ⏎ ").replace("\n", " ⏎ ").replace("\t", "  ")
    return text if len(text) <= longest else text[: longest - 1] + "…"


def most_rows(columns):
    """How many rows of a result with that many columns are put on screen."""
    return max(1, min(MOST_ROWS, MOST_CELLS // max(1, columns)))


def quoted(name):
    """A table's name, written so that any name is safe inside a statement."""
    return '"' + name.replace('"', '""') + '"'


def is_database(path):
    """Whether a file is a SQLite database: by its first bytes, not only by its name."""
    try:
        with open(path, "rb") as file:
            start = file.read(16)
    except OSError:
        return False
    # A database that was made and never written to is an empty file.
    return start == b"" or start == b"SQLite format 3\x00"


def open_database(path, read_only):
    if read_only:
        # Opened for reading only: looking at a table can then change nothing, whatever happens.
        from urllib.parse import quote

        connection = sqlite3.connect("file:" + quote(path) + "?mode=ro", uri=True, timeout=5)
    else:
        # Every statement counts as soon as it has run, as in SQLite's own command line tool.
        connection = sqlite3.connect(path, timeout=5, isolation_level=None)
    # Text that is not good UTF-8 is shown with marks in it, not refused.
    connection.text_factory = lambda raw: raw.decode("utf-8", "replace")
    return connection


def why(problem):
    """A database's complaint, in words that help."""
    text = str(problem)
    if "one statement at a time" in text:
        return "Two statements stand on one line. Write each on a line of its own."
    if "readonly database" in text:
        return "This database cannot be written to."
    if "database is locked" in text:
        return "Another program is using the database right now. Try again in a moment."
    if "interrupted" in text:
        return "Stopped."
    return text[:1].upper() + text[1:]


# ---------------------------------------------------------------- what is in the folder


def find_files(folder, also=()):
    """The databases and the queries under a folder, the nearest first.

    Returns (databases, queries, cut_short). Files named in `also` are in the lists in any
    case, when they exist.
    """
    found_databases, found_queries, short = [], [], False
    waiting, looked = [(folder, 0)] if folder else [], 0
    while waiting:
        here, depth = waiting.pop(0)
        looked += 1
        if looked > MOST_FOLDERS:
            short = True
            break
        try:
            entries = sorted(os.scandir(here), key=lambda entry: entry.name)
        except OSError:
            continue
        for entry in entries:
            if entry.name.startswith("."):
                continue
            try:
                if entry.is_dir(follow_symlinks=False):
                    if depth < DEEPEST and entry.name not in SKIPPED:
                        waiting.append((entry.path, depth + 1))
                    continue
                if not entry.is_file():
                    continue
            except OSError:
                continue
            lower = entry.name.lower()
            if lower.endswith(".sql"):
                target = found_queries
            elif lower.endswith(DATABASE_ENDINGS) and is_database(entry.path):
                target = found_databases
            else:
                continue
            if len(target) < MOST_FILES:
                target.append(entry.path)
            else:
                short = True
    for path in also:
        if path and os.path.isfile(path):
            target = found_queries if path.lower().endswith(".sql") else found_databases
            if path not in target:
                target.append(path)
    return found_databases, found_queries, short


def tables_of(path):
    """The tables and views of a database: ([(name, "table" or "view")], what went wrong)."""
    try:
        connection = open_database(path, read_only=True)
        try:
            rows = connection.execute(
                "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name LIMIT ?",
                (MOST_TABLES,),
            ).fetchall()
        finally:
            connection.close()
        return [(name, kind) for name, kind in rows], ""
    except (sqlite3.Error, sqlite3.Warning) as problem:
        return [], why(problem)


def columns_of(path, name):
    try:
        connection = open_database(path, read_only=True)
        try:
            rows = connection.execute("PRAGMA table_info(%s)" % quoted(name)).fetchall()
        finally:
            connection.close()
        return [(row[1], row[2] or "", bool(row[5])) for row in rows]
    except (sqlite3.Error, sqlite3.Warning):
        return []


def load(also=()):
    """Looks through the folder again. What was picked stays picked while it is still there."""
    global databases, queries, cut_short, database, query, table, columns_of_table
    first_look = not databases and not queries and database is None and query is None
    files, queries, cut_short = find_files(home, [database, query, *also])
    databases = []
    for path in files:
        tables, problem = tables_of(path)
        databases.append({"file": path, "tables": tables, "problem": problem})
    if database not in files:
        # A database is only ever picked unasked when there is no doubt which one is meant:
        # at the start, and only if the folder holds exactly one. Run changes what is in it.
        database = files[0] if first_look and len(files) == 1 else None
    if query not in queries:
        query = None
    if table and not any(entry["file"] == table[0] and any(name == table[1] for name, _ in entry["tables"]) for entry in databases):
        table = None
    columns_of_table = columns_of(*table) if table else []


# ---------------------------------------------------------------- asking a database


def answer(title, columns=None, rows=(), note="", problem=""):
    """What a look or a run gave, ready to show. `rows` are the values as the database gave them."""
    return {"title": title, "columns": columns or [], "rows": [list(row) for row in rows], "note": note, "problem": problem}


def took(began):
    spent = time.monotonic() - began
    return "%d ms" % round(spent * 1000) if spent < 1 else "%.1f s" % spent


def count_of(number, word):
    return "%s %s%s" % (format(number, ","), word, "" if number == 1 else "s")


def look_at_table(job, path, name):
    """The first rows of a table. Reads only."""
    began = time.monotonic()
    title = "%s in %s" % (name, name_of(path))
    try:
        connection = open_database(path, read_only=True)
        job["connection"] = connection
        try:
            cursor = connection.execute("SELECT * FROM %s" % quoted(name))
            columns = [column[0] for column in cursor.description]
            most = most_rows(len(columns))
            rows = cursor.fetchmany(most)
            total = connection.execute("SELECT count(*) FROM %s" % quoted(name)).fetchone()[0]
        finally:
            job["connection"] = None
            connection.close()
    except (sqlite3.Error, sqlite3.Warning) as problem:
        return answer(title, problem=why(problem))
    note = count_of(total, "row") if total <= len(rows) else "The first %d of %s" % (len(rows), count_of(total, "row"))
    return answer(title, columns, rows, "%s  ·  %s" % (note, took(began)))


def run_file(job, path, file):
    """Does what a .sql file says to a database, statement by statement."""
    began = time.monotonic()
    title = "%s on %s" % (name_of(file), name_of(path))
    try:
        # A file is run whole or not at all. Reading only its first part would do the first
        # statements and leave the rest out without a word: half of a set of data.
        if os.path.getsize(file) > LARGEST_FILE:
            return answer(title, problem="This file is larger than %d MB, which is more than is run from here. Nothing was done." % (LARGEST_FILE // (1024 * 1024)))
        with open(file, encoding="utf-8", errors="replace") as source:
            text = source.read()
    except OSError as problem:
        return answer(title, problem="Could not read the file: %s" % problem)
    done, changed, last, line = 0, 0, None, 0

    def stopped_after():
        return answer(title, problem="Stopped." + (" %s before that %s done." % (count_of(done, "statement"), "was" if done == 1 else "were") if done else " Nothing was done."))

    try:
        if job["stopped"]:
            return stopped_after()
        connection = open_database(path, read_only=False)
        job["connection"] = connection
        try:
            for line, statement in statements(text, lambda: job["stopped"]):
                # Stop means the rest of the file too, not only the statement that happens to
                # run at that moment (a short one is over before it can be interrupted).
                if job["stopped"]:
                    return stopped_after()
                before = connection.total_changes
                cursor = connection.execute(statement)
                if cursor.description:
                    columns = [column[0] for column in cursor.description]
                    most = most_rows(len(columns))
                    rows = cursor.fetchmany(most + 1)
                    last = (columns, rows[:most], len(rows) > most)
                # The database's own count of rows put in, changed or taken out: it is right
                # also for a statement that begins with WITH.
                changed += connection.total_changes - before
                done += 1
            # Stop while the file was still being parted into statements.
            if job["stopped"]:
                return stopped_after()
        finally:
            # Nobody may reach for the connection once it is closed (see Stop).
            job["connection"] = None
            connection.close()
    except (sqlite3.Error, sqlite3.Warning) as problem:
        reason = "Stopped." if job["stopped"] else "Line %d: %s" % (line, why(problem)) if line else why(problem)
        # Statements count as soon as they have run: the person must know how far it got.
        before = " %s before it %s done." % (count_of(done, "statement"), "was" if done == 1 else "were") if done else ""
        return answer(title, problem=reason + before)
    if not done:
        return answer(title, problem="There is no statement in this file yet.")
    parts = []
    if last:
        parts.append("The first %d rows; there are more" % len(last[1]) if last[2] else count_of(len(last[1]), "row"))
    if changed:
        parts.append("%s changed" % count_of(changed, "row"))
    if done > 1:
        parts.append(count_of(done, "statement"))
    if not parts:
        parts.append("Done")
    parts.append(took(began))
    return answer(title, last[0] if last else None, last[1] if last else (), "  ·  ".join(parts))


def begin(work, *arguments):
    """Lets the database work beside the reading of messages, so that Stop can be heard."""
    global running, looked_at
    if running:
        return
    job = {"connection": None, "stopped": False}
    running = job
    looked_at = None

    def worker():
        global running, result
        found = work(job, *arguments)
        with lock:
            running = None
            result = found
            load()  # a run may have made or dropped tables
            show_all()

    job["thread"] = threading.Thread(target=worker, daemon=True)
    job["thread"].start()


# ---------------------------------------------------------------- what the blocks show


def show_tables(empty_the_input):
    if "tables" not in started:
        return
    new = {"input": "Name of a new query…", "id": "new"}
    if empty_the_input:
        new["value"] = ""  # without "value", what the person has typed so far stays
    shapes = [{"row": [new, {"button": "New", "id": "create"}]}]
    items = []
    for number, entry in enumerate(databases):
        # The database that Run works on has the tick.
        items.append({"item": name_of(entry["file"]), "icon": "check" if entry["file"] == database else "dot", "id": "db-%d" % number})
        if entry["problem"]:
            items.append({"text": "    " + entry["problem"], "quiet": True})
        elif not entry["tables"]:
            items.append({"text": "    No tables yet.", "quiet": True})
        for position, (name, kind) in enumerate(entry["tables"]):
            items.append({"item": name if kind == "table" else name + "  (view)", "icon": "table", "id": "t-%d-%d" % (number, position)})
            if table == (entry["file"], name):
                for column, kind_of_value, is_key in columns_of_table[:200]:
                    items.append({"text": "        %s   %s%s" % (column, kind_of_value.lower(), "   key" if is_key else ""), "quiet": True})
    if queries:
        items.append({"item": "Queries"})
        for number, path in enumerate(queries):
            items.append({"item": name_of(path), "icon": "play" if path == query else "file", "id": "q-%d" % number})
    if items:
        shapes.append({"list": items})
    if not databases:
        shapes.append({"text": "No database in this folder yet.", "quiet": True})
        shapes.append({"button": "Make an empty database", "id": "make"})
    if cut_short:
        shapes.append({"text": "There are very many folders or files here. Not all were looked through, so something may be missing.", "quiet": True})
    if home:
        shapes.append({"text": "SQLite databases and .sql files in %s" % tilde(home), "quiet": True})
    say({"show": shapes, "block": "tables"})


def show_result():
    if "result" not in started:
        return
    shapes = []
    # Above the button: what Run would run, and on what. Never a guess.
    if not databases:
        shapes.append({"text": "There is no database here yet.", "quiet": True})
    elif not database:
        shapes.append({"text": "Pick a database on the left: a click on its name.", "quiet": True})
    elif not query:
        shapes.append({"text": "Pick a query on the left, or type a name there for a new one.", "quiet": True})
    else:
        shapes.append({"row": [{"button": "Stop" if running else "Run", "id": "run"}, {"text": "%s  on  %s" % (name_of(query), name_of(database))}]})
    if running:
        shapes.append({"text": "The database is working…", "quiet": True})
    elif result:
        shapes.append({"text": result["title"], "quiet": True})
        if result["problem"]:
            shapes.append({"text": result["problem"]})
        elif looked_at is not None and looked_at < len(result["rows"]):
            # One row, field by field: here a long value can be read whole.
            shapes.append({"row": [{"button": "Back to the rows", "id": "back"}, {"text": "Row %d" % (looked_at + 1), "quiet": True}]})
            fields = []
            for column, value in zip(result["columns"], result["rows"][looked_at]):
                fields.append({"text": column, "quiet": True})
                fields.append({"text": cell(value, LONGEST_VALUE) or " "})
            shapes.append({"list": fields})
        else:
            shapes.append({"text": result["note"]})
            if result["columns"]:
                # As many rows as fit: the editor takes no endless message.
                rows, room = [], MOST_SHOWN
                for row in result["rows"]:
                    shown = [cell(value) for value in row]
                    room -= len(json.dumps(shown, ensure_ascii=False).encode("utf-8", "replace"))
                    if room < 0:
                        break
                    rows.append(shown)
                shapes.append({"table": {"columns": [cell(column) for column in result["columns"]], "rows": rows}, "id": "rows"})
                if len(rows) < len(result["rows"]):
                    shapes.append({"text": "%s not shown: the values are very long." % count_of(len(result["rows"]) - len(rows), "more row"), "quiet": True})
    elif database and query:
        shapes.append({"text": "Not run yet. Save the file, then press Run.", "quiet": True})
    say({"show": shapes, "block": "result"})


def show_all(empty_the_input=False):
    show_tables(empty_the_input)
    show_result()
    tables = sum(len(entry["tables"]) for entry in databases)
    say({"status": trouble or (count_of(tables, "table") if databases else "")})


# ---------------------------------------------------------------- what the person did


def create(name):
    """Makes a new query file with that name and opens it; one that is there is only opened."""
    global query, trouble
    name = name.strip()
    if not name:
        return False
    if not home:
        trouble = "There is no folder to keep queries in."
        return False
    file_name = "-".join("".join(" " if letter in '/\\:*?"<>|' or ord(letter) < 32 else letter for letter in name).split()).lstrip(".")[:80] or "query"
    if not file_name.lower().endswith(".sql"):
        file_name += ".sql"
    path = os.path.join(home, file_name)
    start = 'SELECT * FROM %s LIMIT 100;' % quoted(table[1]) if table else "SELECT name, type FROM sqlite_master ORDER BY name;"
    try:
        os.makedirs(home, exist_ok=True)
        # "x": only when there is no such file yet. A file of that name is never written over.
        with open(path, "x", encoding="utf-8") as file:
            file.write("-- %s\n%s\n" % (name, start))
    except FileExistsError:
        pass
    except OSError as problem:
        trouble = "Could not make the file: %s" % problem
        return False
    load([path])
    query = path
    say({"open": path, "line": 2})
    return True


def make_database():
    """Makes an empty database in the folder, for a start."""
    global database, trouble
    if not home:
        trouble = "There is no folder to keep a database in."
        return
    path = os.path.join(home, "data.sqlite")
    try:
        os.makedirs(home, exist_ok=True)
        with open(path, "xb"):
            pass
    except FileExistsError:
        pass
    except OSError as problem:
        trouble = "Could not make the database: %s" % problem
        return
    load([path])
    database = path


def handle(event):
    global home, database, query, table, columns_of_table, looked_at, trouble
    kind, id = event.get("event"), event.get("id")
    trouble = ""
    if kind == "start":
        if not started:
            # The folder that is open holds the databases. Opened on no folder in particular
            # (the whole disk, or the home folder), the explorer keeps to its own folder.
            project = os.path.realpath(event["project"]) if event.get("project") else ""
            is_a_place = project and project != os.path.dirname(project) and project != os.path.realpath(os.path.expanduser("~"))
            own = event.get("data")
            home = project if is_a_place else os.path.realpath(own) if own else None
        started.add(event.get("block"))
        load()
    elif kind == "input" and id == "new":
        return show_all(create(event.get("text") or ""))
    elif kind == "click" and id == "create":
        return show_all(create((event.get("inputs") or {}).get("new") or ""))
    elif kind == "click" and id == "make":
        make_database()
    elif kind == "click" and id == "run":
        if running:
            running["stopped"] = True
            connection = running["connection"]
            if connection:
                try:
                    connection.interrupt()
                except sqlite3.Error:
                    pass  # it finished and closed in this very moment: nothing left to stop
            return
        load()  # what is on disk now is what counts
        if database and query:
            begin(run_file, database, query)
    elif kind == "click" and id == "rows" and isinstance(event.get("row"), int):
        looked_at = event["row"]
    elif kind == "click" and id == "back":
        looked_at = None
    elif kind == "click" and isinstance(id, str) and id.startswith(("db-", "t-", "q-")):
        try:
            numbers = [int(part) for part in id.split("-")[1:]]
            if id.startswith("q-"):
                query = queries[numbers[0]]
                say({"open": query})
            elif id.startswith("db-"):
                database = databases[numbers[0]]["file"]
            else:
                entry = databases[numbers[0]]
                # Looking at a table also says which database is meant.
                database = entry["file"]
                table = (entry["file"], entry["tables"][numbers[1]][0])
                columns_of_table = columns_of(*table)
                begin(look_at_table, *table)
        except (ValueError, IndexError):
            return  # the lists have changed since they were shown
    elif kind == "save":
        saved = os.path.realpath(str(event.get("file") or ""))
        if not saved.lower().endswith(".sql"):
            return
        load([saved])
        # The file just saved is the one being worked on: Run means that file.
        if saved in queries:
            query = saved
    else:
        return  # an event this plugin has no use for
    show_all()


def main():
    for line in sys.stdin:
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if isinstance(event, dict):
            with lock:
                handle(event)
    # The editor has closed the conversation. An answer that is on its way is still given.
    job = running
    if job:
        job["thread"].join()


if __name__ == "__main__":
    main()
