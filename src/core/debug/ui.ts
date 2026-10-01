// Debug pane for the bottom panel: stack frames on the left, variables on the right, an evaluate
// line below. `tools` is the step toolbar the host mounts in the bottom bar.

import { h, clear } from "../dom";
import { icon } from "../icons";
import { effect } from "../store";
import type { Debugger, Var, Scope } from "./index";
import "../debug.css";

export class DebugPane {
  readonly root: HTMLElement;
  readonly tools: HTMLElement;
  private framesEl: HTMLElement;
  private varsEl: HTMLElement;
  private evalInput: HTMLInputElement;
  private evalOut: HTMLElement;
  private status: HTMLElement;
  private btn: Record<string, HTMLButtonElement>;
  private expanded = new Set<string>();

  constructor(private dbg: Debugger) {
    this.framesEl = h("div", { class: "dbg-frames" });
    this.varsEl = h("div", { class: "dbg-vars" });
    this.evalOut = h("div", { class: "dbg-eval-out", hidden: true });
    this.evalInput = h("input", { type: "text", placeholder: "Evaluate an expression in the paused frame", spellcheck: "false", autocomplete: "off" });
    this.evalInput.addEventListener("keydown", (e) => {
      if (e.key !== "Enter") return;
      e.preventDefault();
      const expr = this.evalInput.value.trim();
      if (!expr) return;
      this.evalInput.value = "";
      void this.dbg
        .evaluate(expr)
        .then((r) => this.showEval(expr, r, false))
        .catch((err) => this.showEval(expr, String(err), true));
    });
    this.status = h("span", { class: "dbg-status" });
    this.root = h(
      "section",
      { class: "dbg" },
      h("div", { class: "dbg-cols" }, h("div", { class: "dbg-col" }, h("div", { class: "dbg-col-head" }, "Call stack"), this.framesEl), h("div", { class: "dbg-col" }, h("div", { class: "dbg-col-head" }, "Variables"), this.varsEl)),
      h("div", { class: "dbg-eval" }, h("label", { class: "field" }, icon("chevron", 14), this.evalInput), this.evalOut),
    );

    const mk = (name: string, tip: string, kbd: string | null, run: () => void) =>
      h("button", { class: "icon-btn sm", "data-tip": tip, ...(kbd ? { "data-kbd": kbd } : {}), onClick: run }, icon(name, 15));
    this.btn = {
      go: mk("play", "Continue", "F5", () => void this.dbg.continue_()),
      pause: mk("pause", "Pause", null, () => void this.dbg.pause()),
      over: mk("stepOver", "Step over", "F10", () => void this.dbg.stepOver()),
      into: mk("stepIn", "Step into", "F11", () => void this.dbg.stepIn()),
      out: mk("stepOut", "Step out", "Shift-F11", () => void this.dbg.stepOut()),
      restart: mk("restart", "Restart", null, () => void this.dbg.restart()),
      stop: mk("stop", "Stop debugging", "Shift-F5", () => void this.dbg.stop()),
    };
    this.btn.stop.classList.add("danger");
    this.tools = h("div", { class: "dbg-tools" }, this.status, h("span", { class: "sep" }), this.btn.go, this.btn.pause, this.btn.over, this.btn.into, this.btn.out, this.btn.restart, this.btn.stop);

    effect(() => {
      this.dbg.state();
      this.dbg.frames();
      this.dbg.selectedFrame();
      this.renderFrames();
      this.renderTools();
    });
    effect(() => {
      this.dbg.scopes();
      this.renderVars();
    });
  }

  private renderTools(): void {
    const st = this.dbg.state();
    const paused = st === "paused";
    const live = st === "running" || paused || st === "starting";
    this.btn.go.hidden = !paused;
    this.btn.pause.hidden = paused || !live;
    this.btn.pause.disabled = st !== "running";
    for (const k of ["over", "into", "out"]) this.btn[k].disabled = !paused;
    this.btn.restart.disabled = !this.dbg.lastFile();
    this.btn.stop.disabled = !live;
    const label = st === "idle" ? "Not debugging" : st === "starting" ? "Starting" : st === "running" ? "Running" : st === "paused" ? "Paused" : "Failed";
    this.status.className = `dbg-status ${st}`;
    this.status.replaceChildren(h("span", { class: "dot" }), label);
  }

