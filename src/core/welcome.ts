// The welcome view: what the editor area shows when nothing is open. Every path into the app
// (continue learning, open a project, a new file, a recent item) is one click or one shortcut.

import { h, clear } from "./dom";
import { icon, logo, fileIcon, folderIcon } from "./icons";
import { formatShortcut } from "./palette";

export interface WelcomeHost {
  course(): { name: string; next: { title: string; index: number } | null; done: number; total: number } | null;
  continueLearning(): void;
  openFolder(): void;
  openFile(): void;
  newFile(): void;
  quickOpen(): void;
  palette(): void;
  terminal(): void;
  hasFolder(): boolean;
  recentFolders(): string[];
  recentFiles(): string[];
  openRecentFolder(path: string): void;
  openRecentFile(path: string): void;
}

export class Welcome {
  readonly root: HTMLElement;
  private inner: HTMLElement;

  constructor(private host: WelcomeHost) {
    this.inner = h("div", { class: "welcome-inner" });
    this.root = h("div", { class: "welcome", hidden: true }, this.inner);
  }

  render(): void {
    clear(this.inner);
    const course = this.host.course();
    const folders = this.host.recentFolders().slice(0, 5);
    const files = this.host.recentFiles().slice(0, 5);
    const returning = !!(folders.length || files.length || (course && course.done));
    this.inner.append(
      h(
        "div",
        { class: "welcome-head" },
        logo(56),
        h("div", {}, h("h1", {}, returning ? "Pick up where you left off." : "Make something run."), h("p", {}, returning ? "Your recent projects and lessons are one click away." : "Open a folder to work on a project, or start the first lesson and have real code running in a minute.")),
      ),
    );

    const left = h("div", {});
    if (course && course.total) {
      const pct = course.done / course.total;
      const r = 24;
      const c = 2 * Math.PI * r;
      const ring = h("div", { class: "ring", "data-tip": `${course.done} of ${course.total} lessons complete` });
      ring.innerHTML = `<svg width="56" height="56" viewBox="0 0 56 56" fill="none"><circle class="track" cx="28" cy="28" r="${r}" stroke-width="5"/><circle class="fill" cx="28" cy="28" r="${r}" stroke-width="5" stroke-dasharray="${c.toFixed(2)}" stroke-dashoffset="${(c * (1 - pct)).toFixed(2)}"/></svg>`;
      ring.append(h("span", { class: "ring-label" }, course.done === course.total ? "✓" : `${course.done}/${course.total}`));
      left.append(
        h(
          "div",
          { class: "welcome-learn" },
          ring,
          h(
            "div",
            { class: "truncate" },
            h("div", { class: "course" }, course.name),
            h("div", { class: "title truncate" }, course.next ? course.next.title.replace(/^\d+\.\s*/, "") : "Every lesson complete"),
            h("div", { class: "sub" }, course.next ? `Lesson ${course.next.index + 1} of ${course.total}` : "Open a project and keep building."),
          ),
          course.next ? h("button", { class: "primary", onClick: () => this.host.continueLearning() }, course.done ? "Continue" : "Start lesson") : h("span", {}),
        ),
      );
    }
    left.append(h("h2", {}, "Start"));
    left.append(this.action("folderOpen", "Open a folder", "Mod-Shift-o", () => this.host.openFolder()));
    left.append(this.action("filePlus", "New file", "Mod-n", () => this.host.newFile()));
    if (this.host.hasFolder()) left.append(this.action("search", "Go to a file", "Mod-p", () => this.host.quickOpen()));
    left.append(this.action("terminal", "Open a terminal", "Mod-`", () => this.host.terminal()));
    left.append(this.action("command", "See every command", "Mod-k", () => this.host.palette()));

    const right = h("div", { class: "welcome-recent" });
    if (folders.length) {
      right.append(h("h2", {}, "Recent projects"));
      for (const f of folders) right.append(this.recent(folderIcon(false, 15), f, () => this.host.openRecentFolder(f)));
    }
    if (files.length) {
      right.append(h("h2", { style: folders.length ? "margin-top:16px" : "" }, "Recent files"));
      for (const f of files) right.append(this.recent(fileIcon(base(f), 15), f, () => this.host.openRecentFile(f)));
    }
    if (!folders.length && !files.length) {
      right.append(h("h2", {}, "Good to know"));
      right.append(h("div", { class: "empty" }, h("b", {}, "Drop a folder on this window"), "It opens as a project. Every file in it shows under Files, and its git changes under Changes."));
    }

    this.inner.append(h("div", { class: "welcome-grid" }, left, right));
    this.inner.append(
      h(
        "div",
        { class: "welcome-foot" },
        h("span", {}, h("kbd", {}, formatShortcut("Mod-Enter")), "runs the current file"),
        h("span", {}, h("kbd", {}, formatShortcut("Mod-Shift-f")), "searches the project"),
        h("span", {}, h("kbd", {}, formatShortcut("Mod-b")), "hides the sidebar"),
      ),
    );
  }

  private action(ic: string, label: string, kbd: string, run: () => void): HTMLElement {
    return h("button", { class: "welcome-action", onClick: run }, h("span", { class: "tile" }, icon(ic, 15)), h("span", {}, label), h("span", { class: "kbd-group" }, h("kbd", {}, formatShortcut(kbd))));
  }

  private recent(ic: SVGElement, path: string, run: () => void): HTMLElement {
    return h("div", { class: "recent-row", "data-tip": path, onClick: run }, ic, h("span", { class: "name" }, base(path)), h("span", { class: "where" }, "\u200E" + tildify(dir(path))));
  }
}

function base(p: string): string {
  return p.split(/[\\/]/).pop() ?? p;
}
function dir(p: string): string {
  const i = Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\"));
  return i > 0 ? p.slice(0, i) : p;
}
function tildify(p: string): string {
  return p.replace(/^\/Users\/[^/]+/, "~").replace(/^\/home\/[^/]+/, "~");
}
