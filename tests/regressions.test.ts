// Regressions from the source review in docs/100X-IMPROVEMENT-PLAN.md, section 9.
import { test } from "node:test";
import assert from "node:assert/strict";
import { registerCommands, unregisterOwner, allCommands } from "../src/core/commands";
import { validatePack } from "../src/core/packformat";
import { files as python } from "../src/packs/python-basics/index";

test("pack commands are disposed by owner, not by display group", () => {
  registerCommands([{ id: "pack.a", title: "A", group: "Python basics", owner: "pack", run: () => {} }]);
  registerCommands([{ id: "core.x", title: "X", group: "Lean IDE", run: () => {} }]);
  unregisterOwner("pack");
  assert.equal(allCommands().some((c) => c.id === "pack.a"), false);
  assert.equal(allCommands().some((c) => c.id === "core.x"), true);
});

test("validatePack rejects a lesson regex that would throw at load time", () => {
  const broken = structuredClone(python);
  broken.lessons.lessons[0].steps[0].check = { stdoutMatches: "(" };
  const problems = validatePack(broken);
  assert.ok(problems.some((p) => p.includes("invalid regex")), problems.join("\n"));
});

test("validatePack rejects unlocks that name no feature and duplicate lesson ids", () => {
  const broken = structuredClone(python);
  broken.lessons.lessons[1].id = broken.lessons.lessons[0].id;
  broken.lessons.lessons[2].unlocks = ["nope"];
  const problems = validatePack(broken);
  assert.ok(problems.some((p) => p.includes("duplicate")));
  assert.ok(problems.some((p) => p.includes('unknown feature "nope"')));
});

import { matchesShortcut } from "../src/core/commands";

const key = (k: string, mods: Partial<KeyboardEvent> = {}) => ({ key: k, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, ...mods }) as KeyboardEvent;

test("Ctrl-Tab matches only with Ctrl held, on both platforms", () => {
  assert.equal(matchesShortcut("Ctrl-Tab", key("Tab", { ctrlKey: true }), true), true);
  assert.equal(matchesShortcut("Ctrl-Tab", key("Tab"), true), false);
  assert.equal(matchesShortcut("Ctrl-Tab", key("Tab", { ctrlKey: true }), false), true);
});

test("Mod is Command on macOS and Ctrl elsewhere; extra modifiers reject", () => {
  assert.equal(matchesShortcut("Mod-s", key("s", { metaKey: true }), true), true);
  assert.equal(matchesShortcut("Mod-s", key("s", { ctrlKey: true }), true), false);
  assert.equal(matchesShortcut("Mod-s", key("s", { ctrlKey: true }), false), true);
  assert.equal(matchesShortcut("Mod-s", key("s", { metaKey: true, shiftKey: true }), true), false);
});
