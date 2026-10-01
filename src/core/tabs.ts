// Tab strip over the editor. One tab per open document; the placeholder (welcome) has none.
// Same-named files get their folder as a hint; dirty tabs show a dot that turns into close on hover.

import { h, clear } from "./dom";
import { icon, fileIcon } from "./icons";
import { effect } from "./store";
import { basename, dirname } from "./files";
import type { Documents, Doc } from "./documents";

export class Tabs {
  readonly root: HTMLElement;
  constructor(private docs: Documents, private isDirty: (d: Doc) => boolean, private dirtyVersion: () => unknown) {
    this.root = h("div", { class: "tabs", role: "tablist" });
    this.root.addEventListener("wheel", (e) => {
      if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
        this.root.scrollLeft += e.deltaY;
        e.preventDefault();
      }
    }, { passive: false });
    effect(() => {
      this.docs.docs();
      this.docs.active();
      this.dirtyVersion();
      this.render();
    });
  }

  private render(): void {
    clear(this.root);
    const active = this.docs.active();
    const list = this.docs.docs().filter((d) => !d.placeholder);
    const names = new Map<string, number>();
    for (const d of list) {
      const n = d.path ? basename(d.path) : "Untitled";
      names.set(n, (names.get(n) ?? 0) + 1);
    }
    let activeEl: HTMLElement | null = null;
    for (const d of list) {
      const name = d.path ? basename(d.path) : "Untitled";
      const dirty = this.isDirty(d);
      const hint = d.path && (names.get(name) ?? 0) > 1 ? basename(dirname(d.path)) : "";
      const close = h("button", { class: "tab-close", "data-tip": "Close", "data-kbd": "Mod-w", onClick: (e) => (e.stopPropagation(), void this.docs.close(d)) }, icon("x", 13));
      const tab = h(
        "div",
        {
          class: `tab${d === active ? " active" : ""}${dirty ? " dirty" : ""}${d.conflict ? " conflict" : ""}`,
          role: "tab",
          "aria-selected": d === active ? "true" : "false",
          "data-tip": d.path ?? "Untitled",
          "data-tip-sub": d.conflict ? "(changed on disk)" : dirty ? "(unsaved)" : "",
          onClick: () => this.docs.activate(d),
          onAuxclick: (e) => {
            if ((e as MouseEvent).button === 1) void this.docs.close(d);
          },
        },
        fileIcon(name, 15),
        h("span", { class: "tab-name" }, name),
        hint ? h("span", { class: "tab-hint" }, hint) : null,
        h("span", { class: "tab-end" }, h("span", { class: "tab-dot" }), close),
      );
      if (d === active) activeEl = tab;
      this.root.append(tab);
    }
    this.root.append(h("button", { class: "icon-btn sm tab-add", "data-tip": "New file", "data-kbd": "Mod-n", onClick: () => this.docs.newUntitled() }, icon("plus", 14)));
    if (activeEl) requestAnimationFrame(() => activeEl?.scrollIntoView({ block: "nearest", inline: "nearest" }));
  }
}
