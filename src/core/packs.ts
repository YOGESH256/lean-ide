// Pack registry and switcher. Packs are first-party in v1: the catalog lists what exists,
// the Rust side tracks what is installed (and holds the downloaded runtime), and switching
// hot-swaps every slot without a restart.

import { api, inTauri, openFolderDialog, askDialog } from "./bridge";
import { buildPack, validatePack, type PackSpec } from "./packformat";
import { signal, persisted } from "./store";
import { h, clear } from "./dom";
import { icon } from "./icons";
import type { Pack, PackManifest } from "./types";

export interface CatalogEntry {
  manifest: PackManifest;
  /** Shipped inside the app. External packs were added from a folder. */
  builtin: boolean;
  /** Lazily loads the pack so unused packs cost nothing at startup. */
  load: () => Promise<Pack>;
}

function specToEntry(spec: PackSpec): CatalogEntry {
  return {
    manifest: { id: spec.id, name: spec.name, version: spec.version, description: spec.description, sizeBytes: spec.sizeBytes ?? 0 },
    builtin: false,
    load: async () => buildPack(await api.readPack(spec.id)),
  };
}

export class Packs {
  readonly installed = signal<string[]>([]);
  readonly activeId = persisted<string | null>("lean.activePack", null);
  readonly active = signal<Pack | null>(null);
  readonly busy = signal<string | null>(null);
  readonly root: HTMLElement;
  private list: HTMLElement;
  private loaded = new Map<string, Pack>();

  constructor(
    private catalog: CatalogEntry[],
    private onSwitch: (pack: Pack | null) => void,
    private notify: (text: string, kind?: "ok" | "err" | "info") => void,
  ) {
    this.list = h("div", { class: "pane-body" });
    const add = h("button", { class: "icon-btn", title: "Add pack from folder…", onClick: () => void this.addFromFolder() }, icon("package", 14));
    this.root = h("section", { class: "pane packs" }, h("header", {}, h("span", {}, "Packs"), h("div", { class: "actions" }, add)), this.list);
  }

  async init(): Promise<void> {
    if (inTauri()) {
      try {
        this.installed.set(await api.installedPacks());
        // Packs added from a folder live only in the packs dir; merge them into the catalog.
        for (const spec of await api.externalPacks()) {
          if (!this.catalog.some((c) => c.manifest.id === spec.id)) this.catalog.push(specToEntry(spec));
        }
      } catch (e) {
        console.error(e);
      }
    } else {
      this.installed.set(this.catalog.map((c) => c.manifest.id));
    }
    // First launch: install the first-party default pack so a learner is running code in under a minute.
    if (!this.installed().length && this.catalog.length) await this.install(this.catalog[0].manifest.id);
    const want = this.activeId();
    if (want && this.installed().includes(want)) await this.switchTo(want);
    else if (this.installed().length) await this.switchTo(this.installed()[0]);
    this.render();
  }

  entries(): CatalogEntry[] {
    return this.catalog;
  }

  async install(id: string): Promise<void> {
    const entry = this.catalog.find((c) => c.manifest.id === id);
    if (!entry) return;
    this.busy.set(id);
    this.render();
    try {
      if (inTauri()) {
        const pack = await this.load(entry);
        if (!(await this.runtimeFound(pack))) throw new Error(`no ${pack.runtime.label} was found on this computer. Install it, then try again.`);
        await api.installPack(id);
      }
      this.installed.update((l) => (l.includes(id) ? l : [...l, id]));
      this.notify(`Installed ${entry.manifest.name}`, "ok");
      if (!this.active()) await this.switchTo(id);
    } catch (e) {
      this.notify(`Could not install ${entry.manifest.name}: ${String(e)}`, "err");
    } finally {
      this.busy.set(null);
      this.render();
    }
  }

  /** Pick a folder holding pack.json, lessons.json and errors.json; validate; copy in; switch to it. */
  async addFromFolder(): Promise<void> {
    const dir = await openFolderDialog();
    if (dir) await this.addFromDir(dir);
  }

