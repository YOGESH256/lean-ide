// Packs against their real runtimes: every lesson step has a solution that passes its check, real
// error output parses to the right class and line, and the stdin syntax check flags the right
// line. Skipped per pack when its runtime is not installed, so the suite still runs anywhere.
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { buildPack, validatePack, type PackFiles } from "../src/core/packformat";
import { fillArgv } from "../src/core/tooling";
import type { LessonCheck, Pack } from "../src/core/types";

const here = dirname(fileURLToPath(import.meta.url));
const readPack = (dir: string): PackFiles => {
  const read = (n: string) => JSON.parse(readFileSync(join(here, "..", dir, n), "utf8"));
  return { pack: read("pack.json"), lessons: read("lessons.json"), errors: read("errors.json") };
};

const which = (program: string): string | null => {
  const r = spawnSync(process.platform === "win32" ? "where" : "which", [program], { encoding: "utf8" });
  return r.status === 0 ? r.stdout.split(/\r?\n/)[0].trim() : null;
};

interface Ran {
  exitCode: number | null;
  stdout: string;
  stderr: string;
}

function run(argv: string[], cwd: string, stdin?: string): Ran {
  const r = spawnSync(argv[0], argv.slice(1), { cwd, input: stdin, encoding: "utf8", timeout: 30_000 });
  return { exitCode: r.error ? null : r.status, stdout: r.stdout ?? "", stderr: r.stderr ?? "" };
}

/** Same rule as Lessons.evaluate in src/core/lessons.ts. */
function passes(check: LessonCheck, r: Ran, code: string): boolean {
  if (check.stdoutMatches || check.noError) {
    if (r.exitCode !== 0 && !check.allowError) return false;
    if (check.stdoutMatches && !check.stdoutMatches.test(r.stdout)) return false;
    return !check.codeMatches || check.codeMatches.test(code);
  }
  return !check.codeMatches || check.codeMatches.test(code);
}

interface ErrorCase {
  name: string;
  code: string;
  kind: string;
  line: number | null;
  /** The pack must have a written explanation for this class (not the fallback). */
  explained?: boolean;
}

interface Suite {
  dir: string;
  ext: string;
  /** Program that must exist for the suite to run; also what `{env}` resolves to. */
  program: string;
  /** Per lesson id, the code for each step; null means the starter code must pass unchanged. */
  solutions: Record<string, (string | null)[]>;
  errors: ErrorCase[];
  syntax: { good: string; bad: string; badLine: number };
}

function suite(title: string, s: Suite): void {
  const files = readPack(s.dir);
  const program = which(s.program);
  const skip = program ? false : `${s.program} is not installed`;
  let pack: Pack;
  const work = mkdtempSync(join(tmpdir(), "lean-pack-"));
  const file = join(work, `scratch${s.ext}`);
  const ctx = { env: program, envHome: null, root: null, file };
  const exec = (code: string): Ran => {
    writeFileSync(file, code);
    return run(fillArgv(pack.runtime.command, ctx), work);
  };

  test(`${title}: pack files are valid`, async () => {
    assert.deepEqual(validatePack(files), []);
    pack = await buildPack(files);
  });

  test(`${title}: every lesson step can be solved and its starter code runs`, { skip }, () => {
    for (const lesson of pack.lessons.lessons) {
      const solutions = s.solutions[lesson.id];
      assert.ok(solutions, `no solution written for lesson ${lesson.id}`);
      assert.equal(solutions.length, lesson.steps.length, `${lesson.id}: one solution per step`);
      let carried = "";
      lesson.steps.forEach((step, i) => {
        const code = solutions[i] ?? step.starterCode ?? carried;
        const r = exec(code);
        assert.ok(passes(step.check, r, code), `${lesson.id} step ${i + 1} "${step.title}" exit ${r.exitCode}\nstdout: ${r.stdout}\nstderr: ${r.stderr.slice(-400)}`);
        carried = code;
      });
    }
  });

  test(`${title}: real error output parses to the class and the line in the learner's file`, { skip }, () => {
    for (const c of s.errors) {
      const r = exec(c.code);
      const e = pack.diagnostics.parse(r.stderr);
      const where = `${c.name}\nstderr: ${r.stderr.trim().split("\n").slice(-6).join(" | ")}`;
      assert.ok(e, where);
      assert.equal(e.kind, c.kind, where);
      assert.equal(e.line, c.line, where);
      if (c.explained !== undefined) assert.equal(e.kind in files.errors.explanations, c.explained, where);
      const said = pack.diagnostics.explain(e);
      assert.ok(said.summary && said.why && said.fix, where);
    }
  });

  test(`${title}: the syntax check passes clean code and flags the broken line`, { skip }, () => {
    const argv = fillArgv(pack.runtime.syntaxCheck!, ctx);
    assert.equal(run(argv, work, s.syntax.good).stdout.trim(), "[]");
    const issues = JSON.parse(run(argv, work, s.syntax.bad).stdout) as { line: number }[];
    assert.equal(issues.length, 1);
    assert.equal(issues[0].line, s.syntax.badLine);
  });
}

