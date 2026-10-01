// Test-runner parsers against real pytest output (captured from pytest 8 on a scratch project).
import { test } from "node:test";
import assert from "node:assert/strict";

const g = globalThis as unknown as Record<string, unknown>;
g.window = g.window ?? { confirm: () => false, setTimeout, clearTimeout };
g.navigator = g.navigator ?? { platform: "MacIntel" };
g.localStorage = g.localStorage ?? { getItem: () => null, setItem: () => {}, removeItem: () => {} };
g.document = g.document ?? { createElement: () => ({ append() {}, setAttribute() {}, addEventListener() {}, classList: { add() {}, toggle() {} }, style: {} }), createElementNS: () => ({ setAttribute() {}, append() {}, classList: { add() {} } }), createTextNode: (t: string) => ({ t }), addEventListener() {} };

const { parseDiscovery, parseJunit, matchResults } = await import("../src/core/tests");

const COLLECT = `pkg/test_b.py::test_b
tests/test_a.py::test_add
tests/test_a.py::test_fail
tests/test_a.py::TestX::test_y
tests/test_a.py::TestX::test_skipped
tests/test_a.py::test_param[1]
tests/test_a.py::test_param[2]

7 tests collected in 0.02s
`;

const REPORT = `<?xml version="1.0" encoding="utf-8"?><testsuites name="pytest tests"><testsuite name="pytest" errors="0" failures="2" skipped="1" tests="7" time="0.055" timestamp="2026-10-02T01:00:17.219129+05:30" hostname="h"><testcase classname="pkg.test_b" name="test_b" time="0.001"><failure message="ValueError: boom">def test_b():
&gt;       raise ValueError("boom")
E       ValueError: boom

pkg/test_b.py:2: ValueError</failure></testcase><testcase classname="tests.test_a" name="test_add" time="0.001" /><testcase classname="tests.test_a" name="test_fail" time="0.001"><failure message="assert 1 == 2">def test_fail():
        x = {"a": 1}
&gt;       assert x["a"] == 2
E       assert 1 == 2

tests/test_a.py:8: AssertionError</failure></testcase><testcase classname="tests.test_a.TestX" name="test_y" time="0.000" /><testcase classname="tests.test_a.TestX" name="test_skipped" time="0.000"><skipped type="pytest.skip" message="not yet">/x/tests/test_a.py:14: not yet</skipped></testcase><testcase classname="tests.test_a" name="test_param[1]" time="0.001" /><testcase classname="tests.test_a" name="test_param[2]" time="0.001" /></testsuite></testsuites>`;

test("parseDiscovery reads pytest ids, classes and parametrized names; ignores the summary", () => {
  const found = parseDiscovery("pytest", COLLECT);
  assert.equal(found.length, 7);
  assert.deepEqual(found[3], { id: "tests/test_a.py::TestX::test_y", name: "test_y", file: "tests/test_a.py" });
  assert.equal(found[5].name, "test_param[1]");
  assert.ok(!found.some((f) => f.id.includes("collected")));
});

test("parseDiscovery lines format takes every non-empty line", () => {
  const found = parseDiscovery("lines", "a.spec.js::does a thing\n\nplain-id\n");
  assert.deepEqual(found, [
    { id: "a.spec.js::does a thing", name: "does a thing", file: "a.spec.js" },
    { id: "plain-id", name: "plain-id", file: "" },
  ]);
});

test("parseJunit reads passes, failures with traceback location, and skips", () => {
  const cases = parseJunit(REPORT);
  assert.equal(cases.length, 7);
  const boom = cases[0];
  assert.equal(boom.status, "failed");
  assert.match(boom.message!, /ValueError: boom/);
  assert.equal(boom.file, "pkg/test_b.py");
  assert.equal(boom.line, 2);
  const fail = cases.find((c) => c.name === "test_fail")!;
  assert.equal(fail.line, 8);
  assert.match(fail.message!, />       assert x\["a"\] == 2/); // entities decoded
  const skip = cases.find((c) => c.name === "test_skipped")!;
  assert.equal(skip.status, "skipped");
  assert.equal(skip.message, "not yet");
  assert.equal(cases.find((c) => c.name === "test_add")!.status, "passed");
});

test("matchResults maps dotted classnames back to pytest ids, including classes and params", () => {
  const discovered = parseDiscovery("pytest", COLLECT);
  const matched = matchResults(discovered, parseJunit(REPORT));
  assert.equal(matched.size, 7);
  assert.equal(matched.get("tests/test_a.py::TestX::test_y")!.status, "passed");
  assert.equal(matched.get("tests/test_a.py::TestX::test_skipped")!.status, "skipped");
  assert.equal(matched.get("tests/test_a.py::test_param[2]")!.status, "passed");
  assert.equal(matched.get("pkg/test_b.py::test_b")!.status, "failed");
});

test("matchResults falls back to name plus file suffix when classname does not reconstruct", () => {
  const discovered = [{ id: "src/mod/test_x.py::test_one", name: "test_one", file: "src/mod/test_x.py" }];
  const matched = matchResults(discovered, [{ classname: "test_x", name: "test_one", timeMs: 1, status: "passed" }]);
  assert.equal(matched.get("src/mod/test_x.py::test_one")?.status, "passed");
});
