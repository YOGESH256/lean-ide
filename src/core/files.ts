// Project explorer: a lazy tree over the workspace root with create/rename/delete, plus a home
// view (recent projects and files) when no folder is open.

import { api, openFolderDialog, inTauri, askDialog } from "./bridge";
import { signal, persisted } from "./store";
import { h, clear } from "./dom";
import { icon, fileIcon, folderIcon } from "./icons";
import { openMenu } from "./menu";

export interface FileEntry {
  name: string;
  path: string;
  isDir: boolean;
}

const DIM_DIRS = new Set([".git", "node_modules", "__pycache__", ".venv", "venv", "target", "dist"]);

export class Files {
  readonly folder = signal<string | null>(null);
  readonly recentFolders = persisted<string[]>("lean.recentFolders", []);
  readonly root: HTMLElement;
  private list: HTMLElement;
  private title: HTMLElement;
  private expanded = new Set<string>();
  private children = new Map<string, FileEntry[]>();
  private selected: string | null = null;
  private editing: { parent: string; kind: "file" | "dir" | "rename"; target?: string } | null = null;
  private actions: HTMLElement;
  private error: string | null = null;

  constructor(
    private host: {
      openFile(path: string): Promise<unknown>;
      currentPath(): string | null;
      recentFiles(): string[];
      onFolderChange(folder: string | null): void;
      pathRenamed(from: string, to: string): void;
      pathDeleted(path: string): Promise<void>;
    },
    private extensions: () => string[],
    private notify: (text: string, kind?: "ok" | "err" | "info") => void,
  ) {
    this.list = h("div", { class: "pane-body tree" });
    this.title = h("span", { class: "pane-title" }, "Files");
    this.actions = h(
      "div",
      { class: "actions", style: "margin-left:0" },
      h("button", { class: "icon-btn", "data-tip": "New file", onClick: () => this.startCreate("file") }, icon("filePlus", 15)),
      h("button", { class: "icon-btn", "data-tip": "New folder", onClick: () => this.startCreate("dir") }, icon("folderPlus", 15)),
      h("button", { class: "icon-btn", "data-tip": "Collapse folders", onClick: () => this.collapseAll() }, icon("layers", 15)),
      h("button", { class: "icon-btn", "data-tip": "Refresh", onClick: () => void this.refresh() }, icon("refresh", 15)),
    );
    const open = h("button", { class: "icon-btn", "data-tip": "Open folder…", "data-kbd": "Mod-Shift-o", onClick: () => void this.openFolder() }, icon("folderOpen", 15));
    this.root = h("section", { class: "pane files" }, h("header", {}, this.title, h("div", { class: "actions" }, this.actions, open)), this.list);
    this.list.addEventListener("contextmenu", (e) => e.preventDefault());
    this.render();
  }

  // ---- folder lifecycle ---------------------------------------------------
  async openFolder(path?: string): Promise<void> {
    let dir: string | null | undefined = path;
    if (!dir) {
      try {
        dir = await openFolderDialog();
      } catch (e) {
        this.notify(`Could not show the folder picker: ${String(e)}`, "err");
        return;
      }
    }
    if (!dir) return;
    this.folder.set(dir);
    this.expanded = new Set([dir]);
    this.children.clear();
    this.recentFolders.set([dir, ...this.recentFolders().filter((r) => r !== dir)].slice(0, 8));
    this.host.onFolderChange(dir);
    if (inTauri()) api.watchDir(dir).catch((e) => console.warn("watch failed", e));
    await this.refresh();
  }

  closeFolder(): void {
    this.folder.set(null);
    this.children.clear();
    this.host.onFolderChange(null);
    if (inTauri()) void api.unwatchDir();
    this.render();
  }

  /** Reload expanded directories (cheap: only what is visible). */
  async refresh(): Promise<void> {
    const dir = this.folder();
    if (!dir) return this.render();
    this.expanded.add(dir); // the root is always open, and retried if it failed before
    for (const d of [...this.expanded]) {
      try {
        this.children.set(d, await this.load(d));
      } catch (e) {
        this.expanded.delete(d);
        this.children.delete(d);
        // The project root itself could not be read (moved, deleted, or no permission): say so.
        if (d === dir) {
          this.error = String(e);
          console.error("could not read folder", dir, e);
        }
      }
    }
    if (this.children.has(dir)) this.error = null;
    this.render();
  }

  /** Called on fs-changed events: refresh only when a visible directory is affected. */
  async onChanged(paths: string[]): Promise<void> {
    const dir = this.folder();
    if (!dir) return;
    const hit = paths.some((p) => [...this.expanded].some((d) => p.startsWith(d)));
    if (hit) await this.refresh();
  }

