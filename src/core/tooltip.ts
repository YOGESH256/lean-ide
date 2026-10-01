// Tooltips for anything carrying data-tip (a native title is converted on first hover), with an
// optional shortcut in data-kbd. A short delay, then instant while the pointer moves between
// controls, like the system's own.

import { h } from "./dom";
import { formatShortcut } from "./palette";

let tipEl: HTMLElement | null = null;
let current: Element | null = null;
let timer = 0;
let warmUntil = 0;
/** A control that was just pressed stays quiet until the pointer leaves it. */
let suppressed: Element | null = null;

export function installTooltips(): void {
  document.addEventListener("pointerover", (e) => {
    const el = (e.target as Element | null)?.closest?.("[data-tip], [title]");
    if (!el || el === current) return;
    const title = el.getAttribute("title");
    if (title !== null) {
      el.removeAttribute("title");
      if (title && !el.hasAttribute("data-tip")) el.setAttribute("data-tip", title);
    }
    if (!el.getAttribute("data-tip") || el === suppressed) return;
    hide();
    current = el;
    timer = window.setTimeout(() => show(el), Date.now() < warmUntil ? 40 : 520);
  });
  document.addEventListener("pointerout", (e) => {
    const to = e.relatedTarget as Node | null;
    if (suppressed && !suppressed.contains(to)) suppressed = null;
    if (current && !current.contains(to)) hide();
  });
  document.addEventListener(
    "pointerdown",
    (e) => {
      suppressed = (e.target as Element | null)?.closest?.("[data-tip]") ?? null;
      hide(false);
    },
    true,
  );
  for (const ev of ["keydown", "wheel"]) document.addEventListener(ev, () => hide(false), true);
  window.addEventListener("blur", () => hide(false));
}

function show(el: Element): void {
  if (!el.isConnected || current !== el || el === suppressed) return;
  if (document.querySelector(".menu, .palette-backdrop:not([hidden])")) return;
  const text = el.getAttribute("data-tip") ?? "";
  const kbd = el.getAttribute("data-kbd");
  const sub = el.getAttribute("data-tip-sub");
  tipEl = h("div", { class: "tip", role: "tooltip" }, h("span", {}, text, sub ? h("span", { class: "tip-sub" }, ` ${sub}`) : null), kbd ? h("kbd", {}, formatShortcut(kbd)) : null);
  document.body.append(tipEl);
  const r = el.getBoundingClientRect();
  const t = tipEl.getBoundingClientRect();
  const pref = el.getAttribute("data-tip-pos") ?? "bottom";
  let top = pref === "top" ? r.top - t.height - 6 : r.bottom + 6;
  if (pref !== "top" && top + t.height > innerHeight - 6) top = r.top - t.height - 6;
  if (pref === "top" && top < 6) top = r.bottom + 6;
  let left = r.left + r.width / 2 - t.width / 2;
  left = Math.max(6, Math.min(left, innerWidth - t.width - 6));
  tipEl.style.top = `${Math.round(top)}px`;
  tipEl.style.left = `${Math.round(left)}px`;
  tipEl.style.setProperty("--tip-dy", top < r.top ? "3px" : "-3px");
}

function hide(warm = true): void {
  clearTimeout(timer);
  if (tipEl) {
    tipEl.remove();
    tipEl = null;
    if (warm) warmUntil = Date.now() + 500;
  }
  current = null;
}
