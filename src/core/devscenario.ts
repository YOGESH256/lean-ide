// Dev builds only. A scenario file in the temp dir drives the real desktop app end to end
// (open a project, switch pack, run a file, type, wait for the language server, go to definition,
// run tests, debug) and reports through the Rust debug log, so the native window can be checked
// without clicking in it. The scenario is JSON in the LEAN_DEV_OPEN variable, or in the file
// `$TMPDIR/lean-ide-dev-open` (read once by `dev_open_folder`). Never built into release.

import { api } from "./bridge";
import type { Signal } from "./store";

export interface ScenarioHost {
  openFolder(path: string): Promise<void>;
  openFile(path: string, line?: number, col?: number): Promise<unknown>;
  currentPath(): string | null;
  cursor(): { line: number; col: number };
  lsp: { status: Signal<string>; goToDefinition(): Promise<void>; findReferences(): Promise<void>; allDiagnostics(): unknown[] };
  tests: { runAll(): Promise<void>; summary(): { total: number; passed: number; failed: number; skipped: number }; items: Signal<unknown[]>; discover(): Promise<void> };
  dbg: {
    start(file: string): Promise<void>;
    continue_(): Promise<void>;
    stop(): Promise<void>;
    toggleBreakpoint(path: string, line: number): void;
    state: Signal<string>;
    frames: Signal<{ name: string; path: string | null; line: number }[]>;
    scopes: Signal<{ name: string; variables: { name: string; value: string }[] }[]>;
  };
  envLabel(): string;
  format(): Promise<void>;
  codeAt(): string;
  /** Copies a pack folder into the packs directory without the confirmation dialog, and switches to it. */
  installPack(dir: string): Promise<string>;
  switchPack(id: string): Promise<void>;
  activePack(): string | null;
  /** Runs the current file and reports what the output panel concluded. */
  run(): Promise<{ exitCode: number | null; stdout: string; errorKind: string | null; errorLine: number | null } | null>;
  type(text: string): void;
  undo(): void;
  save(): Promise<void>;
  dirty(): boolean;
  newFile(): void;
  /** Text of every untitled document that is open. */
  untitled(): string[];
}

type Step =
  | { open: string; line?: number; col?: number }
  | { waitLsp: number }
  | { definition: true }
  | { references: true }
  | { runTests: true }
  | { breakpoint: number }
  | { debug: true }
  | { continue: true }
  | { stopDebug: true }
  | { format: true }
  | { sleep: number }
  | { installPack: string }
  | { pack: string }
  | { run: true }
  | { type: string }
  | { undo: number }
  | { save: true }
  | { newFile: true }
  | { untitled: true }
  | { waitDiagnostics: number; atLeast?: number };

interface Scenario {
  folder: string;
  steps: Step[];
}

const log = (m: string) => api.debugLog("info", `scenario: ${m}`).catch(() => {});

async function until(fn: () => boolean, ms: number): Promise<boolean> {
  const t0 = Date.now();
  while (Date.now() - t0 < ms) {
    if (fn()) return true;
    await new Promise((r) => setTimeout(r, 100));
  }
  return fn();
}

