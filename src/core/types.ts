// The domain pack contract. A pack fills exactly these seven slots and nothing else.
// The core knows no language: everything domain-specific lives behind these interfaces.

import type { Extension } from "@codemirror/state";
import type { CompletionSource } from "@codemirror/autocomplete";

export interface PackManifest {
  id: string;
  name: string;
  version: string;
  description: string;
  /** Approximate download size in bytes, shown in the pack switcher. */
  sizeBytes: number;
}

/** Slot 1: Language. Grammar for highlighting, completion source, file extensions. */
export interface LanguageSlot {
  extensions: string[];
  /** CodeMirror extension providing the grammar. */
  grammar: () => Extension;
  completions: CompletionSource;
  /** Comment prefix for toggle-comment. */
  lineComment?: string;
}

/** Slot 2: Runtime. How to run the current file and stream output. */
export interface RuntimeSlot {
  /** Program to spawn; resolved by the Rust side. Placeholders: {file}, {dir}, {packDir}. */
  command: string[];
  /** Program used for background syntax checks, or null if the pack has none. Reads code on stdin, prints JSON. */
  syntaxCheck: string[] | null;
  /** Human-readable name, e.g. "Python 3.13". */
  label: string;
  /** Environment variables for every process the pack starts. */
  env: Record<string, string>;
}

export interface RawError {
  /** Error class as printed by the runtime, e.g. "IndentationError". */
  kind: string;
  message: string;
  line: number | null;
  raw: string;
}

export interface Explanation {
  /** One plain-language sentence for the output panel. */
  summary: string;
  /** Longer text shown under the "why?" expander. */
  why: string;
  /** Concrete thing to try next. */
  fix: string;
}

/** Slot 3: Diagnostics. Parse and runtime errors mapped to plain language. */
export interface DiagnosticsSlot {
  /** Turn raw stderr into a structured error, or null if none was found. */
  parse(stderr: string): RawError | null;
  /** Plain-language explanation for a given error kind. Must cover every common class. */
  explain(error: RawError): Explanation;
}

export type OutputChunk =
  | { kind: "text"; stream: "stdout" | "stderr"; text: string }
  | { kind: "image"; mime: string; base64: string };

/** Slot 4: Output renderer. How results appear. */
export interface OutputRendererSlot {
  /** Render a chunk into the given container. Returns nothing; append in place. */
  render(chunk: OutputChunk, into: HTMLElement): void;
}

export interface PackCommand {
  id: string;
  title: string;
  /** Feature id this command belongs to; gated by lessons. Omit for always-on. */
  feature?: string;
  shortcut?: string;
  run: (ctx: CommandContext) => void | Promise<void>;
}

/** Slot 5: Commands. Entries added to the palette, grouped under the pack name. */
export interface CommandsSlot {
  commands: PackCommand[];
}

export interface LessonCheck {
  /** Check passes when program stdout matches. */
  stdoutMatches?: RegExp;
  /** Check passes when source code matches. */
  codeMatches?: RegExp;
  /** Check passes when the program ran without error. */
  noError?: boolean;
  /** Run-based checks normally require exit code 0; set when the step expects a failing run. */
  allowError?: boolean;
}

export interface LessonStep {
  title: string;
  /** Short markdown-ish text: paragraphs separated by blank lines, `code` inline. */
  text: string;
  starterCode?: string;
  check: LessonCheck;
  hint: string;
}

export interface Lesson {
  id: string;
  title: string;
  steps: LessonStep[];
  /** Feature ids unlocked on completion. */
  unlocks: string[];
}

/** Slot 6: Lessons. Ordered, with starter code, checks, and features each unlocks. */
export interface LessonsSlot {
  lessons: Lesson[];
  /** Feature ids that exist for this pack; all gated until a lesson unlocks them. */
  features: { id: string; title: string }[];
}

export interface InstallHint {
  message: string;
  /** argv run to install the tool; placeholders as in runtime.command plus {env}. */
  installArgv: string[];
}

export interface EnvironmentSpec {
  folders: string[];
  binary: string;
  windowsBinary?: string;
  versionArgv?: string[];
  globalCandidates?: string[];
  extraRoots?: string[];
  /** argv that creates a new environment in the project; {root} and {env} placeholders. */
  createArgv?: string[];
  /** Directory under the environment home to prepend to PATH in terminals, e.g. "bin". */
  binDir?: string;
  /** Environment variables to export in terminals; values may use {home}. */
  activateEnv?: Record<string, string>;
}

/**
 * Slot 7: Tooling. Everything is argv; the core runs the processes and speaks the protocols
 * (LSP, DAP) itself. Placeholders: {env} the selected interpreter, {file}, {dir}, {root}, {report}.
 */
export interface ToolingSlot {
  environments?: EnvironmentSpec;
  languageServer?: {
    argv: string[];
    /** LSP languageId, e.g. "python". */
    languageId: string;
    initializationOptions?: Record<string, unknown>;
    /** workspace/didChangeConfiguration payload. */
    settings?: Record<string, unknown>;
    ifMissing?: InstallHint;
  };
  formatter?: {
    /** Rewrites {file} in place. */
    argv: string[];
    onSave?: boolean;
    ifMissing?: InstallHint;
  };
  tests?: {
    /** Prints one test id per line; format names the parser in the core registry. */
    discoverArgv: string[];
    discoverFormat: "pytest" | "lines";
    /** Runs tests, writing a junit XML report to {report}. {tests} expands to selected ids. */
    runArgv: string[];
    /** Files that may contain tests, as glob-ish suffix/prefix hints for the explorer badge. */
    filePatterns?: string[];
    ifMissing?: InstallHint;
  };
  debugger?: {
    /** Debug adapter speaking DAP over stdio. */
    adapterArgv: string[];
    /** DAP launch request arguments; string values get placeholders substituted. */
    launch: Record<string, unknown>;
    ifMissing?: InstallHint;
  };
}

export interface Pack {
  manifest: PackManifest;
  language: LanguageSlot;
  runtime: RuntimeSlot;
  diagnostics: DiagnosticsSlot;
  output: OutputRendererSlot;
  commands: CommandsSlot;
  lessons: LessonsSlot;
  tooling: ToolingSlot;
}

/** What a command gets to touch. Deliberately narrow: no DOM, no pack internals. */
export interface CommandContext {
  getCode(): string;
  setCode(code: string): void;
  currentFile(): string | null;
  runFile(): Promise<void>;
  runProgram(argv: string[], label: string, ifMissing?: { message: string; installArgv: string[] }, reloadsFile?: boolean): Promise<void>;
  notify(text: string): void;
}

export interface RunResult {
  exitCode: number | null;
  stdout: string;
  stderr: string;
  durationMs: number;
}

export interface SyntaxIssue {
  line: number;
  col: number;
  message: string;
  kind: string;
}
