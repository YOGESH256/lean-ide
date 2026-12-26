"""The tasks of one Notion database, as a plugin for the Lean editor.

A plugin is an ordinary program. It never draws anything. It reads one JSON message per line
from its input (what the person did) and writes one JSON message per line to its output (what
to show). The editor does the drawing.

This plugin fills one block: how many tasks there are, a line to filter them, and the tasks.
A tick is sent to Notion, and is shown once Notion has said yes. A click on a title opens the
page in the browser.

The token is a secret: whoever has it can read what the connection can read. It is taken from
the environment or from a file, goes to Notion with each request, and goes nowhere else. The
places that take care of that are marked "Secret:".
"""

import http.client
import json
import os
import re
import ssl
import subprocess
import sys
import threading
import urllib.error
import urllib.parse
import urllib.request

VERSION = "2026-12-01"  # the version of Notion's API this was written against
TIME_LIMIT = 15  # seconds one request may take, from start to end
MOST_ROWS = 500  # more tasks than this are not read
PAGE_SIZE = 100  # the most Notion gives in one answer
MOST_PAGES = 50  # answers may hold fewer rows than asked for; this many are read at the most
LARGEST_ANSWER = 20 * 1024 * 1024  # in bytes; a longer answer is not read
LONGEST_TITLE = 300  # letters; a longer title is cut
LONGEST_NOTE = 80  # the same for a status

lock = threading.RLock()  # the reader of messages and the workers never speak at once
secrets = set()  # every token used so far, so that `say` can keep them out
data = ""  # this plugin's own folder; the editor names it at the start

setup = []  # what is still to be set up, in lines of text; empty when all is there
connection = None  # {"api", "token", "token_from"}: what the last look was made with
wanted = ""  # the id of the database
source = None  # what the rows are from; see `read_source`
rows = []  # [{"id", "title", "url", "done", "note"}]
more = False  # there are more rows in Notion than were read
looks = 0  # the number of the newest look; the answers to older ones are dropped
looking = False
moment = 0  # counts looks and saved ticks, to tell which came first
saving = {}  # page id: the thread that is changing its checkbox
confirmed = {}  # page id: (moment, done) for the ticks Notion has said yes to
only = ""  # the filter
trouble = ""


# ---------------------------------------------------------------- speaking to the editor


def without_secrets(text):
    for secret in secrets:
        text = text.replace(secret, "(token)")
    return text


def say(message):
    """Sends one message to the editor: one line of JSON."""
    # Secret: no text here is made from the token. But an answer from a server could repeat
    # it, so whatever leaves this program goes through here and is looked through once more.
    line = without_secrets(json.dumps(message, ensure_ascii=False))
    sys.stdout.buffer.write(line.encode("utf-8", "replace") + b"\n")
    sys.stdout.buffer.flush()


def fell_over(kind, *_):
    # Secret: Python's own report of a mistake prints values, and one could be the token. Only
    # the name of the mistake is written.
    sys.stderr.write("notion.py stopped on a mistake of its own: %s\n" % kind.__name__)


def shortened(text, longest):
    text = " ".join(str(text).split())
    return text if len(text) <= longest else text[: longest - 1] + "…"


def count_of(number, word):
    return "%d %s%s" % (number, word, "" if number == 1 else "s")


# ---------------------------------------------------------------- the settings


def database_id(text):
    """The id in what was written down: the id itself, or a link to the database."""
    # A link looks like https://www.notion.so/team/Tasks-<id>?v=<id of a view>. What follows
    # the question mark must go first: a view is not a database.
    path = re.split(r"[?#]", str(text).strip())[0].rstrip("/")
    found = re.search(r"[0-9a-f]{32}$", path.split("/")[-1].replace("-", "").lower())
    return found.group() if found else ""


