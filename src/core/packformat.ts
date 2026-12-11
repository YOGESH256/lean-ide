// Data-only pack format. A pack is a folder with pack.json, lessons.json and errors.json.
// No code ships in a pack: the core turns these files into the seven slots. Grammars are
// loaded lazily by name from a small registry, so the core bundle carries none of them.

import type { Extension } from "@codemirror/state";
import type { CompletionContext, CompletionResult, Completion } from "@codemirror/autocomplete";
import type { Pack, PackManifest, Lesson, LessonStep, LessonCheck, RawError, Explanation, OutputChunk, CommandContext, ToolingSlot } from "./types";
import { h } from "./dom";
import { appendAnsi, freshState as freshAnsi, takeForBlock, BLOCK_CHARS, type AnsiState } from "./ansi";

/** pack.json */
export interface PackSpec {
  id: string;
  name: string;
  version: string;
  description: string;
  sizeBytes?: number;
  language: {
    /** Registry key; see GRAMMARS below ("python", "javascript", "typescript", "jsx", "tsx", "plain"). */
    grammar: string;
    extensions: string[];
    lineComment?: string;
    keywords?: string[];
    builtins?: string[];
    snippets?: { label: string; apply: string; detail?: string }[];
  };
  runtime: {
    label: string;
    /** argv with {file} and {dir} placeholders; argv[0] is resolved bundled-first, then PATH. */
    command: string[];
    syntaxCheck?: string[] | null;
    /** Environment variables set on every process the pack starts (run, syntax check, tools). */
    env?: Record<string, string>;
  };
  commands?: {
    id: string;
    title: string;
    argv: string[];
    feature?: string;
    shortcut?: string;
    /** Requires a saved file. */
    needsFile?: boolean;
    /** Ask for a value before running; substituted for {input}. */
    prompt?: string;
    /** What to say when the program at argv[0] is missing; supports one-click install. */
    ifMissing?: { message: string; installArgv: string[] };
    /** The command rewrites the file on disk (a formatter); reload it into the editor as one undo step. */
    reloadsFile?: boolean;
  }[];
  features?: { id: string; title: string }[];
  /** Optional seventh slot; see ToolingSlot. */
  tooling?: ToolingSlot;
}

/** errors.json */
export interface ErrorsSpec {
  parse: {
    /** Regex with groups: 1 = error class, 2 = message. Tested against the last non-empty stderr line. */
    lastLine: string;
    /** Regex with groups: 1 = file path, 2 = line number, matched against every stderr line. */
    fileLine: string;
    /**
     * Which matching frame is the failing line. Python prints the deepest frame last ("last", the
     * default); JavaScript runtimes print it first ("first").
     */
    frame?: "first" | "last";
    /** Substrings marking frames that belong to the runtime, not the learner. */
    ignorePaths: string[];
  };
  /** Keyed by error class. Templates take {message} and {name} (first 'quoted' token in the message). */
  explanations: Record<string, { summary: string; why: string; fix: string }>;
  fallback: { summary: string; why: string; fix: string };
}

/** lessons.json: regexes are strings. */
export interface LessonsSpec {
  lessons: {
    id: string;
    title: string;
    unlocks?: string[];
    steps: { title: string; text: string; starterCode?: string; hint: string; check: { stdoutMatches?: string; codeMatches?: string; noError?: boolean; allowError?: boolean } }[];
  }[];
}

export interface PackFiles {
  pack: PackSpec;
  lessons: LessonsSpec;
  errors: ErrorsSpec;
}

const GRAMMARS: Record<string, () => Promise<Extension>> = {
  python: () => import("@codemirror/lang-python").then((m) => m.python()),
  javascript: () => import("@codemirror/lang-javascript").then((m) => m.javascript()),
  typescript: () => import("@codemirror/lang-javascript").then((m) => m.javascript({ typescript: true })),
  jsx: () => import("@codemirror/lang-javascript").then((m) => m.javascript({ jsx: true })),
  tsx: () => import("@codemirror/lang-javascript").then((m) => m.javascript({ typescript: true, jsx: true })),
  plain: async () => [],
};

export function knownGrammars(): string[] {
  return Object.keys(GRAMMARS);
}

function template(t: string, err: RawError): string {
  const name = err.message.match(/'([^']+)'/)?.[1] ?? err.message.match(/"([^"]+)"/)?.[1];
  return t.replace(/\{message\}/g, err.message).replace(/\{name\}/g, name ? `'${name}'` : err.message);
}

function compileCheck(c: LessonsSpec["lessons"][number]["steps"][number]["check"]): LessonCheck {
  const out: LessonCheck = {};
  if (c.stdoutMatches) out.stdoutMatches = new RegExp(c.stdoutMatches);
  if (c.codeMatches) out.codeMatches = new RegExp(c.codeMatches, "m");
  if (c.noError) out.noError = true;
  if (c.allowError) out.allowError = true;
  return out;
}

