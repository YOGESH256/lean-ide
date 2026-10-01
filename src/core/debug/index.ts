// The debug session: adapter lifecycle, breakpoints, stop/step state, and the editor extension
// (breakpoint gutter + current-line highlight). The pack's `tooling.debugger` says which adapter
// to run and what the launch request looks like; everything else is DAP.

import { StateField, StateEffect, RangeSet, type Extension } from "@codemirror/state";
import { EditorView, Decoration, gutter, GutterMarker, type DecorationSet } from "@codemirror/view";
import { DapClient } from "./client";
import { fillArgv, fillTemplate, procId, looksMissing, type ToolContext } from "../tooling";
import { signal, persisted, type Signal } from "../store";
import type { Editor } from "../editor";
import type { Documents } from "../documents";
import type { ToolingSlot, InstallHint } from "../types";

export type DebugState = "idle" | "starting" | "running" | "paused" | "error";

export interface Frame {
  id: number;
  name: string;
  path: string | null;
  line: number;
}

export interface Var {
  name: string;
  value: string;
  type?: string;
  variablesReference: number;
  children?: Var[];
}

export interface Scope {
  name: string;
  variablesReference: number;
  variables: Var[];
}

type Notify = (text: string, kind?: "ok" | "err" | "info") => void;

export interface DebuggerOptions {
  editor: Editor;
  docs: Documents;
  notify: Notify;
  getContext: () => ToolContext;
  onMissing: (hint: InstallHint, stderr: string) => void;
  openFile: (path: string, line?: number) => Promise<unknown>;
  output: (stream: "stdout" | "stderr" | "console", text: string) => void;
}

const DEBUG_PROC = "debug-adapter";

// ---- editor extension state ----------------------------------------------
const setBreakpointLines = StateEffect.define<number[]>();
const setCurrentLine = StateEffect.define<number | null>();

class BreakpointMarker extends GutterMarker {
  toDOM(): Node {
    const el = document.createElement("span");
    el.className = "cm-breakpoint";
    return el;
  }
}
const bpMarker = new BreakpointMarker();

const breakpointField = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    set = set.map(tr.changes);
    for (const e of tr.effects) {
      if (e.is(setBreakpointLines)) {
        const lines = e.value.filter((n) => n >= 1 && n <= tr.state.doc.lines);
        set = RangeSet.of(lines.map((n) => bpMarker.range(tr.state.doc.line(n).from)), true);
      }
    }
    return set;
  },
});

const currentLineDeco = Decoration.line({ class: "cm-debug-line" });
const currentLineField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    deco = deco.map(tr.changes);
    for (const e of tr.effects) {
      if (e.is(setCurrentLine)) {
        const n = e.value;
        deco = n && n >= 1 && n <= tr.state.doc.lines ? Decoration.set([currentLineDeco.range(tr.state.doc.line(n).from)]) : Decoration.none;
      }
    }
    return deco;
  },
  provide: (f) => EditorView.decorations.from(f),
});

// ---- the session -----------------------------------------------------------
export class Debugger {
  readonly state = signal<DebugState>("idle");
  readonly frames = signal<Frame[]>([]);
  readonly scopes = signal<Scope[]>([]);
  readonly selectedFrame = signal<number | null>(null);
  readonly breakpoints: Signal<Record<string, number[]>> = persisted<Record<string, number[]>>("lean.breakpoints", {});
  /** The last launched file, for Restart. */
  readonly lastFile = signal<string | null>(null);
  /** Set whenever a session ends with a non-zero code or an adapter error; shown by the host. */
  readonly lastError = signal<string | null>(null);

  private config: ToolingSlot["debugger"] | undefined;
  private client: DapClient | null = null;
  private threadId: number | null = null;
  private missingReported = false;
  private restarting = false;

  constructor(private opts: DebuggerOptions) {
    // Keep the gutter in step with the active document.
    const docs = opts.docs;
    const prevOpened = docs.onOpened;
    docs.onOpened = (d) => {
      prevOpened(d);
      this.syncEditor();
    };
    const prevPath = docs.onPathChanged;
    docs.onPathChanged = (d, from) => {
      prevPath(d, from);
      if (from && d.path && this.breakpoints()[from]) {
        this.breakpoints.update((all) => {
          const next = { ...all, [d.path!]: all[from] };
          delete next[from];
          return next;
        });
      }
      this.syncEditor();
    };
  }

