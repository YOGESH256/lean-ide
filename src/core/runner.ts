// Runs the current file through the active pack's runtime. Output streams from Rust as events
// so the editor never blocks; a run can be stopped at any time.

import { api, onRunOutput, inTauri } from "./bridge";
import { signal } from "./store";
import type { OutputChunk, RunResult } from "./types";

export interface RunListener {
  onStart(label: string): void;
  onChunk(chunk: OutputChunk): void;
  onDone(result: RunResult): void;
}

export class Runner {
  readonly running = signal(false);
  private nextId = 1;
  private activeId: number | null = null;
  private listener: RunListener | null = null;
  private stderrBuf = "";

  constructor() {
    void onRunOutput((e) => {
      if (e.runId !== this.activeId) return;
      if ("done" in e.chunk) return; // final result comes through the invoke promise
      this.listener?.onChunk({ kind: "text", stream: e.chunk.stream, text: e.chunk.text });
      if (e.chunk.stream === "stderr") this.stderrBuf += e.chunk.text;
    });
  }

  setListener(l: RunListener): void {
    this.listener = l;
  }

  /** Runs argv. Placeholders in argv have already been substituted by the caller. */
  async run(argv: string[], cwd: string | null, packId: string, label: string): Promise<RunResult & { stderrSeen: string; superseded: boolean; runId: number }> {
    if (this.activeId !== null) await this.stop();
    const runId = this.nextId++;
    this.activeId = runId;
    this.stderrBuf = "";
    this.running.set(true);
    this.listener?.onStart(label);
    try {
      if (!inTauri()) {
        const fake: RunResult = { exitCode: null, stdout: "", stderr: "Running requires the desktop app.", durationMs: 0 };
        this.listener?.onChunk({ kind: "text", stream: "stderr", text: fake.stderr });
        this.listener?.onDone(fake);
        return { ...fake, stderrSeen: fake.stderr, superseded: false, runId };
      }
      const result = await api.runProgram(runId, argv, cwd, packId);
      const superseded = this.activeId !== runId;
      if (!superseded) this.listener?.onDone(result);
      return { ...result, stderrSeen: this.stderrBuf || result.stderr, superseded, runId };
    } finally {
      if (this.activeId === runId) {
        this.activeId = null;
        this.running.set(false);
      }
    }
  }

  /** Send a line to the running program. Returns false when nothing is running. */
  async write(line: string): Promise<boolean> {
    if (this.activeId === null || !inTauri()) return false;
    await api.writeStdin(this.activeId, line.endsWith("\n") ? line : line + "\n");
    return true;
  }

  async endInput(): Promise<void> {
    if (this.activeId === null || !inTauri()) return;
    await api.closeStdin(this.activeId);
  }

  async stop(): Promise<void> {
    if (this.activeId === null) return;
    const id = this.activeId;
    this.activeId = null;
    this.running.set(false);
    try {
      await api.killRun(id);
    } catch {
      /* already exited */
    }
  }
}
