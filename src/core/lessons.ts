// Lesson pane: the narration. One step at a time (Brilliant), checked automatically after every
// run with feedback inline (not just a toast). Finishing a lesson unlocks features.

import { h, clear, richText } from "./dom";
import { icon } from "./icons";
import { persisted, signal, effect } from "./store";
import type { Lesson, LessonsSlot, LessonStep, RawError } from "./types";

interface Progress {
  steps: Record<string, number>;
  unlocked: string[];
}

export interface LastRun {
  stdout: string;
  error: RawError | null;
  exitCode: number | null;
  /** The exact source that ran; checks grade this, not whatever is in the editor now. */
  code: string;
  /** Lesson open when the run started; a run finishing under a different lesson is ignored. */
  lessonId: string | null;
}

export type Notify = (text: string, kind?: "ok" | "err" | "info") => void;

type Feedback = { kind: "ok"; text: string } | { kind: "nope"; text: string } | null;

export class Lessons {
  readonly root: HTMLElement;
  readonly progress = persisted<Record<string, Progress>>("lean.lessons", {});
  readonly current = signal<{ lessonId: string; step: number } | null>(null);
  readonly unlockAll = persisted<boolean>("lean.unlockAll", false);
  readonly version = signal(0);
  private packId: string | null = null;
  private slot: LessonsSlot | null = null;
  private body: HTMLElement;
  private bar: HTMLElement;
  private lastRun: LastRun | null = null;
  private feedback: Feedback = null;
  private hintOpen = false;
  private courseName = "";
  private head: HTMLElement;
  private meta: HTMLElement;
  /** Set when a lesson was just finished; the list shows a completion card for it. */
  private completed: { lessonId: string; unlocked: string[] } | null = null;

  constructor(
    private getCode: () => string,
    /** Load starter code for a step. `fresh` = new step (overwrite), else keep the learner's attempt. */
    private loadStep: (packId: string, lessonId: string, step: number, code: string, fresh: boolean) => Promise<void>,
    private notify: Notify,
    _checkShortcut: string,
  ) {
    this.body = h("div", { class: "pane-body lesson-body" });
    this.bar = h("div", {});
    this.meta = h("span", { class: "pane-meta" });
    this.head = h("div", { class: "learn-head" });
    this.root = h("section", { class: "pane lessons" }, h("header", {}, h("span", { class: "pane-title" }, "Learn"), this.meta), this.head, this.body);
    effect(() => {
      this.current();
      this.progress();
      this.unlockAll();
      this.render();
    });
  }

  setPack(packId: string | null, slot: LessonsSlot | null, name = ""): void {
    this.packId = packId;
    this.slot = slot;
    this.courseName = name;
    this.completed = null;
    this.current.set(null);
    this.version.update((v) => v + 1);
    this.render();
  }

  lessons(): Lesson[] {
    return this.slot?.lessons ?? [];
  }

  summary(): { done: number; total: number } {
    this.version();
    const p = this.packProgress();
    const ls = this.lessons();
    return { done: ls.filter((l) => (p.steps[l.id] ?? 0) >= l.steps.length).length, total: ls.length };
  }

  isUnlocked(feature: string | undefined): boolean {
    if (!feature) return true;
    if (this.unlockAll()) return true;
    if (!this.slot) return true;
    if (!this.slot.features.some((f) => f.id === feature)) return true;
    return this.packProgress().unlocked.includes(feature);
  }

  recordRun(run: LastRun): void {
    const cur = this.current();
    if (run.lessonId !== (cur?.lessonId ?? null)) return; // late result from another lesson
    this.lastRun = run;
    if (cur) this.check(true);
  }

  open(lessonId: string): void {
    const done = this.packProgress().steps[lessonId] ?? 0;
    const lesson = this.lessons().find((l) => l.id === lessonId);
    if (!lesson) return;
    const step = done >= lesson.steps.length ? 0 : done;
    this.feedback = null;
    this.hintOpen = false;
    this.completed = null;
    this.lastRun = null;
    this.current.set({ lessonId, step });
    const s = lesson.steps[step];
    void this.loadStep(this.packId!, lessonId, step, s.starterCode ?? this.getCode(), false);
  }

  resetStep(): void {
    const cur = this.current();
    const lesson = cur && this.lessons().find((l) => l.id === cur.lessonId);
    if (!cur || !lesson) return;
    const s = lesson.steps[cur.step];
    if (s.starterCode !== undefined) void this.loadStep(this.packId!, lesson.id, cur.step, s.starterCode, true);
  }

  nextLesson(): Lesson | null {
    const p = this.packProgress();
    return this.lessons().find((l) => (p.steps[l.id] ?? 0) < l.steps.length) ?? null;
  }

  closeLesson(): void {
    this.current.set(null);
  }

