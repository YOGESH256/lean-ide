import { test } from "node:test";
import assert from "node:assert/strict";

// bridge.ts imports Tauri modules at the top; stub the globals it may touch at import time.
const g = globalThis as unknown as Record<string, unknown>;
g.window = g.window ?? {};
g.navigator = g.navigator ?? { platform: "MacIntel" };

const { splitFrames, frame } = await import("../src/core/debug/client");

const enc = new TextEncoder();

test("splitFrames returns complete bodies and keeps the partial tail", () => {
  const a = frame(JSON.stringify({ seq: 1, type: "event", event: "initialized" }));
  const b = frame(JSON.stringify({ seq: 2, type: "response", request_seq: 1, success: true }));
  const bytes = enc.encode(a + b);
  const cut = bytes.length - 7;
  const first = splitFrames(bytes.subarray(0, cut));
  assert.equal(first.frames.length, 1);
  assert.deepEqual(JSON.parse(first.frames[0]).event, "initialized");
  const second = splitFrames(new Uint8Array([...first.rest, ...bytes.subarray(cut)]));
  assert.equal(second.frames.length, 1);
  assert.equal(JSON.parse(second.frames[0]).request_seq, 1);
  assert.equal(second.rest.length, 0);
});

test("splitFrames counts bytes, not characters", () => {
  const body = JSON.stringify({ seq: 3, type: "event", event: "output", body: { output: "héllo — wörld ✓" } });
  const bytes = enc.encode(frame(body) + frame(body));
  const { frames, rest } = splitFrames(bytes);
  assert.equal(frames.length, 2);
  assert.equal(JSON.parse(frames[1]).body.output, "héllo — wörld ✓");
  assert.equal(rest.length, 0);
});

test("splitFrames skips a malformed header instead of stalling", () => {
  const bad = enc.encode("Garbage: x\r\n\r\n");
  const good = enc.encode(frame(JSON.stringify({ seq: 4, type: "event", event: "exited" })));
  const { frames } = splitFrames(new Uint8Array([...bad, ...good]));
  assert.equal(frames.length, 1);
  assert.equal(JSON.parse(frames[0]).event, "exited");
});
