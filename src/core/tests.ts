// Test runner. The pack says how to list tests and how to run them with a junit report; the core
// runs those commands, parses the results, and shows a tree. Nothing here knows pytest beyond the
// `pytest` discovery format in the registry below.

import { api, inTauri, onProcEvents, type ProcOut, type ProcExit } from "./bridge";
import { h, clear } from "./dom";
import { icon } from "./icons";
import { signal, effect, type Signal } from "./store";
import { fillArgv, procId, looksMissing, type ToolContext } from "./tooling";
import type { ToolingSlot, InstallHint } from "./types";

export type TestStatus = "none" | "running" | "passed" | "failed" | "skipped";

export interface TestItem {
  /** Stable id as the runner prints it, e.g. "tests/test_a.py::TestX::test_y". */
  id: string;
  name: string;
  /** File relative to the project root. */
  file: string;
  /** Absolute file path. */
  path: string;
  line?: number;
  status: TestStatus;
  message?: string;
  durationMs?: number;
}

export interface JunitCase {
  classname: string;
  name: string;
  timeMs: number;
  status: "passed" | "failed" | "skipped";
  message?: string;
  /** file:line parsed from the failure text when present. */
  file?: string;
  line?: number;
}

type TestsConfig = NonNullable<ToolingSlot["tests"]>;
type Notify = (text: string, kind?: "ok" | "err" | "info") => void;

// ---- one-shot process ---------------------------------------------------------------------

export interface RunOnceResult {
  code: number | null;
  stdout: string;
  stderr: string;
}

/** Runs argv to completion through the helper-process bridge, collecting both streams. */
export async function runOnce(argv: string[], cwd: string | null, env?: Record<string, string>): Promise<RunOnceResult> {
  if (!inTauri()) return { code: null, stdout: "", stderr: "Needs the desktop app." };
  const id = procId("once");
  let stdout = "";
  let stderr = "";
  const sub = { off: () => {} };
  const exited = new Promise<number | null>((resolve) => {
    void onProcEvents({
      out: (e: ProcOut) => {
        if (e.id !== id) return;
        if (e.stream === "stdout") stdout += e.data;
        else stderr += e.data;
      },
      exit: (e: ProcExit) => {
        if (e.id === id) resolve(e.code);
      },
    }).then((un) => (sub.off = un));
  });
  try {
    await api.procSpawn(id, argv, cwd, env);
  } catch (e) {
    sub.off();
    return { code: null, stdout: "", stderr: String(e) };
  }
  const code = await exited;
  sub.off();
  return { code, stdout, stderr };
}

// ---- pure parsers (unit-tested) -------------------------------------------------------------

export interface DiscoveredTest {
  id: string;
  name: string;
  file: string;
}

/** Turns a runner's listing into tests. `pytest`: "path::Class::name" lines. `lines`: one id per line. */
export function parseDiscovery(format: "pytest" | "lines", text: string): DiscoveredTest[] {
  const out: DiscoveredTest[] = [];
  const seen = new Set<string>();
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line) continue;
    if (format === "pytest") {
      const m = line.match(/^(.+?)::(.+)$/);
      if (!m) continue; // "7 tests collected in 0.02s", warnings, blank
      if (/\s/.test(m[1])) continue; // paths never contain spaces in the id form; skips prose lines
      const id = line;
      if (seen.has(id)) continue;
      seen.add(id);
      const parts = m[2].split("::");
      out.push({ id, name: parts[parts.length - 1], file: m[1] });
    } else {
      if (seen.has(line)) continue;
      seen.add(line);
      const sep = line.indexOf("::");
      out.push({ id: line, name: sep >= 0 ? line.slice(sep + 2) : line, file: sep >= 0 ? line.slice(0, sep) : "" });
    }
  }
  return out;
}

function decodeXml(s: string): string {
  return s
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&#(\d+);/g, (_, n) => String.fromCodePoint(Number(n)))
    .replace(/&#x([0-9a-f]+);/gi, (_, n) => String.fromCodePoint(parseInt(n, 16)))
    .replace(/&amp;/g, "&");
}

function attrs(tag: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const m of tag.matchAll(/([\w:.-]+)\s*=\s*"([^"]*)"/g)) out[m[1]] = decodeXml(m[2]);
  return out;
}

