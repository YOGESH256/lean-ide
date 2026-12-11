// Boot: build the shell and wire the features. Nothing here knows a language.

import { h, clear, isMac } from "./core/dom";
import { icon, fileIcon, fileTone } from "./core/icons";
import { effect, persisted } from "./core/store";
import { Editor } from "./core/editor";
import { Documents } from "./core/documents";
import { Tabs } from "./core/tabs";
import { Palette, addPaletteSource, setFeatureGate, formatShortcut, type PaletteItem } from "./core/palette";
import { registerCommands, unregisterOwner, allCommands, matchesShortcut, commandsVersion } from "./core/commands";
import { Runner } from "./core/runner";
import { OutputPanel } from "./core/output";
import { Files, basename, dirname } from "./core/files";
import { Search } from "./core/search";
import { Packs } from "./core/packs";
import { Lessons } from "./core/lessons";
import { Terminal } from "./core/terminal";
import { Changes, DiffView } from "./core/git";
import { Welcome } from "./core/welcome";
import { installTooltips } from "./core/tooltip";
import { openMenu, type MenuEntry } from "./core/menu";
import { attachResizer } from "./core/resize";
import { loadFonts } from "./core/fonts";
import { Environments } from "./core/envs";
import { Tests } from "./core/tests";
import { LanguageService } from "./core/lsp/index";
import { Debugger } from "./core/debug/index";
import { DebugPane } from "./core/debug/ui";
import { fillArgv, runOnce, looksMissing, type ToolContext } from "./core/tooling";
import { flash, ripple, beat, sweep } from "./core/motion";
import type { InstallHint } from "./core/types";
import { api, inTauri, askDialog, onDrop, onCloseRequested, onFsChanged, showWindow, watchFullscreen, setPackEnv } from "./core/bridge";
import { catalog } from "./packs/catalog";
import type { Pack, CommandContext } from "./core/types";

const root = document.documentElement;
if (isMac()) root.classList.add("mac");
const app = document.getElementById("app")!;
const mark = (label: string) => inTauri() && api.startupMs(label).catch(() => 0);
void mark("script-start");
const fontsReady = loadFonts();
installTooltips();

// --- notifications -------------------------------------------------------
const toasts = h("div", { class: "toasts", "aria-live": "polite" });
function notify(text: string, kind: "ok" | "err" | "info" = "info"): void {
  const el = h("div", { class: `toast ${kind}`, role: "status" }, icon(kind === "ok" ? "circleCheck" : kind === "err" ? "alert" : "info", 16), h("div", { class: "toast-text" }, text));
  const dismiss = () => {
    if (el.classList.contains("leaving")) return;
    el.classList.add("leaving");
    setTimeout(() => el.remove(), 170);
  };
  el.addEventListener("click", dismiss);
  toasts.append(el);
  while (toasts.children.length > 3) toasts.firstElementChild!.remove();
  setTimeout(dismiss, kind === "err" ? 6500 : 3400);
}

// --- core objects --------------------------------------------------------
const editorHost = h("div", { class: "editor-host" });
const editor = new Editor(
  editorHost,
  () => void runCommandSafe("file.save"),
  () => void runCommandSafe("run.file"),
);
const docs = new Documents(editor, notify, () => packs.active()?.language.extensions[0] ?? ".txt");
const tabs = new Tabs(docs, (d) => docs.isDirty(d), () => editor.dirty());
const output = new OutputPanel();
output.setRunShortcut(formatShortcut("Mod-Enter"));
output.setGoToLine((line) => {
  editor.goToLine(line);
  requestAnimationFrame(() => {
    const el = editorHost.querySelector<HTMLElement>(".cm-activeLine");
    if (el) beat(el);
  });
});
output.setSourceLine((line) => editor.lineText(line));
const runner = new Runner();
const terminal = new Terminal();
const changes = new Changes(notify);
const diff = new DiffView();

const lessons = new Lessons(
  () => editor.getCode(),
  async (packId, lessonId, step, code, fresh) => {
    const ext = packs.active()?.language.extensions[0] ?? ".txt";
    const rel = `lessons/${packId}/${lessonId}-${step + 1}${ext}`;
    const cur = docs.currentPath();
    if (fresh && cur && cur.endsWith(rel)) await docs.resetDraft(code);
    else await docs.openDraft(rel, code, !fresh);
  },
  notify,
  formatShortcut("Mod-Shift-Enter"),
);
setFeatureGate((f) => lessons.isUnlocked(f));

const files = new Files(
  {
    openFile: (p) => (p ? docs.open(p) : docs.open()),
    currentPath: () => docs.currentPath(),
    recentFiles: () => docs.recentPaths(),
    onFolderChange: (folder) => onFolderChange(folder),
    pathRenamed: (from, to) => docs.pathMoved(from, to),
    pathDeleted: (p) => docs.pathDeleted(p),
  },
  () => packs.active()?.language.extensions ?? [],
  notify,
);
const search = new Search((p, line) => docs.open(p, line));
const packs = new Packs(catalog, (pack) => applyPack(pack), notify);
const palette = new Palette();
const envs = new Environments();
const lsp = new LanguageService({
  editor,
  docs,
  notify,
  getContext: () => toolCtx(),
  onMissing: (hint) => offerInstall(hint, "Code intelligence"),
  openFile: (p, line, col) => docs.open(p, line, col).then(() => {
    if (line) requestAnimationFrame(() => { const el = editorHost.querySelector<HTMLElement>(".cm-activeLine"); if (el) beat(el); });
  }),
  showReferences: (title, items) => {
    setSegment("search");
    search.showList(title, items.map((r) => ({ path: r.path, line: r.line, col: r.col, preview: r.preview })), (r) => void docs.open(r.path, r.line, r.col));
  },
});
const dbg = new Debugger({
  editor,
  docs,
  notify,
  getContext: () => toolCtx(),
  onMissing: (hint) => offerInstall(hint, "The debugger"),
  openFile: (p, line) => docs.open(p, line),
  output: (stream, text) => output.chunk({ kind: "text", stream: stream === "stderr" ? "stderr" : "stdout", text }),
});
const debugPane = new DebugPane(dbg);
const tests = new Tests({
  notify,
  getContext: () => toolCtx(),
  onMissing: (hint) => offerInstall(hint, "The test runner"),
  openFile: (p, line) => docs.open(p, line).then(() => {
    if (line) requestAnimationFrame(() => { const el = editorHost.querySelector<HTMLElement>(".cm-activeLine"); if (el) beat(el); });
  }),
  showFailure: (t, message) => {
    showBottom("output");
    output.start(t.name);
    output.chunk({ kind: "text", stream: "stderr", text: message.endsWith("\n") ? message : message + "\n" });
    output.done({ exitCode: 1, stdout: "", stderr: message, durationMs: t.durationMs ?? 0 }, message);
    flash(bottom, "err");
  },
});

/** Everything a pack tool needs filled into its argv. */
function toolCtx(): ToolContext {
  const envFallback = packs.active()?.tooling.environments?.globalCandidates?.[0] ?? null;
  return { env: envs.binary(), envHome: envs.home(), envFallback, root: files.folder(), file: docs.currentPath() };
}

/** One shared "this tool is missing" path: a note in the output with a one-click install. */
function offerInstall(hint: InstallHint | undefined, what: string): void {
  if (!hint) return notify(`${what} is not available in this environment.`, "err");
  showBottom("output");
  output.offer(hint.message, "Install now", async () => {
    await runProgramArgv(fillArgv(hint.installArgv, toolCtx()), "install", undefined);
    void envs.refresh();
  });
}

function onFolderChange(folder: string | null): void {
  docs.persist(folder);
  terminal.setCwd(folder);
  envs.setRoot(folder);
  void search.setRoot(folder);
  void changes.setRepo(folder);
  tests.configure(packs.active()?.tooling.tests, folder);
  if (folder) setSegment("files");
}