export async function runScenario(raw: string, host: ScenarioHost): Promise<void> {
  let sc: Scenario;
  try {
    sc = JSON.parse(raw) as Scenario;
  } catch {
    return; // a plain folder path, handled by the caller
  }
  await log(`start ${sc.folder}`);
  await host.openFolder(sc.folder);
  await log(`env ${host.envLabel() || "(none)"}`);
  for (const step of sc.steps) {
    try {
      if ("open" in step) {
        await host.openFile(`${sc.folder}/${step.open}`, step.line, step.col);
        await log(`open ${step.open} at ${host.cursor().line}:${host.cursor().col}`);
      } else if ("waitLsp" in step) {
        const ok = await until(() => host.lsp.status() === "ready", step.waitLsp);
        await log(`lsp ${host.lsp.status()}${ok ? "" : " (timeout)"}`);
      } else if ("definition" in step) {
        const before = `${host.currentPath()}:${host.cursor().line}`;
        await host.lsp.goToDefinition();
        await new Promise((r) => setTimeout(r, 300));
        await log(`definition ${before} -> ${host.currentPath()}:${host.cursor().line}:${host.cursor().col} "${host.codeAt().trim()}"`);
      } else if ("references" in step) {
        await host.lsp.findReferences();
        await log("references requested");
      } else if ("runTests" in step) {
        await host.tests.discover();
        await until(() => host.tests.items().length > 0, 15000);
        await host.tests.runAll();
        const s = host.tests.summary();
        await log(`tests total ${s.total} passed ${s.passed} failed ${s.failed} skipped ${s.skipped}`);
      } else if ("breakpoint" in step) {
        const p = host.currentPath();
        if (p) host.dbg.toggleBreakpoint(p, step.breakpoint);
        await log(`breakpoint ${step.breakpoint}`);
      } else if ("debug" in step) {
        const p = host.currentPath();
        if (!p) throw new Error("no file");
        await host.dbg.start(p);
        const paused = await until(() => host.dbg.state() === "paused", 20000);
        const f = host.dbg.frames()[0];
        const vars = host.dbg.scopes()[0]?.variables.map((v) => `${v.name}=${v.value}`).join(" ") ?? "";
        await log(`debug ${host.dbg.state()}${paused ? "" : " (timeout)"} at ${f ? `${f.name} line ${f.line}` : "?"} vars: ${vars}`);
      } else if ("continue" in step) {
        await host.dbg.continue_();
        await until(() => host.dbg.state() === "idle" || host.dbg.state() === "paused", 15000);
        await log(`continue -> ${host.dbg.state()}`);
      } else if ("stopDebug" in step) {
        await host.dbg.stop();
        await log(`stop -> ${host.dbg.state()}`);
      } else if ("format" in step) {
        await host.format();
        await log("format done");
      } else if ("sleep" in step) {
        await new Promise((r) => setTimeout(r, step.sleep));
      } else if ("installPack" in step) {
        const id = await host.installPack(step.installPack);
        await log(`installPack ${id}; active ${host.activePack()}`);
      } else if ("pack" in step) {
        await host.switchPack(step.pack);
        await log(`pack ${host.activePack()}; env ${host.envLabel() || "(none)"}`);
      } else if ("run" in step) {
        const r = await host.run();
        await log(r ? `run exit ${r.exitCode} stdout ${JSON.stringify(r.stdout.slice(0, 120))} error ${r.errorKind ?? "none"}${r.errorLine ? ` line ${r.errorLine}` : ""}` : "run did not start");
      } else if ("type" in step) {
        host.type(step.type);
        await log(`type ${JSON.stringify(step.type)}; dirty ${host.dirty()}`);
      } else if ("undo" in step) {
        for (let i = 0; i < step.undo; i++) host.undo();
        await log(`undo x${step.undo}; dirty ${host.dirty()}`);
      } else if ("save" in step) {
        await host.save();
        await log(`save; dirty ${host.dirty()}`);
      } else if ("newFile" in step) {
        host.newFile();
        await log("newFile");
      } else if ("untitled" in step) {
        await log(`untitled ${JSON.stringify(host.untitled())}`);
      } else if ("waitDiagnostics" in step) {
        const want = step.atLeast ?? 1;
        const count = () => host.lsp.allDiagnostics().length;
        const ok = await until(() => (want === 0 ? count() === 0 : count() >= want), step.waitDiagnostics);
        const first = host.lsp.allDiagnostics()[0] as { line: number; message: string } | undefined;
        await log(`diagnostics ${count()}${ok ? "" : " (timeout)"}${first ? `: line ${first.line} ${first.message.split("\n")[0]}` : ""}`);
      }
    } catch (e) {
      await log(`step failed ${JSON.stringify(step)}: ${String(e)}`);
    }
  }
  await log(`diagnostics ${host.lsp.allDiagnostics().length}; done`);
}
