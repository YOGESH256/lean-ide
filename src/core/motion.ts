// Motion that answers an action. Every effect here is triggered by something the person did or
// something that finished for them; nothing loops for decoration. All respect reduced motion
// through the duration tokens, which go to zero.

const reduced = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** A single soft pulse of accent light around a pane or control that just took focus. */
export function flash(el: HTMLElement, tone: "accent" | "ok" | "err" = "accent"): void {
  if (reduced()) return;
  el.classList.remove("flash-accent", "flash-ok", "flash-err");
  void el.offsetWidth; // restart the animation
  el.classList.add(`flash-${tone}`);
  el.addEventListener("animationend", () => el.classList.remove(`flash-${tone}`), { once: true });
}

/** A press ripple from the pointer position on a button. */
export function ripple(el: HTMLElement, ev?: MouseEvent): void {
  if (reduced()) return;
  const r = el.getBoundingClientRect();
  const x = ev ? ev.clientX - r.left : r.width / 2;
  const y = ev ? ev.clientY - r.top : r.height / 2;
  const dot = document.createElement("span");
  dot.className = "ripple";
  const size = Math.max(r.width, r.height) * 2.2;
  dot.style.cssText = `left:${x - size / 2}px;top:${y - size / 2}px;width:${size}px;height:${size}px`;
  el.append(dot);
  dot.addEventListener("animationend", () => dot.remove(), { once: true });
}

/** Marks a line in the editor for one beat (after a jump from an error, a test or a search). */
export function beat(el: HTMLElement): void {
  if (reduced()) return;
  el.classList.remove("beat");
  void el.offsetWidth;
  el.classList.add("beat");
  el.addEventListener("animationend", () => el.classList.remove("beat"), { once: true });
}

/**
 * A light sweep along the top edge of a panel while work is in progress. Returns a stop function.
 * Used for runs, test runs and language-server start.
 */
export function sweep(el: HTMLElement): () => void {
  el.classList.add("sweeping");
  let stopped = false;
  return () => {
    if (stopped) return;
    stopped = true;
    el.classList.remove("sweeping");
  };
}

/** Counts a number up in place, for status chips. */
export function countTo(el: HTMLElement, to: number, format: (n: number) => string = String): void {
  const from = Number((el.textContent ?? "").replace(/[^\d.-]/g, "")) || 0;
  if (reduced() || from === to || Math.abs(to - from) > 200) {
    el.textContent = format(to);
    return;
  }
  const start = performance.now();
  const dur = 320;
  const tick = (t: number) => {
    const k = Math.min(1, (t - start) / dur);
    const eased = 1 - Math.pow(1 - k, 3);
    el.textContent = format(Math.round(from + (to - from) * eased));
    if (k < 1) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}
