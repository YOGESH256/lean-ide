import { test } from "node:test";
import assert from "node:assert/strict";
import { frame } from "../src/core/lsp/client";

const enc = new TextEncoder();

// Splitting incoming messages is done in Rust (src-tauri/src/stream.rs) and tested there.
test("outgoing frames count the body in UTF-8 bytes", () => {
  const body = JSON.stringify({ x: "café €" });
  assert.equal(frame(body), `Content-Length: ${enc.encode(body).length}\r\n\r\n${body}`);
});

import { EditorState } from "@codemirror/state";
import { contentChanges, posToOffset } from "../src/core/lsp/features";

/** What a server does with a didChange: each edit applies to the text left by the one before it. */
function applyLikeServer(text: string, edits: ReturnType<typeof contentChanges>): string {
  for (const e of edits) {
    const doc = EditorState.create({ doc: text }).doc;
    text = text.slice(0, posToOffset(doc, e.range.start)) + e.text + text.slice(posToOffset(doc, e.range.end));
  }
  return text;
}

test("range edits rebuild the new document when applied one after another", () => {
  const before = "def add(a, b):\n    return a + b\n\nprint(add(1, 2))\n";
  const cases = [
    [{ from: 4, to: 7, insert: "sum" }],
    [{ from: 0, insert: "# top\n" }],
    [{ from: 15, to: 32 }],
    // Several cursors at once: three edits in one transaction, one of them multi-line.
    [{ from: 4, to: 7, insert: "plus" }, { from: 19, to: 25, insert: "yield\n    return" }, { from: 39, to: 42, insert: "plus" }],
    [{ from: before.length, insert: "\u{1F600} done" }],
  ];
  for (const changes of cases) {
    const state = EditorState.create({ doc: before });
    const tr = state.update({ changes });
    assert.equal(applyLikeServer(before, contentChanges(tr.changes, state.doc)), tr.state.doc.toString());
  }
});

test("positions after an astral character count UTF-16 units, as the protocol does by default", () => {
  const state = EditorState.create({ doc: "s = '\u{1F600}'\n" });
  const tr = state.update({ changes: { from: 8, insert: "!" } });
  assert.deepEqual(contentChanges(tr.changes, state.doc)[0].range.start, { line: 0, character: 8 });
});