  configure(config: ToolingSlot["debugger"] | undefined): void {
    this.config = config;
    this.missingReported = false;
  }

  get available(): boolean {
    return !!this.config;
  }

  // ---- breakpoints ----------------------------------------------------------
  toggleBreakpoint(path: string, line: number): void {
    this.breakpoints.update((all) => {
      const cur = all[path] ?? [];
      const next = cur.includes(line) ? cur.filter((l) => l !== line) : [...cur, line].sort((a, b) => a - b);
      const out = { ...all };
      if (next.length) out[path] = next;
      else delete out[path];
      return out;
    });
    this.syncEditor();
    if (this.client?.alive) void this.sendBreakpoints(path).catch(() => {});
  }

  clearBreakpoints(path?: string): void {
    this.breakpoints.update((all) => {
      if (!path) return {};
      const out = { ...all };
      delete out[path];
      return out;
    });
    this.syncEditor();
    if (this.client?.alive && path) void this.sendBreakpoints(path).catch(() => {});
  }

  /** Re-applies gutter markers and the current line to whatever document is in the editor. */
  syncEditor(): void {
    const view = this.opts.editor.view;
    const path = this.opts.docs.active()?.path ?? null;
    const lines = path ? this.breakpoints()[path] ?? [] : [];
    const top = this.frames()[0];
    const current = this.state() === "paused" && top && top.path === path ? top.line : null;
    // The fields may be absent while the extension is not installed; dispatching effects is still safe.
    view.dispatch({ effects: [setBreakpointLines.of(lines), setCurrentLine.of(current)] });
  }

  /** CodeMirror extension: breakpoint gutter and the paused-line highlight. */
  extension(): Extension {
    const self = this;
    return [
      breakpointField,
      currentLineField,
      gutter({
        class: "cm-breakpoint-gutter",
        markers: (v) => v.state.field(breakpointField),
        initialSpacer: () => bpMarker,
        domEventHandlers: {
          mousedown(view, line) {
            const path = self.opts.docs.active()?.path;
            if (!path) return false;
            self.toggleBreakpoint(path, view.state.doc.lineAt(line.from).number);
            return true;
          },
        },
      }),
      EditorView.updateListener.of((u) => {
        // Gutter markers must be re-synced when a document is swapped in (its own state has none).
        if (u.docChanged) return;
        const active = self.opts.docs.active();
        if (!active?.path) return;
        const want = self.breakpoints()[active.path] ?? [];
        const have: number[] = [];
        const bps = u.state.field(breakpointField, false);
        if (bps) {
          const iter = bps.iter();
          while (iter.value) {
            have.push(u.state.doc.lineAt(iter.from).number);
            iter.next();
          }
        }
        if (want.length !== have.length || want.some((l, i) => l !== have[i])) {
          queueMicrotask(() => self.syncEditor());
        }
      }),
    ];
  }

