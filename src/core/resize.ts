// Drag handles for the sidebar and bottom panel. Sizes persist per window; double-click resets.

export interface ResizeOptions {
  axis: "x" | "y";
  /** Current size in px. */
  get(): number;
  set(px: number): void;
  min: number;
  max(): number;
  /** Bottom panels grow upward: dragging up (negative dy) increases size. */
  invert?: boolean;
  reset(): void;
  /** Dragging below this collapses; releasing restores the previous size. */
  collapseBelow?: number;
  onCollapse?(): void;
  onEnd?(): void;
}

export function attachResizer(handle: HTMLElement, app: HTMLElement, o: ResizeOptions): void {
  handle.addEventListener("dblclick", () => {
    o.reset();
    o.onEnd?.();
  });
  handle.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    handle.classList.add("dragging");
    app.classList.add("resizing");
    app.style.setProperty("--resize-cursor", o.axis === "x" ? "col-resize" : "row-resize");
    const start = o.axis === "x" ? e.clientX : e.clientY;
    const from = o.get();
    let collapsed = false;
    const move = (ev: PointerEvent) => {
      const pos = o.axis === "x" ? ev.clientX : ev.clientY;
      const delta = (pos - start) * (o.invert ? -1 : 1);
      const want = from + delta;
      collapsed = o.collapseBelow !== undefined && want < o.collapseBelow;
      o.set(Math.round(Math.max(o.min, Math.min(o.max(), want))));
    };
    const up = () => {
      handle.releasePointerCapture(e.pointerId);
      handle.classList.remove("dragging");
      app.classList.remove("resizing");
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      if (collapsed && o.onCollapse) {
        o.set(from);
        o.onCollapse();
      }
      o.onEnd?.();
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  });
}
