// Command palette: Cmd/Ctrl+K reaches every command, file, lesson and pack action.
// Prefixes narrow the scope: ">" commands, "/" files, "#" lessons. Recents show first on an empty query.

import { h, clear, isMac } from "./dom";
import { fuzzyMatch, highlight } from "./fuzzy";
import { allCommands, type Command } from "./commands";
import { icon, groupIcon, fileIcon } from "./icons";
import { persisted } from "./store";

export interface PaletteItem {
  id: string;
  title: string;
  group: string;
  /** Scope for prefix filtering: "command" | "file" | "lesson". */
  kind: "command" | "file" | "lesson";
  shortcut?: string;
  icon?: string;
  run: () => void | Promise<void>;
}

export interface PaletteSource {
  items(): PaletteItem[];
}

const sources: PaletteSource[] = [];
export function addPaletteSource(s: PaletteSource): void {
  sources.push(s);
}

let isUnlocked: (feature: string | undefined) => boolean = () => true;
export function setFeatureGate(fn: typeof isUnlocked): void {
  isUnlocked = fn;
}

export function formatShortcut(s: string): string {
  const mac = isMac();
  return s
    .replace(/-([a-z])$/, (_, k: string) => `-${k.toUpperCase()}`)
    .replace("Mod", mac ? "⌘" : "Ctrl")
    .replace("Shift", "⇧")
    .replace("Alt", mac ? "⌥" : "Alt")
    .replace("ArrowUp", "↑")
    .replace("ArrowDown", "↓")
    .replace("Enter", "↩")
    .replace("Escape", "esc")
    .replace(/-/g, mac ? "" : "+");
}

const PREFIX: Record<string, PaletteItem["kind"]> = { ">": "command", "/": "file", "#": "lesson" };
const SCOPE_LABEL: Record<PaletteItem["kind"], string> = { command: "Commands", file: "Files", lesson: "Lessons" };

export class Palette {
  readonly root: HTMLElement;
  private input: HTMLInputElement;
  private list: HTMLElement;
  private scope: HTMLElement;
  private items: PaletteItem[] = [];
  private selected = 0;
  private openState = false;
  private recent = persisted<string[]>("lean.recentCommands", []);

