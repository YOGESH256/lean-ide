import { test } from "node:test";
import assert from "node:assert/strict";
import { splitFrames, frame } from "../src/core/lsp/client";

const enc = new TextEncoder();

test("frames count the body in UTF-8 bytes", () => {
  const body = JSON.stringify({ x: "café €" });
  const f = frame(body);
  assert.match(f, new RegExp(`^Content-Length: ${enc.encode(body).length}\\r\\n\\r\\n`));
  const { messages, rest } = splitFrames(enc.encode(f));
  assert.deepEqual(messages, [body]);
  assert.equal(rest.length, 0);
});

test("two messages in one buffer, then a partial one", () => {
  const a = frame('{"a":1}');
  const b = frame('{"b":"ü"}');
  const c = frame('{"c":3}');
  const all = enc.encode(a + b + c);
  const cut = all.subarray(0, all.length - 3);
  const { messages, rest } = splitFrames(cut);
  assert.deepEqual(messages, ['{"a":1}', '{"b":"ü"}']);
  assert.equal(rest.length, enc.encode(c).length - 3);
  const done = splitFrames(new Uint8Array([...rest, ...all.subarray(all.length - 3)]));
  assert.deepEqual(done.messages, ['{"c":3}']);
});

test("a header split across chunks waits for the rest", () => {
  const f = enc.encode(frame('{"ok":true}'));
  const first = splitFrames(f.subarray(0, 9)); // "Content-L"
  assert.deepEqual(first.messages, []);
  assert.equal(first.rest.length, 9);
  const second = splitFrames(new Uint8Array([...first.rest, ...f.subarray(9)]));
  assert.deepEqual(second.messages, ['{"ok":true}']);
});

test("a multibyte body split mid-character still decodes once complete", () => {
  const f = enc.encode(frame('{"s":"日本語"}'));
  const mid = f.length - 4;
  const a = splitFrames(f.subarray(0, mid));
  assert.deepEqual(a.messages, []);
  const b = splitFrames(new Uint8Array([...a.rest, ...f.subarray(mid)]));
  assert.deepEqual(b.messages, ['{"s":"日本語"}']);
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
