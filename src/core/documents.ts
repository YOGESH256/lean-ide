// Open documents. Each has its own CodeMirror state (undo, selection, scroll), a path or none,
// and the text last written to disk. The editor shows exactly one; switching swaps states.

import type { EditorState } from "@codemirror/state";
import { api, askDialog, inTauri, openFileDialog, saveFileDialog } from "./bridge";
import { signal, persisted } from "./store";
import { basename } from "./files";
import type { Editor } from "./editor";

export interface Doc {
  id: number;
  path: string | null;
  /** Text as last read from or written to disk. */
  saved: string;
  state: EditorState | null;
  /** Disk mtime when last read/written; used to notice external edits. */
  mtime: number | null;
  /** Set when the file changed on disk while the buffer was dirty. */
  conflict: boolean;
  /** Set when the file disappeared from disk; autosave must not recreate it. */
  deleted?: boolean;
  /** The stand-in document when nothing is open. The shell shows the welcome view instead of it. */
  placeholder?: boolean;
}

interface Session {
  folder: string | null;
  open: string[];
  active: string | null;
}

/** Where the text of untitled documents is kept between launches. */
export interface BackupStore {
  read(): Promise<string | null>;
  write(json: string): Promise<void>;
}

const backupFile = async () => `${await api.scratchPath()}/unsaved.json`;
const diskBackup: BackupStore = {
  async read() {
    if (!inTauri()) return null;
    return api.readFile(await backupFile()).catch(() => null);
  },
  async write(json) {
    if (inTauri()) await api.writeFile(await backupFile(), json);
  },
};
const NO_BACKUP = JSON.stringify({ docs: [] });

export class Documents {
  readonly docs = signal<Doc[]>([]);
  readonly active = signal<Doc | null>(null);
  readonly recentPaths = persisted<string[]>("lean.recentFiles", []);
  private session = persisted<Session>("lean.session", { folder: null, open: [], active: null });
  private nextId = 1;
  private mru: number[] = [];
  /** Persisting is off until restore() has read the previous session. */
  private restoring = true;
  /** One write at a time per document. */
  private writes = new Map<number, Promise<void>>();

  constructor(
    private editor: Editor,
    private notify: (text: string, kind?: "ok" | "err" | "info") => void,
    private defaultExt: () => string,
    private backup: BackupStore = diskBackup,
  ) {}

  // ---- untitled backup ----------------------------------------------------
  // A named file is autosaved; an untitled one has nowhere to go, so a crash or a forced quit
  // used to lose it. Its text is copied to the app's data folder and brought back by restore().
  private backupTimer = 0;
  private lastBackup = NO_BACKUP;

  /** Call when an untitled document was edited. */
  noteUntitledEdit(): void {
    clearTimeout(this.backupTimer);
    this.backupTimer = window.setTimeout(() => void this.backupUntitled(), 1000) as unknown as number;
  }

  async backupUntitled(): Promise<void> {
    if (this.restoring) return;
    clearTimeout(this.backupTimer);
    const texts = this.docs().filter((d) => !d.path).map((d) => this.textOf(d)).filter((t) => t.length > 0);
    await this.writeBackup(JSON.stringify({ docs: texts.map((text) => ({ text })) }));
  }

  /** The user chose to quit without keeping their untitled work. */
  async discardUntitledBackup(): Promise<void> {
    clearTimeout(this.backupTimer);
    await this.writeBackup(NO_BACKUP);
  }

  private async writeBackup(json: string): Promise<void> {
    if (json === this.lastBackup) return;
    this.lastBackup = json;
    await this.backup.write(json).catch(() => {});
  }

  private async restoreUntitled(): Promise<Doc | null> {
    const raw = await this.backup.read().catch(() => null);
    if (!raw) return null;
    let texts: string[] = [];
    try {
      const parsed = JSON.parse(raw) as { docs?: { text?: unknown }[] };
      texts = (parsed.docs ?? []).map((d) => d.text).filter((t): t is string => typeof t === "string" && t.length > 0);
    } catch {
      return null;
    }
    let last: Doc | null = null;
    for (const text of texts) {
      last = { id: this.nextId++, path: null, saved: "", state: this.editor.freshState(text), mtime: null, conflict: false };
      const doc = last;
      this.docs.update((l) => [...l, doc]);
    }
    this.lastBackup = JSON.stringify({ docs: texts.map((text) => ({ text })) });
    return last;
  }

  private queueWrite(doc: Doc, fn: () => Promise<void>): Promise<void> {
    const prev = this.writes.get(doc.id) ?? Promise.resolve();
    const next = prev.catch(() => {}).then(fn);
    this.writes.set(doc.id, next);
    return next;
  }