  constructor() {
    this.input = h("input", { type: "text", placeholder: "Type a command, or search files and lessons", spellcheck: "false", autocomplete: "off" });
    this.scope = h("span", { class: "scope", hidden: true });
    this.list = h("div", { class: "palette-list", role: "listbox" });
    const footer = h(
      "div",
      { class: "palette-footer" },
      h("span", {}, h("kbd", {}, "↑"), h("kbd", {}, "↓"), "Navigate"),
      h("span", {}, h("kbd", {}, "↩"), "Open"),
      h("span", {}, h("kbd", {}, "esc"), "Close"),
      h("span", { class: "grow" }, h("kbd", {}, ">"), "commands", h("kbd", {}, "/"), "files", h("kbd", {}, "#"), "lessons", h("kbd", {}, ":"), "line"),
    );
    this.root = h(
      "div",
      { class: "palette-backdrop", hidden: true },
      h("div", { class: "palette", role: "dialog" }, h("div", { class: "palette-input" }, icon("search"), this.scope, this.input), this.list, footer),
    );
    this.root.addEventListener("mousedown", (e) => {
      if (e.target === this.root) this.close();
    });
    this.input.addEventListener("input", () => this.refresh());
    this.input.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown" || (e.key === "n" && e.ctrlKey)) {
        e.preventDefault();
        this.select(this.selected + 1);
      } else if (e.key === "ArrowUp" || (e.key === "p" && e.ctrlKey)) {
        e.preventDefault();
        this.select(this.selected - 1);
      } else if (e.key === "Enter") {
        e.preventDefault();
        void this.activate();
      } else if (e.key === "Escape") {
        e.preventDefault();
        this.close();
      }
    });
  }

  isOpen(): boolean {
    return this.openState;
  }

  /** Raw input text, for sources that react to what is typed. */
  query(): string {
    return this.input.value;
  }

  open(prefill = ""): void {
    this.openState = true;
    this.root.hidden = false;
    this.input.value = prefill;
    this.refresh();
    this.input.focus();
    this.input.setSelectionRange(this.input.value.length, this.input.value.length);
  }

  close(): void {
    this.openState = false;
    this.root.hidden = true;
    document.dispatchEvent(new CustomEvent("palette-closed"));
  }

  toggle(): void {
    this.openState ? this.close() : this.open();
  }

  private candidates(): PaletteItem[] {
    const cmds = allCommands()
      .filter((c: Command) => isUnlocked(c.feature) && (!c.when || c.when()))
      .map((c): PaletteItem => ({ id: c.id, title: c.title, group: c.group, kind: "command", shortcut: c.shortcut, icon: c.icon, run: c.run }));
    return [...cmds, ...sources.flatMap((s) => s.items())];
  }

  private refresh(): void {
    const raw = this.input.value;
    const scope = PREFIX[raw[0]] ?? null;
    const q = (scope ? raw.slice(1) : raw).trim();
    this.scope.hidden = !scope;
    if (scope) this.scope.textContent = SCOPE_LABEL[scope];
    const t0 = performance.now();
    const recent = this.recent();
    const scored: { item: PaletteItem; score: number; positions: number[] }[] = [];
    const gotoMode = raw.startsWith(":");
    for (const item of this.candidates()) {
      if (gotoMode) {
        if (item.id === "goto") scored.push({ item, score: 0, positions: [] });
        continue;
      }
      if (scope && item.kind !== scope) continue;
      const m = fuzzyMatch(q, item.title) ?? (q ? fuzzyMatch(q, `${item.group} ${item.title}`) : null);
      if (m) scored.push({ item, score: m.score + (recent.includes(item.id) ? 2 : 0), positions: m.positions });
    }
    if (q) scored.sort((a, b) => b.score - a.score);
    else scored.sort((a, b) => Number(recent.includes(b.item.id)) - Number(recent.includes(a.item.id)));
    const shown = scored.slice(0, 40);
    this.items = shown.map((s) => s.item);
    clear(this.list);
    let lastGroup = "";
    for (const [i, s] of shown.entries()) {
      const group = !q && recent.includes(s.item.id) ? "Recent" : s.item.group;
      if (!q && group !== lastGroup) {
        this.list.append(h("div", { class: "palette-section" }, group));
        lastGroup = group;
      }
      const titleOnly = fuzzyMatch(q, s.item.title);
      const glyph = s.item.kind === "file" && !s.item.icon ? fileIcon(s.item.title.split("/").pop() ?? s.item.title, 14) : icon(s.item.icon ?? groupIcon(s.item.group), 14);
      this.list.append(
        h(
          "div",
          { class: "palette-item", role: "option", "data-i": String(i), onClick: () => void this.activate(i), onMousemove: () => this.select(i, false) },
          h("span", { class: "tile" }, glyph),
          h("div", { class: "palette-title" }, h("span", {}, highlight(s.item.title, q && titleOnly ? titleOnly.positions : [])), q || scope ? h("span", { class: "group" }, s.item.group) : null),
          s.item.shortcut ? h("kbd", {}, formatShortcut(s.item.shortcut)) : h("span", {}),
        ),
      );
    }
    if (!shown.length) {
      this.list.append(
        h(
          "div",
          { class: "palette-empty" },
          icon(gotoMode ? "hash" : "search", 20),
          gotoMode ? "Type a line number and press Enter" : scope === "file" && !q ? "Open a folder to jump to its files" : `Nothing matches “${q}”`,
        ),
      );
    }
    this.selected = 0;
    this.select(0);
    const dt = performance.now() - t0;
    if (dt > 50) console.warn(`palette refresh took ${dt.toFixed(1)} ms (budget 50)`);
  }

  private select(i: number, scroll = true): void {
    if (!this.items.length) return;
    this.selected = ((i % this.items.length) + this.items.length) % this.items.length;
    for (const el of this.list.querySelectorAll(".palette-item")) el.classList.toggle("selected", el.getAttribute("data-i") === String(this.selected));
    if (scroll) this.list.querySelector<HTMLElement>(`.palette-item[data-i="${this.selected}"]`)?.scrollIntoView({ block: "nearest" });
  }

  private async activate(i = this.selected): Promise<void> {
    const item = this.items[i];
    if (!item) return;
    if (item.kind === "command") this.recent.set([item.id, ...this.recent().filter((r) => r !== item.id)].slice(0, 3));
    this.close();
    await item.run();
  }
}
