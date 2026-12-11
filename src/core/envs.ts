// Project environments. The pack says what an environment looks like; this discovers them for the
// open project, remembers the choice per project, and hands the interpreter to Run, the terminal,
// the language server, tests and the debugger.

import { api, inTauri, type EnvInfo } from "./bridge";
import { signal, persisted } from "./store";
import type { EnvironmentSpec } from "./types";

export class Environments {
  readonly list = signal<EnvInfo[]>([]);
  readonly selected = signal<EnvInfo | null>(null);
  readonly busy = signal(false);
  private choices = persisted<Record<string, string>>("lean.envChoice", {});
  private spec: EnvironmentSpec | null = null;
  private root: string | null = null;
  private seq = 0;

  setSpec(spec: EnvironmentSpec | null): void {
    this.spec = spec;
    void this.refresh();
  }

  setRoot(root: string | null): void {
    this.root = root;
    void this.refresh();
  }

  async refresh(): Promise<void> {
    const seq = ++this.seq;
    if (!this.spec || !inTauri()) {
      this.list.set([]);
      this.selected.set(null);
      this.busy.set(false);
      return;
    }
    this.busy.set(true);
    let found: EnvInfo[] = [];
    try {
      const { folders, binary, windowsBinary, versionArgv, globalCandidates, extraRoots } = this.spec;
      found = await api.discoverEnvs(this.root, { folders, binary, windowsBinary, versionArgv, globalCandidates, extraRoots });
    } catch (e) {
      console.warn("environment discovery failed", e);
    }
    if (seq !== this.seq) return;
    this.list.set(found);
    const key = this.root ?? "*";
    const remembered = this.choices()[key];
    const pick = found.find((e) => e.binary === remembered) ?? found.find((e) => e.kind === "project") ?? found[0] ?? null;
    this.selected.set(pick);
    this.busy.set(false);
  }

  select(env: EnvInfo): void {
    this.selected.set(env);
    this.choices.update((c) => ({ ...c, [this.root ?? "*"]: env.binary }));
  }

  /** Interpreter path for {env}, or null. */
  binary(): string | null {
    return this.selected()?.binary ?? null;
  }

  home(): string | null {
    return this.selected()?.home ?? null;
  }

  /** PATH prefix and variables so a terminal opens with the environment active. */
  terminalEnv(): Record<string, string> {
    const s = this.selected();
    const spec = this.spec;
    if (!s || !spec || s.kind === "global") return {};
    const out: Record<string, string> = {};
    if (spec.binDir) out.PATH_PREPEND = `${s.home}/${spec.binDir}`;
    for (const [k, v] of Object.entries(spec.activateEnv ?? {})) out[k] = v.replace(/\{home\}/g, s.home);
    return out;
  }

  canCreate(): boolean {
    return !!(this.spec?.createArgv && this.root);
  }

  createArgv(): string[] | null {
    if (!this.spec?.createArgv || !this.root) return null;
    const base = this.list().find((e) => e.kind !== "project")?.binary ?? this.binary() ?? this.spec.globalCandidates?.[0];
    if (!base) return null;
    return this.spec.createArgv.map((a) => a.replace(/\{root\}/g, this.root!).replace(/\{env\}/g, base));
  }

  /** Short label for the status bar: "Python 3.12 (.venv)". */
  label(): string {
    const s = this.selected();
    if (!s) return "";
    const v = s.version.replace(/^Python\s+/i, "Python ");
    return s.kind === "project" ? `${v} (${s.label})` : s.kind === "user" ? `${v} (${s.label})` : v;
  }
}