  // ---- queries ------------------------------------------------------------
  get current(): Doc | null {
    return this.active();
  }
  currentPath(): string | null {
    return this.active()?.path ?? null;
  }
  isDirty(doc = this.active()): boolean {
    if (!doc) return false;
    return doc === this.active() ? this.editor.dirty() : (doc.state?.doc.toString() ?? doc.saved) !== doc.saved;
  }
  find(path: string): Doc | undefined {
    return this.docs().find((d) => d.path === path);
  }
  textOf(doc: Doc): string {
    return doc === this.active() ? this.editor.getCode() : (doc.state?.doc.toString() ?? doc.saved);
  }

  // ---- open / activate ----------------------------------------------------
  /**
   * A new untitled document. A placeholder is the empty stand-in shown as the welcome view; asking
   * for a real untitled file while only the placeholder exists turns it into one.
   */
  newUntitled(placeholder = false): Doc {
    const only = this.docs().length === 1 ? this.docs()[0] : null;
    if (only?.placeholder && !this.isDirty(only)) {
      only.placeholder = placeholder;
      this.docs.update((l) => [...l]);
      if (this.active() !== only) this.activate(only);
      return only;
    }
    const doc: Doc = { id: this.nextId++, path: null, saved: "", state: null, mtime: null, conflict: false, placeholder };
    this.docs.update((l) => [...l, doc]);
    this.activate(doc);
    return doc;
  }

  /** True while nothing real is open: the shell shows the welcome view. */
  isEmpty(): boolean {
    const list = this.docs();
    return list.length === 1 && !!list[0].placeholder && !this.isDirty(list[0]);
  }

  async open(path?: string, line?: number, col?: number): Promise<Doc | null> {
    const p = path ?? (await openFileDialog());
    if (!p) return null;
    let doc: Doc | undefined = this.find(p);
    if (!doc) {
      let text: string;
      try {
        text = await api.readFile(p);
      } catch (e) {
        this.notify(String(e), "err");
        return null;
      }
      const fresh: Doc = { id: this.nextId++, path: p, saved: text, state: this.editor.freshState(text), mtime: await this.mtime(p), conflict: false };
      doc = fresh;
      // Replace a pristine untitled tab (or the welcome placeholder) instead of stacking next to it.
      const cur = this.active();
      if (cur && !cur.path && !this.isDirty(cur) && this.docs().length === 1) this.docs.set([fresh]);
      else this.docs.update((l) => [...l, fresh]);
      this.touchRecent(p);
      this.onOpened(fresh);
    }
    this.activate(doc);
    if (line) this.editor.goToLine(line, col);
    return doc;
  }

  activate(doc: Doc): void {
    const cur = this.active();
    if (cur === doc) return;
    if (cur) cur.state = this.editor.captureState();
    if (!doc.state) doc.state = this.editor.freshState(doc.saved);
    this.active.set(doc);
    this.editor.swapState(doc.state, doc.saved);
    this.mru = [doc.id, ...this.mru.filter((i) => i !== doc.id)];
    this.persist();
  }

  /** Ctrl+Tab: the most recently used other document. */
  switchRecent(): void {
    for (const id of this.mru.slice(1)) {
      const next = this.docs().find((d) => d.id === id);
      if (next) return this.activate(next);
    }
  }

  async close(doc = this.active()): Promise<boolean> {
    if (!doc) return false;
    if (this.isDirty(doc)) {
      const label = doc.path ? basename(doc.path) : "Untitled";
      const save = await askDialog(`Save changes to ${label} before closing?`, "Unsaved changes");
      if (save && !(await this.save(doc))) return false;
    }
    const list = this.docs();
    const idx = list.indexOf(doc);
    const rest = list.filter((d) => d !== doc);
    this.mru = this.mru.filter((i) => i !== doc.id);
    this.onClosed(doc);
    if (doc === this.active()) {
      const next = rest.find((d) => d.id === this.mru[0]) ?? rest[Math.min(idx, rest.length - 1)];
      if (next) {
        this.docs.set(rest);
        this.active.set(null);
        this.activate(next);
      } else {
        this.docs.set([]);
        this.active.set(null);
        this.newUntitled(true);
      }
    } else this.docs.set(rest);
    this.persist();
    return true;
  }

  async closeOthers(keep = this.active()): Promise<void> {
    for (const d of [...this.docs()]) if (d !== keep) await this.close(d);
  }