  private renderFrames(): void {
    clear(this.framesEl);
    const st = this.dbg.state();
    const frames = this.dbg.frames();
    if (st === "idle" || st === "error") {
      this.framesEl.append(
        h("div", { class: "dbg-empty" }, st === "error" ? this.dbg.lastError() ?? "The debugger could not start." : "Set a breakpoint by clicking left of a line number, then start debugging."),
      );
      return;
    }
    if (st !== "paused") {
      this.framesEl.append(h("div", { class: "dbg-empty" }, st === "starting" ? "Starting the debugger…" : "Running. Pause, or wait for a breakpoint."));
      return;
    }
    const sel = this.dbg.selectedFrame();
    frames.forEach((f, i) => {
      const file = f.path ? f.path.split("/").pop() ?? f.path : "(no source)";
      this.framesEl.append(
        h(
          "div",
          { class: `dbg-frame${f.id === sel ? " on" : ""}`, "data-tip": f.path ?? "", onClick: () => void this.dbg.selectFrame(f.id) },
          h("span", { class: "n" }, String(i)),
          h("span", { class: "fn truncate" }, f.name),
          h("span", { class: "loc" }, `${file}:${f.line}`),
        ),
      );
    });
  }

  private renderVars(): void {
    clear(this.varsEl);
    const scopes = this.dbg.scopes();
    if (!scopes.length) {
      if (this.dbg.state() === "paused") this.varsEl.append(h("div", { class: "dbg-empty" }, "No variables in this frame."));
      return;
    }
    for (const s of scopes) this.varsEl.append(this.scopeEl(s));
  }

  private scopeEl(s: Scope): HTMLElement {
    const key = `scope:${s.name}`;
    const open = !this.expanded.has(`!${key}`); // scopes default open
    const list = h("div", { class: "dbg-tree", hidden: !open });
    for (const v of s.variables) list.append(this.varEl(v, 0, s.name));
    const head = h(
      "div",
      {
        class: `dbg-scope${open ? " open" : ""}`,
        onClick: () => {
          if (this.expanded.has(`!${key}`)) this.expanded.delete(`!${key}`);
          else this.expanded.add(`!${key}`);
          this.renderVars();
        },
      },
      h("span", { class: "twisty" }, icon("chevron", 12)),
      h("span", {}, s.name),
      h("span", { class: "count" }, String(s.variables.length)),
    );
    return h("div", {}, head, list);
  }

  private varEl(v: Var, depth: number, path: string): HTMLElement {
    const key = `${path}/${v.name}`;
    const expandable = v.variablesReference > 0;
    const open = this.expanded.has(key);
    const row = h(
      "div",
      {
        class: `dbg-var${expandable ? " expandable" : ""}${open ? " open" : ""}`,
        style: `--depth:${depth}`,
        "data-tip": v.type ? `${v.name}: ${v.type}` : v.name,
        onClick: () => {
          if (!expandable) return;
          if (open) this.expanded.delete(key);
          else this.expanded.add(key);
          if (!open && !v.children) void this.dbg.expand(v);
          else this.renderVars();
        },
      },
      h("span", { class: "twisty" }, expandable ? icon("chevron", 12) : null),
      h("span", { class: "name" }, v.name),
      h("span", { class: "val truncate", "data-kind": kindOf(v) }, v.value),
    );
    const wrap = h("div", {}, row);
    if (open && v.children) for (const c of v.children) wrap.append(this.varEl(c, depth + 1, key));
    return wrap;
  }

  private showEval(expr: string, result: string, failed: boolean): void {
    this.evalOut.hidden = false;
    this.evalOut.className = `dbg-eval-out${failed ? " err" : ""}`;
    this.evalOut.replaceChildren(h("span", { class: "expr" }, expr), h("span", { class: "arrow" }, "="), h("span", { class: "res" }, result));
  }
}

function kindOf(v: Var): string {
  const t = (v.type ?? "").toLowerCase();
  if (/^(int|float|complex|number|bigint)$/.test(t) || /^-?\d+(\.\d+)?$/.test(v.value)) return "num";
  if (/str|string/.test(t) || /^['"]/.test(v.value)) return "str";
  if (/bool/.test(t) || /^(True|False|true|false|None|null|undefined)$/.test(v.value)) return "kw";
  return "obj";
}
