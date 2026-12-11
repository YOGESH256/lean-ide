// Shared helpers for the tooling slot: placeholder substitution and the per-process id scheme.
// Every tool (language server, formatter, test runner, debug adapter) is argv from the pack with
// these placeholders filled in by the core.

export interface ToolContext {
  /** Selected environment's interpreter, or null when none is chosen. */
  env: string | null;
  /** Program to use for {env} when no environment is selected: the pack's first global candidate. */
  envFallback?: string | null;
  /** The environment's home folder (bin dir parent), or null. */
  envHome: string | null;
  /** Project root, or null when no folder is open. */
  root: string | null;
  /** Current file, or null. */
  file: string | null;
  /** Path where a tool should write its report (tests). */
  report?: string;
  /** Selected test ids, joined for {tests}. */
  tests?: string[];
}

/**
 * Fills {env} {home} {root} {dir} {file} {report} {tests}. Unknown placeholders are left as is, and so
 * is {env} when there is neither a selected environment nor a fallback from the pack.
 */
export function fillArgv(argv: string[], ctx: ToolContext): string[] {
  const dir = ctx.file ? ctx.file.slice(0, Math.max(ctx.file.lastIndexOf("/"), ctx.file.lastIndexOf("\\"))) : ctx.root ?? "";
  const out: string[] = [];
  for (const a of argv) {
    if (a === "{tests}") {
      out.push(...(ctx.tests ?? []));
      continue;
    }
    out.push(
      a
        .replace(/\{env\}/g, ctx.env ?? ctx.envFallback ?? "{env}")
        .replace(/\{home\}/g, ctx.envHome ?? "")
        .replace(/\{root\}/g, ctx.root ?? dir)
        .replace(/\{dir\}/g, dir)
        .replace(/\{file\}/g, ctx.file ?? "")
        .replace(/\{report\}/g, ctx.report ?? ""),
    );
  }
  return out;
}

/** Deep-substitutes placeholders in a JSON-ish launch template (DAP launch args). */
export function fillTemplate<T>(value: T, ctx: ToolContext): T {
  if (typeof value === "string") return fillArgv([value], ctx)[0] as unknown as T;
  if (Array.isArray(value)) return value.map((v) => fillTemplate(v, ctx)) as unknown as T;
  if (value && typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value as Record<string, unknown>)) out[k] = fillTemplate(v, ctx);
    return out as T;
  }
  return value;
}

/** Looks like a "tool not installed" failure from a runtime. */
export function looksMissing(stderr: string): boolean {
  return /No module named|not found|command not found|ENOENT|cannot find module|is not recognized/i.test(stderr);
}

let counter = 0;
export function procId(prefix: string): string {
  return `${prefix}-${Date.now().toString(36)}-${(counter++).toString(36)}`;
}

import { api, onProcEvents } from "./bridge";

export interface OnceResult {
  code: number | null;
  stdout: string;
  stderr: string;
}

/** Runs a helper to completion, collecting its output. For formatters and other quick tools. */
export async function runOnce(argv: string[], cwd: string | null, env?: Record<string, string>, timeoutMs = 60_000): Promise<OnceResult> {
  const id = procId("once");
  let stdout = "";
  let stderr = "";
  return new Promise<OnceResult>((resolve, reject) => {
    let un: (() => void) | null = null;
    const finish = (code: number | null) => {
      clearTimeout(timer);
      un?.();
      resolve({ code, stdout, stderr });
    };
    const timer = setTimeout(() => {
      void api.procKill(id);
      finish(null);
    }, timeoutMs);
    void onProcEvents({
      out: (e) => {
        if (e.id !== id) return;
        if (e.stream === "stdout") stdout += e.data;
        else stderr += e.data;
      },
      exit: (e) => {
        if (e.id === id) finish(e.code);
      },
    }).then((u) => {
      un = u;
      api.procSpawn(id, argv, cwd, env).catch((err) => {
        clearTimeout(timer);
        u();
        reject(err);
      });
    });
  });
}
