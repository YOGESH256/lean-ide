// The language service: starts the pack's server, keeps it in sync with open documents, and
// exposes editor features (completion, hover, definition, references, rename, diagnostics).
//
// Diagnostics: setDiagnostics replaces the editor's whole diagnostic set, so while this service
// is "ready" the host turns the pack's syntax checker off (editor.setLanguage with a null
// checker); the server reports syntax errors too.

import { EditorView, type ViewUpdate } from "@codemirror/view";
import type { Extension, Text } from "@codemirror/state";
import type { CompletionSource } from "@codemirror/autocomplete";
import { api, inTauri } from "../bridge";
import { signal, type Signal } from "../store";
import { fillArgv, looksMissing, type ToolContext } from "../tooling";
import type { Editor } from "../editor";
import type { Documents, Doc } from "../documents";
import type { InstallHint, ToolingSlot } from "../types";
import { RpcClient } from "./client";
import {
  applyDiagnostics, completionSource, contentChanges, definitionClickExtension, firstLocation, fromUri, hoverExtension, offsetToPos, posToOffset, toUri,
  type Link, type LspContentChange, type LspDiagnostic, type LspLocation, type LspRange,
} from "./features";
import "../lsp.css";

type ServerConfig = NonNullable<ToolingSlot["languageServer"]>;

export interface ReferenceItem {
  path: string;
  line: number;
  col: number;
  preview: string;
}

export interface LanguageServiceOptions {
  editor: Editor;
  docs: Documents;
  notify: (text: string, kind?: "ok" | "err" | "info") => void;
  getContext: () => ToolContext;
  onMissing: (hint: InstallHint, stderr: string) => void;
  openFile: (path: string, line?: number, col?: number) => Promise<unknown>;
  showReferences: (title: string, items: ReferenceItem[]) => void;
}

export class LanguageService {
  readonly status: Signal<"off" | "starting" | "ready" | "error"> = signal<"off" | "starting" | "ready" | "error">("off");
  readonly serverName = signal("");
  private client: RpcClient | null = null;
  private config: ServerConfig | null = null;
  private root: string | null = null;
  private extensions: string[] = [];
  private key = "";
  /** uri -> version for documents the server knows about */
  private open = new Map<string, number>();
  private changeTimer = 0;
  /**
   * Edits not yet sent for one document: range edits when the server takes them, otherwise the
   * document to send whole. The text is only flattened when the message goes out, not per keystroke.
   */
  private pendingChange: { uri: string; edits: LspContentChange[]; full: Text | null } | null = null;
  /** The server accepts range edits (TextDocumentSyncKind.Incremental). */
  private incremental = false;
  private diagnostics = new Map<string, LspDiagnostic[]>();
  private missingReported = false;
  private hooked = false;
  private ext: Extension | null = null;

  constructor(private opts: LanguageServiceOptions) {}

  // ---- lifecycle ----------------------------------------------------------
  async start(config: ServerConfig, root: string | null, extensions: string[]): Promise<void> {
    if (!inTauri()) return;
    const ctx = this.opts.getContext();
    const key = JSON.stringify([config.argv, root, extensions, ctx.env]);
    if (key === this.key && this.client?.running) return;
    await this.stop();
    this.key = key;
    this.config = config;
    this.root = root;
    this.extensions = extensions;
    this.missingReported = false;
    this.installHooks();
    this.status.set("starting");

    const client = new RpcClient("lsp");
    this.client = client;
    client.onExit = (code) => this.handleExit(client, code);
    client.onNotification("textDocument/publishDiagnostics", (p) => this.onDiagnostics(p as { uri: string; diagnostics: LspDiagnostic[] }));
    client.onNotification("window/logMessage", () => {});
    client.onNotification("window/showMessage", (p) => {
      const m = p as { type: number; message: string };
      if (m.type <= 2) this.opts.notify(m.message, m.type === 1 ? "err" : "info");
    });
    client.onRequest("window/workDoneProgress/create", () => null);
    client.onRequest("client/registerCapability", () => null);
    client.onRequest("client/unregisterCapability", () => null);
    client.onRequest("workspace/configuration", (p) => {
      const items = (p as { items: { section?: string }[] }).items ?? [];
      return items.map((it) => sectionOf(config.settings ?? {}, it.section));
    });
    client.onRequest("window/showMessageRequest", (p) => {
      const m = p as { message: string };
      this.opts.notify(m.message, "info");
      return null;
    });
    client.onRequest("workspace/workspaceFolders", () => (root ? [{ uri: toUri(root), name: root.split("/").pop() }] : null));

    try {
      await client.start(fillArgv(config.argv, ctx), root, {});
      const init = await client.request<{ serverInfo?: { name?: string }; capabilities?: { textDocumentSync?: number | { change?: number } } }>("initialize", {
        processId: null,
        rootUri: root ? toUri(root) : null,
        rootPath: root,
        workspaceFolders: root ? [{ uri: toUri(root), name: root.split("/").pop() }] : null,
        clientInfo: { name: "Lean IDE", version: "0.1" },
        initializationOptions: config.initializationOptions ?? {},
        capabilities: {
          workspace: { configuration: true, workspaceFolders: true, didChangeConfiguration: { dynamicRegistration: false }, applyEdit: false },
          textDocument: {
            synchronization: { dynamicRegistration: false, willSave: false, didSave: true },
            completion: { completionItem: { snippetSupport: false, documentationFormat: ["markdown", "plaintext"], deprecatedSupport: true }, contextSupport: true },
            hover: { contentFormat: ["markdown", "plaintext"] },
            definition: { linkSupport: true },
            references: {},
            rename: { prepareSupport: false },
            publishDiagnostics: { relatedInformation: false, versionSupport: true },
          },
          window: { workDoneProgress: true },
        },
      });
      if (this.client !== client) return; // superseded while initializing
      this.serverName.set(init?.serverInfo?.name ?? config.argv[0]);
      const sync = init?.capabilities?.textDocumentSync;
      this.incremental = (typeof sync === "number" ? sync : sync?.change) === 2;
      client.notify("initialized", {});
      if (config.settings) client.notify("workspace/didChangeConfiguration", { settings: config.settings });
      this.status.set("ready");
      // Tell the server about everything already open.
      for (const d of this.opts.docs.docs()) this.openDoc(d);
    } catch (e) {
      if (this.client !== client) return;
      this.status.set("error");
      this.reportFailure(String(e), client.stderr);
    }
  }

