"""The parts of the Notion plugin that need no editor: reading ids, addresses and properties,
and how a request is made. No test reaches the internet: where a server is needed, it is one on
this machine. Run with: python3 notion_test.py"""

import importlib.util
import os
import socket
import sys
import threading
import time

# Python would put a compiled copy next to the plugin. Any new file in a kit's folder makes the
# shell ask again whether the kit may run.
sys.dont_write_bytecode = True

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("notion", os.path.join(here, "..", "..", "..", "..", "kits", "notion", "plugins", "notion", "notion.py"))
notion = importlib.util.module_from_spec(spec)
spec.loader.exec_module(notion)

ID = "0123456789abcdef0123456789abcdef"
DASHED = "01234567-89ab-cdef-0123-456789abcdef"
VIEW = "ffffffffffffffffffffffffffffffff"
TOKEN = "ntn_made_up_for_the_tests_0000"


def server(answer):
    """A server on this machine for one connection. `answer` gets the connection once asked."""
    listener = socket.create_server(("127.0.0.1", 0))

    def serve():
        stream, _ = listener.accept()
        stream.recv(65536)
        try:
            answer(stream)
        except OSError:
            pass  # the plugin hung up first
        stream.close()

    threading.Thread(target=serve, daemon=True).start()
    return {"api": "http://127.0.0.1:%d" % listener.getsockname()[1], "token": TOKEN, "token_from": "NOTION_TOKEN"}


def refusal(link):
    try:
        notion.ask(link, "GET", "/v1/x")
    except notion.Refused as problem:
        return problem
    raise AssertionError("it was not refused")


def an_id_is_found_in_whatever_was_pasted():
    for text in (ID, DASHED, ID.upper(), " %s " % ID, "https://www.notion.so/team/Our-Tasks-%s?v=%s" % (ID, VIEW), "https://app.notion.com/p/%s?v=%s&source=copy" % (DASHED, VIEW), "https://team.notion.site/Cafe-%s/#part" % ID, "notion.so/" + ID):
        assert notion.database_id(text) == ID, text
    # The id of a view alone is not the id of a database.
    for text in ("", "tasks", "https://www.notion.so/team?v=" + VIEW, ID[:-1], "the link"):
        assert notion.database_id(text) == "", text


def the_token_only_goes_over_a_safe_connection():
    assert notion.api_address("https://api.notion.com/") == "https://api.notion.com"
    assert notion.api_address("http://127.0.0.1:80") == "http://127.0.0.1:80"
    for address in ("http://api.notion.com", "http://127.0.0.1.example.com", "ftp://api.notion.com", "api.notion.com", "https://", "http://["):
        assert notion.api_address(address) == "", address


def only_addresses_of_notion_are_opened():
    def opened(url):
        return notion.address_to_open({"id": DASHED, "url": url})

    for url in ("https://www.notion.so/Buy-milk-" + ID, "https://notion.so/" + ID, "https://team.notion.site/x"):
        assert opened(url) == url
    # The address Notion's answers give today is not on the list; the same page is.
    assert opened("https://app.notion.com/p/Buy-milk-" + ID) == "https://www.notion.so/" + ID
    for url in (None, 7, "", "http://www.notion.so/x", "https://evil-notion.so/x", "https://notion.so.example.com/x", "https://notion.so@example.com/x", "https://example.com/?notion.so", "https://www.notion.so:8080/x", "file:///etc/passwd", "https://www.notion.so/a b", "https://example.com\\@notion.so/", "-a", "https://["):
        assert opened(url) == "", url


def the_likely_property_is_taken_among_several():
    properties = {"Archived": {"type": "checkbox"}, "Done": {"type": "checkbox"}, "Size": {"type": "select"}, "Stage": {"type": "status"}, "Made": {"type": "date"}, "Due": {"type": "date"}}
    assert notion.pick(properties, ["checkbox"], ["done"]) == "Done"
    assert notion.pick(properties, ["status", "select"], ["status"]) == "Stage"
    assert notion.pick(properties, ["date"], ["due"]) == "Due"
    assert notion.pick(properties, ["checkbox"], []) == "Archived"
    assert notion.pick(properties, ["people"], []) is None


