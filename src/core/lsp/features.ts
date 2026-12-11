// CodeMirror pieces for the language service: position mapping, completion source, hover
// tooltips, diagnostics, Mod-click definition. Everything here is stateless over a `Link` to
// the running service so the extension can be built once and survive restarts.

import { EditorView, hoverTooltip, type Tooltip } from "@codemirror/view";
import type { ChangeSet, Text } from "@codemirror/state";
import { setDiagnostics, type Diagnostic } from "@codemirror/lint";
import type { CompletionContext, CompletionResult, Completion } from "@codemirror/autocomplete";

export interface LspPosition {
  line: number;
  character: number;
}
export interface LspRange {
  start: LspPosition;
  end: LspPosition;
}
export interface LspLocation {
  uri: string;
  range: LspRange;
}
export interface LspDiagnostic {
  range: LspRange;
  severity?: number;
  message: string;
  source?: string;
  code?: string | number;
}

/** What features need from the service: who is active, and a way to send requests. */
export interface Link {
  ready(): boolean;
  /** URI of the document shown in the editor, or null when it is not a language file. */
  activeUri(): string | null;
  request<T>(method: string, params: unknown): Promise<T>;
  openLocation(loc: LspLocation): void;
}

export function toUri(path: string): string {
  return "file://" + encodeURI(path).replace(/[?#]/g, (c) => encodeURIComponent(c));
}
export function fromUri(uri: string): string {
  return decodeURI(uri.replace(/^file:\/\//, ""));
}

export interface LspContentChange {
  range: LspRange;
  text: string;
}

/**
 * A change set as range edits against `before`, the document it applies to. Servers apply the
 * list one after another, so it is ordered last position first: no edit shifts a range that
 * comes after it in the list.
 */
export function contentChanges(changes: ChangeSet, before: Text): LspContentChange[] {
  const out: LspContentChange[] = [];
  changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
    out.push({ range: { start: offsetToPos(before, fromA), end: offsetToPos(before, toA) }, text: inserted.toString() });
  });
  return out.reverse();
}

export function posToOffset(doc: Text, p: LspPosition): number {
  const line = doc.line(Math.min(Math.max(p.line + 1, 1), doc.lines));
  return Math.min(line.from + p.character, line.to);
}
export function offsetToPos(doc: Text, off: number): LspPosition {
  const line = doc.lineAt(off);
  return { line: line.number - 1, character: off - line.from };
}

/** Markdown-ish server docs to a DOM node: paragraphs, `code` spans, fenced blocks. Plain otherwise. */
export function renderDocs(text: string): HTMLElement {
  const el = document.createElement("div");
  el.className = "lsp-docs";
  const parts = text.split(/```[a-zA-Z]*\n?/);
  parts.forEach((part, i) => {
    if (i % 2 === 1) {
      const pre = document.createElement("pre");
      pre.textContent = part.replace(/\n$/, "");
      el.append(pre);
      return;
    }
    for (const para of part.split(/\n\s*\n/)) {
      if (!para.trim()) continue;
      const p = document.createElement("p");
      for (const bit of para.split(/(`[^`]+`)/g)) {
        if (bit.startsWith("`") && bit.endsWith("`") && bit.length > 1) {
          const c = document.createElement("code");
          c.textContent = bit.slice(1, -1);
          p.append(c);
        } else if (bit) p.append(document.createTextNode(bit.replace(/\\([_*#])/g, "$1")));
      }
      el.append(p);
    }
  });
  return el;
}

function markupText(v: unknown): string {
  if (!v) return "";
  if (typeof v === "string") return v;
  if (Array.isArray(v)) return v.map(markupText).join("\n\n");
  const o = v as { value?: string; language?: string; kind?: string };
  if (o.language && o.value) return "```" + o.language + "\n" + o.value + "\n```";
  return o.value ?? "";
}

const KIND: Record<number, string> = {
  1: "text", 2: "method", 3: "function", 4: "constructor", 5: "property", 6: "variable", 7: "class", 8: "interface",
  9: "namespace", 10: "property", 11: "constant", 12: "constant", 13: "enum", 14: "keyword", 15: "text", 16: "constant",
  17: "text", 18: "text", 19: "namespace", 20: "constant", 21: "constant", 22: "type", 23: "text", 24: "type", 25: "type",
};

export function completionSource(link: Link): (ctx: CompletionContext) => Promise<CompletionResult | null> {
  return async (ctx) => {
    const uri = link.activeUri();
    if (!link.ready() || !uri) return null;
    const word = ctx.matchBefore(/[A-Za-z_][A-Za-z0-9_]*/);
    const before = ctx.state.doc.sliceString(Math.max(0, ctx.pos - 1), ctx.pos);
    if (!word && !ctx.explicit && before !== ".") return null;
    let res: { items?: unknown[] } | unknown[] | null;
    try {
      res = await link.request("textDocument/completion", {
        textDocument: { uri },
        position: offsetToPos(ctx.state.doc, ctx.pos),
        context: { triggerKind: before === "." ? 2 : 1, triggerCharacter: before === "." ? "." : undefined },
      });
    } catch {
      return null;
    }
    const items = (Array.isArray(res) ? res : res?.items ?? []) as { label: string; kind?: number; detail?: string; insertText?: string; textEdit?: { newText: string }; sortText?: string; documentation?: unknown }[];
    if (!items.length) return null;
    const options: Completion[] = items.slice(0, 200).map((it) => ({
      label: it.label,
      type: KIND[it.kind ?? 1] ?? "text",
      detail: it.detail,
      apply: it.textEdit?.newText ?? it.insertText ?? it.label,
      boost: it.sortText ? -it.sortText.charCodeAt(0) / 100 : 0,
      info: it.documentation ? () => renderDocs(markupText(it.documentation)) : undefined,
    }));
    return { from: word ? word.from : ctx.pos, options, validFor: /^[A-Za-z0-9_]*$/ };
  };
}

export function hoverExtension(link: Link) {
  return hoverTooltip(
    async (view, pos): Promise<Tooltip | null> => {
      const uri = link.activeUri();
      if (!link.ready() || !uri) return null;
      let res: { contents?: unknown; range?: LspRange } | null;
      try {
        res = await link.request("textDocument/hover", { textDocument: { uri }, position: offsetToPos(view.state.doc, pos) });
      } catch {
        return null;
      }
      const text = markupText(res?.contents).trim();
      if (!text) return null;
      const from = res?.range ? posToOffset(view.state.doc, res.range.start) : pos;
      const to = res?.range ? posToOffset(view.state.doc, res.range.end) : pos;
      return {
        pos: from,
        end: to,
        above: true,
        create: () => {
          const dom = document.createElement("div");
          dom.className = "lsp-hover";
          dom.append(renderDocs(text));
          return { dom };
        },
      };
    },
    { hoverTime: 350 },
  );
}

/** Mod-click jumps to the definition under the pointer. */
export function definitionClickExtension(link: Link) {
  return EditorView.domEventHandlers({
    mousedown(e, view) {
      if (!(e.metaKey || e.ctrlKey) || e.button !== 0) return false;
      const uri = link.activeUri();
      if (!link.ready() || !uri) return false;
      const pos = view.posAtCoords({ x: e.clientX, y: e.clientY });
      if (pos == null) return false;
      e.preventDefault();
      void link
        .request<LspLocation | LspLocation[] | { targetUri: string; targetRange: LspRange }[] | null>("textDocument/definition", { textDocument: { uri }, position: offsetToPos(view.state.doc, pos) })
        .then((res) => {
          const loc = firstLocation(res);
          if (loc) link.openLocation(loc);
        })
        .catch(() => {});
      return true;
    },
  });
}

export function firstLocation(res: unknown): LspLocation | null {
  const list = Array.isArray(res) ? res : res ? [res] : [];
  const first = list[0] as (LspLocation & { targetUri?: string; targetSelectionRange?: LspRange; targetRange?: LspRange }) | undefined;
  if (!first) return null;
  if (first.targetUri) return { uri: first.targetUri, range: first.targetSelectionRange ?? first.targetRange! };
  return first;
}

/** Replaces the editor's diagnostics with the server's (the syntax checker is turned off meanwhile). */
export function applyDiagnostics(view: EditorView, items: LspDiagnostic[]): void {
  const doc = view.state.doc;
  const out: Diagnostic[] = items.map((d) => {
    const from = posToOffset(doc, d.range.start);
    const to = Math.max(from, posToOffset(doc, d.range.end));
    const severity: Diagnostic["severity"] = d.severity === 1 ? "error" : d.severity === 2 ? "warning" : d.severity === 3 ? "info" : "hint";
    return { from, to: to === from ? Math.min(from + 1, doc.length) : to, severity, message: d.message, source: d.source };
  });
  view.dispatch(setDiagnostics(view.state, out));
}