  // ---- session --------------------------------------------------------------
  async start(file: string): Promise<void> {
    if (!this.config) return this.opts.notify("This pack has no debugger.", "err");
    if (this.client?.alive) await this.stop();
    const ctx = this.opts.getContext();
    const argv = fillArgv(this.config.adapterArgv, { ...ctx, file });
    const client = new DapClient(procId(DEBUG_PROC));
    this.client = client;
    this.lastFile.set(file);
    this.lastError.set(null);
    this.state.set("starting");
    this.frames.set([]);
    this.scopes.set([]);
    this.threadId = null;

    client.onExit = (code) => {
      if (this.client !== client) return;
      const stderr = client.stderr;
      if (this.state() === "starting" && !this.missingReported && this.config?.ifMissing && looksMissing(stderr)) {
        this.missingReported = true;
        this.opts.onMissing(this.config.ifMissing, stderr);
      } else if (this.state() === "starting" && stderr.trim()) {
        this.lastError.set(stderr.trim().split("\n").slice(-3).join("\n"));
        this.opts.output("stderr", stderr);
      }
      this.finish(code);
    };
    const initializedReady = new Promise<void>((resolve) => {
      const off = client.onEvent("initialized", () => {
        off();
        resolve();
      });
    });
    client.onEvent("output", (b) => {
      const body = b as { category?: string; output?: string };
      if (!body.output || body.category === "telemetry") return;
      const cat = body.category ?? "console";
      this.opts.output(cat === "stderr" ? "stderr" : cat === "stdout" ? "stdout" : "console", body.output);
    });
    client.onEvent("stopped", (b) => void this.onStopped(b as { threadId?: number; reason?: string; text?: string }));
    client.onEvent("continued", () => {
      this.state.set("running");
      this.frames.set([]);
      this.scopes.set([]);
      this.selectedFrame.set(null);
      this.syncEditor();
    });
    client.onEvent("thread", (b) => {
      const body = b as { reason?: string; threadId?: number };
      if (body.reason === "started" && this.threadId === null && body.threadId !== undefined) this.threadId = body.threadId;
    });
    client.onEvent("terminated", () => void this.stop(false));
    client.onEvent("exited", (b) => {
      const code = (b as { exitCode?: number }).exitCode;
      if (code !== undefined && code !== 0) this.opts.output("console", `\nProgram exited with code ${code}\n`);
    });

    try {
      await client.spawn(argv, ctx.root, undefined);
    } catch (e) {
      const msg = String(e);
      this.client = null;
      this.state.set("error");
      if (this.config.ifMissing && looksMissing(msg) && !this.missingReported) {
        this.missingReported = true;
        this.opts.onMissing(this.config.ifMissing, msg);
      } else this.opts.notify(`Could not start the debugger: ${msg}`, "err");
      return;
    }

    try {
      await client.request("initialize", {
        clientID: "lean-ide",
        clientName: "Lean IDE",
        adapterID: String(this.config.launch.type ?? "debugger"),
        linesStartAt1: true,
        columnsStartAt1: true,
        pathFormat: "path",
        supportsRunInTerminalRequest: false,
        supportsVariableType: true,
        locale: "en",
      });
      const launchArgs = fillTemplate(this.config.launch, { ...ctx, file });
      // launch resolves only after the program is configured; don't await it before configurationDone.
      const launch = client.request("launch", launchArgs, 60000);
      launch.catch(() => {});
      await Promise.race([initializedReady, new Promise<void>((_, rej) => setTimeout(() => rej(new Error("adapter never sent initialized")), 20000))]);
      for (const path of Object.keys(this.breakpoints())) await this.sendBreakpoints(path);
      await client.request("configurationDone", {});
      await launch;
      if (this.client === client && this.state() === "starting") this.state.set("running");
    } catch (e) {
      if (this.client !== client) return;
      const stderr = client.stderr;
      if (this.config.ifMissing && looksMissing(stderr + String(e)) && !this.missingReported) {
        this.missingReported = true;
        this.opts.onMissing(this.config.ifMissing, stderr);
      } else {
        this.lastError.set(String(e));
        this.opts.notify(`Debugger: ${String(e)}`, "err");
      }
      await this.stop(false);
      this.state.set("error");
    }
  }

  async stop(terminate = true): Promise<void> {
    const client = this.client;
    if (!client) return;
    this.client = null;
    if (terminate && client.alive) {
      await client.request("disconnect", { terminateDebuggee: true }, 3000).catch(() => {});
    }
    await client.kill();
    this.finish(null);
  }

  private finish(code: number | null): void {
    if (this.restarting) return;
    this.client = null;
    this.threadId = null;
    this.frames.set([]);
    this.scopes.set([]);
    this.selectedFrame.set(null);
    if (this.state() !== "error") this.state.set("idle");
    if (code !== null && code !== 0 && this.lastError() === null) this.lastError.set(`Debug adapter exited with code ${code}`);
    this.syncEditor();
  }

  async restart(): Promise<void> {
    const file = this.lastFile();
    if (!file) return;
    this.restarting = true;
    try {
      await this.stop();
    } finally {
      this.restarting = false;
    }
    this.finish(null);
    await this.start(file);
  }

  continue_(): Promise<void> {
    return this.threadRequest("continue");
  }
  stepOver(): Promise<void> {
    return this.threadRequest("next");
  }
  stepIn(): Promise<void> {
    return this.threadRequest("stepIn");
  }
  stepOut(): Promise<void> {
    return this.threadRequest("stepOut");
  }
  async pause(): Promise<void> {
    if (!this.client?.alive || this.state() !== "running") return;
    const tid = await this.resolveThread();
    if (tid === null) return;
    await this.client.request("pause", { threadId: tid }).catch((e) => this.opts.notify(String(e), "err"));
  }