// --- run pipeline --------------------------------------------------------
runner.setListener({ onStart: (l) => output.start(l), onChunk: (c) => output.chunk(c), onDone: () => {} });
output.setInput(
  (line) => runner.write(line),
  () => runner.endInput(),
);

async function resolveArgv(template: string[], pack: Pack, file: string | null): Promise<string[] | null> {
  const filled = fillArgv(template, { ...toolCtx(), file });
  const program = filled[0];
  // "{env}" already resolved to an interpreter path; bare names go through bundled-first lookup.
  const resolved = program.includes("/") || !inTauri() ? program : await api.resolveRuntime(pack.manifest.id, program);
  if (!resolved) {
    output.start(pack.runtime.label);
    output.message(`${pack.runtime.label} is not available on this computer. Pick an environment from the status bar, or install ${program}.`);
    showBottom("output");
    return null;
  }
  return [resolved, ...filled.slice(1)];
}

/** Run an already-filled argv in the output panel (installs, pack commands). */
async function runProgramArgv(argv: string[], label: string, ifMissing?: InstallHint): Promise<void> {
  const pack = packs.active();
  if (!pack) return;
  showBottom("output");
  const stop = sweep(bottom);
  const result = await runner.run(argv, files.folder() ?? null, pack.manifest.id, label);
  stop();
  if (result.superseded) return;
  output.done(result, result.stderrSeen);
  if (ifMissing && result.exitCode !== 0 && looksMissing(result.stderrSeen)) offerInstall(ifMissing, label);
}

/** What the last Run concluded; read by dev scenarios. */
let lastRun: { exitCode: number | null; stdout: string; errorKind: string | null; errorLine: number | null } | null = null;

async function runFile(): Promise<void> {
  lastRun = null;
  const pack = packs.active();
  if (!pack) return notify("Install a pack first.", "err");
  if (docs.isEmpty()) return notify("Open or create a file to run it.", "info");
  // Bind everything to the document that was active when Run was pressed, before any await.
  const doc = docs.current;
  const lessonId = lessons.current()?.lessonId ?? null;
  if (!doc) return;
  const written = await docs.ensureOnDisk(doc);
  if (!written) return notify(inTauri() ? "Could not write the file to run it. Resolve the conflict and try again." : "Running needs the desktop app.", "err");
  const { path: file, text: snapshot } = written;
  if (!pack.language.extensions.some((x) => file.endsWith(x))) {
    return notify(`${basename(file)} is not a ${pack.manifest.name} file. Open a ${pack.language.extensions.join(" or ")} file to run it.`, "err");
  }
  const argv = await resolveArgv(pack.runtime.command, pack, file);
  if (!argv) return;
  showBottom("output");
  const cwd = files.folder() ?? dirname(file);
  const stop = sweep(bottom);
  const result = await runner.run(argv, cwd, pack.manifest.id, basename(file));
  stop();
  if (result.superseded) return;
  const error = output.done(result, result.stderrSeen);
  lastRun = { exitCode: result.exitCode, stdout: result.stdout, errorKind: error?.kind ?? null, errorLine: error?.line ?? null };
  flash(bottom, result.exitCode === 0 ? "ok" : result.exitCode === null ? "accent" : "err");
  lessons.recordRun({ stdout: result.stdout, error, exitCode: result.exitCode, code: snapshot, lessonId });
  void changes.refresh();
}

async function runProgram(argv: string[], label: string, ifMissing?: { message: string; installArgv: string[] }, reloadsFile?: boolean): Promise<void> {
  const pack = packs.active();
  if (!pack) return;
  const doc = docs.current;
  const file = doc?.path ?? null;
  let given = "";
  if (reloadsFile && doc) {
    // The tool reads the file from disk, so "what it was given" is the text the save wrote, not the
    // buffer afterwards. If the save was refused, or typing continued during it, do not format.
    await docs.saveQuiet(doc);
    if (docs.isDirty(doc)) return notify("Could not save before formatting (edited during save, or the file has a conflict). Try again.", "err");
    given = doc.saved;
  }
  const full = await resolveArgv(argv, pack, file);
  if (!full) return;
  showBottom("output");
  const result = await runner.run(full, files.folder() ?? (file ? dirname(file) : null), pack.manifest.id, label);
  if (result.superseded) return;
  output.done(result, result.stderrSeen);
  if (reloadsFile && doc && file && result.exitCode === 0) {
    const text = await api.readFile(file);
    docs.applyRewrite(doc, text, given);
  }
  if (ifMissing && result.exitCode !== 0 && /No module named|not found|command not found|ENOENT/i.test(result.stderrSeen)) {
    output.offer(ifMissing.message, "Install now", () => runProgram(ifMissing.installArgv, "install"));
  }
}

async function debugCurrent(): Promise<void> {
  const doc = docs.current;
  if (!doc) return;
  const written = await docs.ensureOnDisk(doc);
  if (!written) return notify("Could not write the file to debug it.", "err");
  showBottom("debug");
  await dbg.start(written.path);
}

const commandContext: CommandContext = {
  getCode: () => editor.getCode(),
  setCode: (c) => editor.replaceAll(c),
  currentFile: () => docs.currentPath(),
  runFile,
  runProgram,
  notify,
};

// --- pack switching: swap every slot, no restart --------------------------
function ownsFile(pack: Pack | null, file: string | null): boolean {
  return !!pack && (!file || pack.language.extensions.some((x) => file.endsWith(x)));
}

function syncLanguage(): void {
  const pack = packs.active();
  const file = docs.currentPath();
  if (!pack || !ownsFile(pack, file)) return editor.setLanguage(null, null);
  const check = pack.runtime.syntaxCheck;
  const serverReady = lsp.status() === "ready";
  // With a language server publishing diagnostics, the stdin syntax check would only duplicate them.
  editor.setLanguage(
    pack.language,
    check && inTauri() && !serverReady
      ? async (code) => {
          const argv = await resolveArgv(check, pack, docs.currentPath());
          return argv ? api.checkSyntax(argv, code, pack.manifest.id) : [];
        }
      : null,
    pack.tooling.languageServer ? [lsp.completionSource()] : [],
  );
}

/** Starts or stops the pack's language server as pack, folder or environment change. */
function syncLanguageServer(): void {
  const pack = packs.active();
  const cfg = pack?.tooling.languageServer;
  if (!pack || !cfg || !inTauri()) return void lsp.stop();
  // While environments are being looked up the selection still belongs to the previous folder.
  // Starting now would start the server twice, and requests in between hit one being replaced.
  if (pack.tooling.environments && envs.busy()) return;
  if (!envs.binary() && cfg.argv[0] === "{env}") return void lsp.stop();
  void lsp.start(cfg, files.folder(), pack.language.extensions);
}

function applyPack(pack: Pack | null): void {
  unregisterOwner("pack");
  setPackEnv(pack?.runtime.env ?? {});
  if (!pack) {
    editor.setLanguage(null, null);
    output.setPack(null, null);
    lessons.setPack(null, null);
    envs.setSpec(null);
    tests.configure(undefined, files.folder());
    dbg.configure(undefined);
    switcherName.textContent = "No pack";
    switcherMark.textContent = "–";
    switcherMark.style.removeProperty("--mark");
    return;
  }
  syncLanguage();
  output.setPack(pack.output, pack.diagnostics);
  lessons.setPack(pack.manifest.id, pack.lessons, pack.manifest.name);
  envs.setSpec(pack.tooling.environments ?? null);
  tests.configure(pack.tooling.tests, files.folder());
  dbg.configure(pack.tooling.debugger);
  registerCommands(
    pack.commands.commands.map((c) => ({
      id: `pack.${c.id}`,
      title: c.title,
      group: pack.manifest.name,
      owner: "pack",
      shortcut: c.shortcut,
      feature: c.feature,
      icon: "bolt",
      run: () => c.run(commandContext),
    })),
  );
  switcherName.textContent = pack.manifest.name;
  switcherMark.textContent = pack.manifest.name[0].toUpperCase();
  const tone = fileTone(`x${pack.language.extensions[0] ?? ""}`);
  switcherMark.style.setProperty("--mark", tone === "plain" ? "var(--accent)" : `var(--ft-${tone})`);
  files.rerender();
}