  async stop(): Promise<void> {
    const c = this.client;
    this.client = null;
    this.key = "";
    this.open.clear();
    this.diagnostics.clear();
    clearTimeout(this.changeTimer);
    this.pendingChange = null;
    if (c?.running) {
      try {
        await Promise.race([c.request("shutdown"), new Promise((r) => setTimeout(r, 800))]);
        c.notify("exit");
      } catch {
        /* exiting anyway */
      }
      await c.kill();
    }
    if (this.status() !== "off") this.status.set("off");
    this.serverName.set("");
    this.applyActiveDiagnostics();
  }

  async restart(): Promise<void> {
    const cfg = this.config;
    const root = this.root;
    const exts = this.extensions;
    this.key = "";
    if (cfg) await this.start(cfg, root, exts);
  }

  private handleExit(client: RpcClient, code: number | null): void {
    if (this.client !== client) return;
    this.client = null;
    this.open.clear();
    if (this.status() === "off") return;
    this.status.set("error");
    this.reportFailure(`language server exited (code ${code ?? "?"})`, client.stderr);
  }

  private reportFailure(summary: string, stderr: string): void {
    if (this.config?.ifMissing && looksMissing(stderr) && !this.missingReported) {
      this.missingReported = true;
      this.opts.onMissing(this.config.ifMissing, stderr);
      return;
    }
    console.warn("language server:", summary, stderr.slice(-600));
  }

  // ---- document sync ------------------------------------------------------
  private owns(path: string | null): boolean {
    return !!path && this.extensions.some((x) => path.endsWith(x));
  }

  private installHooks(): void {
    if (this.hooked) return;
    this.hooked = true;
    const docs = this.opts.docs;
    const prevOpened = docs.onOpened;
    docs.onOpened = (d) => {
      prevOpened(d);
      this.openDoc(d);
    };
    const prevClosed = docs.onClosed;
    docs.onClosed = (d) => {
      prevClosed(d);
      if (d.path) this.closeUri(toUri(d.path));
    };
    const prevPath = docs.onPathChanged;
    docs.onPathChanged = (d, from) => {
      prevPath(d, from);
      if (from) this.closeUri(toUri(from));
      this.openDoc(d);
    };
  }

  private openDoc(d: Doc): void {
    if (!this.client?.running || this.status() !== "ready" || !d.path || !this.owns(d.path)) return;
    const uri = toUri(d.path);
    if (this.open.has(uri)) return;
    this.open.set(uri, 1);
    this.client.notify("textDocument/didOpen", { textDocument: { uri, languageId: this.config!.languageId, version: 1, text: this.opts.docs.textOf(d) } });
  }

  private closeUri(uri: string): void {
    if (!this.open.has(uri)) return;
    if (this.pendingChange?.uri === uri) this.pendingChange = null;
    this.open.delete(uri);
    this.diagnostics.delete(uri);
    this.client?.notify("textDocument/didClose", { textDocument: { uri } });
  }

