// Documents model against a fake editor and no Tauri: the paths that lost or misdirected work.
import { test } from "node:test";
import assert from "node:assert/strict";

// Minimal browser globals so the model can load outside a webview.
const g = globalThis as unknown as Record<string, unknown>;
g.window = { confirm: () => false, setTimeout, clearTimeout } as unknown;
g.navigator = { platform: "MacIntel" };
g.localStorage = { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const { Documents } = await import("../src/core/documents");

function fakeEditor() {
  let text = "";
  let baseline = "";
  return {
    text: (t: string) => (text = t),
    freshState: (doc: string) => ({ doc: { toString: () => doc } }),
    captureState: () => ({ doc: { toString: () => text } }),
    swapState: (state: { doc: { toString(): string } }, base: string) => ((text = state.doc.toString()), (baseline = base)),
    getCode: () => text,
    dirty: () => text !== baseline,
    markClean: (w: string = text) => (baseline = w),
    replaceAll: (t: string) => (text = t),
    goToLine: () => {},
  };
}

test("restore creates the untitled fallback and only then persists", async () => {
  const ed = fakeEditor();
  const docs = new Documents(ed as never, () => {}, () => ".py");
  assert.equal(docs.docs().length, 0);
  const restored = await docs.restore();
  assert.equal(restored, false);
  assert.equal(docs.docs().length, 1);
  assert.equal(docs.current?.path, null);
});

test("a closed document is never autosaved, even with a pending edit", async () => {
  const ed = fakeEditor();
  const docs = new Documents(ed as never, () => {}, () => ".py");
  await docs.restore();
  const a = docs.current!;
  a.path = "/tmp/a.py";
  a.saved = "old";
  ed.text("new"); // dirty
  let closed: unknown = null;
  docs.onClosed = (d) => (closed = d);
  await docs.close(a); // confirm() is false: discard
  assert.equal(closed, a);
  assert.equal(docs.docs().includes(a), false);
  // Without Tauri any real write would throw; saveQuiet must return before reaching it.
  await docs.saveQuiet(a);
});

test("ensureOnDisk refuses conflicted and deleted documents", async () => {
  const ed = fakeEditor();
  const notes: string[] = [];
  const docs = new Documents(ed as never, (t) => notes.push(t), () => ".py");
  await docs.restore();
  const a = docs.current!;
  a.path = "/tmp/a.py";
  a.conflict = true;
  assert.equal(await docs.ensureOnDisk(a), null);
  a.conflict = false;
  a.deleted = true;
  assert.equal(await docs.ensureOnDisk(a), null);
  assert.equal(notes.length, 2);
});

test("applyRewrite refuses when the buffer moved on since the tool ran", async () => {
  const ed = fakeEditor();
  const docs = new Documents(ed as never, () => {}, () => ".py");
  await docs.restore();
  const a = docs.current!;
  a.path = "/tmp/a.py";
  ed.text("x = 1");
  ed.markClean("x = 1");
  a.saved = "x = 1";
  ed.text("x = 1\ny = 2"); // typed after the formatter was given "x = 1"
  assert.equal(docs.applyRewrite(a, "x=1\n", "x = 1"), false);
  assert.equal(ed.getCode(), "x = 1\ny = 2");
  ed.text("x = 1");
  assert.equal(docs.applyRewrite(a, "x = 1\n", "x = 1"), true);
  assert.equal(ed.getCode(), "x = 1\n");
});