function openProjectMenu(anchor: Element): void {
  const folder = files.folder();
  const recents = files.recentFolders().filter((f) => f !== folder).slice(0, 6);
  const entries: MenuEntry[] = [];
  if (folder) entries.push({ heading: tildify(folder) });
  entries.push({ label: "Open folder…", icon: "folderOpen", hint: formatShortcut("Mod-Shift-o"), run: () => files.openFolder() });
  if (recents.length) {
    entries.push({ sep: true }, { heading: "Recent projects" });
    for (const r of recents) entries.push({ label: basename(r), icon: "folder", hint: tildify(dirname(r)), run: () => files.openFolder(r) });
  }
  if (folder) {
    entries.push(
      { sep: true },
      { label: "Copy path", icon: "copy", run: () => void navigator.clipboard?.writeText(folder) },
      { label: "Close folder", icon: "x", run: () => files.closeFolder() },
    );
  }
  openMenu(entries, anchor, { minWidth: 260 });
}

function tildify(p: string): string {
  return p.replace(/^\/Users\/[^/]+/, "~").replace(/^\/home\/[^/]+/, "~");
}

function openPackMenu(anchor: Element): void {
  const entries: MenuEntry[] = [{ heading: "Packs" }];
  const activeId = packs.activeId();
  for (const e of packs.entries()) {
    const id = e.manifest.id;
    const installed = packs.installed().includes(id);
    entries.push({
      label: e.manifest.name,
      icon: "package",
      checked: id === activeId,
      hint: id === activeId ? undefined : installed ? "Switch" : "Install",
      run: () => (installed ? packs.switchTo(id) : packs.install(id)),
    });
  }
  entries.push({ sep: true }, { label: "Add pack from folder…", icon: "packagePlus", run: () => packs.addFromFolder() });
  const active = packs.entries().find((e) => e.manifest.id === activeId);
  if (active) {
    entries.push({
      label: `Remove ${active.manifest.name}…`,
      icon: "trash",
      danger: true,
      run: async () => {
        if (await askDialog(`Remove the ${active.manifest.name} pack? Your files and lesson drafts stay on disk.`, "Remove pack")) await packs.remove(active.manifest.id);
      },
    });
  }
  openMenu(entries, anchor, { minWidth: 240 });
}

// --- layout: sidebar -----------------------------------------------------
type Segment = "learn" | "files" | "search" | "changes" | "tests";
type Bottom = "output" | "terminal" | "debug";

interface Layout {
  sidebar: number;
  bottom: number;
  sidebarHidden: boolean;
  bottomOpen: boolean;
  segment: Segment;
}
const layoutStore = persisted<Layout>("lean.layout", { sidebar: 268, bottom: 240, sidebarHidden: false, bottomOpen: true, segment: "learn" });
// Defaults first, so a layout saved by an older build (missing keys) still loads.
const L: Layout = Object.assign({ sidebar: 268, bottom: 240, sidebarHidden: false, bottomOpen: true, segment: "learn" as Segment }, layoutStore());
const saveLayout = () => layoutStore.set({ ...L });

const switcherMark = h("span", { class: "mark" }, "L");
const switcherName = h("span", { class: "name" }, "Lean IDE");
const switcher = h("button", { class: "switcher", "data-tip": "Switch or manage packs", onClick: () => openPackMenu(switcher) }, switcherMark, switcherName, h("span", { class: "chev" }, icon("chevron", 12)));
const hideSidebarBtn = h("button", { class: "icon-btn", "data-tip": "Hide sidebar", "data-kbd": "Mod-b", onClick: () => toggleSidebar() }, icon("panelLeft", 16));
const sidebarTop = h("div", { class: "sidebar-top", "data-tauri-drag-region": true }, switcher, h("span", { class: "grow", "data-tauri-drag-region": true }), hideSidebarBtn);

const NAV: { id: Segment; icon: string; label: string; kbd?: string }[] = [
  { id: "learn", icon: "learn", label: "Learn" },
  { id: "files", icon: "folder", label: "Files", kbd: "Mod-Shift-e" },
  { id: "search", icon: "search", label: "Search", kbd: "Mod-Shift-f" },
  { id: "changes", icon: "branch", label: "Changes", kbd: "Mod-Shift-g" },
  { id: "tests", icon: "circleCheck", label: "Tests", kbd: "Mod-Shift-t" },
];
const changesDot = h("span", { class: "nav-dot", hidden: true });
const navButtons = {} as Record<Segment, HTMLButtonElement>;
for (const n of NAV) {
  navButtons[n.id] = h("button", { ...(n.kbd ? { "data-tip": n.label, "data-kbd": n.kbd } : {}), "aria-label": n.label, role: "tab", onClick: () => setSegment(n.id) }, icon(n.icon, 17), h("span", {}, n.label), n.id === "changes" ? changesDot : null);
}
const nav = h("nav", { class: "nav", role: "tablist" }, h("span", { class: "nav-indicator" }), ...NAV.map((n) => navButtons[n.id]));
nav.style.setProperty("--n", String(NAV.length));
const panes: Record<Segment, HTMLElement> = { learn: lessons.root, files: files.root, search: search.root, changes: changes.root, tests: tests.root };

function setSegment(which: Segment): void {
  if (L.sidebarHidden) toggleSidebar(false);
  L.segment = which;
  nav.style.setProperty("--i", String(NAV.findIndex((n) => n.id === which)));
  for (const n of NAV) {
    panes[n.id].hidden = n.id !== which;
    navButtons[n.id].classList.toggle("on", n.id === which);
    navButtons[n.id].setAttribute("aria-selected", String(n.id === which));
  }
  if (which === "search") search.focus();
  if (which === "changes") void changes.refresh();
  flash(panes[which]);
  saveLayout();
}

const sidebarResizer = h("div", { class: "resizer resizer-x", "data-tip": "Drag to resize, double-click to reset" });
const sidebar = h("aside", { class: "sidebar" }, sidebarTop, nav, lessons.root, files.root, search.root, changes.root, tests.root, sidebarResizer);

function toggleSidebar(hidden = !L.sidebarHidden): void {
  L.sidebarHidden = hidden;
  applyLayout();
  saveLayout();
  setTimeout(() => terminal.fit(), 260);
}

// --- layout: title bar ---------------------------------------------------
const showSidebarBtn = h("button", { class: "icon-btn", "data-tip": "Show sidebar", "data-kbd": "Mod-b", onClick: () => toggleSidebar(false) }, icon("panelLeft", 16));
const crumbs = h("div", { class: "crumbs", "data-tauri-drag-region": true });
const commandPill = h(
  "button",
  { class: "command-pill", "data-tip": "Search files, commands and lessons", "data-kbd": "Mod-k", onClick: () => palette.open() },
  icon("search", 14),
  h("span", { class: "grow" }, "Search or run a command"),
  h("span", { class: "kbd-group" }, h("kbd", {}, isMac() ? "⌘" : "Ctrl"), h("kbd", {}, "K")),
);
const runBtn: HTMLButtonElement = h("button", { class: "primary run-btn", "data-tip": "Run the current file", "data-kbd": "Mod-Enter", onClick: (e) => (ripple(runBtn, e as MouseEvent), void runCommandSafe("run.file")) }, icon("play", 12), "Run");
const stopBtn = h("button", { class: "run-btn running", hidden: true, "data-tip": "Stop the program", "data-kbd": "Mod-.", onClick: () => void runner.stop() }, icon("stop", 12), "Stop");
const panelBtn = h("button", { class: "icon-btn", "data-tip": "Toggle panel", "data-kbd": "Mod-j", onClick: () => toggleBottom() }, icon("panelBottom", 16));
const titlebar = h(
  "div",
  { class: "titlebar", "data-tauri-drag-region": true },
  h("div", { class: "titlebar-left", "data-tauri-drag-region": true }, showSidebarBtn, crumbs),
  commandPill,
  h("div", { class: "titlebar-right", "data-tauri-drag-region": true }, panelBtn, runBtn, stopBtn),
);

