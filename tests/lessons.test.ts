import { test } from "node:test";
import assert from "node:assert/strict";
import { buildPack, validatePack } from "../src/core/packformat";
import { files } from "../src/packs/python-basics/index";

const pack = await buildPack(files);
const { lessons, features } = pack.lessons;

test("bundled pack passes the same validation as an external pack", () => {
  assert.deepEqual(validatePack(files), []);
});

test("first pack ships at least 10 lessons, each with steps and hints", () => {
  assert.ok(lessons.length >= 10);
  for (const l of lessons) {
    assert.ok(l.steps.length > 0, l.id);
    for (const s of l.steps) {
      assert.ok(s.hint.length > 0, `${l.id}: ${s.title}`);
      assert.ok(Object.keys(s.check).length > 0, `${l.id}: ${s.title} has no check`);
    }
  }
});

test("lesson ids are unique and every unlock names a real feature", () => {
  const ids = new Set(lessons.map((l) => l.id));
  assert.equal(ids.size, lessons.length);
  const known = new Set(features.map((f) => f.id));
  for (const l of lessons) for (const u of l.unlocks) assert.ok(known.has(u), u);
});

test("every feature is unlocked by some lesson", () => {
  const unlocked = new Set(lessons.flatMap((l) => l.unlocks));
  for (const f of features) assert.ok(unlocked.has(f.id), f.id);
});
