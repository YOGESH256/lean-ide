// Changes pane: branch, staged and unstaged files, diff, commit. Backed by the git CLI through
// bridge.ts. The host mounts `Changes.root` in the sidebar and `DiffView.root` over the editor.

import { api, inTauri, askDialog, type GitStatus, type GitFile } from "./bridge";
import { h, clear } from "./dom";
import { icon, fileIcon } from "./icons";
import { signal } from "./store";
import "./git.css";

type Notify = (text: string, kind?: "ok" | "err" | "info") => void;

export class Changes {
  readonly root: HTMLElement;
  /** Current status, or null when no repo / not in Tauri. */
  readonly status = signal<GitStatus | null>(null);
  /** Set by the host: open a diff for a file row. */
  onOpenDiff: (path: string, staged: boolean) => void = () => {};
  private repo: string | null = null;
  private body: HTMLElement;
  private message = "";
  private selected: { path: string; staged: boolean } | null = null;
  private branchListOpen = false;
  private branches: string[] = [];
  private error: string | null = null;
  private meta: HTMLElement;
  private commitArea: HTMLTextAreaElement | null = null;

  constructor(private notify: Notify) {
    this.body = h("div", { class: "pane-body" });
    this.meta = h("span", { class: "pane-meta" });
    const refresh = h("button", { class: "icon-btn", "data-tip": "Refresh", onClick: () => void this.refresh() }, icon("refresh", 15));
    this.root = h("section", { class: "pane changes" }, h("header", {}, h("span", { class: "pane-title" }, "Changes"), this.meta, h("div", { class: "actions" }, refresh)), this.body);
    this.render();
  }

  /** Puts the cursor in the commit message box. */
  focusMessage(): void {
    this.commitArea?.focus();
  }

  /** Any path inside the repository; null clears the pane. */
  async setRepo(path: string | null): Promise<void> {
    this.repo = path;
    this.selected = null;
    this.branchListOpen = false;
    await this.refresh();
  }

  async refresh(): Promise<void> {
    this.error = null;
    if (!this.repo || !inTauri()) {
      this.status.set(null);
      this.render();
      return;
    }
    try {
      this.status.set(await api.gitStatus(this.repo));
    } catch (e) {
      this.status.set(null);
      const msg = String(e);
      this.error = msg.includes("not a git repository") ? null : msg;
    }
    this.render();
  }

  /** Branch label for a status bar. */
  branchLabel(): string {
    const s = this.status();
    if (!s) return "";
    const ab = [s.ahead ? `↑${s.ahead}` : "", s.behind ? `↓${s.behind}` : ""].filter(Boolean).join(" ");
    return ab ? `${s.branch} ${ab}` : s.branch;
  }

  changedCount(): number {
    return this.status()?.files.length ?? 0;
  }

  async stage(paths: string[]): Promise<void> {
    await this.act(() => api.gitStage(this.repo!, paths));
  }

  async unstage(paths: string[]): Promise<void> {
    await this.act(() => api.gitUnstage(this.repo!, paths));
  }

  async discard(path: string): Promise<void> {
    if (!(await askDialog(`Discard your changes to ${path}? This cannot be undone.`, "Discard changes"))) return;
    await this.act(() => api.gitDiscard(this.repo!, path));
  }

  async commit(): Promise<void> {
    const s = this.status();
    if (!s || !this.message.trim() || !s.files.some((f) => f.staged)) return;
    try {
      const hash = await api.gitCommit(this.repo!, this.message.trim());
      this.message = "";
      this.notify(`Committed ${hash}`, "ok");
    } catch (e) {
      this.notify(String(e), "err");
    }
    await this.refresh();
  }

  async checkout(branch: string): Promise<void> {
    this.branchListOpen = false;
    try {
      await api.gitCheckout(this.repo!, branch);
      this.notify(`Switched to ${branch}`, "ok");
    } catch (e) {
      this.notify(String(e), "err");
    }
    await this.refresh();
  }