function crumb(label: string | Node, cls: string, tip: string, run: () => void): HTMLElement {
  return h("button", { class: `crumb ${cls}`, "data-tip": tip, onClick: run }, typeof label === "string" ? h("span", { class: "truncate" }, label) : label);
}

function renderCrumbs(): void {
  clear(crumbs);
  const d = docs.active();
  const folder = files.folder();
  const sep = () => h("span", { class: "crumb-sep", "data-tauri-drag-region": true }, "/");
  const project: HTMLElement = h(
    "button",
    { class: `crumb project${folder ? "" : " none"}`, "data-tip": folder ? "Switch project" : "Open a project", "data-kbd": "Mod-Shift-o", onClick: () => openProjectMenu(project) },
    icon(folder ? "folder" : "folderOpen", 14),
    h("span", { class: "truncate" }, folder ? basename(folder) : "Open folder"),
    h("span", { class: "chev" }, icon("chevron", 11)),
  );
  crumbs.append(project);
  if (!d || d.placeholder) return;
  const path = d.path;
  if (path && docs.isDraft(path)) {
    crumbs.append(sep(), crumb("Lesson practice", "", "A private draft for this lesson step", () => setSegment("learn")), sep());
  } else if (path && folder && path.startsWith(folder + "/")) {
    const dirs = path.slice(folder.length + 1).split("/").slice(0, -1);
    const shown = dirs.length > 2 ? ["…", ...dirs.slice(-1)] : dirs;
    crumbs.append(sep());
    for (const part of shown) crumbs.append(crumb(part, "", part === "…" ? dirs.join("/") : part, () => setSegment("files")), sep());
  } else crumbs.append(sep());
  const name = path ? basename(path) : "Untitled";
  const dirty = editor.dirty();
  crumbs.append(
    h(
      "button",
      { class: "crumb file", "data-tip": path ?? "Not saved yet", "data-tip-sub": dirty ? "(unsaved)" : "", "data-kbd": "Mod-p", onClick: () => palette.open("/") },
      fileIcon(name, 14),
      h("span", { class: "truncate" }, name),
      dirty ? h("span", { class: "dirty" }) : null,
    ),
  );
}

// --- layout: sheet (tabs, editor, bottom panel) ---------------------------
const welcome = new Welcome({
  course: () => {
    const pack = packs.active();
    if (!pack || !lessons.lessons().length) return null;
    const next = lessons.nextLesson();
    const { done, total } = lessons.summary();
    return { name: pack.manifest.name, next: next ? { title: next.title, index: lessons.lessons().indexOf(next) } : null, done, total };
  },
  continueLearning: () => {
    const next = lessons.nextLesson();
    setSegment("learn");
    if (next) lessons.open(next.id);
  },
  openFolder: () => void files.openFolder(),
  openFile: () => void docs.open(),
  newFile: () => void docs.newUntitled(),
  quickOpen: () => palette.open("/"),
  palette: () => palette.open(),
  terminal: () => showBottom("terminal"),
  hasFolder: () => !!files.folder(),
  recentFolders: () => files.recentFolders(),
  recentFiles: () => docs.recentPaths(),
  openRecentFolder: (p) => void files.openFolder(p),
  openRecentFile: (p) => void docs.open(p),
});
const editorArea = h("div", { class: "editor-area" }, editorHost, welcome.root, diff.root);

const bottomTabs: Record<Bottom, HTMLButtonElement> = {
  output: h("button", { class: "bottom-tab", "data-tip": "Program output", "data-kbd": "Mod-j", onClick: () => showBottom("output") }, "Output"),
  terminal: h("button", { class: "bottom-tab", "data-tip": "Terminal", "data-kbd": "Mod-`", onClick: () => showBottom("terminal") }, "Terminal"),
  debug: h("button", { class: "bottom-tab", hidden: true, "data-tip": "Debugger: stack and variables", onClick: () => showBottom("debug") }, "Debug"),
};
const toolsSlot = h("div", { style: "display:contents" });
const collapseBtn = h("button", { class: "icon-btn sm collapse", "data-tip": "Hide panel", "data-kbd": "Mod-j", onClick: () => toggleBottom() }, icon("chevron", 14));
const bottomBar = h("div", { class: "bottom-bar" }, bottomTabs.output, bottomTabs.terminal, bottomTabs.debug, toolsSlot, h("span", { class: "grow" }), collapseBtn);
const bottomResizer = h("div", { class: "resizer resizer-y" });
const bottom = h("div", { class: "bottom" }, bottomResizer, bottomBar, output.root, terminal.root, debugPane.root);
const sheet = h("div", { class: "sheet" }, tabs.root, editorArea, bottom);
const mainCol = h("main", { class: "main-col" }, titlebar, sheet);

let currentBottom: Bottom = "output";
function showBottom(which: Bottom): void {
  currentBottom = which;
  if (!L.bottomOpen) {
    L.bottomOpen = true;
    applyLayout();
    saveLayout();
  }
  output.root.hidden = which !== "output";
  terminal.root.hidden = which !== "terminal";
  debugPane.root.hidden = which !== "debug";
  for (const k of Object.keys(bottomTabs) as Bottom[]) bottomTabs[k].classList.toggle("on", k === which);
  toolsSlot.replaceChildren(which === "output" ? output.tools : which === "terminal" ? terminal.tools : debugPane.tools);
  if (which === "terminal") {
    requestAnimationFrame(() => {
      terminal.fit();
      if (!terminal.hasSession()) void terminal.open().then(() => terminal.focus());
      else terminal.focus();
    });
  }
}
function toggleBottom(open = !L.bottomOpen): void {
  L.bottomOpen = open;
  applyLayout();
  saveLayout();
  if (open) showBottom(currentBottom);
  else editor.focus();
}

// --- layout: status bar --------------------------------------------------
const sbBranchText = h("span", {});
const sbBranch = h("button", { class: "item", "data-tip": "Changes", "data-kbd": "Mod-Shift-g", "data-tip-pos": "top", onClick: () => setSegment("changes") }, icon("branch", 13), sbBranchText);
const sbChanges = h("button", { class: "item", "data-tip": "Uncommitted changes", "data-tip-pos": "top", onClick: () => setSegment("changes") });
const sbProblems = h("button", { class: "item", "data-tip": "Go to the next problem", "data-tip-pos": "top", onClick: () => editor.nextProblem() });
const sbCursor = h("button", { class: "item", "data-tip": "Go to line", "data-kbd": "Mod-g", "data-tip-pos": "top", onClick: () => palette.open(":") }, "Ln 1, Col 1");
const sbLang = h("button", { class: "item", "data-tip": "Language pack", "data-tip-pos": "top", onClick: () => openPackMenu(sbLang) });
const sbEnv = h("button", { class: "item", "data-tip": "Environment used to run, check and complete code", "data-tip-pos": "top", onClick: () => openEnvMenu(sbEnv) });
const sbLsp = h("button", { class: "item", hidden: true, "data-tip": "Language server: completions, hover, go to definition", "data-tip-pos": "top", onClick: () => void lsp.restart() });