  // ---- save ---------------------------------------------------------------
  async save(doc = this.active()): Promise<boolean> {
    if (!doc) return false;
    if (!doc.path) {
      const p = await saveFileDialog(`untitled${this.defaultExt()}`);
      if (!p) return false;
      doc.path = p;
      this.docs.update((l) => [...l]);
      this.onPathChanged(doc, null);
    }
    const path = doc.path;
    const text = this.textOf(doc);
    await this.queueWrite(doc, async () => {
      await api.writeFile(path, text);
      this.markSaved(doc, text);
    });
    this.touchRecent(path);
    this.notify(`Saved ${basename(path)}`, "ok");
    this.persist();
    return true;
  }

  /** Autosave: named, dirty, no toast. Only the revision written becomes the baseline. */
  async saveQuiet(doc = this.active()): Promise<void> {
    if (!doc || !doc.path || !this.isDirty(doc) || doc.conflict || doc.deleted) return;
    if (!this.docs().includes(doc)) return; // closed (and possibly discarded) since the save was scheduled
    const path = doc.path;
    const text = this.textOf(doc);
    await this.queueWrite(doc, async () => {
      if (doc.path !== path || doc.conflict || doc.deleted || !this.docs().includes(doc)) return;
      await api.writeFile(path, text);
      this.markSaved(doc, text);
    });
  }

  /** Called when a document leaves the open list; lets the host drop pending autosaves. */
  onClosed: (doc: Doc) => void = () => {};
  /** Called after a document's text reached disk (save or autosave). Formatters hook here. */
  onSaved: (doc: Doc) => void | Promise<void> = () => {};
  /** Called when a document with a path becomes open (first open or restore). */
  onOpened: (doc: Doc) => void = () => {};
  /** Called when a document's path changes (save-as, rename). */
  onPathChanged: (doc: Doc, from: string | null) => void = () => {};

  async saveAll(): Promise<void> {
    for (const d of this.docs()) if (d.path) await this.saveQuiet(d);
  }

  /**
   * Run needs a path. Returns the path and the exact text now on disk for `doc`, so the caller
   * grades what actually ran. Untitled work goes to a scratch file and stays untitled.
   */
  async ensureOnDisk(doc = this.active()): Promise<{ path: string; text: string } | null> {
    if (!doc) return null;
    if (doc.conflict) {
      this.notify(`${basename(doc.path!)} changed on disk. Save to keep your version, or close and reopen to take the disk version, then run again.`, "err");
      return null;
    }
    if (doc.deleted) {
      this.notify(`${basename(doc.path!)} was deleted. Save it again to recreate it, then run.`, "err");
      return null;
    }
    if (doc.path) {
      await this.saveQuiet(doc);
      if (this.isDirty(doc)) return null; // refused (conflict) or edited during the write: do not run stale disk contents
      return { path: doc.path, text: doc.saved };
    }
    if (!inTauri()) return null;
    const text = this.textOf(doc);
    const p = `${await api.scratchPath()}/scratch${this.defaultExt()}`;
    await api.writeFile(p, text);
    return { path: p, text };
  }

  private markSaved(doc: Doc, text: string, notifyHook = true): void {
    doc.saved = text;
    doc.conflict = false;
    doc.deleted = false;
    if (notifyHook) void this.onSaved(doc);
    if (doc === this.active()) this.editor.markClean(text);
    void this.mtime(doc.path!).then((m) => (doc.mtime = m));
    this.docs.update((l) => [...l]);
  }

  // ---- drafts (lessons) ---------------------------------------------------
  async openDraft(relPath: string, starter: string, keepExisting: boolean): Promise<void> {
    if (!inTauri()) {
      // Browser preview: no disk. Show the starter in the current buffer as a real document.
      const doc = this.active();
      if (doc?.placeholder) {
        doc.placeholder = false;
        this.docs.update((l) => [...l]);
      }
      this.editor.replaceAll(starter);
      this.editor.markClean(starter);
      return;
    }
    const dir = await api.scratchPath();
    const path = `${dir}/${relPath}`;
    let text = starter;
    if (keepExisting) {
      try {
        text = await api.readFile(path);
      } catch {
        /* first visit */
      }
    }
    await api.writeFile(path, text);
    const existing = this.find(path);
    if (existing) {
      this.activate(existing);
      this.editor.replaceAll(text);
      this.markSaved(existing, text);
    } else await this.open(path);
  }

  async resetDraft(code: string): Promise<void> {
    const doc = this.active();
    if (!inTauri()) return void this.editor.replaceAll(code);
    if (!doc?.path) return;
    this.editor.replaceAll(code);
    await api.writeFile(doc.path, code);
    this.markSaved(doc, code);
  }

  isDraft(path: string | null): boolean {
    return !!path && path.includes("/scratch/");
  }