/** Parses a junit XML report without a DOM, so it runs in the webview and in node tests alike. */
export function parseJunit(xml: string): JunitCase[] {
  const out: JunitCase[] = [];
  // Self-closing testcases and ones with children, in document order.
  const re = /<testcase\b([^>]*?)(\/>|>([\s\S]*?)<\/testcase>)/g;
  for (const m of xml.matchAll(re)) {
    const a = attrs(m[1]);
    const body = m[3] ?? "";
    const c: JunitCase = { classname: a.classname ?? "", name: a.name ?? "", timeMs: Math.round(Number(a.time ?? 0) * 1000), status: "passed" };
    const fail = body.match(/<(failure|error)\b([^>]*?)(\/>|>([\s\S]*?)<\/\1>)/);
    const skip = body.match(/<skipped\b([^>]*?)(\/>|>([\s\S]*?)<\/skipped>)/);
    if (fail) {
      c.status = "failed";
      const fa = attrs(fail[2]);
      const text = decodeXml(fail[4] ?? "").trim();
      c.message = [fa.message, text].filter(Boolean).join("\n\n") || fail[1];
      // pytest ends a traceback with "path/file.py:LINE: ErrorType"
      const where = [...text.matchAll(/^([^\s:][^:\n]*?\.\w+):(\d+):/gm)].pop();
      if (where) {
        c.file = where[1];
        c.line = Number(where[2]);
      }
    } else if (skip) {
      c.status = "skipped";
      const sa = attrs(skip[1]);
      c.message = sa.message || decodeXml(skip[3] ?? "").trim() || "skipped";
    }
    out.push(c);
  }
  return out;
}

/**
 * Maps junit cases back to discovered ids. pytest writes classname as a dotted module path plus
 * any classes ("tests.test_a.TestX"); the id is "tests/test_a.py::TestX::test_y". Matching tries
 * the exact reconstruction first, then falls back to name plus a file-suffix match.
 */
export function matchResults(discovered: DiscoveredTest[], cases: JunitCase[]): Map<string, JunitCase> {
  const byId = new Map<string, JunitCase>();
  const files = [...new Set(discovered.map((d) => d.file))];
  const stem = (f: string) => f.replace(/\.[^./]+$/, "").replace(/[\\/]/g, ".");
  for (const c of cases) {
    let hit: DiscoveredTest | undefined;
    // Exact: find a file whose dotted stem is a prefix of classname; the rest are class names.
    for (const f of files) {
      const s = stem(f);
      if (c.classname === s || c.classname.startsWith(s + ".")) {
        const classes = c.classname === s ? "" : c.classname.slice(s.length + 1).replace(/\./g, "::");
        const id = classes ? `${f}::${classes}::${c.name}` : `${f}::${c.name}`;
        hit = discovered.find((d) => d.id === id);
        if (hit) break;
      }
    }
    if (!hit) {
      const tail = c.classname.split(".");
      const candidates = discovered.filter((d) => d.name === c.name);
      hit =
        candidates.find((d) => tail.some((t) => d.file.replace(/\.[^./]+$/, "").endsWith(t))) ??
        (candidates.length === 1 ? candidates[0] : undefined);
    }
    if (hit) byId.set(hit.id, c);
  }
  return byId;
}

// ---- the pane ------------------------------------------------------------------------------

export class Tests {
  readonly root: HTMLElement;
  /** Summary chip for the status bar; hidden until there are results. */
  readonly tools: HTMLElement;
  readonly items: Signal<TestItem[]> = signal<TestItem[]>([]);
  readonly running = signal(false);
  readonly lastReport = signal("");
  private config: TestsConfig | undefined;
  private rootDir: string | null = null;
  private body: HTMLElement;
  private meta: HTMLElement;
  private runAllBtn: HTMLButtonElement;
  private rerunBtn: HTMLButtonElement;
  private refreshBtn: HTMLButtonElement;
  private chip: HTMLElement;
  private state: "idle" | "discovering" | "ready" | "empty" | "missing" | "error" = "idle";
  private error = "";
  private missingShown = false;
  private discoverSeq = 0;
  private runProc: string | null = null;
  private collapsed = new Set<string>();