function openEnvMenu(anchor: Element): void {
  const list = envs.list();
  const cur = envs.selected();
  const entries: MenuEntry[] = [{ heading: files.folder() ? `Environment for ${basename(files.folder()!)}` : "Environment" }];
  const groups: [string, string][] = [["project", "In this project"], ["user", "On this computer"], ["global", "System"]];
  for (const [kind, label] of groups) {
    const items = list.filter((e) => e.kind === kind);
    if (!items.length) continue;
    entries.push({ heading: label });
    for (const e of items) entries.push({ label: `${e.version}`, hint: e.kind === "global" ? e.binary : e.label, icon: "package", checked: e === cur, run: () => { envs.select(e); notify(`Using ${envs.label()}`, "ok"); } });
  }
  if (!list.length) entries.push({ label: envs.busy() ? "Looking for environments…" : "No interpreter found", disabled: true, run: () => {} });
  entries.push({ sep: true });
  if (envs.canCreate()) {
    entries.push({
      label: "Create .venv in this project",
      icon: "plus",
      run: async () => {
        const argv = envs.createArgv();
        if (!argv) return;
        await runProgramArgv(argv, "create environment");
        await envs.refresh();
        const made = envs.list().find((e) => e.kind === "project");
        if (made) {
          envs.select(made);
          notify(`Created and selected ${envs.label()}`, "ok");
        }
      },
    });
  }
  entries.push({ label: "Look again", icon: "refresh", run: () => envs.refresh() });
  openMenu(entries, anchor, { minWidth: 280 });
}
const sbMeter = h("i", {});
const sbLessonsText = h("span", {});
const sbLessons = h(
  "button",
  { class: "item", "data-tip": "Continue learning", "data-tip-pos": "top", onClick: () => { setSegment("learn"); const n = lessons.nextLesson(); if (n && !lessons.current()) lessons.open(n.id); } },
  icon("learn", 13),
  h("span", { class: "meter" }, sbMeter),
  sbLessonsText,
);
const statusbar = h(
  "footer",
  { class: "statusbar" },
  sbBranch,
  sbChanges,
  sbProblems,
  tests.tools,
  h("span", { class: "grow" }),
  sbCursor,
  sbLsp,
  sbEnv,
  sbLang,
  sbLessons,
);

app.append(h("div", { class: "body" }, sidebar, mainCol), statusbar);
document.body.append(palette.root, toasts);

function applyLayout(): void {
  app.style.setProperty("--sidebar-w", `${L.sidebar}px`);
  app.style.setProperty("--bottom-h", `${L.bottom}px`);
  app.classList.toggle("sidebar-hidden", L.sidebarHidden);
  app.classList.toggle("bottom-closed", !L.bottomOpen);
  showSidebarBtn.hidden = !L.sidebarHidden;
  collapseBtn.setAttribute("data-tip", L.bottomOpen ? "Hide panel" : "Show panel");
}
attachResizer(sidebarResizer, app, {
  axis: "x",
  get: () => L.sidebar,
  set: (px) => {
    L.sidebar = px;
    applyLayout();
  },
  min: 220,
  max: () => Math.min(460, innerWidth - 520),
  reset: () => {
    L.sidebar = 268;
    applyLayout();
  },
  collapseBelow: 150,
  onCollapse: () => toggleSidebar(true),
  onEnd: () => {
    saveLayout();
    terminal.fit();
  },
});
attachResizer(bottomResizer, app, {
  axis: "y",
  invert: true,
  get: () => L.bottom,
  set: (px) => {
    L.bottom = px;
    applyLayout();
  },
  min: 120,
  max: () => Math.max(160, sheet.clientHeight - 160),
  reset: () => {
    L.bottom = 240;
    applyLayout();
  },
  collapseBelow: 80,
  onCollapse: () => toggleBottom(false),
  onEnd: () => {
    saveLayout();
    terminal.fit();
  },
});
window.addEventListener("resize", () => {
  const max = Math.max(160, sheet.clientHeight - 160);
  if (L.bottom > max) {
    L.bottom = max;
    applyLayout();
  }
});

