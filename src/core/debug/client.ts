// Debug Adapter Protocol over stdio. The Rust side assembles the adapter's Content-Length framed
// messages and delivers one whole body per proc-out event. Nothing in this file knows a language.

import { api, onProcEvents } from "../bridge";

export interface DapMessage {
  seq: number;
  type: "request" | "response" | "event";
  command?: string;
  event?: string;
  request_seq?: number;
  success?: boolean;
  message?: string;
  body?: unknown;
  arguments?: unknown;
}

export function frame(body: string): string {
  const bytes = new TextEncoder().encode(body).length;
  return `Content-Length: ${bytes}\r\n\r\n${body}`;
}

type Handler = (body: unknown) => void;

export class DapClient {
  private seq = 1;
  private pending = new Map<number, { resolve: (b: unknown) => void; reject: (e: Error) => void; command: string }>();
  private handlers = new Map<string, Set<Handler>>();
  private unlisten: (() => void) | null = null;
  private exited = false;
  stderr = "";
  onExit: (code: number | null) => void = () => {};

  constructor(readonly id: string) {}

  async spawn(argv: string[], cwd: string | null, env?: Record<string, string>): Promise<void> {
    this.unlisten = await onProcEvents({
      out: (e) => {
        if (e.id !== this.id) return;
        if (e.stream === "stderr") {
          this.stderr = (this.stderr + e.data).slice(-8000);
          return;
        }
        this.dispatch(e.data);
      },
      exit: (e) => {
        if (e.id !== this.id) return;
        this.exited = true;
        for (const p of this.pending.values()) p.reject(new Error(`debug adapter exited during ${p.command}`));
        this.pending.clear();
        this.onExit(e.code);
      },
    });
    try {
      await api.procSpawn(this.id, argv, cwd, env, true);
    } catch (e) {
      this.unlisten?.();
      this.unlisten = null;
      throw e;
    }
  }

  get alive(): boolean {
    return !this.exited && this.unlisten !== null;
  }

  request<T = unknown>(command: string, args?: unknown, timeoutMs = 15000): Promise<T> {
    if (!this.alive) return Promise.reject(new Error("debug adapter is not running"));
    const seq = this.seq++;
    const msg: DapMessage = { seq, type: "request", command, arguments: args ?? {} };
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.pending.delete(seq)) reject(new Error(`${command} timed out`));
      }, timeoutMs);
      this.pending.set(seq, {
        command,
        resolve: (b) => (clearTimeout(timer), resolve(b as T)),
        reject: (e) => (clearTimeout(timer), reject(e)),
      });
      void api.procWrite(this.id, frame(JSON.stringify(msg))).catch((e) => {
        this.pending.delete(seq);
        clearTimeout(timer);
        reject(e instanceof Error ? e : new Error(String(e)));
      });
    });
  }

  onEvent(event: string, handler: Handler): () => void {
    const set = this.handlers.get(event) ?? new Set();
    set.add(handler);
    this.handlers.set(event, set);
    return () => set.delete(handler);
  }

  async kill(): Promise<void> {
    this.unlisten?.();
    this.unlisten = null;
    await api.procKill(this.id).catch(() => {});
  }

  private dispatch(text: string): void {
    let msg: DapMessage;
    try {
      msg = JSON.parse(text) as DapMessage;
    } catch {
      return;
    }
    if (msg.type === "response" && msg.request_seq !== undefined) {
      const p = this.pending.get(msg.request_seq);
      if (!p) return;
      this.pending.delete(msg.request_seq);
      if (msg.success) p.resolve(msg.body);
      else p.reject(new Error(msg.message ?? `${msg.command ?? "request"} failed`));
    } else if (msg.type === "event" && msg.event) {
      for (const h of this.handlers.get(msg.event) ?? []) h(msg.body);
      for (const h of this.handlers.get("*") ?? []) h(msg);
    } else if (msg.type === "request" && msg.command) {
      // Reverse requests from the adapter. We run programs in the adapter's own console, so
      // runInTerminal is declined; anything else gets a polite failure.
      const reply: DapMessage = { seq: this.seq++, type: "response", request_seq: msg.seq, command: msg.command, success: false, message: `${msg.command} is not supported by this client` };
      void api.procWrite(this.id, frame(JSON.stringify(reply))).catch(() => {});
    }
  }
}