export function validatePack(files: PackFiles): string[] {
  const problems: string[] = [];
  const p = files.pack;
  if (!p.id || !/^[a-z0-9-]+$/.test(p.id)) problems.push("pack.json: id must be lowercase letters, digits and dashes");
  if (!p.name) problems.push("pack.json: name is required");
  if (!p.language?.extensions?.length) problems.push("pack.json: language.extensions is required");
  if (!(p.language?.grammar in GRAMMARS)) problems.push(`pack.json: language.grammar must be one of ${knownGrammars().join(", ")}`);
  if (!p.runtime?.command?.length) problems.push("pack.json: runtime.command is required");
  if (!Array.isArray(files.lessons?.lessons)) problems.push("lessons.json: lessons must be a list");
  if (!files.errors?.parse?.lastLine) problems.push("errors.json: parse.lastLine is required");
  const frame = files.errors?.parse?.frame;
  if (frame !== undefined && frame !== "first" && frame !== "last") problems.push('errors.json: parse.frame must be "first" or "last"');
  const env = p.runtime?.env;
  if (env !== undefined && (typeof env !== "object" || env === null || Object.values(env).some((v) => typeof v !== "string"))) problems.push("pack.json: runtime.env must map names to strings");
  const t = p.tooling;
  if (t) {
    if (t.environments && (!t.environments.folders || !t.environments.binary)) problems.push("pack.json: tooling.environments needs folders and binary");
    if (t.languageServer && (!t.languageServer.argv?.length || !t.languageServer.languageId)) problems.push("pack.json: tooling.languageServer needs argv and languageId");
    if (t.formatter && !t.formatter.argv?.length) problems.push("pack.json: tooling.formatter needs argv");
    if (t.tests && (!t.tests.discoverArgv?.length || !t.tests.runArgv?.length || !["pytest", "lines"].includes(t.tests.discoverFormat))) problems.push("pack.json: tooling.tests needs discoverArgv, runArgv and a known discoverFormat");
    if (t.debugger && (!t.debugger.adapterArgv?.length || !t.debugger.launch)) problems.push("pack.json: tooling.debugger needs adapterArgv and launch");
  }
  const tryRe = (src: string | undefined, where: string) => {
    if (src === undefined) return;
    try {
      new RegExp(src);
    } catch (e) {
      problems.push(`${where}: invalid regex ${JSON.stringify(src)} (${(e as Error).message})`);
    }
  };
  tryRe(files.errors?.parse?.lastLine, "errors.json parse.lastLine");
  tryRe(files.errors?.parse?.fileLine, "errors.json parse.fileLine");
  const ids = new Set<string>();
  for (const l of files.lessons?.lessons ?? []) {
    if (!l.id || ids.has(l.id)) problems.push(`lessons.json: duplicate or missing lesson id "${l.id}"`);
    ids.add(l.id);
    for (const u of l.unlocks ?? []) if (!(p.features ?? []).some((f) => f.id === u)) problems.push(`lessons.json: "${l.title}" unlocks unknown feature "${u}"`);
    for (const s of l.steps ?? []) {
      if (!Object.keys(s.check ?? {}).length) problems.push(`lessons.json: "${l.title}" › "${s.title}" has no check`);
      tryRe(s.check?.stdoutMatches, `lessons.json "${s.title}" stdoutMatches`);
      tryRe(s.check?.codeMatches, `lessons.json "${s.title}" codeMatches`);
    }
  }
  return problems;
}