// --- commands ------------------------------------------------------------
registerCommands([
  { id: "palette.open", title: "Command palette", group: "Lean IDE", shortcut: "Mod-k", icon: "command", when: () => !palette.isOpen(), run: () => palette.toggle() },
  { id: "quickOpen", title: "Go to file…", group: "Lean IDE", shortcut: "Mod-p", icon: "file", run: () => palette.open("/") },
  { id: "run.file", title: "Run file", group: "Lean IDE", shortcut: "Mod-Enter", icon: "play", run: runFile },
  { id: "run.stop", title: "Stop running program", group: "Lean IDE", shortcut: "Mod-.", icon: "stop", when: () => runner.running(), run: () => runner.stop() },
  { id: "view.sidebar", title: "Toggle sidebar", group: "Lean IDE", shortcut: "Mod-b", icon: "panelLeft", run: () => toggleSidebar() },
  { id: "view.terminal", title: "Toggle terminal", group: "Lean IDE", shortcut: "Mod-`", icon: "terminal", run: () => (currentBottom === "terminal" && L.bottomOpen ? toggleBottom(false) : showBottom("terminal")) },
  { id: "view.output", title: "Toggle output panel", group: "Lean IDE", shortcut: "Mod-j", icon: "panelBottom", run: () => (currentBottom === "output" && L.bottomOpen ? toggleBottom(false) : showBottom("output")) },
  { id: "view.search", title: "Search in project", group: "Lean IDE", shortcut: "Mod-Shift-f", icon: "search", run: () => setSegment("search") },
  { id: "view.files", title: "Show files", group: "Lean IDE", shortcut: "Mod-Shift-e", icon: "folder", run: () => setSegment("files") },
  { id: "view.changes", title: "Show changes", group: "Lean IDE", shortcut: "Mod-Shift-g", icon: "branch", run: () => setSegment("changes") },
  { id: "view.learn", title: "Show lessons", group: "Lean IDE", icon: "learn", run: () => setSegment("learn") },
  { id: "view.tests", title: "Show tests", group: "Lean IDE", shortcut: "Mod-Shift-t", icon: "circleCheck", run: () => setSegment("tests") },
  { id: "tests.runAll", title: "Run all tests", group: "Tests", icon: "play", when: () => !!packs.active()?.tooling.tests && !!files.folder(), run: () => { setSegment("tests"); return tests.runAll(); } },
  { id: "tests.runFile", title: "Run tests in this file", group: "Tests", icon: "play", when: () => !!packs.active()?.tooling.tests && !!docs.currentPath(), run: () => { setSegment("tests"); return tests.runFile(docs.currentPath()!); } },
  { id: "tests.rerunFailed", title: "Rerun failed tests", group: "Tests", icon: "circleX", when: () => tests.summary().failed > 0, run: () => tests.rerunFailed() },
  { id: "tests.refresh", title: "Find tests again", group: "Tests", icon: "refresh", when: () => !!packs.active()?.tooling.tests, run: () => tests.discover() },
  { id: "view.focusEditor", title: "Focus editor", group: "Lean IDE", shortcut: "Escape", run: () => (diff.isOpen() ? (diff.hide(), editor.focus()) : editor.focus()) },
  { id: "file.new", title: "New file", group: "Files", shortcut: "Mod-n", icon: "filePlus", run: () => void docs.newUntitled() },
  { id: "file.open", title: "Open file…", group: "Files", shortcut: "Mod-o", run: () => docs.open() },
  { id: "file.openFolder", title: "Open folder…", group: "Files", shortcut: "Mod-Shift-o", icon: "folderOpen", run: () => files.openFolder() },
  { id: "file.closeFolder", title: "Close folder", group: "Files", when: () => !!files.folder(), run: () => files.closeFolder() },
  { id: "file.save", title: "Save", group: "Files", shortcut: "Mod-s", run: () => docs.save() },
  { id: "file.saveAll", title: "Save all", group: "Files", shortcut: "Mod-Alt-s", run: () => docs.saveAll() },
  { id: "file.close", title: "Close file", group: "Files", shortcut: "Mod-w", icon: "x", when: () => !docs.isEmpty(), run: () => docs.close() },
  { id: "file.closeOthers", title: "Close other files", group: "Files", when: () => docs.docs().length > 1, run: () => docs.closeOthers() },
  { id: "file.switchRecent", title: "Switch to last file", group: "Files", shortcut: "Ctrl-Tab", when: () => docs.docs().length > 1, run: () => docs.switchRecent() },
  { id: "packs.menu", title: "Switch pack…", group: "Packs", icon: "package", run: () => openPackMenu(switcher) },
  { id: "packs.add", title: "Add pack from folder…", group: "Packs", icon: "packagePlus", run: () => packs.addFromFolder() },
  { id: "git.refresh", title: "Refresh changes", group: "Changes", icon: "refresh", run: () => changes.refresh() },
  { id: "git.stageAll", title: "Stage all changes", group: "Changes", icon: "plus", when: () => !!changes.status()?.files.some((f) => !f.staged), run: () => changes.stage(changes.status()!.files.filter((f) => !f.staged).map((f) => f.path)) },
  { id: "git.unstageAll", title: "Unstage all", group: "Changes", icon: "minus", when: () => !!changes.status()?.files.some((f) => f.staged), run: () => changes.unstage(changes.status()!.files.filter((f) => f.staged).map((f) => f.path)) },
  { id: "git.commit", title: "Commit staged changes…", group: "Changes", icon: "commit", when: () => !!changes.status(), run: () => { setSegment("changes"); requestAnimationFrame(() => changes.focusMessage()); } },
  { id: "git.init", title: "Initialize git repository", group: "Changes", icon: "branch", when: () => changes.status() === null && !!files.folder(), run: () => changes.init() },
  { id: "lessons.next", title: "Continue next lesson", group: "Lessons", icon: "learn", when: () => lessons.nextLesson() !== null && lessons.current() === null, run: () => { setSegment("learn"); lessons.open(lessons.nextLesson()!.id); } },
  { id: "lessons.check", title: "Check this step", group: "Lessons", shortcut: "Mod-Shift-Enter", icon: "check", when: () => lessons.current() !== null, run: () => void lessons.check() },
  { id: "lessons.close", title: "Back to all lessons", group: "Lessons", when: () => lessons.current() !== null, run: () => lessons.closeLesson() },
  { id: "lessons.unlockAll", title: "Unlock every feature (skip lessons)", group: "Lessons", icon: "lock", when: () => !lessons.unlockAll(), run: () => { lessons.unlockAll.set(true); notify("All features unlocked.", "ok"); } },
  { id: "lessons.relock", title: "Re-lock features (follow lessons)", group: "Lessons", icon: "lock", when: () => lessons.unlockAll(), run: () => lessons.unlockAll.set(false) },
  { id: "debug.start", title: "Debug file", group: "Debug", shortcut: "F5", icon: "bug", when: () => dbg.available && !dbg.isActive() && !docs.isEmpty(), run: debugCurrent },
  { id: "debug.continue", title: "Continue", group: "Debug", shortcut: "F5", icon: "play", when: () => dbg.state() === "paused", run: () => dbg.continue_() },
  { id: "debug.pause", title: "Pause", group: "Debug", icon: "pause", when: () => dbg.state() === "running", run: () => dbg.pause() },
  { id: "debug.stepOver", title: "Step over", group: "Debug", shortcut: "F10", icon: "stepOver", when: () => dbg.state() === "paused", run: () => dbg.stepOver() },
  { id: "debug.stepIn", title: "Step into", group: "Debug", shortcut: "F11", icon: "stepIn", when: () => dbg.state() === "paused", run: () => dbg.stepIn() },
  { id: "debug.stepOut", title: "Step out", group: "Debug", shortcut: "Shift-F11", icon: "stepOut", when: () => dbg.state() === "paused", run: () => dbg.stepOut() },
  { id: "debug.stop", title: "Stop debugging", group: "Debug", shortcut: "Shift-F5", icon: "stop", when: () => dbg.isActive(), run: () => dbg.stop() },
  { id: "debug.restart", title: "Restart debugging", group: "Debug", icon: "restart", when: () => dbg.isActive(), run: () => dbg.restart() },
  { id: "debug.toggleBreakpoint", title: "Toggle breakpoint", group: "Debug", shortcut: "F9", icon: "dot", when: () => !!docs.currentPath(), run: () => { const p = docs.currentPath(); if (p) dbg.toggleBreakpoint(p, editor.view.state.doc.lineAt(editor.view.state.selection.main.head).number); } },
  { id: "code.definition", title: "Go to definition", group: "Code", shortcut: "F12", icon: "arrowRight", when: () => lsp.status() === "ready", run: () => lsp.goToDefinition() },
  { id: "code.references", title: "Find references", group: "Code", shortcut: "Shift-F12", icon: "search", when: () => lsp.status() === "ready", run: () => lsp.findReferences() },
  { id: "code.rename", title: "Rename symbol…", group: "Code", shortcut: "F2", icon: "pencil", when: () => lsp.status() === "ready", run: () => lsp.rename() },
  { id: "code.restart", title: "Restart code intelligence", group: "Code", icon: "refresh", when: () => lsp.status() !== "off", run: () => lsp.restart() },
  { id: "code.format", title: "Format file", group: "Code", shortcut: "Mod-Shift-i", icon: "sparkle", when: () => !!packs.active()?.tooling.formatter, run: () => formatCurrent() },
  { id: "env.pick", title: "Choose environment…", group: "Code", icon: "package", when: () => !!packs.active()?.tooling.environments, run: () => openEnvMenu(sbEnv) },
  { id: "editor.find", title: "Find and replace", group: "Editor", shortcut: "Mod-f", icon: "search", run: () => void editor.actions.find() },
  { id: "editor.goToLine", title: "Go to line…", group: "Editor", shortcut: "Mod-g", icon: "hash", run: () => palette.open(":") },
  { id: "editor.nextProblem", title: "Go to next problem", group: "Editor", shortcut: "F8", icon: "alert", run: () => editor.nextProblem() },
  { id: "editor.toggleComment", title: "Toggle comment", group: "Editor", shortcut: "Mod-/", run: () => void editor.actions.toggleComment() },
  { id: "editor.selectNext", title: "Select next occurrence", group: "Editor", shortcut: "Mod-d", run: () => void editor.actions.selectNext() },
  { id: "editor.selectAllMatches", title: "Select all occurrences", group: "Editor", shortcut: "Mod-Shift-l", run: () => void editor.actions.selectAllMatches() },
  { id: "editor.moveUp", title: "Move line up", group: "Editor", shortcut: "Alt-ArrowUp", run: () => void editor.actions.moveLineUp() },
  { id: "editor.moveDown", title: "Move line down", group: "Editor", shortcut: "Alt-ArrowDown", run: () => void editor.actions.moveLineDown() },
  { id: "editor.duplicate", title: "Duplicate line", group: "Editor", shortcut: "Shift-Alt-ArrowDown", run: () => void editor.actions.duplicateLine() },
  { id: "editor.deleteLine", title: "Delete line", group: "Editor", shortcut: "Mod-Shift-k", run: () => void editor.actions.deleteLine() },
  { id: "editor.indent", title: "Indent", group: "Editor", shortcut: "Mod-]", run: () => void editor.actions.indent() },
  { id: "editor.outdent", title: "Outdent", group: "Editor", shortcut: "Mod-[", run: () => void editor.actions.outdent() },
  { id: "editor.foldAll", title: "Fold all", group: "Editor", run: () => void editor.actions.foldAll() },
  { id: "editor.unfoldAll", title: "Unfold all", group: "Editor", run: () => void editor.actions.unfoldAll() },
]);