def a_date_is_shown_without_what_nobody_reads():
    assert notion.when(None) == ""
    assert notion.when({"start": "2026-09-15", "end": None}) == "2026-09-15"
    assert notion.when({"start": "2026-09-15", "end": "2026-09-18"}) == "2026-09-15 to 2026-09-18"
    assert notion.when({"start": "2026-09-15T09:00:00.000-07:00"}) == "2026-09-15 09:00"


def a_row_with_nothing_filled_in_is_still_a_row():
    about = {"title": "Name", "checkbox": "Done", "status": "Stage", "date": "Due"}
    empty = {"Name": {"type": "title", "title": []}, "Done": {"type": "checkbox", "checkbox": False}, "Stage": {"type": "status", "status": None}, "Due": {"type": "date", "date": None}}
    page = {"object": "page", "id": DASHED, "url": "x", "properties": empty}
    assert notion.row_from(page, about) == {"id": DASHED, "title": "Untitled", "url": "x", "done": False, "note": ""}
    assert notion.row_from(dict(page, in_trash=True), about) is None
    # An id goes into the address of a request, so it must be nothing but an id.
    assert notion.row_from(dict(page, id="../users"), about) is None


def an_answer_that_drips_in_is_not_waited_for_without_end():
    def drip(stream):
        stream.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n")
        for _ in range(100):
            stream.sendall(b" ")
            time.sleep(0.1)

    before, notion.TIME_LIMIT = notion.TIME_LIMIT, 1
    try:
        began = time.monotonic()
        problem = refusal(server(drip))
        assert time.monotonic() - began < 3
        assert problem.words == "Notion gave no answer within 1 seconds." and problem.unsure
    finally:
        notion.TIME_LIMIT = before
    assert notion.TIME_LIMIT == 15


def a_redirect_is_not_followed_and_a_strange_answer_is_said():
    reached = []
    other = server(lambda stream: reached.append(1))
    problem = refusal(server(lambda stream: stream.sendall(("HTTP/1.1 302 Found\r\nLocation: %s/x\r\nContent-Length: 0\r\n\r\n" % other["api"]).encode())))
    assert "points to another address (302)" in problem.words and not reached
    assert "cannot be read" in refusal(server(lambda stream: stream.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\n<html>"))).words
    broken = refusal(server(lambda stream: None))
    assert broken.words == "The connection to Notion broke off." and broken.unsure


def every_refusal_has_its_own_words():
    def words(status, headers={}, answer={}):
        return notion.why_refused({"token_from": "NOTION_TOKEN"}, status, headers, answer).words

    assert "not allowed" in words(403, answer={"code": "restricted_resource"})
    assert "not shared with your connection" in words(404)
    assert words(429, {"Retry-After": "7"}).endswith("Try again in 7 seconds.")
    assert words(429, {"Retry-After": "soon"}).endswith("Try again in a moment.")
    assert "(503)" in words(503)
    assert words(400, answer={"message": "Done is gone"}) == 'Notion refused (400). It says: "Done is gone"'


if __name__ == "__main__":
    for test in [an_id_is_found_in_whatever_was_pasted, the_token_only_goes_over_a_safe_connection, only_addresses_of_notion_are_opened, the_likely_property_is_taken_among_several, a_date_is_shown_without_what_nobody_reads, a_row_with_nothing_filled_in_is_still_a_row, an_answer_that_drips_in_is_not_waited_for_without_end, a_redirect_is_not_followed_and_a_strange_answer_is_said, every_refusal_has_its_own_words]:
        test()
        print("ok:", test.__name__.replace("_", " "))
