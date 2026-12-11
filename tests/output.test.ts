import { test } from "node:test";
import assert from "node:assert/strict";
import { takeForBlock } from "../src/core/ansi";

test("output blocks: a line is never split over two blocks", () => {
  assert.equal(takeForBlock("abc\n", 10), 4, "fits: all of it");
  assert.equal(takeForBlock("abc\ndef\nghi\n", 5), 8, "does not fit: up to the first line end at or past the room");
  assert.equal(takeForBlock("abc\ndef\nghi\n", 4), 4, "the line end is exactly the last character that fits");
  assert.equal(takeForBlock("abc\ndef\n", 0), 4, "a full block still takes the rest of its open line");
  assert.equal(takeForBlock("no line end here", 3), 16, "no line end: the line stays whole");
});