  async init(): Promise<void> {
    if (!this.repo) return;
    try {
      await api.gitInit(this.repo);
      this.notify("Repository initialized", "ok");
    } catch (e) {
      this.notify(String(e), "err");
    }
    await this.refresh();
  }

  private async act(fn: () => Promise<void>): Promise<void> {
    try {
      await fn();
    } catch (e) {
      this.notify(String(e), "err");
    }
    await this.refresh();
  }

  private async toggleBranchList(): Promise<void> {
    this.branchListOpen = !this.branchListOpen;
    if (this.branchListOpen) {
      try {
        this.branches = (await api.gitBranches(this.repo!)).branches;
      } catch (e) {
        this.notify(String(e), "err");
        this.branchListOpen = false;
      }
    }
    this.render();
  }

  private render(): void {
    clear(this.body);
    this.commitArea = null;
    const s = this.status();
    this.meta.textContent = s && s.files.length ? String(s.files.length) : "";
    if (!this.repo) {
      this.body.append(h("div", { class: "empty" }, h("span", { class: "empty-icon" }, icon("branch", 16)), h("b", {}, "No folder open"), "Open a project to review and commit its changes."));
      return;
    }
    if (this.error) {
      this.body.append(h("div", { class: "empty" }, h("span", { class: "empty-icon" }, icon("alert", 16)), h("b", {}, "Git could not run"), this.error, h("div", { class: "row" }, h("button", { class: "sm", onClick: () => void this.refresh() }, "Try again"))));
      return;
    }
    if (!s) {
      this.body.append(
        h(
          "div",
          { class: "empty" },
          h("span", { class: "empty-icon" }, icon("folderGit", 16)),
          h("b", {}, "Not a git repository"),
          inTauri() ? "Start tracking this folder to see what changed and commit it." : "Git needs the desktop app.",
          inTauri() ? h("div", { class: "row" }, h("button", { class: "sm primary", onClick: () => void this.init() }, "Initialize repository")) : null,
        ),
      );
      return;
    }

    const scroll = h("div", { class: "changes-scroll" });
    this.body.append(scroll);

    // Branch
    scroll.append(
      h(
        "div",
        { class: "changes-branch", "data-tip": s.root },
        icon("branch", 15),
        h("span", { class: "name" }, s.branch),
        s.ahead || s.behind ? h("span", { class: "ab" }, s.ahead ? h("span", { "data-tip": `${s.ahead} to push` }, `↑${s.ahead}`) : null, s.behind ? h("span", { "data-tip": `${s.behind} to pull` }, `↓${s.behind}`) : null) : null,
        h("button", { class: "ghost sm", onClick: () => void this.toggleBranchList() }, "Switch", icon("chevron", 12)),
      ),
    );
    if (this.branchListOpen) {
      const list = h("div", { class: "branch-list" });
      if (!this.branches.length) list.append(h("div", { class: "branch-item" }, h("span", { class: "ink-3" }, "No branches yet")));
      for (const b of this.branches) {
        const current = b === s.branch;
        list.append(h("div", { class: `branch-item${current ? " current" : ""}`, onClick: () => (current ? this.toggleBranchList() : this.checkout(b)) }, icon(current ? "check" : "branch", 14), h("span", { class: "truncate" }, b)));
      }
      scroll.append(list);
    }

    const staged = s.files.filter((f) => f.staged);
    const unstaged = s.files.filter((f) => !f.staged);

    if (!s.files.length) {
      scroll.append(h("div", { class: "empty" }, h("span", { class: "empty-icon" }, icon("circleCheck", 16)), h("b", {}, "Working tree clean"), "Nothing to commit. Edit a file and it shows up here."));
    } else {
      scroll.append(
        h(
          "div",
          { class: "changes-section" },
          "Staged",
          h("span", { class: "count" }, String(staged.length)),
          h("div", { class: "actions" }, staged.length ? h("button", { class: "icon-btn sm", "data-tip": "Unstage all", onClick: () => void this.unstage(staged.map((f) => f.path)) }, icon("minus", 14)) : null),
        ),
      );
      if (!staged.length) scroll.append(h("div", { class: "changes-empty" }, "Stage a change to include it in the next commit."));
      for (const f of staged) scroll.append(this.row(f));
      scroll.append(
        h(
          "div",
          { class: "changes-section" },
          "Changes",
          h("span", { class: "count" }, String(unstaged.length)),
          h("div", { class: "actions" }, unstaged.length ? h("button", { class: "icon-btn sm", "data-tip": "Stage all", onClick: () => void this.stage(unstaged.map((f) => f.path)) }, icon("plus", 14)) : null),
        ),
      );
      if (!unstaged.length) scroll.append(h("div", { class: "changes-empty" }, "Everything is staged."));
      for (const f of unstaged) scroll.append(this.row(f));
    }

    // Commit box, pinned to the bottom of the pane
    const ta = h("textarea", { class: "field-area", placeholder: `Message (${isMacLike() ? "⌘" : "Ctrl"}↩ to commit on ${s.branch})`, spellcheck: "true" }) as HTMLTextAreaElement;
    ta.value = this.message;
    this.commitArea = ta;
    const btn = h("button", { class: "primary sm", disabled: true, onClick: () => void this.commit() }, icon("check", 13), "Commit");
    const hint = h("span", { class: "hint" });
    const sync = () => {
      this.message = ta.value;
      btn.disabled = !(staged.length && this.message.trim());
      hint.textContent = staged.length ? `${staged.length} file${staged.length === 1 ? "" : "s"} staged` : s.files.length ? "Stage files to commit" : "";
    };
    sync();
    ta.addEventListener("input", sync);
    ta.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        void this.commit();
      }
    });
    this.body.append(h("div", { class: "commit-box" }, ta, h("div", { class: "row" }, hint, btn)));
  }

  private row(f: GitFile): HTMLElement {
    const active = this.selected?.path === f.path && this.selected?.staged === f.staged;
    const letter = f.status === "?" ? "U" : f.status;
    const chip = h("span", { class: `status-chip ${letter}`, "data-tip": statusName(f.status) }, letter);
    const name = f.path.split("/").pop() ?? f.path;
    const dir = f.path.includes("/") ? f.path.slice(0, f.path.lastIndexOf("/")) : "";
    const actions = h(
      "div",
      { class: "row-actions" },
      !f.staged && f.status !== "C" ? h("button", { class: "icon-btn sm", "data-tip": "Discard changes", onClick: (e: Event) => (e.stopPropagation(), void this.discard(f.path)) }, icon("undo", 13)) : null,
      f.staged
        ? h("button", { class: "icon-btn sm", "data-tip": "Unstage", onClick: (e: Event) => (e.stopPropagation(), void this.unstage([f.path])) }, icon("minus", 14))
        : h("button", { class: "icon-btn sm", "data-tip": "Stage", onClick: (e: Event) => (e.stopPropagation(), void this.stage([f.path])) }, icon("plus", 14)),
    );
    return h(
      "div",
      {
        class: `change-row${active ? " active" : ""}${f.status === "D" ? " deleted" : ""}`,
        "data-tip": f.path,
        onClick: () => {
          this.selected = { path: f.path, staged: f.staged };
          this.render();
          this.onOpenDiff(f.path, f.staged);
        },
      },
      fileIcon(name, 15),
      h("span", { class: "path" }, h("span", { class: "fname" }, name), dir ? h("span", { class: "fdir" }, "\u200E" + dir) : null),
      h("span", { style: "display:flex;align-items:center;gap:2px" }, actions, chip),
    );
  }
}

