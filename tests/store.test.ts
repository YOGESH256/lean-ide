import { test } from "node:test";
import assert from "node:assert/strict";
import { signal, effect } from "../src/core/store";

test("effects rerun when a read signal changes, and not otherwise", () => {
  const a = signal(1);
  const b = signal(10);
  let runs = 0;
  let seen = 0;
  effect(() => {
    runs++;
    seen = a();
  });
  b.set(11);
  assert.equal(runs, 1);
  a.set(2);
  assert.equal(runs, 2);
  assert.equal(seen, 2);
  a.set(2);
  assert.equal(runs, 2);
});

test("dispose stops an effect", () => {
  const a = signal(0);
  let runs = 0;
  const stop = effect(() => {
    a();
    runs++;
  });
  stop();
  a.set(1);
  assert.equal(runs, 1);
});
