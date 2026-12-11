// Terminal panel: real PTY sessions (Rust, portable-pty) rendered by xterm.js.
// xterm loads lazily on first open, so the core bundle does not carry it.

import type { Terminal as XTerm } from "@xterm/xterm";
import type { FitAddon } from "@xterm/addon-fit";
import { h, clear } from "./dom";
import { icon } from "./icons";
import { api, inTauri, onTermEvent } from "./bridge";
import "./terminal.css";

interface Session {
  id: number;
  term: XTerm;
  fit: FitAddon;
  host: HTMLElement;
  tab: HTMLElement;
  cwd: string | null;
  exited: boolean;
  disposeData: { dispose(): void } | null;
}

/** Resolve the app's CSS tokens into concrete colours; xterm cannot read var() itself. */
function themeFromCss(): Record<string, string> {
  const cs = getComputedStyle(document.documentElement);
  const v = (name: string) => cs.getPropertyValue(name).trim();
  const forced = document.documentElement.dataset.theme;
  const dark = forced ? forced === "dark" : matchMedia("(prefers-color-scheme: dark)").matches;
  // A muted ANSI palette that sits on the app's canvas. Bright variants nudge toward the ink.
  const ansi = dark
    ? {
        black: "#2a2c33", red: "#f0645e", green: "#4cc38a", yellow: "#e2b04a", blue: "#6aa7ff", magenta: "#c29dff", cyan: "#6fd3de", white: "#c6c9d0",
        brightBlack: "#5d616b", brightRed: "#f7837e", brightGreen: "#74d4a5", brightYellow: "#eec474", brightBlue: "#8fbcff", brightMagenta: "#d4b8ff", brightCyan: "#95e0e8", brightWhite: "#ececf0",
      }
    : {
        black: "#3a3d45", red: "#d6433b", green: "#16965a", yellow: "#b7771a", blue: "#2a6fdc", magenta: "#7a3ee6", cyan: "#0b7a86", white: "#7a7e88",
        brightBlack: "#6b6f79", brightRed: "#e25a52", brightGreen: "#22ad6b", brightYellow: "#c98a1b", brightBlue: "#3d80ec", brightMagenta: "#8b54ee", brightCyan: "#12909d", brightWhite: "#17181c",
      };
  return {
    background: v("--panel") || (dark ? "#0f1012" : "#fbfbfc"),
    foreground: v("--ink") || (dark ? "#ececf0" : "#17181c"),
    cursor: v("--caret") || (dark ? "#9d9bff" : "#5b58eb"),
    cursorAccent: v("--panel") || (dark ? "#0f1012" : "#fbfbfc"),
    selectionBackground: v("--sel") || (dark ? "rgba(122, 120, 250, 0.3)" : "rgba(91, 88, 235, 0.16)"),
    selectionInactiveBackground: v("--sel-match") || (dark ? "rgba(122, 120, 250, 0.16)" : "rgba(91, 88, 235, 0.1)"),
    ...ansi,
  };
}

export class Terminal {
  readonly root: HTMLElement;
  /** Session tabs and the new-shell button; the host mounts this in the bottom bar. */
  readonly tools: HTMLElement;
  private body: HTMLElement;
  private tabs: HTMLElement;
  private sessions: Session[] = [];
  private active: Session | null = null;
  private nextId = 1;
  private cwd: string | null = null;
  private env: Record<string, string> = {};
  private listening: Promise<() => void> | null = null;
  private resizeObserver: ResizeObserver | null = null;
  private colorWatch: (() => void) | null = null;

  constructor() {
    this.tabs = h("div", { class: "term-tabs" });
    this.body = h("div", { class: "term-body" });
    const add = h("button", { class: "icon-btn sm", "data-tip": "New shell", onClick: () => void this.open(this.cwd) }, icon("plus", 14));
    this.tools = h("div", { class: "term-tools" }, this.tabs, add);
    this.root = h("section", { class: "terminal" }, this.body);
    this.renderEmpty();
    this.resizeObserver = new ResizeObserver(() => this.fit());
    this.resizeObserver.observe(this.body);
  }

  /** Working directory for sessions opened after this call. */
  setCwd(cwd: string | null): void {
    this.cwd = cwd;
  }

  /** Extra environment (PATH_PREPEND, VIRTUAL_ENV…) for sessions opened after this call. */
  setEnv(env: Record<string, string>): void {
    this.env = env;
  }

