// The only file that talks to the Rust side. Everything else imports from here,
// so the frontend can also run in a plain browser (with stubs) during UI work.

import type { RunResult, SyntaxIssue } from "./types";
import type { PackFiles, PackSpec } from "./packformat";
import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface TauriWindow {
  __TAURI_INTERNALS__?: unknown;
}

export const inTauri = (): boolean => Boolean((window as unknown as TauriWindow).__TAURI_INTERNALS__);

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inTauri()) throw new Error(`Not running inside Tauri: cannot call ${cmd}`);
  return tauriInvoke<T>(cmd, args);
}

/** Variables the active pack sets on every process it starts (pack.json runtime.env). */
let packEnv: Record<string, string> = {};
export function setPackEnv(env: Record<string, string>): void {
  packEnv = env;
}
const withPackEnv = (env?: Record<string, string>): Record<string, string> => ({ ...packEnv, ...(env ?? {}) });

export interface GitFile {
  path: string;
  /** "M" modified, "A" added, "D" deleted, "R" renamed, "?" untracked, "C" conflict. */
  status: "M" | "A" | "D" | "R" | "?" | "C" | string;
  staged: boolean;
}

export interface GitStatus {
  root: string;
  branch: string;
  ahead: number;
  behind: number;
  files: GitFile[];
}

export interface RunEvent {
  runId: number;
  chunk: { stream: "stdout" | "stderr"; text: string } | { done: true; exitCode: number | null; durationMs: number };
}

/**
 * Runs `fn` once the window has drawn a frame, or right away when the window is hidden and draws
 * nothing. The timer is for a window that stops drawing after the frame was asked for.
 */
function afterFrame(fn: () => void): void {
  if (document.hidden) return fn();
  let ran = false;
  const once = () => {
    if (ran) return;
    ran = true;
    fn();
  };
  requestAnimationFrame(once);
  setTimeout(once, 250);
}

/**
 * Output of running programs, in bundles. Each bundle is confirmed to Rust after the frame that
 * shows it; Rust holds the program back while too many are unconfirmed. So output can never
 * arrive faster than the window draws it, however fast the program prints.
 */
export async function onRunOutput(handler: (e: RunEvent) => void): Promise<() => void> {
  if (!inTauri()) return () => {};
  return listen<RunEvent>("run-output", (e) => {
    const { runId, chunk } = e.payload;
    try {
      handler(e.payload);
    } finally {
      if (!("done" in chunk)) afterFrame(() => void tauriInvoke("run_ack", { runId }).catch(() => {}));
    }
  });
}

export interface TermOutput {
  id: number;
  data: string;
}
export interface TermExit {
  id: number;
  code: number | null;
}

/** Terminal session events, routed by session id. Returns a disposer for both listeners. */
export async function onTermEvent(handlers: { output: (e: TermOutput) => void; exit: (e: TermExit) => void }): Promise<() => void> {
  if (!inTauri()) return () => {};
  const a = await listen<TermOutput>("term-output", (e) => handlers.output(e.payload));
  const b = await listen<TermExit>("term-exit", (e) => handlers.exit(e.payload));
  return () => {
    a();
    b();
  };
}