  private async threadRequest(command: string): Promise<void> {
    if (!this.client?.alive || this.state() !== "paused") return;
    const tid = await this.resolveThread();
    if (tid === null) return;
    this.state.set("running");
    this.frames.set([]);
    this.scopes.set([]);
    this.selectedFrame.set(null);
    this.syncEditor();
    await this.client.request(command, { threadId: tid }).catch((e) => {
      this.opts.notify(String(e), "err");
    });
  }

  private async resolveThread(): Promise<number | null> {
    if (this.threadId !== null) return this.threadId;
    if (!this.client?.alive) return null;
    const body = await this.client.request<{ threads: { id: number; name: string }[] }>("threads").catch(() => null);
    this.threadId = body?.threads[0]?.id ?? null;
    return this.threadId;
  }

  private async onStopped(body: { threadId?: number; reason?: string; text?: string }): Promise<void> {
    const client = this.client;
    if (!client?.alive) return;
    if (body.threadId !== undefined) this.threadId = body.threadId;
    const tid = await this.resolveThread();
    if (tid === null) return;
    this.state.set("paused");
    if (body.reason === "exception" && body.text) this.opts.output("stderr", `\nPaused on exception: ${body.text}\n`);
    try {
      const st = await client.request<{ stackFrames: { id: number; name: string; line: number; source?: { path?: string } }[] }>("stackTrace", { threadId: tid, startFrame: 0, levels: 40 });
      const frames: Frame[] = st.stackFrames.map((f) => ({ id: f.id, name: f.name, path: f.source?.path ?? null, line: f.line }));
      this.frames.set(frames);
      if (frames[0]) {
        await this.selectFrame(frames[0].id);
        if (frames[0].path) {
          await this.opts.openFile(frames[0].path, frames[0].line);
        }
      }
    } catch (e) {
      this.opts.notify(`Debugger: ${String(e)}`, "err");
    }
    this.syncEditor();
  }

  /** Loads scopes and one level of variables for a frame; the UI calls this on frame click. */
  async selectFrame(frameId: number): Promise<void> {
    const client = this.client;
    if (!client?.alive) return;
    this.selectedFrame.set(frameId);
    const sc = await client.request<{ scopes: { name: string; variablesReference: number; expensive?: boolean }[] }>("scopes", { frameId }).catch(() => ({ scopes: [] }));
    const scopes: Scope[] = [];
    for (const s of sc.scopes) {
      const vars = s.expensive ? [] : await this.fetchVars(s.variablesReference);
      scopes.push({ name: s.name, variablesReference: s.variablesReference, variables: vars });
    }
    if (this.selectedFrame() === frameId) this.scopes.set(scopes);
    const frame = this.frames().find((f) => f.id === frameId);
    if (frame?.path && frame !== this.frames()[0]) await this.opts.openFile(frame.path, frame.line);
  }

  async expand(v: Var): Promise<void> {
    if (!v.variablesReference || v.children) return;
    v.children = await this.fetchVars(v.variablesReference);
    this.scopes.update((s) => [...s]);
  }

  private async fetchVars(ref: number): Promise<Var[]> {
    const client = this.client;
    if (!client?.alive || !ref) return [];
    const body = await client.request<{ variables: { name: string; value: string; type?: string; variablesReference: number }[] }>("variables", { variablesReference: ref }).catch(() => ({ variables: [] }));
    return body.variables
      .filter((x) => !/^(special variables|function variables|class variables)$/i.test(x.name))
      .map((x) => ({ name: x.name, value: x.value, type: x.type, variablesReference: x.variablesReference }));
  }

  async evaluate(expr: string): Promise<string> {
    const client = this.client;
    if (!client?.alive) throw new Error("No debug session");
    const frameId = this.selectedFrame() ?? this.frames()[0]?.id;
    const body = await client.request<{ result: string }>("evaluate", { expression: expr, frameId, context: "repl" });
    return body.result;
  }

  private async sendBreakpoints(path: string): Promise<void> {
    const client = this.client;
    if (!client?.alive) return;
    const lines = this.breakpoints()[path] ?? [];
    await client.request("setBreakpoints", { source: { path }, breakpoints: lines.map((line) => ({ line })), sourceModified: false });
  }

  isActive(): boolean {
    return this.state() === "running" || this.state() === "paused" || this.state() === "starting";
  }
}