  check(quiet = false): boolean {
    const cur = this.current();
    if (!cur || !this.slot) return false;
    const lesson = this.lessons().find((l) => l.id === cur.lessonId)!;
    const step = lesson.steps[cur.step];
    if (!this.evaluate(step)) {
      // After a run: a specific reason. After a manual check: the hint.
      const reason = this.lastRun?.error
        ? `The program stopped with ${this.lastRun.error.kind}. Read the explanation under the output.`
        : quiet && this.lastRun
          ? "Ran fine, but this step is not done yet. Hint: " + step.hint
          : step.hint;
      this.feedback = { kind: "nope", text: reason };
      this.render();
      return false;
    }
    const doneSteps = cur.step + 1;
    const finished = doneSteps === lesson.steps.length;
    this.progress.update((all) => {
      const p = all[this.packId!] ?? { steps: {}, unlocked: [] };
      const steps = { ...p.steps, [lesson.id]: Math.max(p.steps[lesson.id] ?? 0, doneSteps) };
      const unlocked = finished ? [...new Set([...p.unlocked, ...lesson.unlocks])] : p.unlocked;
      return { ...all, [this.packId!]: { steps, unlocked } };
    });
    if (finished) {
      const names = lesson.unlocks.map((id) => this.slot!.features.find((f) => f.id === id)?.title ?? id);
      this.completed = { lessonId: lesson.id, unlocked: names };
      // The completion card says it in the pane; a toast only when the pane is not on screen.
      if (!this.root.offsetParent) this.notify(names.length ? `Lesson complete. Unlocked ${names.join(", ")}.` : "Lesson complete.", "ok");
      this.feedback = null;
      this.hintOpen = false;
      this.current.set(null);
    } else {
      const next = lesson.steps[doneSteps];
      this.feedback = { kind: "ok", text: `Step ${doneSteps} done. Next: ${next.title}.` };
      this.hintOpen = false;
      this.lastRun = null;
      this.current.set({ lessonId: lesson.id, step: doneSteps });
      // Steps without starter code continue from the learner's current code.
      void this.loadStep(this.packId!, lesson.id, doneSteps, next.starterCode ?? this.getCode(), true);
    }
    return true;
  }

  private evaluate(step: LessonStep): boolean {
    const c = step.check;
    const needsRun = !!(c.stdoutMatches || c.noError);
    if (needsRun) {
      const run = this.lastRun;
      // The run must exist, have finished successfully (unless the step expects an error), and
      // the code graded is the snapshot that produced that output, not the current buffer.
      if (!run) return false;
      if (run.exitCode !== 0 && !c.allowError) return false;
      if (c.stdoutMatches && !c.stdoutMatches.test(run.stdout)) return false;
      if (c.codeMatches && !c.codeMatches.test(run.code)) return false;
      return true;
    }
    if (c.codeMatches && !c.codeMatches.test(this.getCode())) return false;
    return true;
  }

  private packProgress(): Progress {
    return (this.packId && this.progress()[this.packId]) || { steps: {}, unlocked: [] };
  }

  private render(): void {
    clear(this.body);
    clear(this.head);
    const { done, total } = this.summary();
    this.meta.textContent = total ? (done === total ? "All done" : `${done} of ${total}`) : "";
    if (!this.slot) {
      this.body.append(h("div", { class: "empty" }, h("span", { class: "empty-icon" }, icon("package", 16)), h("b", {}, "No pack installed"), "Install a pack to get lessons, a runner and plain-language errors."));
      return;
    }
    const cur = this.current();
    if (!cur) {
      this.head.append(h("div", { class: "progress", "data-tip": `${this.courseName || "Lessons"}: ${done} of ${total} complete` }, this.bar));
      this.bar.style.width = total ? `${(done / total) * 100}%` : "0";
      return this.renderList();
    }
    this.renderLesson(cur);
  }

