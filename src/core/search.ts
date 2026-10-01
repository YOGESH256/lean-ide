// Workspace search: quick open by filename (index kept in memory) and text search across files.

import { api, inTauri } from "./bridge";
import { h, clear } from "./dom";
import { icon, fileIcon } from "./icons";
import { fuzzyMatch, highlight } from "./fuzzy";
import { basename, dirname } from "./files";

interface Hit {
  path: string;
  line: number;
  col: number;
  text: string;
}

export class Search {
  readonly root: HTMLElement;
  private input: HTMLInputElement;
  private caseBtn: HTMLButtonElement;
  private caseSensitive = false;
  private results: HTMLElement;
  private status: HTMLElement;
  private meta: HTMLElement;
  private root_: string | null = null;
  private index: string[] = [];
  private timer = 0;
  private seq = 0;

  constructor(private open: (path: string, line?: number) => Promise<unknown>) {
    this.input = h("input", { type: "text", placeholder: "Search in project", spellcheck: "false", autocomplete: "off" });
    this.caseBtn = h("button", { class: "toggle-chip", "data-tip": "Match case", onClick: () => this.toggleCase() }, "Aa");
    this.results = h("div", { class: "search-results settle" });
    this.status = h("div", { class: "search-status" });
    this.meta = h("span", { class: "pane-meta" });
    this.input.addEventListener("input", () => this.schedule());
    this.input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") void this.run();
      if (e.key === "Escape") {
        if (this.input.value) {
          this.input.value = "";
          void this.run();
        } else this.input.blur();
      }
    });
    this.root = h(
      "section",
      { class: "pane search" },
      h("header", {}, h("span", { class: "pane-title" }, "Search"), this.meta),
      h("div", { class: "search-head" }, h("label", { class: "field" }, icon("search", 14), this.input, this.caseBtn), this.status),
      this.results,
    );
    this.renderIdle();
  }

  focus(): void {
    this.input.focus();
    this.input.select();
  }

  /** Shows an arbitrary list of locations (references, symbols) in place of search results. */
  showList(title: string, items: { path: string; line: number; col: number; preview: string }[], open: (item: { path: string; line: number; col: number }) => void): void {
    clear(this.results);
    clear(this.status);
    this.meta.textContent = String(items.length);
    this.status.append(h("span", {}, title), h("span", { class: "grow" }), h("button", { class: "link small", onClick: () => this.renderIdle() }, "Clear"));
    const byFile = new Map<string, typeof items>();
    for (const it of items) byFile.set(it.path, [...(byFile.get(it.path) ?? []), it]);
    const root = this.root_ ?? "";
    for (const [path, list] of byFile) {
      const rel = root && path.startsWith(root + "/") ? path.slice(root.length + 1) : path;
      const group = h("div", { class: "search-group" }, h("div", { class: "search-file", "data-tip": path }, fileIcon(basename(path), 14), h("span", {}, basename(path)), h("span", { class: "dir" }, dirname(rel)), h("span", { class: "count" }, String(list.length))));
      for (const it of list) group.append(h("div", { class: "search-hit", onClick: () => open(it) }, h("span", { class: "ln" }, String(it.line)), h("span", { class: "snippet" }, it.preview || `column ${it.col}`)));
      this.results.append(group);
    }
    this.results.classList.add("settle");
  }

  async setRoot(root: string | null): Promise<void> {
    this.root_ = root;
    this.index = [];
    this.renderIdle();
    if (root && inTauri()) await this.reindex();
  }

  async reindex(): Promise<void> {
    if (!this.root_) return;
    try {
      this.index = await api.indexFiles(this.root_);
    } catch (e) {
      console.warn("index failed", e);
    }
    if (!this.input.value) this.renderIdle();
  }

  /** Quick-open candidates for the palette's "/" scope: best 30 matches by fuzzy score. */
  quickOpen(query: string): { rel: string; abs: string; positions: number[] }[] {
    if (!this.root_) return [];
    const out: { rel: string; abs: string; score: number; positions: number[] }[] = [];
    for (const rel of this.index) {
      const m = fuzzyMatch(query, rel);
      if (m) out.push({ rel, abs: `${this.root_}/${rel}`, score: m.score + (query ? fuzzyMatch(query, basename(rel))?.score ?? 0 : 0), positions: m.positions });
      if (!query && out.length > 30) break;
    }
    if (query) out.sort((a, b) => b.score - a.score);
    return out.slice(0, 30);
  }

  private toggleCase(): void {
    this.caseSensitive = !this.caseSensitive;
    this.caseBtn.classList.toggle("on", this.caseSensitive);
    void this.run();
  }

  private schedule(): void {
    clearTimeout(this.timer);
    this.timer = window.setTimeout(() => void this.run(), 220);
  }

  private renderIdle(): void {
    clear(this.results);
    clear(this.status);
    this.meta.textContent = "";
    if (!this.root_) {
      this.results.append(h("div", { class: "empty" }, h("span", { class: "empty-icon" }, icon("search", 16)), h("b", {}, "No project open"), "Open a folder to search across its files."));
      return;
    }
    this.status.append(h("span", {}, this.index.length ? `${this.index.length.toLocaleString()} files indexed` : "Indexing…"));
  }

  private async run(): Promise<void> {
    const q = this.input.value;
    const seq = ++this.seq;
    if (!q.trim() || !this.root_) return this.renderIdle();
    clear(this.status);
    if (!inTauri()) {
      this.status.append("Search needs the desktop app.");
      return;
    }
    this.status.append(icon("loader", 13), "Searching…");
    this.status.firstElementChild?.classList.add("spin");
    let hits: Hit[];
    try {
      hits = await api.searchText(this.root_, q, this.caseSensitive, 500);
    } catch (e) {
      if (seq === this.seq) {
        clear(this.status);
        this.status.append(String(e));
      }
      return;
    }
    if (seq !== this.seq) return; // a newer query superseded this one
    clear(this.results);
    clear(this.status);
    const files = new Map<string, Hit[]>();
    for (const hit of hits) files.set(hit.path, [...(files.get(hit.path) ?? []), hit]);
    this.meta.textContent = hits.length ? `${hits.length}${hits.length >= 500 ? "+" : ""}` : "";
    this.status.append(hits.length ? `${hits.length}${hits.length >= 500 ? "+" : ""} results in ${files.size} file${files.size === 1 ? "" : "s"}` : "No results");
    if (!hits.length) {
      this.results.append(h("div", { class: "empty" }, h("b", {}, "Nothing found"), `No file in this project contains “${q}”.`));
      return;
    }
    for (const [path, list] of files) {
      const dir = dirname(path) === path ? "" : dirname(path);
      const group = h(
        "div",
        { class: "search-group" },
        h("div", { class: "search-file", "data-tip": path }, fileIcon(basename(path), 14), h("span", {}, basename(path)), dir ? h("span", { class: "dir" }, dir) : null, h("span", { class: "count" }, String(list.length))),
      );
      for (const hit of list) {
        const at = hit.col - 1;
        const lead = hit.text.slice(0, at);
        const trimmed = lead.length > 36 ? "…" + lead.slice(-34).trimStart() : lead.trimStart();
        group.append(
          h(
            "div",
            { class: "search-hit", onClick: () => void this.open(`${this.root_}/${hit.path}`, hit.line) },
            h("span", { class: "ln" }, String(hit.line)),
            h("span", { class: "snippet" }, trimmed, h("mark", {}, hit.text.slice(at, at + q.length)), hit.text.slice(at + q.length)),
          ),
        );
      }
      this.results.append(group);
    }
  }
}

export { highlight };