addPaletteSource({
  items: () => {
    const q = palette.query();
    const items: PaletteItem[] = [];
    if (q.startsWith(":") && /^\d+$/.test(q.slice(1))) {
      items.push({ id: "goto", title: `Go to line ${q.slice(1)}`, group: "Editor", kind: "command", icon: "hash", run: () => editor.goToLine(Number(q.slice(1))) });
    }
    if (q.startsWith("/")) {
      const hits = search.quickOpen(q.slice(1).trim());
      for (const hit of hits) items.push({ id: `file:${hit.abs}`, title: hit.rel, group: "Files", kind: "file", run: () => void docs.open(hit.abs) });
      if (!hits.length) for (const p of docs.recentPaths()) items.push({ id: `file:${p}`, title: basename(p), group: "Recent", kind: "file", run: () => void docs.open(p) });
    }
    for (const d of docs.docs()) if (d.path && d !== docs.current) items.push({ id: `open:${d.path}`, title: basename(d.path), group: "Open files", kind: "file", run: () => docs.activate(d) });
    for (const r of files.recentFolders()) if (r !== files.folder()) items.push({ id: `project:${r}`, title: `Open ${basename(r)}`, group: "Recent projects", kind: "command", icon: "folder", run: () => files.openFolder(r) });
    for (const l of lessons.lessons()) items.push({ id: `lesson:${l.id}`, title: l.title, group: "Lessons", kind: "lesson", icon: "learn", run: () => { setSegment("learn"); lessons.open(l.id); } });
    for (const e of packs.entries()) {
      if (packs.installed().includes(e.manifest.id) && packs.activeId() !== e.manifest.id) items.push({ id: `pack:${e.manifest.id}`, title: `Switch to ${e.manifest.name} pack`, group: "Packs", kind: "command", icon: "package", run: () => packs.switchTo(e.manifest.id) });
      if (!packs.installed().includes(e.manifest.id)) items.push({ id: `pack-install:${e.manifest.id}`, title: `Install ${e.manifest.name} pack`, group: "Packs", kind: "command", icon: "package", run: () => packs.install(e.manifest.id) });
    }
    return items;
  },
});

async function runCommandSafe(id: string): Promise<void> {
  const cmd = allCommands().find((c) => c.id === id);
  if (!cmd) return;
  try {
    await cmd.run();
  } catch (e) {
    notify(String(e), "err");
    console.error(e);
  }
}

const EDITOR_OWNED = new Set(["Mod-f", "Mod-/", "Mod-d", "Mod-Shift-l", "Alt-ArrowUp", "Alt-ArrowDown", "Shift-Alt-ArrowDown", "Mod-Shift-k", "Mod-]", "Mod-["]);
const TERMINAL_PASSTHROUGH = ["Mod-k", "Mod-`", "Mod-j", "Mod-p", "Mod-b", "Mod-Shift-e", "Mod-Shift-f", "Mod-Shift-g", "Mod-Shift-t", "F5", "Shift-F5", "F9", "F10", "F11", "Shift-F11"];
window.addEventListener("keydown", (e) => {
  if (palette.isOpen() && e.key !== "Escape") return;
  if (document.querySelector(".menu")) return; // menus own the keyboard while open
  const inEditor = editorHost.contains(document.activeElement);
  const inTerminal = terminal.root.contains(document.activeElement);
  for (const c of allCommands()) {
    if (!c.shortcut || !matchesShortcut(c.shortcut, e)) continue;
    if (inEditor && EDITOR_OWNED.has(c.shortcut)) return;
    if (inTerminal && !TERMINAL_PASSTHROUGH.includes(c.shortcut)) return;
    if (c.feature && !lessons.isUnlocked(c.feature)) continue;
    if (c.when && !c.when()) continue;
    if (c.id === "view.focusEditor" && palette.isOpen()) continue;
    e.preventDefault();
    void runCommandSafe(c.id);
    return;
  }
});

// --- wiring --------------------------------------------------------------
changes.onOpenDiff = async (path, staged) => {
  const s = changes.status();
  if (!s) return;
  diff.show(path, await api.gitDiff(s.root, path, staged), staged ? "staged" : "working copy");
};
diff.onClose = () => {
  diff.hide();
  editor.focus();
};

effect(() => {
  docs.active();
  docs.docs();
  editor.dirty();
  files.folder();
  renderCrumbs();
});
effect(() => {
  const r = runner.running();
  runBtn.hidden = r;
  stopBtn.hidden = !r;
});
effect(() => {
  lessons.progress();
  packs.active();
  const { done, total } = lessons.summary();
  sbLessons.hidden = !total;
  sbLessonsText.textContent = `${done}/${total}`;
  sbMeter.style.width = total ? `${(done / total) * 100}%` : "0";
});
effect(() => {
  const s = changes.status();
  const n = s?.files.length ?? 0;
  sbBranch.hidden = !s;
  sbBranchText.textContent = changes.branchLabel();
  sbChanges.hidden = !s || !n;
  sbChanges.replaceChildren(h("span", { class: "dot", style: "background:var(--warn)" }), `${n} changed`);
  changesDot.hidden = !n;
  changesDot.textContent = n > 99 ? "99+" : String(n);
});
effect(() => {
  commandsVersion();
});
effect(() => {
  docs.active();
  files.rerender();
});
let lastLangFile: string | null | undefined;
effect(() => {
  const f = docs.active()?.path ?? null;
  const pack = packs.active();
  if (f !== lastLangFile) {
    lastLangFile = f;
    syncLanguage();
  }
  const owned = ownsFile(pack, f);
  sbLang.replaceChildren(pack && owned ? icon("package", 13) : icon("fileText", 13), pack && owned ? pack.runtime.label : f ? (f.includes(".") ? f.slice(f.lastIndexOf(".") + 1).toUpperCase() : "Plain text") : "Plain text");
});
// The welcome view stands in for the editor while nothing is open.
effect(() => {
  docs.docs();
  docs.active();
  editor.dirty();
  lessons.progress();
  packs.active();
  files.folder();
  const empty = docs.isEmpty();
  welcome.root.hidden = !empty;
  sheet.classList.toggle("is-empty", empty);
  editorHost.inert = empty;
  if (empty) welcome.render();
});
editor.onCursor((line, col) => (sbCursor.textContent = `Ln ${line}, Col ${col}`));
editor.setExtraExtensions([lsp.extension(), dbg.extension()]);
effect(() => {
  docs.active();
  dbg.syncEditor();
});
effect(() => {
  const st = dbg.state();
  bottomTabs.debug.hidden = st === "idle" && !dbg.lastError();
  if (st === "starting") showBottom("debug");
  if (st === "paused") flash(bottom, "accent");
  if (st === "running" || st === "starting") bottomTabs.debug.classList.add("live");
  else bottomTabs.debug.classList.remove("live");
});
effect(() => {
  packs.active();
  files.folder();
  envs.selected();
  envs.busy();
  syncLanguageServer();
});
effect(() => {
  const st = lsp.status();
  const name = lsp.serverName();
  sbLsp.hidden = st === "off";
  sbLsp.className = `item${st === "error" ? " err" : ""}`;
  sbLsp.replaceChildren(
    st === "starting" ? icon("loader", 13) : icon(st === "ready" ? "sparkle" : "alert", 13),
    st === "starting" ? "Starting code intelligence" : st === "ready" ? name || "Code intelligence" : "Code intelligence stopped",
  );
  sbLsp.querySelector(".icon-loader")?.classList.add("spin");
  if (st === "ready") flash(editorHost);
  syncLanguage();
});
effect(() => {
  const e = envs.selected();
  envs.list();
  const spec = packs.active()?.tooling.environments;
  sbEnv.hidden = !spec;
  sbEnv.replaceChildren(icon(e ? (e.kind === "project" ? "folderGit" : "package") : "alert", 13), e ? envs.label() : envs.busy() ? "Finding environments…" : "No interpreter");
  sbEnv.classList.toggle("warn", !e && !envs.busy());
  sbEnv.classList.add("changed");
  setTimeout(() => sbEnv.classList.remove("changed"), 300);
  terminal.setEnv(envs.terminalEnv());
});
// Format on save, when the pack declares a formatter for it.
async function formatDoc(doc: import("./core/documents").Doc, force: boolean): Promise<void> {
  const pack = packs.active();
  const f = pack?.tooling.formatter;
  if (!pack || !f || (!f.onSave && !force) || !doc.path || !ownsFile(pack, doc.path) || docs.isDraft(doc.path)) return;
  const given = doc.saved;
  const argv = fillArgv(f.argv, { ...toolCtx(), file: doc.path });
  let res;
  try {
    res = await runOnce(argv, files.folder() ?? dirname(doc.path), undefined, 20_000);
  } catch (e) {
    return offerInstall(f.ifMissing, "The formatter");
  }
  if (res.code !== 0) {
    if (looksMissing(res.stderr)) offerInstall(f.ifMissing, "The formatter");
    return;
  }
  const text = await api.readFile(doc.path).catch(() => null);
  if (text !== null && text !== given) {
    docs.applyRewrite(doc, text, given);
    if (force) notify("Formatted", "ok");
  } else if (force) notify("Already formatted", "ok");
}
docs.onSaved = (doc) => formatDoc(doc, false);
async function formatCurrent(): Promise<void> {
  const doc = docs.current;
  if (!doc) return;
  if (!doc.path) return notify("Save the file first, then format.", "info");
  await docs.saveQuiet(doc);
  if (docs.isDirty(doc)) return notify("Could not save before formatting. Try again.", "err");
  await formatDoc(doc, true);
}
editor.onProblems((n) => {
  sbProblems.className = `item${n ? " err" : ""}`;
  sbProblems.replaceChildren(icon(n ? "circleX" : "circleCheck", 13), n ? `${n} problem${n === 1 ? "" : "s"}` : "No problems");
});
sbProblems.replaceChildren(icon("circleCheck", 13), "No problems");