  private renderLesson(cur: { lessonId: string; step: number }): void {
    const lesson = this.slot!.lessons.find((l) => l.id === cur.lessonId)!;
    const index = this.slot!.lessons.indexOf(lesson);
    const wrap = h("div", { class: "lesson" });
    wrap.append(
      h(
        "div",
        { class: "lesson-nav" },
        h("button", { class: "ghost sm", onClick: () => this.closeLesson() }, icon("arrowLeft", 14), "All lessons"),
        h("span", { class: "lesson-eyebrow" }, `Lesson ${index + 1} of ${this.slot!.lessons.length}`),
      ),
      h("h3", {}, lesson.title.replace(/^\d+\.\s*/, "")),
    );
    const seg = h("div", { class: "segments-bar", "data-tip": `Step ${cur.step + 1} of ${lesson.steps.length}` });
    lesson.steps.forEach((_, i) => seg.append(h("i", { class: i < cur.step ? "done" : i === cur.step ? "now" : "" })));
    wrap.append(seg);

    lesson.steps.forEach((s, i) => {
      if (i !== cur.step) {
        wrap.append(h("div", { class: `step-row${i < cur.step ? " done" : ""}` }, h("span", { class: "n" }, i < cur.step ? icon("check", 11) : String(i + 1)), h("span", { class: "truncate" }, s.title)));
        return;
      }
      const fb = this.feedback;
      const hintBody = h("div", { class: "hint-body", hidden: !this.hintOpen }, s.hint);
      const hintBtn = h(
        "button",
        {
          class: `icon-btn hint-toggle${this.hintOpen ? " on" : ""}`,
          "data-tip": this.hintOpen ? "Hide the hint" : "Show a hint",
          onClick: () => {
            this.hintOpen = !this.hintOpen;
            hintBody.hidden = !this.hintOpen;
            hintBtn.classList.toggle("on", this.hintOpen);
            hintBtn.setAttribute("data-tip", this.hintOpen ? "Hide the hint" : "Show a hint");
          },
        },
        icon("bulb", 15),
      );
      wrap.append(
        h(
          "div",
          { class: "step-card" },
          h("div", { class: "step-card-head" }, h("span", { class: "n" }, String(i + 1)), h("h4", {}, s.title)),
          h("div", { class: "step-text" }, richText(s.text)),
          fb ? h("div", { class: `feedback ${fb.kind}` }, icon(fb.kind === "ok" ? "circleCheck" : "info", 15), h("span", {}, fb.text)) : null,
          hintBody,
          h(
            "div",
            { class: "step-actions" },
            hintBtn,
            h("span", { class: "grow" }),
            s.starterCode !== undefined ? h("button", { class: "icon-btn", "data-tip": "Reset to the starter code", onClick: () => this.resetStep() }, icon("undo", 15)) : null,
            h("button", { class: "sm", "data-tip": "Check this step", "data-kbd": "Mod-Shift-Enter", onClick: () => this.check() }, icon("check", 13), "Check"),
          ),
        ),
      );
    });
    this.body.append(wrap);
  }

  private renderList(): void {
    const prog = this.packProgress();
    const next = this.nextLesson();
    const lessons = this.slot!.lessons;
    if (this.completed) {
      const doneLesson = lessons.find((l) => l.id === this.completed!.lessonId);
      const burst = icon("check", 18);
      this.body.append(
        h(
          "div",
          { class: "celebrate" },
          h("span", { class: "burst" }, burst),
          h("b", {}, `${doneLesson?.title.replace(/^\d+\.\s*/, "") ?? "Lesson"} complete`),
          h("span", { class: "sub" }, this.completed.unlocked.length ? `Unlocked ${this.completed.unlocked.join(" and ")}.` : next ? "Nice work. Keep the streak going." : "That was the last lesson in this pack."),
          next
            ? h("div", { class: "actions" }, h("button", { class: "sm primary", onClick: () => this.open(next.id) }, `Next: ${next.title.replace(/^\d+\.\s*/, "")}`), h("button", { class: "sm ghost", onClick: () => ((this.completed = null), this.render()) }, "Dismiss"))
            : null,
        ),
      );
    } else if (next === lessons[0] && (prog.steps[next.id] ?? 0) === 0) {
      this.body.append(
        h("div", { class: "callout" }, icon("sparkle", 16), h("div", {}, h("b", {}, "Start with lesson 1"), "Each lesson opens its own practice file. Run it after every change; steps check themselves.")),
      );
    }
    const list = h("ol", { class: "path settle" });
    for (const [i, l] of lessons.entries()) {
      const done = prog.steps[l.id] ?? 0;
      const state = done >= l.steps.length ? "done" : done > 0 ? "partial" : l === next ? "next" : "";
      const sub = state === "done" ? "Completed" : state === "partial" ? `Step ${done + 1} of ${l.steps.length}` : state === "next" ? "Up next" : `${l.steps.length} steps`;
      list.append(
        h(
          "li",
          { class: `path-item ${state}`, onClick: () => this.open(l.id) },
          h("span", { class: "path-node" }, state === "done" ? icon("check", 12) : String(i + 1)),
          h("span", { class: "path-text" }, h("span", { class: "path-title" }, l.title.replace(/^\d+\.\s*/, "")), h("span", { class: "path-sub" }, sub)),
          l.unlocks.length && state !== "done" ? h("span", { class: "path-meta", "data-tip": `Unlocks ${l.unlocks.map((u) => this.slot!.features.find((f) => f.id === u)?.title ?? u).join(", ")}` }, icon("lock", 12)) : h("span", {}),
        ),
      );
    }
    this.body.append(list);
    const locked = this.slot!.features.filter((f) => !this.isUnlocked(f.id));
    if (locked.length) {
      this.body.append(h("div", { class: "locked" }, icon("lock", 14), h("span", {}, `${locked.map((f) => f.title).join(" and ")} unlock as you go. To skip, run “Unlock every feature” from the command palette.`)));
    }
  }
}
