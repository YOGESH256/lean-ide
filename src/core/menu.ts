// Dropdown and context menus: one surface, keyboard-complete (arrows, Enter, Escape).

import { h } from "./dom";
import { icon } from "./icons";

export type MenuEntry =
  | { label: string; icon?: string | SVGElement; hint?: string; checked?: boolean; danger?: boolean; disabled?: boolean; run: () => void | Promise<void> }
  | { heading: string }
  | { sep: true };

let open: { el: HTMLElement; close: () => void } | null = null;

export function closeMenu(): void {
  open?.close();
}

/** Opens a menu under an element (or at a point). Returns a function that closes it. */
export function openMenu(entries: MenuEntry[], at: Element | { x: number; y: number }, opts: { align?: "start" | "end"; minWidth?: number } = {}): () => void {
  closeMenu();
  const items: HTMLButtonElement[] = [];
  const el = h("div", { class: "menu", role: "menu" });
  if (opts.minWidth) el.style.minWidth = `${opts.minWidth}px`;
  for (const e of entries) {
    if ("sep" in e) {
      el.append(h("div", { class: "menu-sep" }));
      continue;
    }
    if ("heading" in e) {
      el.append(h("div", { class: "menu-label" }, e.heading));
      continue;
    }
    const ic = typeof e.icon === "string" ? icon(e.icon, 15) : e.icon ?? null;
    const btn = h(
      "button",
      { class: `menu-item${e.danger ? " danger" : ""}`, role: "menuitem", disabled: !!e.disabled },
      ic ?? h("span", { style: "width:15px;flex:none" }),
      h("span", { class: "truncate" }, e.label),
      e.checked ? h("span", { class: "check" }, icon("check", 14)) : e.hint ? h("span", { class: "hint" }, e.hint) : null,
    );
    btn.addEventListener("click", () => {
      close();
      void e.run();
    });
    btn.addEventListener("pointermove", () => highlight(items.indexOf(btn)));
    items.push(btn);
    el.append(btn);
  }
  document.body.append(el);

  // Position: below the anchor, flipped or shifted to stay on screen.
  const m = el.getBoundingClientRect();
  let x: number;
  let y: number;
  if (at instanceof Element) {
    const r = at.getBoundingClientRect();
    x = opts.align === "end" ? r.right - m.width : r.left;
    y = r.bottom + 4;
    if (y + m.height > innerHeight - 8) y = r.top - m.height - 4;
    el.style.setProperty("--origin", `${opts.align === "end" ? "top right" : "top left"}`);
  } else {
    x = at.x;
    y = at.y;
    if (y + m.height > innerHeight - 8) y = Math.max(8, at.y - m.height);
  }
  el.style.left = `${Math.round(Math.max(8, Math.min(x, innerWidth - m.width - 8)))}px`;
  el.style.top = `${Math.round(Math.max(8, y))}px`;

  let hl = -1;
  function highlight(i: number): void {
    hl = i;
    items.forEach((b, j) => b.classList.toggle("hl", j === i));
  }
  function onKey(e: KeyboardEvent): void {
    const enabled = items.filter((b) => !b.disabled);
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      e.stopPropagation();
      if (!enabled.length) return;
      const cur = enabled.indexOf(items[hl]);
      const next = e.key === "ArrowDown" ? (cur + 1) % enabled.length : (cur - 1 + enabled.length) % enabled.length;
      highlight(items.indexOf(enabled[next]));
    } else if (e.key === "Enter" && hl >= 0) {
      e.preventDefault();
      e.stopPropagation();
      items[hl].click();
    }
  }
  function onDown(e: PointerEvent): void {
    if (!el.contains(e.target as Node)) close();
  }
  function close(): void {
    document.removeEventListener("keydown", onKey, true);
    document.removeEventListener("pointerdown", onDown, true);
    window.removeEventListener("blur", close);
    el.remove();
    if (open?.el === el) open = null;
  }
  document.addEventListener("keydown", onKey, true);
  setTimeout(() => document.addEventListener("pointerdown", onDown, true), 0);
  window.addEventListener("blur", close);
  open = { el, close };
  return close;
}
