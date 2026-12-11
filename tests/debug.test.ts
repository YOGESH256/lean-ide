import { test } from "node:test";
import assert from "node:assert/strict";

// bridge.ts imports Tauri modules at the top; stub the globals it may touch at import time.
const g = globalThis as unknown as Record<string, unknown>;
g.window = g.window ?? {};
g.navigator = g.navigator ?? { platform: "MacIntel" };

const { frame } = await import("../src/core/debug/client");

const enc = new TextEncoder();

// Splitting incoming messages is done in Rust (src-tauri/src/stream.rs) and tested there.
test("outgoing frames count the body in bytes, not characters", () => {
  const body = JSON.stringify({ seq: 3, type: "event", event: "output", body: { output: "héllo — wörld ✓" } });
  assert.equal(frame(body), `Content-Length: ${enc.encode(body).length}\r\n\r\n${body}`);
});