suite("python-basics", {
  dir: "src/packs/python-basics",
  ext: ".py",
  program: process.platform === "win32" ? "python" : "python3",
  solutions: {
    "01-print": [null, 'print("Hi there")\n', 'print("Hi")\nprint("there")\n'],
    "02-variables": [null, 'name = "Ada"\nage = 12\nprint(name)\nprint(age + 1)\n'],
    "03-input": [null, 'print("Age: " + str(12))\n', 'name = "Ada"\nage = 12\nprint(f"{name} is {age}")\n'],
    "04-if": [null, 'temperature = 10\nif temperature > 25:\n    print("Hot")\nelse:\n    print("Cool")\n', null],
    "05-lists": [null, 'fruits = ["apple", "pear", "plum"]\nprint(fruits[2])\n', 'fruits = ["apple", "pear", "plum"]\nfruits.append("fig")\nprint(len(fruits))\n'],
    "06-loops": [null, "for n in range(1, 6):\n    print(n)\n", "n = 3\nwhile n > 0:\n    print(n)\n    n = n - 1\n"],
    "07-functions": [null, 'def greet(name):\n    print(f"Hello, {name}!")\n\ngreet("Ada")\ngreet("Alan")\n', null],
    "08-dicts": [null, 'ages = {"Ada": 36, "Alan": 41}\nages["Grace"] = 85\nprint(ages["Grace"])\n'],
    "09-errors": [
      'text = "abc"\ntry:\n    number = int(text)\n    print(number)\nexcept ValueError:\n    print("Not a number")\n',
      "def safe_divide(a, b):\n    if b == 0:\n        return None\n    return a / b\n\nprint(safe_divide(1, 0))\n",
    ],
    "10-project": [
      'prices = {"apple": 1.5, "bread": 3.0, "milk": 5.0}\ntotal = 0\nfor p in prices.values():\n    total += p\nprint(f"Total: {total}")\n',
      'prices = {"apple": 1.5, "bread": 3.0, "milk": 5.0}\ndef total_of(prices):\n    total = 0\n    for p in prices.values():\n        total += p\n    return total\nprint(f"Total: {total_of(prices)}")\n',
      null,
    ],
  },
  errors: [
    { name: "NameError", code: "x = 1\nprint(y)\n", kind: "NameError", line: 2, explained: true },
    { name: "TypeError", code: 'print("Age: " + 12)\n', kind: "TypeError", line: 1, explained: true },
    { name: "ZeroDivisionError inside a function", code: "def f(a):\n    return a / 0\n\nprint(f(1))\n", kind: "ZeroDivisionError", line: 2, explained: true },
    { name: "SyntaxError", code: 'print("a")\nprint("hi"\n', kind: "SyntaxError", line: 2, explained: true },
    { name: "IndentationError", code: "if True:\nprint(1)\n", kind: "IndentationError", line: 2, explained: true },
    { name: "IndexError", code: "a = [1]\nprint(a[5])\n", kind: "IndexError", line: 2, explained: true },
    { name: "KeyError", code: 'd = {}\nprint(d["x"])\n', kind: "KeyError", line: 2, explained: true },
    { name: "ModuleNotFoundError", code: "import nosuchmodule_xyz\n", kind: "ModuleNotFoundError", line: 1, explained: true },
    { name: "error raised inside the standard library", code: 'import json\n\njson.loads("{bad")\n', kind: "JSONDecodeError", line: 3 },
    { name: "AttributeError", code: "x = None\nx.go()\n", kind: "AttributeError", line: 2, explained: true },
    { name: "RecursionError", code: "def f():\n    return f()\n\nf()\n", kind: "RecursionError", line: 2, explained: true },
    { name: "input() with stdin closed", code: 'name = input("name? ")\n', kind: "EOFError", line: 1, explained: true },
    { name: "the learner's own exception class", code: "class Boom(Exception):\n    pass\n\nraise Boom('x')\n", kind: "Boom", line: 4, explained: false },
    { name: "an exception with no message still gets its line", code: "class Boom(Exception):\n    pass\n\nraise Boom\n", kind: "Error", line: 4 },
  ],
  syntax: { good: "x = 1\nprint(x)\n", bad: 'x = 1\nprint("hi"\n', badLine: 2 },
});

