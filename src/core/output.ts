// Output panel: stdout/stderr as they arrive, then a plain-language explanation of the first
// error beside it. The pack owns the renderer and the explanations; this owns the frame.

import { h, clear } from "./dom";
import { icon } from "./icons";
import type { OutputChunk, OutputRendererSlot, DiagnosticsSlot, RunResult, RawError } from "./types";

export class OutputPanel {
  readonly root: HTMLElement;
  /** Status pill and actions; the host mounts this in the bottom bar while Output is showing. */
  readonly tools: HTMLElement;
  private body: HTMLElement;
  private wrap: HTMLElement;
  private pill: HTMLElement;
  private explain: HTMLElement;
  private renderer: OutputRendererSlot | null = null;
  private diagnostics: DiagnosticsSlot | null = null;
  private onGoToLine: (line: number) => void = () => {};
  private sourceLine: (line: number) => string | null = () => null;
  private runShortcut = "⌘↩";
  private inputRow: HTMLElement;
  private inputField: HTMLInputElement;
  private onInput: (line: string) => Promise<boolean> = async () => false;
  private onEndInput: () => Promise<void> = async () => {};
  private lastStdoutEndedLine = true;

  constructor() {
    this.pill = h("span", { class: "pill" }, "Idle");
    this.body = h("div", { class: "output-body" });
    this.explain = h("div", { class: "explain", hidden: true });
    this.inputField = h("input", { type: "text", placeholder: "Type input for the program, then press ↩", spellcheck: "false", autocomplete: "off" });
    this.inputField.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        const line = this.inputField.value;
        this.inputField.value = "";
        void this.onInput(line).then((sent) => {
          if (sent) this.chunk({ kind: "text", stream: "stdout", text: line + "\n" });
        });
      } else if (e.key === "d" && e.ctrlKey) {
        e.preventDefault();
        void this.onEndInput();
      }
    });
    this.inputRow = h("label", { class: "output-input", hidden: true, "data-tip": "Input for the running program", "data-tip-sub": "(Ctrl+D ends input)" }, icon("chevron", 14), this.inputField, h("kbd", {}, "↩"));
    this.wrap = h("div", { class: "output-wrap" }, h("div", { class: "output-main" }, this.body, this.inputRow), this.explain);
    const clearBtn = h("button", { class: "icon-btn sm", "data-tip": "Clear output", onClick: () => this.reset() }, icon("trash", 14));
    this.tools = h("div", { class: "bottom-tools" }, this.pill, clearBtn);
    this.root = h("section", { class: "output" }, this.wrap);
    this.reset();
  }

  setRunShortcut(label: string): void {
    this.runShortcut = label;
  }

  setInput(send: (line: string) => Promise<boolean>, end: () => Promise<void>): void {
    this.onInput = send;
    this.onEndInput = end;
  }

  setPack(renderer: OutputRendererSlot | null, diagnostics: DiagnosticsSlot | null): void {
    this.renderer = renderer;
    this.diagnostics = diagnostics;
  }

  setGoToLine(fn: (line: number) => void): void {
    this.onGoToLine = fn;
  }

  /** Lets the card show the failing source line ("where", after friendly-traceback). */
  setSourceLine(fn: (line: number) => string | null): void {
    this.sourceLine = fn;
  }

  reset(): void {
    clear(this.body);
    this.inputRow.hidden = true;
    this.body.append(h("div", { class: "output-hint" }, icon("play", 13), "Press", h("kbd", {}, this.runShortcut), "to run the current file. Its output and any errors show here."));
    this.hideExplain();
    this.setPill("Ready", "");
  }

  start(label: string): void {
    clear(this.body);
    this.rendered = 0;
    this.hideExplain();
    this.setPill(`Running ${label}`, "running");
    this.inputRow.hidden = false;
    this.inputRow.classList.remove("waiting");
    this.lastStdoutEndedLine = true;
  }

  private rendered = 0;
  private static readonly MAX_CHARS = 400_000;

  chunk(c: OutputChunk): void {
    if (this.renderer) this.renderer.render(c, this.body);
    else if (c.kind === "text") this.body.append(h("pre", { class: c.stream }, c.text));
    // Keep the panel bounded: an infinite loop must not grow memory without limit.
    if (c.kind === "text") {
      this.rendered += c.text.length;
      while (this.rendered > OutputPanel.MAX_CHARS && this.body.firstElementChild) {
        const first = this.body.firstElementChild as HTMLElement;
        const len = first.textContent?.length ?? 0;
        if (len > 50_000 && this.body.children.length === 1) {
          first.textContent = first.textContent!.slice(-OutputPanel.MAX_CHARS / 2);
          this.rendered = first.textContent.length;
          break;
        }
        first.remove();
        this.rendered -= len;
      }
    }
    this.followEnd();
    // A prompt with no newline ("Name? ") means the program is waiting on input(): pull focus there.
    if (c.kind === "text" && c.stream === "stdout") {
      this.lastStdoutEndedLine = c.text.endsWith("\n");
      this.inputRow.classList.toggle("waiting", !this.lastStdoutEndedLine);
      if (!this.lastStdoutEndedLine) this.inputField.focus();
    }
  }

  /**
   * Keeps the newest output in view. Once per frame, not once per chunk: reading the height
   * makes the browser lay out, and doing that for every chunk of a flood freezes the window.
   */
  private following = false;
  private followEnd(): void {
    if (this.following) return;
    this.following = true;
    requestAnimationFrame(() => {
      this.following = false;
      this.body.scrollTop = this.body.scrollHeight;
    });
  }

  /** Called with the full run result. Returns the parsed error, if any, so lessons can check it. */
  done(result: RunResult, stderrSeen: string): RawError | null {
    this.inputRow.hidden = true;
    this.inputRow.classList.remove("waiting");
    const ok = result.exitCode === 0;
    if (ok) this.setPill(`Finished in ${formatMs(result.durationMs)}`, "ok");
    else if (result.exitCode === null) this.setPill("Stopped", "");
    else this.setPill(`Failed with exit code ${result.exitCode}`, "err");
    if (!this.body.children.length) this.body.append(h("pre", { class: "note" }, ok ? "The program finished without printing anything." : ""));
    if (ok || !this.diagnostics) return null;
    const err = this.diagnostics.parse(stderrSeen);
    if (!err) return null;
    this.showExplanation(err);
    return err;
  }

  message(text: string): void {
    this.body.append(h("pre", { class: "note" }, text));
  }

  /** A note with one action, e.g. "Install now". */
  offer(text: string, action: string, run: () => void | Promise<void>): void {
    const btn = h("button", { class: "sm primary", onClick: () => void run() }, action);
    this.body.append(h("div", { class: "offer" }, h("span", {}, text), btn));
    this.body.scrollTop = this.body.scrollHeight;
  }

  private setPill(text: string, cls: string): void {
    this.pill.textContent = text;
    this.pill.className = `pill ${cls} changed`;
    setTimeout(() => this.pill.classList.remove("changed"), 400);
  }

  private hideExplain(): void {
    this.explain.hidden = true;
    this.wrap.classList.remove("has-explain");
  }

  private showExplanation(err: RawError): void {
    const exp = this.diagnostics!.explain(err);
    clear(this.explain);
    const why = h("div", { class: "why-body", hidden: true }, exp.why);
    const toggle = h(
      "button",
      {
        class: "link why-toggle",
        onClick: () => {
          why.hidden = !why.hidden;
          toggle.classList.toggle("open", !why.hidden);
          toggle.lastChild!.textContent = why.hidden ? "Why this happens" : "Hide explanation";
        },
      },
      icon("chevron", 12),
      h("span", {}, "Why this happens"),
    );
    const src = err.line ? this.sourceLine(err.line) : null;
    const where = err.line
      ? h(
          "button",
          { class: "where", "data-tip": "Jump to this line", onClick: () => this.onGoToLine(err.line!) },
          h("span", { class: "ln" }, `L${err.line}`),
          h("span", { class: "code" }, src?.trim() || "(line not in this file)"),
          h("span", { class: "go" }, "Go", icon("arrowRight", 11)),
        )
      : null;
    this.explain.append(
      h("div", { class: "explain-head" }, h("span", { class: "explain-kind" }, icon("alert", 13), err.kind)),
      h("p", { class: "explain-summary" }, exp.summary),
      h("div", {}, toggle, why),
      where ?? "",
      h("div", { class: "fix" }, icon("bulb", 15), h("span", {}, exp.fix)),
    );
    this.explain.hidden = false;
    this.wrap.classList.add("has-explain");
  }
}

function formatMs(ms: number): string {
  return ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(2)} s`;
}
