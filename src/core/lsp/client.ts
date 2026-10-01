// JSON-RPC 2.0 over a helper process's stdio, with LSP/DAP-style Content-Length framing.
// proc-out delivers decoded text; bodies are counted in UTF-8 bytes, so chunks are re-encoded
// and framed on bytes. Pure framing lives in splitFrames so it can be unit-tested.

import { api, onProcEvents, type ProcOut, type ProcExit } from "../bridge";
import { procId } from "../tooling";

const enc = new TextEncoder();
const dec = new TextDecoder();

/** Pulls complete messages out of a byte buffer; returns the unconsumed tail. */
export function splitFrames(buffer: Uint8Array): { messages: string[]; rest: Uint8Array } {
  const messages: string[] = [];
  let pos = 0;
  while (pos < buffer.length) {
    // Find the end of the header block ("\r\n\r\n").
    let hdrEnd = -1;
    for (let i = pos; i + 3 < buffer.length; i++) {
      if (buffer[i] === 13 && buffer[i + 1] === 10 && buffer[i + 2] === 13 && buffer[i + 3] === 10) {
        hdrEnd = i;
        break;
      }
    }
    if (hdrEnd < 0) break;
    const header = dec.decode(buffer.subarray(pos, hdrEnd));
    const m = header.match(/Content-Length:\s*(\d+)/i);
    if (!m) {
      // Malformed header: skip it rather than stall the stream.
      pos = hdrEnd + 4;
      continue;
    }
    const len = Number(m[1]);
    const bodyStart = hdrEnd + 4;
    if (bodyStart + len > buffer.length) break;
    messages.push(dec.decode(buffer.subarray(bodyStart, bodyStart + len)));
    pos = bodyStart + len;
  }
  return { messages, rest: buffer.subarray(pos) };
}

export function frame(body: string): string {
  const bytes = enc.encode(body).length;
  return `Content-Length: ${bytes}\r\n\r\n${body}`;
}

export interface RpcError {
  code: number;
  message: string;
  data?: unknown;
}

type Handler = (params: unknown) => unknown | Promise<unknown>;

export class RpcClient {
  readonly id: string;
  private nextId = 1;
  private pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void; method: string }>();
  private notifications = new Map<string, (params: unknown) => void>();
  private requests = new Map<string, Handler>();
  private buffer: Uint8Array = new Uint8Array(0);
  private unlisten: (() => void) | null = null;
  private exited = false;
  stderr = "";
  onExit: (code: number | null) => void = () => {};

  constructor(prefix: string) {
    this.id = procId(prefix);
  }

  async start(argv: string[], cwd: string | null, env?: Record<string, string>): Promise<void> {
    this.unlisten = await onProcEvents({
      out: (e: ProcOut) => {
        if (e.id !== this.id) return;
        if (e.stream === "stderr") {
          this.stderr = (this.stderr + e.data).slice(-8000);
          for (const line of e.data.split("\n")) if (line.trim()) console.warn(`[${this.id}] ${line}`);
          return;
        }
        this.feed(e.data);
      },
      exit: (e: ProcExit) => {
        if (e.id !== this.id) return;
        this.exited = true;
        const err = new Error(`process exited (code ${e.code ?? "?"})`);
        for (const p of this.pending.values()) p.reject(err);
        this.pending.clear();
        this.unlisten?.();
        this.unlisten = null;
        this.onExit(e.code);
      },
    });
    await api.procSpawn(this.id, argv, cwd, env);
  }

  private feed(text: string): void {
    const bytes = enc.encode(text);
    const merged = new Uint8Array(this.buffer.length + bytes.length);
    merged.set(this.buffer);
    merged.set(bytes, this.buffer.length);
    const { messages, rest } = splitFrames(merged);
    this.buffer = new Uint8Array(rest);
    for (const msg of messages) {
      let parsed: { id?: number | string; method?: string; params?: unknown; result?: unknown; error?: RpcError };
      try {
        parsed = JSON.parse(msg);
      } catch {
        console.warn(`[${this.id}] bad JSON frame`);
        continue;
      }
      void this.dispatch(parsed);
    }
  }

  private async dispatch(msg: { id?: number | string; method?: string; params?: unknown; result?: unknown; error?: RpcError }): Promise<void> {
    if (msg.method !== undefined) {
      if (msg.id !== undefined) {
        const h = this.requests.get(msg.method);
        if (!h) {
          this.send({ jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: `method not found: ${msg.method}` } });
          return;
        }
        try {
          const result = await h(msg.params);
          this.send({ jsonrpc: "2.0", id: msg.id, result: result ?? null });
        } catch (e) {
          this.send({ jsonrpc: "2.0", id: msg.id, error: { code: -32603, message: String(e) } });
        }
      } else {
        this.notifications.get(msg.method)?.(msg.params);
      }
      return;
    }
    if (msg.id !== undefined) {
      const p = this.pending.get(Number(msg.id));
      if (!p) return;
      this.pending.delete(Number(msg.id));
      if (msg.error) p.reject(Object.assign(new Error(`${p.method}: ${msg.error.message}`), { code: msg.error.code, data: msg.error.data }));
      else p.resolve(msg.result);
    }
  }

  private send(obj: unknown): void {
    if (this.exited) return;
    void api.procWrite(this.id, frame(JSON.stringify(obj))).catch((e) => console.warn(`[${this.id}] write failed`, e));
  }

  request<T = unknown>(method: string, params?: unknown): Promise<T> {
    if (this.exited) return Promise.reject(new Error("process not running"));
    const id = this.nextId++;
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, { resolve: resolve as (v: unknown) => void, reject, method });
      this.send({ jsonrpc: "2.0", id, method, params });
    });
  }

  notify(method: string, params?: unknown): void {
    this.send({ jsonrpc: "2.0", method, params });
  }

  onNotification(method: string, handler: (params: unknown) => void): void {
    this.notifications.set(method, handler);
  }

  onRequest(method: string, handler: Handler): void {
    this.requests.set(method, handler);
  }

  get running(): boolean {
    return !this.exited;
  }

  async kill(): Promise<void> {
    if (this.exited) return;
    this.exited = true;
    this.unlisten?.();
    this.unlisten = null;
    const err = new Error("process stopped");
    for (const p of this.pending.values()) p.reject(err);
    this.pending.clear();
    await api.procKill(this.id).catch(() => {});
  }
}