/** Turns pack files into the six slots. Grammar loads on first use. */
export async function buildPack(files: PackFiles): Promise<Pack> {
  const spec = files.pack;
  const problems = validatePack(files);
  if (problems.length) throw new Error(problems.join("\n"));
  const grammar = await GRAMMARS[spec.language.grammar]();

  const words: Completion[] = [
    ...(spec.language.snippets ?? []).map((s) => ({ label: s.label, apply: s.apply, detail: s.detail, type: "keyword" })),
    ...(spec.language.keywords ?? []).map((k) => ({ label: k, type: "keyword" })),
    ...(spec.language.builtins ?? []).map((k) => ({ label: k, type: "function" })),
  ];
  const seen = new Set<string>();
  const completions = words.filter((w) => (seen.has(w.label) ? false : (seen.add(w.label), true)));

  const lastLine = new RegExp(files.errors.parse.lastLine);
  const fileLine = new RegExp(files.errors.parse.fileLine);
  const ignore = files.errors.parse.ignorePaths ?? [];
  const firstFrame = files.errors.parse.frame === "first";

  const manifest: PackManifest = { id: spec.id, name: spec.name, version: spec.version, description: spec.description, sizeBytes: spec.sizeBytes ?? 0 };

  return {
    manifest,
    language: {
      extensions: spec.language.extensions,
      grammar: () => grammar,
      lineComment: spec.language.lineComment,
      completions(ctx: CompletionContext): CompletionResult | null {
        const word = ctx.matchBefore(/[A-Za-z_][A-Za-z0-9_]*/);
        if (!word || (word.from === word.to && !ctx.explicit)) return null;
        const doc = ctx.state.doc.toString();
        const local = new Set<string>();
        for (const m of doc.matchAll(/^\s*(?:def|class|function|const|let|var)\s+([A-Za-z_]\w*)|^\s*([A-Za-z_]\w*)\s*=/gm)) local.add(m[1] || m[2]);
        local.delete(word.text);
        return { from: word.from, options: [...completions, ...[...local].map((l) => ({ label: l, type: "variable" }))], validFor: /^\w*$/ };
      },
    },
    runtime: { label: spec.runtime.label, command: spec.runtime.command, syntaxCheck: spec.runtime.syntaxCheck ?? null, env: spec.runtime.env ?? {} },
    diagnostics: {
      parse(stderr: string): RawError | null {
        const text = stderr.trim();
        if (!text) return null;
        const lines = text.split("\n");
        // The class line is usually last, but some runtimes append a footer (Node prints its version).
        let m: RegExpMatchArray | null = null;
        for (let i = lines.length - 1; i >= 0 && !m; i--) m = lines[i].trim().match(lastLine);
        // The failing line is found whether or not the class was recognised.
        let line: number | null = null;
        for (const l of lines) {
          const fm = l.match(fileLine);
          if (!fm || ignore.some((p) => fm[1].includes(p))) continue;
          line = Number(fm[2]);
          if (firstFrame) break;
        }
        if (!m) {
          const last = [...lines].reverse().find((l) => l.trim())?.trim() ?? "";
          return { kind: "Error", message: last, line, raw: text };
        }
        return { kind: m[1].split(".").pop()!, message: m[2] ?? "", line, raw: text };
      },
      explain(err: RawError): Explanation {
        const e = files.errors.explanations[err.kind] ?? files.errors.fallback;
        return { summary: template(e.summary, err), why: template(e.why, err), fix: template(e.fix, err) };
      },
    },
    output: {
      render(chunk: OutputChunk, into: HTMLElement) {
        if (chunk.kind === "image") return void into.append(h("img", { src: `data:${chunk.mime};base64,${chunk.base64}`, alt: "figure" }));
        // Consecutive chunks of one stream continue in the same <pre>, so colours and partial
        // lines carry over; a full block is closed at a line end and the next one started.
        type Block = HTMLElement & { ansi?: AnsiState; size?: number; lineEnd?: boolean };
        const add = (ansi: AnsiState): Block => {
          const pre = h("pre", { class: chunk.stream }) as Block;
          pre.ansi = ansi;
          pre.size = 0;
          into.append(pre);
          return pre;
        };
        let pre = into.lastElementChild as Block | null;
        if (!pre || pre.tagName !== "PRE" || !pre.classList.contains(chunk.stream) || !pre.ansi) pre = add(freshAnsi());
        let text = chunk.text;
        while (text) {
          if ((pre.size ?? 0) >= BLOCK_CHARS && pre.lineEnd) pre = add(pre.ansi!);
          const take = takeForBlock(text, BLOCK_CHARS - (pre.size ?? 0));
          appendAnsi(pre, text.slice(0, take), pre.ansi!);
          pre.size = (pre.size ?? 0) + take;
          pre.lineEnd = text[take - 1] === "\n";
          text = text.slice(take);
        }
      },
    },
    commands: {
      commands: (spec.commands ?? []).map((c) => ({
        id: c.id,
        title: c.title,
        feature: c.feature,
        shortcut: c.shortcut,
        run: async (ctx: CommandContext) => {
          if (c.needsFile && !ctx.currentFile()) return ctx.notify("Save the file first.");
          let argv = c.argv;
          if (c.prompt) {
            const v = window.prompt(c.prompt);
            if (!v) return;
            argv = argv.map((a) => a.replace("{input}", v.trim()));
          }
          await ctx.runProgram(argv, c.title, c.ifMissing, c.reloadsFile);
        },
      })),
    },
    tooling: spec.tooling ?? {},
    lessons: {
      features: spec.features ?? [],
      lessons: files.lessons.lessons.map(
        (l): Lesson => ({
          id: l.id,
          title: l.title,
          unlocks: l.unlocks ?? [],
          steps: l.steps.map((s): LessonStep => ({ title: s.title, text: s.text, starterCode: s.starterCode, hint: s.hint, check: compileCheck(s.check) })),
        }),
      ),
    },
  };
}