def is_id(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{32}", value.replace("-", "").lower()) is not None


def api_address(text):
    """The address of the API without a slash at its end, or "" when it may not be used."""
    address = text.strip().rstrip("/")
    try:
        parts = urllib.parse.urlsplit(address)
        host = parts.hostname
    except ValueError:
        return ""
    # Secret: over plain http anyone on the way could read the token. That is only good enough
    # for a server on this very machine, which is what the tests use.
    if host and (parts.scheme == "https" or (parts.scheme == "http" and host in ("127.0.0.1", "localhost", "::1"))):
        return address
    return ""


def tilde(path):
    user = os.path.expanduser("~")
    return "~" + path[len(user):] if path.startswith(user + os.sep) else path


def first_line(path):
    with open(path, encoding="utf-8-sig", errors="replace") as file:
        return file.readline(4096).strip()


def read_settings():
    """Finds the token and the database: (connection, database id, what is still to be done)."""
    steps = []
    token_file = os.path.join(data, "token") if data else ""
    config_file = os.path.join(data, "config.json") if data else ""

    token, token_from = os.environ.get("NOTION_TOKEN", "").strip(), "NOTION_TOKEN"
    if not token and token_file:
        token_from = tilde(token_file)
        try:
            token = first_line(token_file)
        except FileNotFoundError:
            pass
        except OSError:
            steps.append("The file %s is there but cannot be read." % token_from)
    if not token:
        steps += [
            "The token is missing. It is Notion's key for this block:",
            "1. In the browser, open https://app.notion.com/developers/connections and choose New connection. (Only an owner of the workspace can.)",
            "2. Give it a name, choose API token, and create it.",
            "3. On its Configuration tab, let it read content and update content. Copy the API token.",
        ]
        if token_file:
            steps.append("4. Put the token on the first line of the file %s (or in the environment variable NOTION_TOKEN)." % tilde(token_file))
        else:
            steps.append("4. Put the token in the environment variable NOTION_TOKEN.")
    elif not re.fullmatch(r"[A-Za-z0-9._~+/=-]{20,500}", token):
        # Secret: what is there may be half a token, so it is not repeated.
        steps.append("What is in %s does not look like a token. A token is one long word of letters and digits, usually starting with ntn_." % token_from)

    written, database_from = os.environ.get("NOTION_DATABASE", "").strip(), "NOTION_DATABASE"
    if not written and config_file:
        database_from = tilde(config_file)
        try:
            with open(config_file, encoding="utf-8-sig") as file:
                config = json.load(file)
            written = config.get("database") if isinstance(config, dict) else None
            written = written.strip() if isinstance(written, str) else ""
        except FileNotFoundError:
            pass
        except (OSError, ValueError):
            steps.append('The file %s cannot be read. It should hold: { "database": "..." }' % database_from)
    database = database_id(written)
    if not written:
        steps += [
            "The database is missing. To say which one to show:",
            "1. In Notion, open the database as a page of its own. In its ••• menu choose Connections, then Add connection, and pick your connection.",
            "2. Copy the link to the database.",
        ]
        if config_file:
            steps.append('3. Put the link into the file %s, like this: { "database": "the link" } (or in the environment variable NOTION_DATABASE).' % tilde(config_file))
        else:
            steps.append("3. Put the link in the environment variable NOTION_DATABASE.")
    elif not database:
        steps.append("What is in %s is not a link to a Notion database, nor its id. The id is the 32 letters and digits near the end of the link." % database_from)

    api = api_address(os.environ.get("NOTION_API") or "https://api.notion.com")
    if not api:
        steps.append("The address in NOTION_API must begin with https:// (http:// is only for this machine).")
    if steps:
        return None, database, steps + ["Then press Look again."]
    secrets.add(token)
    return {"api": api, "token": token, "token_from": token_from}, database, []


# ---------------------------------------------------------------- asking Notion


class Refused(Exception):
    """Notion did not do what it was asked. `unsure`: it may have done it all the same."""

    def __init__(self, words, unsure=False):
        super().__init__(words)
        self.words = words
        self.unsure = unsure


class NoRedirects(urllib.request.HTTPRedirectHandler):
    # Secret: Python would follow a redirect to any address and send the token along.
    def redirect_request(self, *_):
        return None


def certificates():
    """What an https address is checked against."""
    context = ssl.create_default_context()
    # The Python from python.org knows no certificates until a script of its own is run. A Mac
    # has them in this file. The check itself is never turned off.
    if not context.get_ca_certs() and os.path.isfile("/etc/ssl/cert.pem"):
        context.load_verify_locations("/etc/ssl/cert.pem")
    return context


def exchange(link, method, path, body):
    """One request and its answer: (status, headers, bytes)."""
    request = urllib.request.Request(link["api"] + path, method=method, data=None if body is None else json.dumps(body).encode())
    request.add_header("Authorization", "Bearer " + link["token"])
    request.add_header("Notion-Version", VERSION)
    request.add_header("Content-Type", "application/json")
    if link["api"].startswith("https:"):
        opener = urllib.request.build_opener(NoRedirects, urllib.request.HTTPSHandler(context=certificates()))
    else:
        # A server on this machine is spoken to directly, never through a proxy.
        opener = urllib.request.build_opener(NoRedirects, urllib.request.ProxyHandler({}))
    try:
        with opener.open(request, timeout=TIME_LIMIT) as answer:
            return answer.status, answer.headers, answer.read(LARGEST_ANSWER + 1)
    except urllib.error.HTTPError as answer:
        with answer:
            return answer.code, answer.headers, answer.read(LARGEST_ANSWER + 1)


def ask(link, method, path, body=None):
    """Asks Notion and gives its answer, read from JSON. Anything else is a Refused."""
    got = {}
    over = threading.Event()

    def worker():
        try:
            got["answer"] = exchange(link, method, path, body)
        except Exception as problem:  # told in plain words below
            got["problem"] = problem
        over.set()

    # The limit Python offers is for each piece of an answer: a server that sends one letter a
    # second would never reach it, and looking up a name has none. So the asking is done
    # beside this thread, which waits only so long for the whole of it.
    threading.Thread(target=worker, daemon=True).start()
    if not over.wait(TIME_LIMIT):
        raise Refused(no_answer(), unsure=True)
    if "problem" in got:
        raise why_unreached(got["problem"])
    status, headers, raw = got["answer"]
    if len(raw) > LARGEST_ANSWER:
        raise Refused("Notion's answer is too long to be read here.", unsure=True)
    try:
        answer = json.loads(raw)
    except ValueError:
        answer = None
    if status != 200:
        raise why_refused(link, status, headers, answer if isinstance(answer, dict) else {})
    if not isinstance(answer, dict):
        raise Refused("The answer is not from Notion: it cannot be read.", unsure=True)
    return answer


def no_answer():
    return "Notion gave no answer within %d seconds." % TIME_LIMIT


def why_unreached(problem):
    # Secret: the text of a mistake may hold the request, so only its kind is looked at.
    reason = getattr(problem, "reason", problem)
    if isinstance(reason, TimeoutError) or "timed out" in str(reason):  # (Python 3.9 has a kind of its own for it)
        return Refused(no_answer(), unsure=True)
    if isinstance(reason, ssl.SSLError):
        return Refused("The connection to Notion is not safe: its certificate could not be checked. Nothing was sent.")
    if isinstance(problem, urllib.error.URLError):
        return Refused("Notion cannot be reached. Is this machine online?")
    if isinstance(problem, (OSError, http.client.HTTPException)):
        return Refused("The connection to Notion broke off.", unsure=True)
    return Refused("The request could not be made (%s)." % type(problem).__name__, unsure=True)


def why_refused(link, status, headers, answer):
    """An answer that says no, in plain words."""
    code = answer.get("code")
    if status == 401:
        return Refused("Notion does not accept the token (401). It may be mistyped, expired or replaced by a newer one. It was read from %s." % link["token_from"])
    if status == 403 and code in (None, "restricted_resource"):
        return Refused("The connection is not allowed to do this (403). On its Configuration tab in Notion, let it read content and update content.")
    if status == 404:
        return Refused("Notion does not find it, or it is not shared with your connection (404). In Notion, open the database, and in its ••• menu under Connections add your connection.")
    if status in (429, 529):
        wait = (headers.get("Retry-After") or "").strip()
        again = "Try again in %s." % count_of(int(wait), "second") if re.fullmatch(r"[0-9]{1,6}", wait) else "Try again in a moment."
        return Refused(("Too many requests: Notion asks to wait (429). " if status == 429 else "Notion has too much to do right now (529). ") + again)
    if status >= 500:
        return Refused("Notion has trouble of its own (%d). Try again in a while." % status, unsure=True)
    if 300 <= status < 400:
        return Refused("The answer points to another address (%d). It was not followed, so that the token stays with Notion." % status)
    message = answer.get("message")
    said = ' It says: "%s"' % shortened(message, 300) if isinstance(message, str) and message else ""
    return Refused("Notion refused (%d).%s" % (status, said))


# ---------------------------------------------------------------- reading Notion's answers


def plain(pieces):
    """A text of Notion's comes in pieces, each with its own look. This is only its letters."""
    return "".join(piece.get("plain_text") or "" for piece in pieces or [])


def pick(properties, kinds, likely):
    """The name of the property to use: of the first kind there is, a likely name before others."""
    for kind in kinds:
        names = sorted(name for name, about in properties.items() if about.get("type") == kind)
        for name in likely:
            for candidate in names:
                if candidate.strip().lower() == name:
                    return candidate
        if names:
            return names[0]
    return None


def read_source(link, database):
    """What has to be known before the rows can be asked for.

    A database holds one or more "data sources"; the rows, and the properties they have,
    belong to a data source.
    """
    about = ask(link, "GET", "/v1/databases/" + database)
    sources = [entry for entry in about.get("data_sources") or [] if is_id(entry.get("id"))]
    if not sources:
        raise Refused("This database shows no rows of its own. If it is a linked view, share the original database and use its link.")
    schema = ask(link, "GET", "/v1/data_sources/" + sources[0]["id"])
    properties = schema.get("properties") or {}
    return {
        "database": database,
        "id": sources[0]["id"],
        "name": shortened(plain(about.get("title")) or sources[0].get("name") or "Untitled", LONGEST_NOTE),
        "others": len(sources) - 1,
        "title": pick(properties, ["title"], []),
        "checkbox": pick(properties, ["checkbox"], ["done", "complete", "completed", "finished"]),
        "status": pick(properties, ["status", "select"], ["status", "state", "stage"]),
        "date": pick(properties, ["date"], ["due", "due date", "deadline", "date"]),
    }


def when(date):
    """A date as Notion writes it, made easier to read: 2026-09-15T09:00:00-07:00 loses its tail."""
    def short(text):
        return str(text)[:16].replace("T", " ")

    if not date or not date.get("start"):
        return ""
    return short(date["start"]) + (" to " + short(date["end"]) if date.get("end") else "")


def row_from(page, about):
    """What is shown of one page, or None for something that is not a page to show."""
    if page.get("object") != "page" or not is_id(page.get("id")) or page.get("in_trash"):
        return None
    properties = page.get("properties") or {}

    def value(which):
        found = properties.get(about[which]) if about[which] else None
        return found.get(found.get("type")) if found else None

    status = value("status")
    notes = [shortened(status["name"], LONGEST_NOTE) if status and status.get("name") else "", when(value("date"))]
    done = value("checkbox")
    return {
        "id": page["id"],
        "title": shortened(plain(value("title")), LONGEST_TITLE) or "Untitled",
        "url": page.get("url"),
        "done": done if isinstance(done, bool) else None,
        "note": "  ·  ".join(note for note in notes if note),
    }


def read_rows(link, about, given_up=lambda: False):
    """The rows, one answer after the other: (rows, whether there are more)."""
    # Without being asked by name, this version of the API gives nothing but the titles.
    names = [about[which] for which in ("title", "checkbox", "status", "date") if about[which]]
    path = "/v1/data_sources/%s/query?%s" % (about["id"], urllib.parse.urlencode([("filter_properties", name) for name in names], quote_via=urllib.parse.quote))
    found, cursor = [], None
    for _ in range(MOST_PAGES):
        body = {"page_size": PAGE_SIZE, "result_type": "page"}
        if cursor:
            body["start_cursor"] = cursor
        answer = ask(link, "POST", path, body)
        found += [row for row in (row_from(page, about) for page in answer.get("results") or []) if row]
        cursor = answer.get("next_cursor")
        if not answer.get("has_more"):
            return found[:MOST_ROWS], len(found) > MOST_ROWS
        if len(found) >= MOST_ROWS or not cursor or given_up():
            break
    return found[:MOST_ROWS], True


def address_to_open(row):
    """The address of a page for the browser, or "" when it is not one of Notion's."""
    url = row["url"] if isinstance(row["url"], str) else ""
    try:
        parts = urllib.parse.urlsplit(url)
        host = (parts.hostname or "").lower()
        plain_https = parts.scheme == "https" and parts.port is None and parts.username is None
    except ValueError:
        return ""
    if not plain_https or re.search(r"[\s\\\x00-\x1f\x7f]", url):
        return ""
    # The dot matters: "evil-notion.so" ends in "notion.so" too.
    if host in ("notion.so", "notion.site") or host.endswith((".notion.so", ".notion.site")):
        return url
    # Since July 2026 Notion's answers name app.notion.com. Only addresses of notion.so and
    # notion.site are opened from here, and a page is also found there, by its id.
    if host == "app.notion.com":
        return "https://www.notion.so/" + row["id"].replace("-", "").lower()
    return ""


# ---------------------------------------------------------------- the work beside the reading


def in_words(work, *arguments):
    """Does the work; gives (what came of it, None) or (None, the Refused)."""
    try:
        return work(*arguments), None
    except Refused as problem:
        return None, problem
    except Exception:
        # The answer was JSON, but not in the shape Notion describes. Whatever tripped over it,
        # the block must say so: left alone, it would show "Looking…" for ever.
        return None, Refused("Notion's answer is not in the form this block knows.", unsure=True)


def look():
    """Reads the settings and the rows anew. The answer comes later; see `worker`."""
    global setup, connection, wanted, source, rows, more, looks, looking, moment
    looks += 1  # whatever is still on its way for an older look is dropped
    connection, database, setup = read_settings()
    if setup or database != wanted:
        source, rows, more = None, [], False  # rows of another database must not stay
    wanted = database
    looking = not setup
    if setup:
        return
    moment += 1
    number, began, link = looks, moment, connection

    def read():
        about = read_source(link, database)
        if number != looks:
            return None
        return (about,) + read_rows(link, about, lambda: number != looks)

    def worker():
        global source, rows, more, looking, trouble
        found, problem = in_words(read)
        with lock:
            if number != looks:
                return
            looking = False
            if problem:
                trouble = problem.words + (" The list is the one from before." if rows else "")
            else:
                source, rows, more = found
                # A tick that was saved while this look was under way may be missing from it.
                for row in rows:
                    at, done = confirmed.get(row["id"], (0, None))
                    if at > began and row["done"] is not None:
                        row["done"] = done
                confirmed.clear()
            show()

    threading.Thread(target=worker, daemon=True).start()


def tick(page, done):
    """Changes the checkbox of a page in Notion. The row follows only when Notion says yes."""
    row = next((row for row in rows if row["id"] == page), None)
    if not row or row["done"] is None or page in saving or not connection:
        return
    link, name, title = connection, source["checkbox"], row["title"]

    def save():
        answer = ask(link, "PATCH", "/v1/pages/" + page, {"properties": {name: {"checkbox": done}}})
        # The answer holds the page as it is now, or only its id.
        now = ((answer.get("properties") or {}).get(name) or {}).get("checkbox")
        return now if isinstance(now, bool) else done

    def worker():
        global moment, trouble
        now, problem = in_words(save)
        with lock:
            del saving[page]
            if problem:
                trouble = "“%s” %s %s" % (shortened(title, 60), "may not have been changed; Look again shows how it is." if problem.unsure else "was not changed.", problem.words)
            else:
                moment += 1
                confirmed[page] = (moment, now)
                # Looked for again: the list may have been read anew in the meantime.
                for row in rows:
                    if row["id"] == page:
                        row["done"] = now
            show()

    saving[page] = threading.Thread(target=worker, daemon=True)
    saving[page].start()


def open_page(page):
    global trouble
    row = next((row for row in rows if row["id"] == page), None)
    if not row:
        return
    address = address_to_open(row)
    if not address:
        trouble = "This page's address is not one of Notion's, so it was not opened."
        return
    # Secret: a program started from here gets the environment, but not the token in it.
    environment = {name: value for name, value in os.environ.items() if name != "NOTION_TOKEN"}
    try:
        # A list of words, not a line for a shell: nothing in the address can be a command. Its
        # output is thrown away, because this program's output is the talk with the editor.
        started = subprocess.Popen(["open" if sys.platform == "darwin" else "xdg-open", address], env=environment, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        threading.Thread(target=started.wait, daemon=True).start()  # so that it is tidied away when it ends
    except OSError:
        trouble = "The browser could not be started."


# ---------------------------------------------------------------- what the block shows


def show():
    if setup:
        say({"show": [{"button": "Look again", "id": "look"}, {"list": [{"text": line} for line in setup]}]})
        say({"status": "Notion is not set up yet"})
        return
    shown = [row for row in rows if only.casefold() in row["title"].casefold()]
    shapes = [{"row": [{"input": "Only titles with…", "id": "filter"}, {"button": "Look again", "id": "look"}]}]
    counted = ""
    if source:
        counted = "the first %s" % count_of(len(rows), "task") if more else count_of(len(rows), "task")
        line = "%s in %s" % (counted[:1].upper() + counted[1:], source["name"])
        if more:
            line += "; there are more in Notion"
        shapes.append({"text": line})
        if only:
            shapes.append({"text": "%d of them with “%s” in the title" % (len(shown), shortened(only, 60)), "quiet": True})
        if source["checkbox"]:
            # A database may have several checkboxes. Which one a tick changes is never a guess.
            shapes.append({"text": "A tick changes “%s” in Notion." % shortened(source["checkbox"], 60), "quiet": True})
        if source["others"]:
            shapes.append({"text": "This database has %s more; only the first is shown." % count_of(source["others"], "data source"), "quiet": True})
    if looking:
        shapes.append({"text": "Looking…", "quiet": True})
    if trouble:
        shapes.append({"text": trouble})
    items = []
    for row in shown:
        # A click anywhere on a checkbox's label ticks it, so the title is not its label.
        title = {"item": row["title"], "id": "open-" + row["id"]}
        items.append({"row": [{"checkbox": "", "id": "done-" + row["id"], "done": row["done"]}, title]} if row["done"] is not None else title)
        # Under the title and not beside it: a long title would push it out of the block.
        note = "  ·  ".join(part for part in (row["note"], "Saving…" if row["id"] in saving else "") if part)
        if note:
            items.append({"text": "        " + note, "quiet": True})
    if items:
        shapes.append({"list": items})
    say({"show": shapes})
    say({"status": trouble or counted})


# ---------------------------------------------------------------- what the person did


def handle(event):
    global data, only, trouble
    kind, id = event.get("event"), event.get("id")
    if kind == "start":
        data = event.get("data") or ""
        look()
    elif kind == "input" and id == "filter":
        only = str(event.get("text") or "").strip()
    elif kind == "click" and id == "look":
        trouble = ""
        only = str((event.get("inputs") or {}).get("filter", only) or "").strip()
        look()
    elif kind == "click" and isinstance(id, str) and id.startswith("open-"):
        trouble = ""
        open_page(id[len("open-"):])
    elif kind == "check" and isinstance(id, str) and id.startswith("done-"):
        # The window has drawn the tick already. The `show` below takes it back until Notion
        # has said yes.
        trouble = ""
        tick(id[len("done-"):], event.get("done") is True)
    else:
        return  # an event this plugin has no use for
    show()


def main():
    sys.excepthook = fell_over
    threading.excepthook = lambda about: fell_over(about.exc_type)
    for line in sys.stdin:
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if isinstance(event, dict):
            with lock:
                handle(event)
    # The editor has closed the conversation. A tick that is on its way still gets there; a
    # look is of no use to anyone any more, so the program ends without waiting for it.
    with lock:
        last = list(saving.values())
    for thread in last:
        thread.join(TIME_LIMIT + 1)
    with lock:
        os._exit(0)


if __name__ == "__main__":
    main()
