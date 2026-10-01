import { test } from "node:test";
import assert from "node:assert/strict";
import { fuzzyMatch } from "../src/core/fuzzy";

test("matches subsequences and rejects non-matches", () => {
  assert.ok(fuzzyMatch("rf", "Lean IDE: Run file"));
  assert.equal(fuzzyMatch("xyz", "Run file"), null);
});

test("prefers word starts and consecutive runs", () => {
  const a = fuzzyMatch("run", "Lean IDE: Run file")!.score;
  const b = fuzzyMatch("run", "Files: Open folder…  r u n")!.score;
  assert.ok(a > b);
});

test("stays under the 50 ms palette budget for 2000 candidates", () => {
  const targets = Array.from({ length: 2000 }, (_, i) => `Group ${i % 7}: Command number ${i} with some words`);
  // Best of three: a cold JIT or a busy machine must not fail the budget check.
  let best = Infinity;
  for (let i = 0; i < 3; i++) {
    const t0 = performance.now();
    for (const t of targets) fuzzyMatch("cmd wrd", t);
    best = Math.min(best, performance.now() - t0);
  }
  assert.ok(best < 50, `took ${best.toFixed(1)} ms`);
});