function isMacLike(): boolean {
  return /Mac|iPhone|iPad/.test(navigator.platform);
}

function statusName(s: string): string {
  return { M: "Modified", A: "Added", D: "Deleted", R: "Renamed", "?": "Untracked", C: "Conflict" }[s] ?? s;
}

/** Renders a unified diff. The host mounts `root` over the editor and calls `show`. */
export class DiffView {
  readonly root: HTMLElement;
  onClose: () => void = () => {};
  private head: HTMLElement;
  private body: HTMLElement;

  constructor() {
    this.head = h("div", { style: "display:contents" });
    this.body = h("div", { class: "diff-body" });
    const close = h("button", { class: "icon-btn", "data-tip": "Close diff", "data-kbd": "Escape", onClick: () => this.onClose() }, icon("x", 15));
    this.root = h("div", { class: "diff-view", hidden: true }, h("header", {}, this.head, h("span", { class: "grow" }), close), this.body);
  }

  show(title: string, diff: string, subtitle = ""): void {
    clear(this.head);
    clear(this.body);
    this.root.hidden = false;
    const lines = diff.replace(/\r\n/g, "\n").split("\n");
    const adds = lines.filter((l) => l.startsWith("+") && !l.startsWith("+++")).length;
    const dels = lines.filter((l) => l.startsWith("-") && !l.startsWith("---")).length;
    this.head.append(
      fileIcon(title.split("/").pop() ?? title, 15),
      h("span", { class: "title", "data-tip": title }, title),
      subtitle ? h("span", { class: `badge${subtitle === "staged" ? " ok" : ""}` }, subtitle) : "",
      diff.trim() ? h("span", { class: "stats" }, h("span", { class: "add" }, `+${adds}`), h("span", { class: "del" }, `−${dels}`)) : "",
    );
    if (!diff.trim()) {
      this.body.append(h("div", { class: "diff-empty" }, icon("circleCheck", 20), "No differences."));
      return;
    }
    let oldNo = 0;
    let newNo = 0;
    const frag = document.createDocumentFragment();
    for (const line of lines) {
      if (line.startsWith("@@")) {
        const m = line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
        if (m) {
          oldNo = Number(m[1]);
          newNo = Number(m[2]);
        }
        const ctx = line.replace(/^@@[^@]*@@\s?/, "");
        frag.append(h("div", { class: "diff-line hunk" }, h("span", { class: "ln" }), h("span", { class: "ln" }), h("span", { class: "txt" }, ctx || `Line ${newNo}`)));
      } else if (line.startsWith("+++") || line.startsWith("---") || line.startsWith("diff ") || line.startsWith("index ") || line.startsWith("new file") || line.startsWith("deleted file") || line.startsWith("similarity") || line.startsWith("rename ")) {
        continue;
      } else if (line.startsWith("+")) {
        frag.append(h("div", { class: "diff-line add" }, h("span", { class: "ln" }), h("span", { class: "ln" }, String(newNo++)), h("span", { class: "sign" }, "+"), h("span", { class: "txt" }, line.slice(1))));
      } else if (line.startsWith("-")) {
        frag.append(h("div", { class: "diff-line del" }, h("span", { class: "ln" }, String(oldNo++)), h("span", { class: "ln" }), h("span", { class: "sign" }, "−"), h("span", { class: "txt" }, line.slice(1))));
      } else if (line.startsWith("\\")) {
        continue;
      } else if (line === "" && lines[lines.length - 1] === line) {
        // trailing newline from split
      } else {
        frag.append(h("div", { class: "diff-line ctx" }, h("span", { class: "ln" }, String(oldNo++)), h("span", { class: "ln" }, String(newNo++)), h("span", { class: "sign" }), h("span", { class: "txt" }, line.startsWith(" ") ? line.slice(1) : line)));
      }
    }
    this.body.append(frag);
  }

  hide(): void {
    this.root.hidden = true;
  }

  isOpen(): boolean {
    return !this.root.hidden;
  }
}