  private scheduleChange(uri: string, u: ViewUpdate): void {
    // One document at a time: edits to another file send what is waiting first.
    if (this.pendingChange && this.pendingChange.uri !== uri) this.flushChange();
    const p = (this.pendingChange ??= { uri, edits: [], full: null });
    if (this.incremental && !p.full) p.edits.push(...contentChanges(u.changes, u.startState.doc));
    else {
      p.full = u.state.doc;
      p.edits = [];
    }
    clearTimeout(this.changeTimer);
    this.changeTimer = window.setTimeout(() => this.flushChange(), 150);
  }

  private flushChange(): void {
    const p = this.pendingChange;
    this.pendingChange = null;
    clearTimeout(this.changeTimer);
    if (!p || !this.client?.running || !this.open.has(p.uri)) return;
    const contentChanges = p.full ? [{ text: p.full.toString() }] : p.edits;
    if (!contentChanges.length) return;
    const version = (this.open.get(p.uri) ?? 1) + 1;
    this.open.set(p.uri, version);
    this.client.notify("textDocument/didChange", { textDocument: { uri: p.uri, version }, contentChanges });
  }

  private activeUri(): string | null {
    const p = this.opts.docs.active()?.path ?? null;
    return this.owns(p) ? toUri(p!) : null;
  }

  private onDiagnostics(p: { uri: string; diagnostics: LspDiagnostic[] }): void {
    this.diagnostics.set(p.uri, p.diagnostics ?? []);
    if (p.uri === this.activeUri()) this.applyActiveDiagnostics();
  }

  private applyActiveDiagnostics(): void {
    const uri = this.activeUri();
    const items = uri && this.status() === "ready" ? this.diagnostics.get(uri) ?? [] : [];
    const view = this.opts.editor.view;
    if (!uri && this.status() !== "ready") return; // leave the syntax checker's diagnostics alone
    applyDiagnostics(view, items);
  }

  /** Diagnostics for the status bar or a problems list: path, line, message, severity. */
  allDiagnostics(): { path: string; line: number; col: number; message: string; severity: number }[] {
    const out: { path: string; line: number; col: number; message: string; severity: number }[] = [];
    for (const [uri, list] of this.diagnostics) for (const d of list) out.push({ path: fromUri(uri), line: d.range.start.line + 1, col: d.range.start.character + 1, message: d.message, severity: d.severity ?? 1 });
    return out;
  }

  // ---- editor extension ---------------------------------------------------
  private link(): Link {
    return {
      ready: () => this.status() === "ready" && !!this.client?.running,
      activeUri: () => this.activeUri(),
      request: <T>(method: string, params: unknown) => {
        if (!this.client?.running) return Promise.reject(new Error("language server not running"));
        this.flushChange();
        return this.client.request<T>(method, params);
      },
      openLocation: (loc) => void this.openLocation(loc),
    };
  }

  /** The host installs this once (it survives restarts) and chains completionSource() into the pack grammar. */
  extension(): Extension {
    if (this.ext) return this.ext;
    const link = this.link();
    let lastUri: string | null = null;
    this.ext = [
      EditorView.updateListener.of((u) => {
        const uri = this.activeUri();
        if (uri !== lastUri) {
          lastUri = uri;
          const d = this.opts.docs.active();
          if (d) this.openDoc(d);
          this.applyActiveDiagnostics();
        }
        if (u.docChanged && uri && this.open.has(uri)) this.scheduleChange(uri, u);
      }),
      hoverExtension(link),
      definitionClickExtension(link),
    ];
    return this.ext;
  }

  completionSource(): CompletionSource {
    return completionSource(this.link());
  }

  // ---- commands -----------------------------------------------------------
  private async openLocation(loc: LspLocation): Promise<void> {
    const path = fromUri(loc.uri);
    await this.opts.openFile(path, loc.range.start.line + 1, loc.range.start.character + 1);
    const view = this.opts.editor.view;
    if (this.opts.docs.active()?.path === path) {
      const from = posToOffset(view.state.doc, loc.range.start);
      const to = posToOffset(view.state.doc, loc.range.end);
      view.dispatch({ selection: { anchor: from, head: to }, scrollIntoView: true });
      view.focus();
    }
  }

  private cursorParams(): { textDocument: { uri: string }; position: { line: number; character: number } } | null {
    const uri = this.activeUri();
    if (!uri || this.status() !== "ready") return null;
    const view = this.opts.editor.view;
    return { textDocument: { uri }, position: offsetToPos(view.state.doc, view.state.selection.main.head) };
  }

  async goToDefinition(): Promise<void> {
    const p = this.cursorParams();
    if (!p) return this.opts.notify("Code intelligence is not ready for this file.", "info");
    this.flushChange();
    try {
      const loc = firstLocation(await this.client!.request("textDocument/definition", p));
      if (!loc) return this.opts.notify("No definition found.", "info");
      await this.openLocation(loc);
    } catch (e) {
      this.opts.notify(String(e), "err");
    }
  }