export const api = {
  termOpen: (id: number, cwd: string | null, cols: number, rows: number, env?: Record<string, string>) => invoke<void>("term_open", { id, cwd, cols, rows, env: env ?? null }),
  termWrite: (id: number, data: string) => invoke<void>("term_write", { id, data }),
  /** Confirms one bundle of terminal output as shown; Rust holds the shell back without these. */
  termAck: (id: number) => invoke<void>("term_ack", { id }),
  termResize: (id: number, cols: number, rows: number) => invoke<void>("term_resize", { id, cols, rows }),
  termClose: (id: number) => invoke<void>("term_close", { id }),
  readFile: (path: string) => invoke<string>("read_file", { path }),
  writeFile: (path: string, contents: string) => invoke<void>("write_file", { path, contents }),
  listDir: (path: string) => invoke<{ name: string; path: string; isDir: boolean }[]>("list_dir", { path }),
  /** Starts a program. Output arrives on the "run-output" event; the promise resolves with the final result. */
  runProgram: (runId: number, argv: string[], cwd: string | null, packId: string) =>
    invoke<RunResult>("run_program", { runId, argv, cwd, packId, env: withPackEnv() }),
  killRun: (runId: number) => invoke<void>("kill_run", { runId }),
  writeStdin: (runId: number, text: string) => invoke<void>("write_stdin", { runId, text }),
  closeStdin: (runId: number) => invoke<void>("close_stdin", { runId }),
  checkSyntax: (argv: string[], code: string, packId: string) =>
    invoke<SyntaxIssue[]>("check_syntax", { argv, code, packId, env: withPackEnv() }),
  installedPacks: () => invoke<string[]>("installed_packs"),
  installPack: (packId: string) => invoke<void>("install_pack", { packId }),
  removePack: (packId: string) => invoke<void>("remove_pack", { packId }),
  readPack: (packId: string) => invoke<PackFiles>("read_pack", { packId }),
  readPackDir: (dir: string) => invoke<PackFiles>("read_pack_dir_cmd", { dir }),
  externalPacks: () => invoke<PackSpec[]>("external_packs"),
  installPackFromDir: (dir: string) => invoke<string>("install_pack_from_dir", { dir }),
  // git: `repo` is any path inside the repository; Rust resolves the root.
  gitStatus: (repo: string) => invoke<GitStatus>("git_status", { repo }),
  gitDiff: (repo: string, path: string, staged: boolean) => invoke<string>("git_diff", { repo, path, staged }),
  gitShowHead: (repo: string, path: string) => invoke<string>("git_show_head", { repo, path }),
  gitStage: (repo: string, paths: string[]) => invoke<void>("git_stage", { repo, paths }),
  gitUnstage: (repo: string, paths: string[]) => invoke<void>("git_unstage", { repo, paths }),
  gitDiscard: (repo: string, path: string) => invoke<void>("git_discard", { repo, path }),
  gitCommit: (repo: string, message: string) => invoke<string>("git_commit", { repo, message }),
  gitBranches: (repo: string) => invoke<{ current: string; branches: string[] }>("git_branches", { repo }),
  gitCheckout: (repo: string, branch: string) => invoke<void>("git_checkout", { repo, branch }),
  gitInit: (repo: string) => invoke<void>("git_init", { repo }),
  /** Where the pack's runtime lives, or null if not found. */
  resolveRuntime: (packId: string, program: string) => invoke<string | null>("resolve_runtime", { packId, program }),
  scratchPath: () => invoke<string>("scratch_path"),
  // workspace
  indexFiles: (root: string) => invoke<string[]>("index_files", { root }),
  searchText: (root: string, query: string, caseSensitive: boolean, maxResults = 500) =>
    invoke<{ path: string; line: number; col: number; text: string }[]>("search_text", { root, query, caseSensitive, maxResults }),
  createFile: (path: string) => invoke<void>("create_file", { path }),
  createDir: (path: string) => invoke<void>("create_dir", { path }),
  renamePath: (from: string, to: string) => invoke<void>("rename_path", { from, to }),
  deletePath: (path: string) => invoke<void>("delete_path", { path }),
  statMtime: (path: string) => invoke<number | null>("stat_mtime", { path }),
  pathExists: (path: string) => invoke<boolean>("path_exists", { path }),
  readTextFile: (path: string) => invoke<string>("read_text_file", { path }),
  // long-lived helper processes (language servers, debug adapters, test runs)
  // With `framed`, stdout is Content-Length framed (LSP, DAP): each proc-out event is one whole message body.
  procSpawn: (id: string, argv: string[], cwd: string | null, env?: Record<string, string>, framed = false) =>
    invoke<number>("proc_spawn", { id, argv, cwd, env: withPackEnv(env), framed }),
  procWrite: (id: string, data: string) => invoke<void>("proc_write", { id, data }),
  procKill: (id: string) => invoke<void>("proc_kill", { id }),
  procRunning: (id: string) => invoke<boolean>("proc_running", { id }),
  discoverEnvs: (root: string | null, spec: EnvSpecWire) => invoke<EnvInfo[]>("discover_envs", { root, spec }),
  watchDir: (root: string) => invoke<void>("watch_dir", { root }),
  unwatchDir: () => invoke<void>("unwatch_dir"),
  startupMs: (label: string) => invoke<number>("startup_ms", { label }),
  debugLog: (level: string, message: string) => invoke<void>("debug_log", { level, message }),
  devOpenFolder: () => invoke<string | null>("dev_open_folder"),
};

