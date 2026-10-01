import { test } from "node:test";
import assert from "node:assert/strict";
import { buildPack } from "../src/core/packformat";
import { files } from "../src/packs/python-basics/index";

const pack = await buildPack(files);
const diagnostics = pack.diagnostics;

const tb = (kind: string, msg: string, line = 3) =>
  `Traceback (most recent call last):\n  File "/tmp/scratch.py", line ${line}, in <module>\n    x = y\n${kind}: ${msg}\n`;

test("parses class, message and user line from a traceback", () => {
  const e = diagnostics.parse(tb("NameError", "name 'y' is not defined"))!;
  assert.equal(e.kind, "NameError");
  assert.equal(e.line, 3);
  assert.match(diagnostics.explain(e).summary, /'y'/);
});

test("parses SyntaxError format (no traceback header)", () => {
  const e = diagnostics.parse('  File "/tmp/a.py", line 2\n    print("hi"\n              ^\nSyntaxError: \'(\' was never closed\n')!;
  assert.equal(e.kind, "SyntaxError");
  assert.equal(e.line, 2);
});

test("ignores interpreter frames when picking the line", () => {
  const raw = `Traceback (most recent call last):\n  File "/tmp/a.py", line 7, in <module>\n    json.loads(s)\n  File "/usr/lib/python3.13/json/__init__.py", line 346, in loads\n    return _default_decoder.decode(s)\nValueError: bad\n`;
  assert.equal(diagnostics.parse(raw)!.line, 7);
});

test("every common error class has a written explanation", () => {
  for (const kind of ["SyntaxError", "IndentationError", "NameError", "TypeError", "ValueError", "ZeroDivisionError", "IndexError", "KeyError", "AttributeError", "ModuleNotFoundError", "FileNotFoundError", "RecursionError"]) {
    const exp = diagnostics.explain({ kind, message: "'x'", line: 1, raw: "" });
    assert.ok(exp.summary.length > 10 && exp.why.length > 20 && exp.fix.length > 10, kind);
  }
});

test("returns null for empty stderr", () => {
  assert.equal(diagnostics.parse("   \n"), null);
});