  constructor(
    private opts: {
      notify: Notify;
      getContext: () => ToolContext;
      onMissing: (hint: InstallHint, stderr: string) => void;
      openFile: (path: string, line?: number) => Promise<unknown>;
      showFailure: (test: TestItem, message: string) => void;
    },
  ) {
    // Styles load with the pane, not the module, so the pure parsers stay importable in node tests.
    void import("./tests.css");
    this.body = h("div", { class: "pane-body tests-body" });
    this.meta = h("span", { class: "pane-meta" });
    this.runAllBtn = h("button", { class: "icon-btn", "data-tip": "Run all tests", onClick: () => void this.runAll() }, icon("play", 15));
    this.rerunBtn = h("button", { class: "icon-btn", "data-tip": "Rerun failed tests", onClick: () => void this.rerunFailed() }, icon("circleX", 15));
    this.refreshBtn = h("button", { class: "icon-btn", "data-tip": "Find tests again", onClick: () => void this.discover() }, icon("refresh", 15));
    this.root = h(
      "section",
      { class: "pane tests" },
      h("header", {}, h("span", { class: "pane-title" }, "Tests"), this.meta, h("div", { class: "actions" }, this.rerunBtn, this.runAllBtn, this.refreshBtn)),
      this.body,
    );
    this.chip = h("button", { class: "pill tests-chip", hidden: true, "data-tip": "Test results" });
    this.tools = this.chip;
    effect(() => {
      this.items();
      this.running();
      this.render();
    });
  }

  /** Called when the pack or project changes. Clears results; discovery starts on demand. */
  configure(config: TestsConfig | undefined, root: string | null): void {
    const changed = config !== this.config || root !== this.rootDir;
    this.config = config;
    this.rootDir = root;
    if (!changed) return;
    this.state = "idle";
    this.error = "";
    this.missingShown = false;
    this.collapsed.clear();
    this.lastReport.set("");
    if (this.runProc) void api.procKill(this.runProc).catch(() => {});
    this.runProc = null;
    this.running.set(false);
    this.items.set([]);
    if (config && root) void this.discover();
  }

  summary(): { total: number; passed: number; failed: number; skipped: number } {
    const list = this.items();
    return {
      total: list.length,
      passed: list.filter((t) => t.status === "passed").length,
      failed: list.filter((t) => t.status === "failed").length,
      skipped: list.filter((t) => t.status === "skipped").length,
    };
  }

  async discover(): Promise<void> {
    const config = this.config;
    const root = this.rootDir;
    if (!config || !root) return;
    const seq = ++this.discoverSeq;
    this.state = "discovering";
    this.render();
    const argv = fillArgv(config.discoverArgv, this.opts.getContext());
    const res = await runOnce(argv, root);
    if (seq !== this.discoverSeq) return;
    const found = parseDiscovery(config.discoverFormat, res.stdout);
    if (!found.length && res.code !== 0 && res.code !== 5 && looksMissing(res.stderr + res.stdout)) {
      this.state = "missing";
      this.error = res.stderr.trim();
      if (!this.missingShown && config.ifMissing) {
        this.missingShown = true;
        this.opts.onMissing(config.ifMissing, res.stderr);
      }
      this.items.set([]);
      return;
    }
    if (!found.length && res.code !== 0 && res.code !== 5) {
      this.state = "error";
      this.error = (res.stderr || res.stdout).trim().split("\n").slice(-6).join("\n");
      this.items.set([]);
      return;
    }
    const previous = new Map(this.items().map((t) => [t.id, t]));
    this.state = found.length ? "ready" : "empty";
    this.error = "";
    this.items.set(
      found.map((d) => {
        const old = previous.get(d.id);
        return { id: d.id, name: d.name, file: d.file, path: `${root}/${d.file}`, line: old?.line, status: old?.status ?? "none", message: old?.message, durationMs: old?.durationMs };
      }),
    );
  }

  runAll(): Promise<void> {
    return this.run(this.items().map((t) => t.id));
  }

  runFile(path: string): Promise<void> {
    const ids = this.items().filter((t) => t.path === path || t.file === path).map((t) => t.id);
    return this.run(ids);
  }

  rerunFailed(): Promise<void> {
    return this.run(this.items().filter((t) => t.status === "failed").map((t) => t.id));
  }