  /** Open a new shell session in `cwd` (falls back to the last setCwd, then $HOME) and make it active. */
  async open(cwd: string | null = this.cwd): Promise<void> {
    if (!inTauri()) {
      this.renderEmpty("Terminal needs the desktop app.");
      return;
    }
    const [{ Terminal: XTermCtor }, { FitAddon: FitCtor }] = await Promise.all([import("@xterm/xterm"), import("@xterm/addon-fit")]);
    await import("@xterm/xterm/css/xterm.css");
    this.ensureListening();

    const id = this.nextId++;
    const host = h("div", { class: "term-host" });
    const term = new XTermCtor({
      cursorBlink: true,
      cursorStyle: "bar",
      fontFamily: getComputedStyle(document.documentElement).getPropertyValue("--mono").trim() || "Menlo, monospace",
      fontSize: 12.5,
      lineHeight: 1.3,
      letterSpacing: 0,
      fontWeight: 400,
      fontWeightBold: 650,
      scrollback: 5000,
      allowProposedApi: true,
      theme: themeFromCss(),
    });
    const fit = new FitCtor();
    term.loadAddon(fit);

    const tab = h("span", { class: "term-tab", onClick: () => this.activate(session) }, h("span", {}, `Shell ${id}`), h("button", { class: "icon-btn", title: "Close", onClick: (e) => (e.stopPropagation(), void this.close(session)) }, icon("x", 12)));
    const session: Session = { id, term, fit, host, tab, cwd: cwd ?? null, exited: false, disposeData: null };
    this.sessions.push(session);
    this.tabs.append(tab);

    const empty = this.body.querySelector(".term-empty");
    if (empty) empty.remove();
    this.body.append(host);
    term.open(host);
    this.activate(session);
    fit.fit();

    try {
      await api.termOpen(id, session.cwd, term.cols, term.rows, this.env);
    } catch (e) {
      term.writeln(`\x1b[31m${String(e)}\x1b[0m`);
      session.exited = true;
      return;
    }
    session.disposeData = term.onData((data) => {
      if (session.exited) {
        if (data === "\r") void this.restart(session);
        return;
      }
      void api.termWrite(id, data).catch(() => {});
    });
    term.onResize(({ cols, rows }) => {
      if (!session.exited) void api.termResize(id, cols, rows).catch(() => {});
    });
    term.focus();
  }

  focus(): void {
    this.active?.term.focus();
  }

  /** Types into the active shell, as the keyboard would. */
  send(data: string): void {
    const s = this.active;
    if (s && !s.exited) void api.termWrite(s.id, data).catch(() => {});
  }

  /** What the active shell shows, scrollback included. */
  text(): string {
    const buf = this.active?.term.buffer.active;
    if (!buf) return "";
    const lines: string[] = [];
    for (let i = 0; i < buf.length; i++) lines.push(buf.getLine(i)?.translateToString(true) ?? "");
    return lines.join("\n");
  }

  /** Re-measure the active session. Call after the panel is shown or resized. */
  fit(): void {
    const s = this.active;
    if (!s || s.host.hidden || !s.host.isConnected || s.host.clientHeight === 0) return;
    try {
      s.fit.fit();
    } catch {
      /* not laid out yet */
    }
  }

  /** Whether any session exists; lets the host decide to open one on first show. */
  hasSession(): boolean {
    return this.sessions.length > 0;
  }

  dispose(): void {
    for (const s of [...this.sessions]) void this.close(s);
    this.resizeObserver?.disconnect();
    this.colorWatch?.();
    void this.listening?.then((un) => un());
    this.listening = null;
  }

  private activate(session: Session): void {
    this.active = session;
    for (const s of this.sessions) {
      s.host.hidden = s !== session;
      s.tab.classList.toggle("active", s === session);
    }
    this.tabs.hidden = this.sessions.length < 2;
    this.fit();
    session.term.focus();
  }

  private async close(session: Session): Promise<void> {
    const i = this.sessions.indexOf(session);
    if (i < 0) return;
    this.sessions.splice(i, 1);
    session.disposeData?.dispose();
    session.term.dispose();
    session.host.remove();
    session.tab.remove();
    if (!session.exited) await api.termClose(session.id).catch(() => {});
    if (this.active === session) {
      this.active = null;
      const next = this.sessions[Math.min(i, this.sessions.length - 1)];
      if (next) this.activate(next);
      else this.renderEmpty();
    }
    this.tabs.hidden = this.sessions.length < 2;
  }

  private async restart(session: Session): Promise<void> {
    const cwd = session.cwd;
    await this.close(session);
    await this.open(cwd);
  }

  private renderEmpty(text = "No shell open."): void {
    clear(this.body);
    this.body.append(h("div", { class: "term-empty" }, icon("terminal", 16), text, inTauri() ? h("button", { class: "sm", onClick: () => void this.open(this.cwd) }, "Open a shell") : null));
  }

  private ensureListening(): void {
    if (this.listening) return;
    this.listening = onTermEvent({
      output: (e) => {
        // Confirm each bundle once xterm has taken it in; that is what paces a flooding shell.
        const done = () => void api.termAck(e.id).catch(() => {});
        const s = this.sessions.find((x) => x.id === e.id);
        if (s) s.term.write(e.data, done);
        else done();
      },
      exit: (e) => {
        const s = this.sessions.find((x) => x.id === e.id);
        if (!s || s.exited) return;
        s.exited = true;
        s.term.writeln(`\r\n\x1b[2mShell exited (code ${e.code ?? "?"}). Press Enter to restart.\x1b[0m`);
      },
    });
    // Follow the OS appearance: re-theme every open session when it flips.
    const mq = matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => {
      const theme = themeFromCss();
      for (const s of this.sessions) s.term.options.theme = theme;
    };
    mq.addEventListener("change", onChange);
    this.colorWatch = () => mq.removeEventListener("change", onChange);
  }
}