export interface EnvSpecWire {
  folders: string[];
  binary: string;
  windowsBinary?: string;
  versionArgv?: string[];
  globalCandidates?: string[];
  extraRoots?: string[];
}
export interface EnvInfo {
  binary: string;
  home: string;
  label: string;
  version: string;
  kind: "project" | "user" | "global";
}
export interface ProcOut {
  id: string;
  stream: "stdout" | "stderr";
  data: string;
}
export interface ProcExit {
  id: string;
  code: number | null;
}

/** Output and exit of helper processes started with api.procSpawn. */
export async function onProcEvents(h: { out?: (e: ProcOut) => void; exit?: (e: ProcExit) => void }): Promise<() => void> {
  if (!inTauri()) return () => {};
  const uns = await Promise.all([
    h.out ? listen<ProcOut>("proc-out", (e) => h.out!(e.payload)) : Promise.resolve(() => {}),
    h.exit ? listen<ProcExit>("proc-exit", (e) => h.exit!(e.payload)) : Promise.resolve(() => {}),
  ]);
  return () => uns.forEach((u) => u());
}

/** Paths changed under the watched project root. */
export async function onFsChanged(handler: (paths: string[]) => void): Promise<() => void> {
  if (!inTauri()) return () => {};
  return listen<string[]>("fs-changed", (e) => handler(e.payload));
}

/**
 * Reveal the window (it starts hidden). The native background is set to the page's canvas colour
 * first, so whatever WebKit has not painted yet is the right colour in either appearance.
 */
export async function showWindow(canvas: string): Promise<void> {
  if (!inTauri()) return;
  const { getCurrentWebviewWindow } = await import("@tauri-apps/api/webviewWindow");
  const w = getCurrentWebviewWindow();
  const rgb = canvas.match(/\d+(\.\d+)?/g)?.slice(0, 3).map((n) => Math.round(Number(n)));
  if (rgb && rgb.length === 3) await w.setBackgroundColor([rgb[0], rgb[1], rgb[2], 255]).catch(() => {});
  await w.show();
}

/** Calls back with the fullscreen state now and whenever the window resizes. */
export async function watchFullscreen(cb: (fullscreen: boolean) => void): Promise<void> {
  if (!inTauri()) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  const w = getCurrentWindow();
  const check = async () => cb(await w.isFullscreen().catch(() => false));
  await check();
  await w.onResized(() => void check());
}

export async function askDialog(message: string, title: string): Promise<boolean> {
  if (!inTauri()) return window.confirm(message);
  const { ask } = await import("@tauri-apps/plugin-dialog");
  return ask(message, { title, kind: "warning" });
}

/** Files or folders dropped onto the window. Returns a disposer. */
export async function onDrop(handler: (paths: string[]) => void): Promise<() => void> {
  if (!inTauri()) return () => {};
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  return getCurrentWebview().onDragDropEvent((e) => {
    if (e.payload.type === "drop") handler(e.payload.paths);
  });
}

export async function onCloseRequested(handler: () => Promise<boolean>): Promise<void> {
  if (!inTauri()) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().onCloseRequested(async (e) => {
    if (!(await handler())) e.preventDefault();
  });
}

export async function openFileDialog(): Promise<string | null> {
  if (!inTauri()) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: false });
  return typeof r === "string" ? r : null;
}

export async function openFolderDialog(): Promise<string | null> {
  if (!inTauri()) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: true });
  return typeof r === "string" ? r : null;
}

export async function saveFileDialog(defaultName: string): Promise<string | null> {
  if (!inTauri()) return null;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return save({ defaultPath: defaultName });
}