suite("js-basics", {
  dir: "examples/js-basics",
  ext: ".js",
  program: "node",
  solutions: {
    "01-log": [null, 'console.log("Hi there");\n'],
    "02-variables": [null, 'const name = "Ada";\nconst age = 12;\nconsole.log(name);\nconsole.log(age + 1);\n'],
    "03-functions": [null],
  },
  errors: [
    { name: "ReferenceError", code: "const x = 1;\nconsole.log(y);\n", kind: "ReferenceError", line: 2, explained: true },
    { name: "TypeError", code: "const u = undefined;\nconsole.log(u.name);\n", kind: "TypeError", line: 2, explained: true },
    { name: "SyntaxError", code: 'console.log("a");\nconsole.log("hi";\n', kind: "SyntaxError", line: 2, explained: true },
    { name: "throw new Error", code: 'const a = 1;\nthrow new Error("boom");\n', kind: "Error", line: 2 },
    { name: "RangeError", code: "const a = 1;\nnew Array(-1);\n", kind: "RangeError", line: 2 },
    // Node prints the deepest frame first; the line is where it failed, not where it was called from.
    { name: "error inside a called function", code: "function f() {\n  return nope + 1;\n}\n\nconsole.log(f());\n", kind: "ReferenceError", line: 2, explained: true },
    { name: "rejected promise", code: 'async function g() {\n  throw new TypeError("bad");\n}\ng();\n', kind: "TypeError", line: 2, explained: true },
  ],
  syntax: { good: "const x = 1;\nconsole.log(x);\n", bad: 'const x = 1;\nconsole.log("hi";\n', badLine: 2 },
});

test("a program that only writes to stderr is not mistaken for an exception class", async () => {
  const python = await buildPack(readPack("src/packs/python-basics"));
  const e = python.diagnostics.parse("Oops\n")!;
  assert.equal(e.kind, "Error");
  assert.equal(e.message, "Oops");
});

test("{env} comes from the selected environment, then the pack's fallback, and is never guessed", () => {
  const base = { envHome: null, root: null, file: "/p/a.rb" };
  assert.deepEqual(fillArgv(["{env}", "{file}"], { ...base, env: "/p/.venv/bin/ruby", envFallback: "ruby" }), ["/p/.venv/bin/ruby", "/p/a.rb"]);
  assert.deepEqual(fillArgv(["{env}", "{file}"], { ...base, env: null, envFallback: "ruby" }), ["ruby", "/p/a.rb"]);
  assert.deepEqual(fillArgv(["{env}", "{file}"], { ...base, env: null }), ["{env}", "/p/a.rb"]);
});

test("a pack can name the TypeScript grammars and set variables for its processes", async () => {
  const files = readPack("examples/js-basics");
  for (const grammar of ["typescript", "jsx", "tsx"]) {
    const pack = await buildPack({ ...files, pack: { ...files.pack, language: { ...files.pack.language, grammar }, runtime: { ...files.pack.runtime, env: { NODE_NO_WARNINGS: "1" } } } });
    assert.deepEqual(pack.runtime.env, { NODE_NO_WARNINGS: "1" });
  }
  const bad = { ...files, errors: { ...files.errors, parse: { ...files.errors.parse, frame: "middle" as "first" } } };
  assert.ok(validatePack(bad).some((p) => p.includes("parse.frame")));
  assert.deepEqual((await buildPack(readPack("src/packs/python-basics"))).runtime.env, { PYTHONIOENCODING: "utf-8", PYTHONUNBUFFERED: "1" });
});
