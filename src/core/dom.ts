// Minimal DOM helpers. No virtual DOM; we build nodes once and mutate them.

type Child = Node | string | null | undefined | false;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Record<string, string | boolean | ((e: Event) => void)> = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (typeof v === "function") el.addEventListener(k.replace(/^on/, "").toLowerCase(), v);
    else if (v === true) el.setAttribute(k, "");
    else if (v !== false) el.setAttribute(k, v);
  }
  for (const c of children) {
    if (c === null || c === undefined || c === false) continue;
    el.append(typeof c === "string" ? document.createTextNode(c) : c);
  }
  return el;
}

export function clear(el: HTMLElement): void {
  while (el.firstChild) el.removeChild(el.firstChild);
}

/** Render lesson text: paragraphs, `code`, *emphasis* and **strong**. Not a markdown parser; just enough. */
export function richText(text: string): DocumentFragment {
  const frag = document.createDocumentFragment();
  for (const para of text.trim().split(/\n\s*\n/)) {
    const p = document.createElement("p");
    for (const part of para.split(/(`[^`]+`)/g)) {
      if (part.startsWith("`") && part.endsWith("`") && part.length > 1) {
        p.append(h("code", {}, part.slice(1, -1)));
        continue;
      }
      for (const bit of part.split(/(\*\*[^*]+\*\*|\*[^*\s][^*]*\*)/g)) {
        if (bit.startsWith("**") && bit.endsWith("**") && bit.length > 4) p.append(h("strong", {}, bit.slice(2, -2)));
        else if (bit.startsWith("*") && bit.endsWith("*") && bit.length > 2) p.append(h("em", {}, bit.slice(1, -1)));
        else if (bit) p.append(document.createTextNode(bit));
      }
    }
    frag.append(p);
  }
  return frag;
}

export function isMac(): boolean {
  return /Mac|iPhone|iPad/.test(navigator.platform);
}

export function modKey(): string {
  return isMac() ? "⌘" : "Ctrl";
}