  async run(ids: string[]): Promise<void> {
    const config = this.config;
    const root = this.rootDir;
    if (!config || !root || !ids.length || this.running()) return;
    if (!inTauri()) return this.opts.notify("Running tests needs the desktop app.", "err");
    const report = `${await api.scratchPath()}/tests/report-${Date.now()}.xml`;
    await api.writeFile(report, "");
    const chosen = new Set(ids);
    this.items.update((l) => l.map((t) => (chosen.has(t.id) ? { ...t, status: "running" as TestStatus, message: undefined } : t)));
    this.running.set(true);
    const ctx = { ...this.opts.getContext(), report, tests: ids };
    const argv = fillArgv(config.runArgv, ctx);
    const id = procId("tests");
    this.runProc = id;
    let stdout = "";
    let stderr = "";
    let code: number | null = null;
    const sub = { off: () => {} };
    try {
      const exited = new Promise<number | null>((resolve) => {
        void onProcEvents({
          out: (e) => {
            if (e.id !== id) return;
            if (e.stream === "stdout") stdout += e.data;
            else stderr += e.data;
          },
          exit: (e) => {
            if (e.id === id) resolve(e.code);
          },
        }).then((un) => (sub.off = un));
      });
      await api.procSpawn(id, argv, root);
      code = await exited;
      sub.off();
    } catch (e) {
      sub.off();
      stderr = String(e);
    }
    if (this.runProc !== id) return; // configuration changed under us; results belong to the old project
    this.runProc = null;
    this.running.set(false);
    this.lastReport.set([stdout, stderr].filter(Boolean).join("\n"));

    let xml = "";
    try {
      xml = await api.readTextFile(report);
    } catch {
      /* no report written */
    }
    const cases = xml ? parseJunit(xml) : [];
    if (!cases.length) {
      if (looksMissing(stderr + stdout)) {
        this.state = "missing";
        this.error = stderr.trim();
        if (!this.missingShown && config.ifMissing) {
          this.missingShown = true;
          this.opts.onMissing(config.ifMissing, stderr);
        }
      } else {
        this.opts.notify(code === 0 ? "The run finished but produced no report." : "Tests could not run. See the output.", "err");
      }
      this.items.update((l) => l.map((t) => (chosen.has(t.id) ? { ...t, status: "none" as TestStatus } : t)));
      return;
    }
    const matched = matchResults(
      this.items().map((t) => ({ id: t.id, name: t.name, file: t.file })),
      cases,
    );
    this.items.update((l) =>
      l.map((t) => {
        const c = matched.get(t.id);
        if (!c) return chosen.has(t.id) ? { ...t, status: "none" as TestStatus } : t;
        return { ...t, status: c.status, message: c.message, durationMs: c.timeMs, line: c.line ?? t.line };
      }),
    );
    const s = this.summary();
    const ran = ids.length;
    const failed = this.items().filter((t) => chosen.has(t.id) && t.status === "failed").length;
    this.opts.notify(failed ? `${failed} of ${ran} test${ran === 1 ? "" : "s"} failed.` : `${ran} test${ran === 1 ? "" : "s"} passed.`, failed ? "err" : "ok");
    void s;
  }

  // ---- rendering ----------------------------------------------------------