  async findReferences(): Promise<void> {
    const p = this.cursorParams();
    if (!p) return this.opts.notify("Code intelligence is not ready for this file.", "info");
    this.flushChange();
    try {
      const res = (await this.client!.request<LspLocation[] | null>("textDocument/references", { ...p, context: { includeDeclaration: true } })) ?? [];
      const view = this.opts.editor.view;
      const activePath = this.opts.docs.active()?.path;
      const items: ReferenceItem[] = res.map((loc) => {
        const path = fromUri(loc.uri);
        let preview = "";
        if (path === activePath) preview = view.state.doc.line(Math.min(loc.range.start.line + 1, view.state.doc.lines)).text.trim();
        return { path, line: loc.range.start.line + 1, col: loc.range.start.character + 1, preview };
      });
      const word = view.state.wordAt(view.state.selection.main.head);
      const name = word ? view.state.doc.sliceString(word.from, word.to) : "symbol";
      if (!items.length) return this.opts.notify(`No references to ${name}.`, "info");
      this.opts.showReferences(`${items.length} reference${items.length === 1 ? "" : "s"} to ${name}`, items);
    } catch (e) {
      this.opts.notify(String(e), "err");
    }
  }

  async rename(): Promise<void> {
    const p = this.cursorParams();
    if (!p) return this.opts.notify("Code intelligence is not ready for this file.", "info");
    const view = this.opts.editor.view;
    const word = view.state.wordAt(view.state.selection.main.head);
    const current = word ? view.state.doc.sliceString(word.from, word.to) : "";
    const newName = window.prompt(`Rename ${current || "symbol"} to`, current);
    if (!newName || newName === current) return;
    this.flushChange();
    try {
      const edit = await this.client!.request<{ changes?: Record<string, { range: LspRange; newText: string }[]>; documentChanges?: { textDocument: { uri: string }; edits: { range: LspRange; newText: string }[] }[] } | null>("textDocument/rename", { ...p, newName });
      if (!edit) return this.opts.notify("Nothing to rename here.", "info");
      const perUri = new Map<string, { range: LspRange; newText: string }[]>();
      for (const [uri, edits] of Object.entries(edit.changes ?? {})) perUri.set(uri, edits);
      for (const dc of edit.documentChanges ?? []) if (dc.textDocument) perUri.set(dc.textDocument.uri, [...(perUri.get(dc.textDocument.uri) ?? []), ...dc.edits]);
      let files = 0;
      const activeUri = this.activeUri();
      const docs = this.opts.docs;
      for (const [uri, edits] of perUri) {
        const path = fromUri(uri);
        files++;
        const open = docs.find(path);
        if (open) {
          if (uri !== activeUri) docs.activate(open);
          const v = this.opts.editor.view;
          const changes = edits.map((e) => ({ from: posToOffset(v.state.doc, e.range.start), to: posToOffset(v.state.doc, e.range.end), insert: e.newText }));
          // The editor's update listener queues this edit for the server.
          v.dispatch({ changes, userEvent: "input" });
        } else {
          const text = await api.readFile(path);
          await api.writeFile(path, applyTextEdits(text, edits));
        }
      }
      // Return to where the user was.
      const back = activeUri ? docs.find(fromUri(activeUri)) : null;
      if (back && docs.active() !== back) docs.activate(back);
      this.opts.notify(`Renamed to ${newName} in ${files} file${files === 1 ? "" : "s"}.`, "ok");
    } catch (e) {
      this.opts.notify(String(e), "err");
    }
  }
}

function sectionOf(settings: Record<string, unknown>, section?: string): unknown {
  if (!section) return settings;
  let cur: unknown = settings;
  for (const part of section.split(".")) {
    if (!cur || typeof cur !== "object") return null;
    cur = (cur as Record<string, unknown>)[part];
  }
  return cur ?? null;
}

/** Applies LSP edits to plain text (for files that are not open). */
export function applyTextEdits(text: string, edits: { range: LspRange; newText: string }[]): string {
  const lines = text.split("\n");
  const offsets: number[] = [];
  let acc = 0;
  for (const l of lines) {
    offsets.push(acc);
    acc += l.length + 1;
  }
  const off = (p: { line: number; character: number }) => Math.min((offsets[p.line] ?? text.length) + p.character, text.length);
  const sorted = [...edits].sort((a, b) => off(b.range.start) - off(a.range.start));
  let out = text;
  for (const e of sorted) out = out.slice(0, off(e.range.start)) + e.newText + out.slice(off(e.range.end));
  return out;
}