  /** Installs the pack in `dir`. `confirm` false skips the dialog (dev scenarios only). */
  async addFromDir(dir: string, confirm = true): Promise<void> {
    let files;
    try {
      files = await api.readPackDir(dir);
    } catch (e) {
      return this.notify(String(e), "err");
    }
    const problems = validatePack(files);
    if (problems.length) return this.notify(`Not a valid pack. ${problems[0]}`, "err");
    const spec = files.pack;
    const runs = spec.runtime.command[0];
    if (confirm && !(await askDialog(`Install "${spec.name}" v${spec.version}? It runs files with "${runs}" and adds ${(spec.commands ?? []).length} commands and ${files.lessons.lessons.length} lessons.`, "Add pack"))) return;
    this.busy.set(spec.id);
    this.render();
    try {
      const id = await api.installPackFromDir(dir);
      const existing = this.catalog.findIndex((c) => c.manifest.id === id);
      const entry = specToEntry(spec);
      if (existing >= 0) this.catalog[existing] = entry;
      else this.catalog.push(entry);
      this.loaded.delete(id);
      this.installed.update((l) => (l.includes(id) ? l : [...l, id]));
      this.notify(`Installed ${spec.name}`, "ok");
      await this.switchTo(id);
    } catch (e) {
      this.notify(`Could not install: ${String(e)}`, "err");
    } finally {
      this.busy.set(null);
      this.render();
    }
  }

  async remove(id: string): Promise<void> {
    this.busy.set(id);
    this.render();
    try {
      if (inTauri()) await api.removePack(id);
      this.loaded.delete(id);
      const entry = this.catalog.find((c) => c.manifest.id === id);
      if (entry && !entry.builtin) this.catalog.splice(this.catalog.indexOf(entry), 1);
      this.installed.update((l) => l.filter((x) => x !== id));
      if (this.activeId() === id) {
        const next = this.installed()[0] ?? null;
        if (next) await this.switchTo(next);
        else {
          this.activeId.set(null);
          this.active.set(null);
          this.onSwitch(null);
        }
      }
    } finally {
      this.busy.set(null);
      this.render();
    }
  }

  private async load(entry: CatalogEntry): Promise<Pack> {
    const id = entry.manifest.id;
    let pack = this.loaded.get(id);
    if (!pack) {
      pack = await entry.load();
      this.loaded.set(id, pack);
    }
    return pack;
  }

  /** Whether the program the pack runs files with exists: its bundled copy, or one of its names on PATH. */
  private async runtimeFound(pack: Pack): Promise<boolean> {
    const program = pack.runtime.command[0];
    const names = program === "{env}" ? pack.tooling.environments?.globalCandidates ?? [] : [program];
    for (const name of names) {
      if (name.includes("/") || (await api.resolveRuntime(pack.manifest.id, name))) return true;
    }
    return names.length === 0;
  }

  async switchTo(id: string): Promise<void> {
    const entry = this.catalog.find((c) => c.manifest.id === id);
    if (!entry) return;
    const pack = await this.load(entry);
    this.activeId.set(id);
    this.active.set(pack);
    this.onSwitch(pack);
    this.render();
  }

  private render(): void {
    clear(this.list);
    for (const entry of this.catalog) {
      const m = entry.manifest;
      const isInstalled = this.installed().includes(m.id);
      const isActive = this.activeId() === m.id;
      const isBusy = this.busy() === m.id;
      const action = isBusy
        ? h("span", { class: "faint small" }, "Working…")
        : !isInstalled
          ? h("button", { class: "sm", onClick: () => void this.install(m.id) }, `Install · ${formatBytes(m.sizeBytes)}`)
          : isActive
            ? h("button", { class: "sm ghost danger", title: "Remove pack", onClick: () => void this.remove(m.id) }, "Remove")
            : h("button", { class: "sm", onClick: () => void this.switchTo(m.id) }, "Switch");
      this.list.append(
        h(
          "div",
          { class: `pack-item${isActive ? " active" : ""}` },
          icon("package", 16),
          h("div", {}, h("div", { class: "pack-name" }, m.name), h("div", { class: "pack-desc" }, isActive ? h("span", { class: "badge" }, "Active") : isInstalled ? "Installed" : formatBytes(m.sizeBytes), entry.builtin ? "" : " · added from folder")),
          action,
        ),
      );
    }
    this.list.append(
      h("div", { class: "empty" }, h("b", {}, "Add your own pack"), "A pack is a folder with pack.json, lessons.json and errors.json. See docs/PACK-FORMAT.md.", h("div", { class: "row" }, h("button", { class: "sm", onClick: () => void this.addFromFolder() }, "Add pack from folder…"))),
    );
  }
}

function formatBytes(n: number): string {
  return n >= 1_000_000 ? `${(n / 1_000_000).toFixed(0)} MB` : `${Math.round(n / 1000)} KB`;
}