  private render(): void {
    clear(this.body);
    const list = this.items();
    const s = this.summary();
    const running = this.running();
    const hasConfig = !!this.config;
    this.runAllBtn.hidden = !list.length;
    this.rerunBtn.hidden = !s.failed;
    this.refreshBtn.hidden = !hasConfig || !this.rootDir;
    this.runAllBtn.disabled = running;
    this.rerunBtn.disabled = running;
    this.refreshBtn.disabled = running || this.state === "discovering";
    this.meta.textContent = list.length ? (s.passed + s.failed + s.skipped ? `${s.passed} passed, ${s.failed} failed` : `${list.length}`) : "";
    this.renderChip(s);

    if (!hasConfig) {
      this.body.append(h("div", { class: "empty" }, h("span", { class: "empty-icon" }, icon("check", 16)), h("b", {}, "No test runner in this pack"), "The active pack does not say how to find or run tests."));
      return;
    }
    if (!this.rootDir) {
      this.body.append(h("div", { class: "empty" }, h("span", { class: "empty-icon" }, icon("check", 16)), h("b", {}, "No project open"), "Open a folder to find and run its tests."));
      return;
    }
    if (this.state === "discovering" && !list.length) {
      this.body.append(h("div", { class: "tests-status" }, icon("loader", 14), "Looking for tests"));
      this.body.querySelector(".icon")?.classList.add("spin");
      return;
    }
    if (this.state === "missing") {
      this.body.append(
        h("div", { class: "empty" }, h("span", { class: "empty-icon" }, icon("circleX", 16)), h("b", {}, "Test runner not installed"), this.config?.ifMissing?.message ?? "The pack's test runner is not available in this environment.", h("div", { class: "row" }, h("button", { class: "sm", onClick: () => void this.discover() }, "Try again"))),
      );
      return;
    }
    if (this.state === "error") {
      this.body.append(
        h("div", { class: "empty" }, h("span", { class: "empty-icon" }, icon("circleX", 16)), h("b", {}, "Could not list tests"), h("pre", { class: "tests-error" }, this.error || "The runner exited with an error."), h("div", { class: "row" }, h("button", { class: "sm", onClick: () => void this.discover() }, "Try again"))),
      );
      return;
    }
    if (!list.length) {
      const patterns = this.config?.filePatterns?.length ? this.config.filePatterns.join(" or ") : "a test file";
      this.body.append(
        h("div", { class: "empty" }, h("span", { class: "empty-icon" }, icon("check", 16)), h("b", {}, "No tests yet"), `Add a file named ${patterns} in this project and it shows up here.`, h("div", { class: "row" }, h("button", { class: "sm", onClick: () => void this.discover() }, "Look again"))),
      );
      return;
    }

    const files = new Map<string, TestItem[]>();
    for (const t of list) files.set(t.file, [...(files.get(t.file) ?? []), t]);
    for (const [file, tests] of files) {
      const passed = tests.filter((t) => t.status === "passed").length;
      const failed = tests.filter((t) => t.status === "failed").length;
      const isRunning = tests.some((t) => t.status === "running");
      const open = !this.collapsed.has(file);
      const group = h("div", { class: `tests-group${failed ? " has-failed" : ""}` });
      const path = tests[0].path;
      group.append(
        h(
          "div",
          {
            class: "tests-file",
            "data-tip": file,
            onClick: () => {
              if (open) this.collapsed.add(file);
              else this.collapsed.delete(file);
              this.render();
            },
          },
          h("span", { class: `twisty${open ? " open" : ""}` }, icon("chevron", 13)),
          icon("file", 14),
          h("span", { class: "name" }, file),
          h("span", { class: "counts" }, isRunning ? icon("loader", 13) : failed ? h("span", { class: "n fail" }, String(failed)) : passed ? h("span", { class: "n pass" }, `${passed}/${tests.length}`) : h("span", { class: "n" }, String(tests.length))),
          h("button", { class: "icon-btn sm run", "data-tip": "Run this file", disabled: running, onClick: (e: Event) => (e.stopPropagation(), void this.runFile(path)) }, icon("play", 13)),
        ),
      );
      if (isRunning) group.querySelector(".counts .icon")?.classList.add("spin");
      if (open) {
        for (const t of tests) group.append(this.row(t));
      }
      this.body.append(group);
    }
  }

  private row(t: TestItem): HTMLElement {
    const glyphName = t.status === "running" ? "loader" : t.status === "passed" ? "check" : t.status === "failed" ? "circleX" : "circle";
    const glyph = icon(glyphName, 14);
    if (t.status === "running") glyph.classList.add("spin");
    const nameParts = t.id.split("::").slice(1);
    const scope = nameParts.length > 1 ? nameParts.slice(0, -1).join("::") : "";
    return h(
      "div",
      {
        class: `tests-row ${t.status}`,
        "data-tip": t.message ? t.message.split("\n")[0].slice(0, 160) : t.id,
        onClick: () => {
          void this.opts.openFile(t.path, t.line);
          if (t.status === "failed" && t.message) this.opts.showFailure(t, t.message);
        },
      },
      h("span", { class: "glyph" }, glyph),
      h("span", { class: "label" }, scope ? h("span", { class: "scope" }, scope) : null, h("span", { class: "name" }, t.name)),
      t.durationMs !== undefined && t.status !== "running" && t.status !== "none" ? h("span", { class: "time" }, formatMs(t.durationMs)) : null,
      h("button", { class: "icon-btn sm run", "data-tip": "Run this test", disabled: this.running(), onClick: (e: Event) => (e.stopPropagation(), void this.run([t.id])) }, icon("play", 12)),
    );
  }

  private renderChip(s: { total: number; passed: number; failed: number; skipped: number }): void {
    clear(this.chip);
    const ran = s.passed + s.failed + s.skipped;
    if (!ran && !this.running()) {
      this.chip.hidden = true;
      return;
    }
    this.chip.hidden = false;
    this.chip.className = `pill tests-chip ${this.running() ? "running" : s.failed ? "err" : "ok"}`;
    if (this.running()) this.chip.append("Running tests");
    else this.chip.append(s.failed ? `${s.failed} failed, ${s.passed} passed` : `${s.passed} passed${s.skipped ? `, ${s.skipped} skipped` : ""}`);
  }
}

function formatMs(ms: number): string {
  return ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(2)} s`;
}