  /**
   * A tool rewrote `doc`'s file (formatter). Apply only if the buffer still holds `expected`,
   * the text the tool was given; otherwise the learner typed meanwhile and their edits win.
   */
  applyRewrite(doc: Doc, text: string, expected: string): boolean {
    if (!this.docs().includes(doc) || this.textOf(doc) !== expected) {
      this.notify("The file changed while it was being formatted, so the result was not applied.", "info");
      return false;
    }
    if (doc === this.active()) {
      this.editor.replaceAll(text);
      this.editor.markClean(text);
    } else doc.state = this.editor.freshState(text);
    this.markSaved(doc, text, false);
    return true;
  }

  /** Explorer renamed or moved a path; update every open document under it. */
  pathMoved(from: string, to: string): void {
    let changed = false;
    for (const d of this.docs()) {
      if (!d.path) continue;
      const before = d.path;
      if (d.path === from) d.path = to;
      else if (d.path.startsWith(from + "/")) d.path = to + d.path.slice(from.length);
      else continue;
      changed = true;
      this.onPathChanged(d, before);
    }
    if (changed) {
      this.docs.update((l) => [...l]);
      this.persist();
    }
  }

  /** Explorer deleted a path: clean buffers under it close, dirty ones stay and stop autosaving. */
  async pathDeleted(path: string): Promise<void> {
    for (const d of [...this.docs()]) {
      if (!d.path || (d.path !== path && !d.path.startsWith(path + "/"))) continue;
      if (this.isDirty(d)) {
        d.deleted = true;
        this.notify(`${basename(d.path)} was deleted but you have unsaved edits. Save to recreate it.`, "info");
      } else await this.closeSilently(d);
    }
    this.docs.update((l) => [...l]);
  }

  private async closeSilently(doc: Doc): Promise<void> {
    const rest = this.docs().filter((d) => d !== doc);
    this.mru = this.mru.filter((i) => i !== doc.id);
    this.onClosed(doc);
    if (doc === this.active()) {
      this.docs.set(rest);
      this.active.set(null);
      const next = rest.find((d) => d.id === this.mru[0]) ?? rest[0];
      if (next) this.activate(next);
      else this.newUntitled(true);
    } else this.docs.set(rest);
    this.persist();
  }

  // ---- external changes ---------------------------------------------------
  /** Re-read open documents whose file changed on disk. Clean buffers reload; dirty ones flag a conflict. */
  async checkExternal(paths?: string[]): Promise<void> {
    for (const doc of this.docs()) {
      if (!doc.path) continue;
      if (paths && !paths.some((p) => p === doc.path)) continue;
      const m = await this.mtime(doc.path);
      if (m === null) {
        if (!doc.deleted && doc.mtime !== null) await this.pathDeleted(doc.path);
        continue;
      }
      if (m === doc.mtime) continue;
      const text = await api.readFile(doc.path).catch(() => null);
      if (text === null) continue;
      doc.mtime = m;
      if (text === this.textOf(doc)) {
        doc.saved = text;
        continue;
      }
      if (!this.isDirty(doc)) {
        doc.saved = text;
        if (doc === this.active()) {
          this.editor.replaceAll(text);
          this.editor.markClean(text);
        } else doc.state = this.editor.freshState(text);
      } else {
        doc.conflict = true;
        this.notify(`${basename(doc.path)} changed on disk while you were editing. Save to overwrite, or close to discard.`, "info");
      }
      this.docs.update((l) => [...l]);
    }
  }

  private async mtime(path: string): Promise<number | null> {
    return inTauri() ? api.statMtime(path) : null;
  }

  // ---- session ------------------------------------------------------------
  private touchRecent(p: string): void {
    if (this.isDraft(p)) return;
    this.recentPaths.set([p, ...this.recentPaths().filter((r) => r !== p)].slice(0, 10));
  }

  persist(folder?: string | null): void {
    if (this.restoring) return;
    const s = this.session();
    this.session.set({
      folder: folder === undefined ? s.folder : folder,
      open: this.docs().map((d) => d.path).filter((p): p is string => !!p),
      active: this.active()?.path ?? null,
    });
    void this.backupUntitled();
  }

  sessionFolder(): string | null {
    return this.session().folder;
  }

  /** Reopen the previous session. Always leaves at least one document open. */
  async restore(): Promise<boolean> {
    const s = this.session();
    if (inTauri()) for (const p of s.open) await this.open(p);
    const untitled = await this.restoreUntitled();
    const active = s.active && this.find(s.active);
    if (active) this.activate(active);
    else if (untitled) this.activate(untitled);
    const restored = this.docs().some((d) => d.path) || !!untitled;
    if (!this.docs().length) this.newUntitled(true);
    this.restoring = false;
    this.persist();
    return restored;
  }
}