// Autosave: the edited document (not whichever is active when the timer fires), 800 ms after its last edit.
const autosaveTimers = new Map<number, number>();
docs.onClosed = (doc) => {
  clearTimeout(autosaveTimers.get(doc.id));
  autosaveTimers.delete(doc.id);
};
editor.onChange(() => {
  const doc = docs.current;
  if (!doc) return;
  if (!doc.path) docs.noteUntitledEdit();
  clearTimeout(autosaveTimers.get(doc.id));
  autosaveTimers.set(
    doc.id,
    window.setTimeout(() => {
      autosaveTimers.delete(doc.id);
      void docs.saveQuiet(doc).then(() => changes.refresh()).catch((e) => notify(String(e), "err"));
    }, 800),
  );
});

// External changes: refresh the tree and re-read open files.
let fsTimer = 0;
let fsPaths = new Set<string>();
void onFsChanged((paths) => {
  for (const p of paths) fsPaths.add(p);
  clearTimeout(fsTimer);
  fsTimer = window.setTimeout(() => {
    const batch = [...fsPaths];
    fsPaths = new Set();
    void files.onChanged(batch);
    void docs.checkExternal(batch);
    void changes.refresh();
    void search.reindex();
  }, 300);
});
window.addEventListener("focus", () => void docs.checkExternal());

void onCloseRequested(async () => {
  await docs.saveAll();
  const dirty = docs.docs().filter((d) => docs.isDirty(d));
  if (!dirty.length) return true;
  const save = await askDialog(`Save ${dirty.length === 1 ? "your untitled file" : `${dirty.length} unsaved files`} before closing?`, "Unsaved changes");
  if (!save) {
    await docs.discardUntitledBackup();
    return true;
  }
  for (const d of dirty) if (!(await docs.save(d))) return false;
  return true;
});

void onDrop(async (paths) => {
  const p = paths[0];
  if (!p) return;
  const isDir = await api.listDir(p).then(() => true, () => false);
  if (isDir) await files.openFolder(p);
  else await docs.open(p);
});

void watchFullscreen((fs) => root.classList.toggle("fullscreen", fs));

if (import.meta.env.DEV && inTauri()) {
  // The native webview's console is not visible from the terminal; forward what matters.
  const fmt = (a: unknown) => (a instanceof Error ? `${a.message}\n${a.stack ?? ""}` : typeof a === "string" ? a : JSON.stringify(a));
  const send = (level: string, args: unknown[]) => void api.debugLog(level, args.map(fmt).join(" ")).catch(() => {});
  const origError = console.error.bind(console);
  const origWarn = console.warn.bind(console);
  console.error = (...a: unknown[]) => (origError(...a), send("error", a));
  console.warn = (...a: unknown[]) => (origWarn(...a), send("warn", a));
  window.addEventListener("error", (e) => send("error", [e.message, `${e.filename}:${e.lineno}`]));
  window.addEventListener("unhandledrejection", (e) => send("error", ["unhandled rejection:", e.reason]));
}

if (import.meta.env.DEV) {
  (window as unknown as { __lean: unknown }).__lean = {
    output, lessons, notify, docs, files, changes, diff, terminal, editor, palette,
    setTheme: (t: "light" | "dark" | null) => (t ? (root.dataset.theme = t) : delete root.dataset.theme),
  };
}

// --- start ---------------------------------------------------------------
applyLayout();
setSegment(L.segment);
showBottom("output");
if (!L.bottomOpen) toggleBottom(false);

void (async () => {
  // A hidden window gets no animation frames in WebKit, so wait on fonts and a layout tick instead.
  const reveal = fontsReady.then(() => new Promise<void>((r) => setTimeout(r, 16)));
  const boot = (async () => {
    await packs.init();
    void mark("pack-ready");
    const folder = docs.sessionFolder();
    if (folder && inTauri()) await files.openFolder(folder).catch(() => files.closeFolder());
    const restored = await docs.restore();
    if (!restored && !folder) setSegment(lessons.lessons().length ? "learn" : "files");
    return restored;
  })();
  // Show the window after the first painted frame with fonts, and after the session is back if that
  // is quick, so the user does not see the welcome view flash before their files.
  await Promise.all([reveal, Promise.race([boot, new Promise((r) => setTimeout(r, 300))])]);
  void mark("first-frame");
  void showWindow(getComputedStyle(document.body).backgroundColor);
  await boot;
  if (!docs.isEmpty()) editor.focus();
  void mark("interactive");
  if (import.meta.env.DEV && inTauri()) {
    const devMarker = await api.devOpenFolder().catch(() => null);
    if (devMarker?.trim().startsWith("{")) {
      const { runScenario } = await import("./core/devscenario");
      await runScenario(devMarker, {
        openFolder: (p) => files.openFolder(p),
        openFile: (p, line, col) => docs.open(p, line, col),
        currentPath: () => docs.currentPath(),
        cursor: () => {
          const head = editor.view.state.selection.main.head;
          const line = editor.view.state.doc.lineAt(head);
          return { line: line.number, col: head - line.from + 1 };
        },
        lsp,
        tests,
        dbg,
        envLabel: () => envs.label(),
        format: () => formatCurrent(),
        codeAt: () => editor.lineText(editor.view.state.doc.lineAt(editor.view.state.selection.main.head).number) ?? "",
        installPack: async (dir) => {
          await packs.addFromDir(dir, false);
          return packs.activeId() ?? "";
        },
        switchPack: (id) => packs.switchTo(id),
        activePack: () => packs.activeId(),
        run: async () => {
          await runFile();
          return lastRun;
        },
        type: (text) => editor.view.dispatch(editor.view.state.replaceSelection(text), { userEvent: "input.type" }),
        undo: () => void editor.actions.undo(),
        save: () => docs.save().then(() => {}),
        dirty: () => editor.dirty(),
        newFile: () => void docs.newUntitled(),
        untitled: () => docs.docs().filter((d) => !d.path && !d.placeholder).map((d) => docs.textOf(d)),
        stop: () => runner.stop(),
        terminal: {
          show: async () => {
            showBottom("terminal");
            if (!terminal.hasSession()) await terminal.open();
            await new Promise((r) => setTimeout(r, 1500)); // let the shell print its prompt
          },
          send: (data) => terminal.send(data),
          text: () => terminal.text(),
        },
      });
    } else if (devMarker) {
      await files.openFolder(devMarker);
      const tree = document.querySelectorAll(".tree-row").length;
      void api.debugLog("info", `dev open ${devMarker}: ${tree} rows in the tree, git ${changes.status() ? changes.branchLabel() : "none"}`);
    }
  }
})();