  private async load(dir: string): Promise<FileEntry[]> {
    const all = await api.listDir(dir);
    all.sort((a, b) => Number(b.isDir) - Number(a.isDir) || a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
    return all;
  }

  // ---- file operations ----------------------------------------------------
  private startCreate(kind: "file" | "dir"): void {
    const dir = this.folder();
    if (!dir) return void this.notify("Open a folder first.", "info");
    const parent = this.selected ? (this.isDirPath(this.selected) ? this.selected : dirname(this.selected)) : dir;
    this.expanded.add(parent);
    this.editing = { parent, kind };
    void this.refresh();
  }

  private startRename(path: string): void {
    this.editing = { parent: dirname(path), kind: "rename", target: path };
    this.render();
  }

  private async commitEdit(value: string): Promise<void> {
    const ed = this.editing;
    this.editing = null;
    const name = value.trim();
    if (!ed || !name || name.includes("/")) return this.render();
    try {
      if (ed.kind === "rename") {
        const to = `${ed.parent}/${name}`;
        await api.renamePath(ed.target!, to);
        this.host.pathRenamed(ed.target!, to);
        this.selected = to;
      } else {
        const p = `${ed.parent}/${name}`;
        if (ed.kind === "dir") await api.createDir(p);
        else {
          await api.createFile(p);
          this.selected = p;
          await this.host.openFile(p);
        }
      }
    } catch (e) {
      this.notify(String(e), "err");
    }
    await this.refresh();
  }

  private async remove(path: string): Promise<void> {
    if (!(await askDialog(`Move "${basename(path)}" to the Trash?`, "Move to Trash"))) return;
    try {
      await api.deletePath(path);
      await this.host.pathDeleted(path);
      this.notify(`Moved ${basename(path)} to the Trash.`, "ok");
    } catch (e) {
      this.notify(String(e), "err");
    }
    await this.refresh();
  }

  private isDirPath(path: string): boolean {
    for (const list of this.children.values()) {
      const e = list.find((x) => x.path === path);
      if (e) return e.isDir;
    }
    return path === this.folder();
  }

  // ---- rendering ----------------------------------------------------------
  collapseAll(): void {
    const dir = this.folder();
    if (!dir) return;
    this.expanded = new Set([dir]);
    this.render();
  }

  private render(): void {
    clear(this.list);
    const folder = this.folder();
    this.actions.hidden = !folder;
    if (!folder) return this.renderHome();
    this.title.textContent = basename(folder);
    this.title.setAttribute("data-tip", folder);
    this.list.className = "pane-body tree settle";
    if (this.error && !this.children.has(folder)) {
      const reason = /not permitted|permission/i.test(this.error) ? "macOS did not give Lean IDE permission to read it. Allow access in System Settings › Privacy & Security › Files and Folders, then try again." : this.error;
      this.list.append(
        h(
          "div",
          { class: "empty" },
          h("span", { class: "empty-icon" }, icon("alert", 16)),
          h("b", {}, `Could not read ${basename(folder)}`),
          reason,
          h("div", { class: "row" }, h("button", { class: "sm", onClick: () => void this.refresh() }, "Try again"), h("button", { class: "sm ghost", onClick: () => void this.openFolder() }, "Open another folder…")),
        ),
      );
      return;
    }
    this.renderDir(folder, 0);
  }

  private renderHome(): void {
    this.title.textContent = "Files";
    this.title.removeAttribute("data-tip");
    this.list.className = "pane-body home";
    this.list.append(
      h(
        "div",
        { class: "empty" },
        h("span", { class: "empty-icon" }, icon("folderOpen", 16)),
        h("b", {}, "Open a project"),
        "Its files, folders and git changes show up here. You can also drop a folder on the window.",
        h(
          "div",
          { class: "row" },
          h("button", { class: "sm primary", onClick: () => void this.openFolder() }, "Open folder…"),
          h("button", { class: "sm", onClick: () => void this.host.openFile("") }, "Open file…"),
        ),
      ),
    );
    const folders = this.recentFolders();
    if (folders.length) {
      this.list.append(h("div", { class: "list-label" }, "Recent projects"));
      for (const f of folders) this.list.append(recentRow(folderIcon(false, 15), basename(f), dirname(f), () => void this.openFolder(f)));
    }
    const cur = this.host.currentPath();
    const recents = this.host.recentFiles().filter((r) => r !== cur);
    if (recents.length) {
      this.list.append(h("div", { class: "list-label" }, "Recent files"));
      for (const r of recents.slice(0, 6)) this.list.append(recentRow(fileIcon(basename(r), 15), basename(r), dirname(r), () => void this.host.openFile(r)));
    }
  }

  private renderDir(dir: string, depth: number): void {
    const entries = this.children.get(dir);
    if (!entries) return;
    const ed = this.editing;
    if (ed && ed.parent === dir && ed.kind !== "rename") this.list.append(this.editRow(depth, ed.kind === "dir", ""));
    for (const e of entries) {
      if (ed && ed.kind === "rename" && ed.target === e.path) {
        this.list.append(this.editRow(depth, e.isDir, e.name));
        continue;
      }
      this.list.append(this.row(e, depth));
      if (e.isDir && this.expanded.has(e.path)) this.renderDir(e.path, depth + 1);
    }
    if (!entries.length && depth === 0 && !ed) {
      this.list.append(h("div", { class: "empty" }, h("b", {}, "Empty folder"), "Create a file with the button above, or save one here."));
    }
  }

  private row(e: FileEntry, depth: number): HTMLElement {
    const cur = this.host.currentPath();
    const exts = this.extensions();
    const dim = e.isDir ? DIM_DIRS.has(e.name) : exts.length > 0 && !exts.some((x) => e.name.endsWith(x)) && e.name.startsWith(".");
    const open = e.isDir && this.expanded.has(e.path);
    return h(
      "div",
      {
        class: `tree-row${e.path === cur ? " active" : ""}${e.path === this.selected ? " selected" : ""}${dim ? " dim" : ""}${e.isDir ? " dir" : ""}`,
        style: `--depth:${depth}`,
        role: "treeitem",
        onClick: () => {
          this.selected = e.path;
          if (e.isDir) void this.toggle(e.path);
          else void this.host.openFile(e.path);
        },
        onContextmenu: (ev) => this.menu(ev as MouseEvent, e),
      },
      e.isDir ? h("span", { class: `twisty${open ? " open" : ""}` }, icon("chevron", 13)) : h("span", { class: "twisty none" }),
      e.isDir ? folderIcon(open, 15) : fileIcon(e.name, 15),
      h("span", { class: "name" }, e.name),
      h(
        "span",
        { class: "row-actions" },
        h("button", { class: "icon-btn sm", "data-tip": "Rename", onClick: (ev) => (ev.stopPropagation(), this.startRename(e.path)) }, icon("pencil", 13)),
        h("button", { class: "icon-btn sm", "data-tip": "Move to Trash", onClick: (ev) => (ev.stopPropagation(), void this.remove(e.path)) }, icon("trash", 13)),
      ),
    );
  }

  private editRow(depth: number, isDir: boolean, value: string): HTMLElement {
    const input = h("input", { class: "tree-input", value, spellcheck: "false", placeholder: isDir ? "Folder name" : "File name" });
    let done = false;
    const commit = () => {
      if (done) return;
      done = true;
      void this.commitEdit(input.value);
    };
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") commit();
      if (e.key === "Escape") {
        done = true;
        this.editing = null;
        this.render();
      }
    });
    input.addEventListener("blur", commit);
    const row = h("div", { class: "tree-row editing", style: `--depth:${depth}` }, h("span", { class: "twisty none" }), isDir ? folderIcon(false, 15) : fileIcon(value || "file", 15), input);
    queueMicrotask(() => {
      input.focus();
      const dot = value.lastIndexOf(".");
      input.setSelectionRange(0, dot > 0 ? dot : value.length);
    });
    return row;
  }

  private menu(ev: MouseEvent, e: FileEntry): void {
    ev.preventDefault();
    this.selected = e.path;
    this.render();
    openMenu(
      [
        ...(e.isDir
          ? [
              { label: "New file here", icon: "filePlus", run: () => ((this.selected = e.path), this.startCreate("file")) },
              { label: "New folder here", icon: "folderPlus", run: () => ((this.selected = e.path), this.startCreate("dir")) },
            ]
          : [{ label: "Open", icon: "file", run: () => void this.host.openFile(e.path) }]),
        { sep: true as const },
        { label: "Rename", icon: "pencil", run: () => this.startRename(e.path) },
        { label: "Copy path", icon: "copy", run: () => void navigator.clipboard?.writeText(e.path) },
        { sep: true as const },
        { label: "Move to Trash", icon: "trash", danger: true, run: () => void this.remove(e.path) },
      ],
      { x: ev.clientX, y: ev.clientY },
    );
  }

  private async toggle(dir: string): Promise<void> {
    if (this.expanded.has(dir)) this.expanded.delete(dir);
    else {
      this.expanded.add(dir);
      if (!this.children.has(dir)) {
        try {
          this.children.set(dir, await this.load(dir));
        } catch (e) {
          this.notify(String(e), "err");
        }
      }
    }
    this.render();
  }

  rerender(): void {
    this.render();
  }
}

function recentRow(ic: SVGElement, name: string, where: string, run: () => void): HTMLElement {
  return h("div", { class: "recent-row", "data-tip": `${where}/${name}`, onClick: run }, ic, h("span", { class: "name" }, name), h("span", { class: "where" }, "\u200E" + tildify(where)));
}

function tildify(p: string): string {
  return p.replace(/^\/Users\/[^/]+/, "~").replace(/^\/home\/[^/]+/, "~");
}

export function basename(p: string): string {
  return p.split(/[\\/]/).pop() ?? p;
}

export function dirname(p: string): string {
  const i = Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\"));
  return i > 0 ? p.slice(0, i) : p;
}
