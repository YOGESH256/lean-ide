// A small ANSI SGR renderer for program output: colours, bold, dim, italic, underline.
// Other escape sequences (cursor movement, erase) are dropped; a lone carriage return rewinds
// the current line so progress bars overwrite themselves instead of piling up.

export interface AnsiState {
  fg: string | null;
  bg: string | null;
  bold: boolean;
  dim: boolean;
  italic: boolean;
  underline: boolean;
}

export function freshState(): AnsiState {
  return { fg: null, bg: null, bold: false, dim: false, italic: false, underline: false };
}

const BASE = ["var(--ink-4)", "var(--err)", "var(--ok)", "var(--warn)", "var(--info)", "var(--syn-keyword)", "var(--syn-escape)", "var(--ink-2)"];
const BRIGHT = ["var(--ink-3)", "var(--err)", "var(--ok)", "var(--warn)", "var(--info)", "var(--syn-meta)", "var(--syn-property)", "var(--ink)"];

function xterm256(n: number): string {
  if (n < 8) return BASE[n];
  if (n < 16) return BRIGHT[n - 8];
  if (n < 232) {
    const i = n - 16;
    const c = (v: number) => (v === 0 ? 0 : 55 + v * 40);
    return `rgb(${c(Math.floor(i / 36))}, ${c(Math.floor(i / 6) % 6)}, ${c(i % 6)})`;
  }
  const g = 8 + (n - 232) * 10;
  return `rgb(${g}, ${g}, ${g})`;
}

function apply(st: AnsiState, params: number[]): void {
  if (!params.length) params = [0];
  for (let i = 0; i < params.length; i++) {
    const p = params[i];
    if (p === 0) Object.assign(st, freshState());
    else if (p === 1) st.bold = true;
    else if (p === 2) st.dim = true;
    else if (p === 3) st.italic = true;
    else if (p === 4) st.underline = true;
    else if (p === 22) (st.bold = false), (st.dim = false);
    else if (p === 23) st.italic = false;
    else if (p === 24) st.underline = false;
    else if (p >= 30 && p <= 37) st.fg = BASE[p - 30];
    else if (p >= 90 && p <= 97) st.fg = BRIGHT[p - 90];
    else if (p === 39) st.fg = null;
    else if (p >= 40 && p <= 47) st.bg = BASE[p - 40];
    else if (p >= 100 && p <= 107) st.bg = BRIGHT[p - 100];
    else if (p === 49) st.bg = null;
    else if ((p === 38 || p === 48) && params[i + 1] === 5) {
      const c = xterm256(params[i + 2] ?? 0);
      if (p === 38) st.fg = c;
      else st.bg = c;
      i += 2;
    } else if ((p === 38 || p === 48) && params[i + 1] === 2) {
      const c = `rgb(${params[i + 2] ?? 0}, ${params[i + 3] ?? 0}, ${params[i + 4] ?? 0})`;
      if (p === 38) st.fg = c;
      else st.bg = c;
      i += 4;
    }
  }
}

function span(text: string, st: AnsiState): Node {
  const plain = !st.fg && !st.bg && !st.bold && !st.dim && !st.italic && !st.underline;
  if (plain) return document.createTextNode(text);
  const el = document.createElement("span");
  el.textContent = text;
  if (st.fg) el.style.color = st.fg;
  if (st.bg) el.style.backgroundColor = st.bg;
  const cls = [st.bold && "ansi-bold", st.dim && "ansi-dim", st.italic && "ansi-italic", st.underline && "ansi-underline"].filter(Boolean) as string[];
  if (cls.length) el.className = cls.join(" ");
  return el;
}

// eslint-disable-next-line no-control-regex
const ESC = /\x1b\[([0-9;?]*)([A-Za-z])|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[()][A-Za-z0-9]|\r(?!\n)/g;

/**
 * Output is kept in blocks of about this many characters, each closed at a line end. Appending
 * then makes the browser lay out one small block, not everything printed so far.
 */
export const BLOCK_CHARS = 8_000;

/**
 * How much of `text` goes into a block that has `room` characters left: all of it when it fits,
 * otherwise up to the first line end at or past the room (a line is never split over two blocks).
 */
export function takeForBlock(text: string, room: number): number {
  if (text.length <= room) return text.length;
  const nl = text.indexOf("\n", Math.max(0, room - 1));
  return nl < 0 ? text.length : nl + 1;
}

/** Appends `text` to `into`, interpreting ANSI codes. `st` carries styling across chunks. */
export function appendAnsi(into: HTMLElement, text: string, st: AnsiState): void {
  let last = 0;
  ESC.lastIndex = 0;
  let m: RegExpExecArray | null;
  const flush = (s: string) => {
    if (s) into.append(span(s, st));
  };
  while ((m = ESC.exec(text))) {
    flush(text.slice(last, m.index));
    last = ESC.lastIndex;
    if (m[0] === "\r") {
      rewindLine(into);
    } else if (m[2] === "m") {
      apply(st, m[1] ? m[1].split(";").map((x) => Number(x) || 0) : []);
    }
    // everything else (cursor moves, erase, OSC titles) is dropped
  }
  flush(text.slice(last));
}

/** Removes content back to the last newline inside `into`. */
function rewindLine(into: HTMLElement): void {
  for (let node = into.lastChild; node; node = into.lastChild) {
    const t = node.textContent ?? "";
    const nl = t.lastIndexOf("\n");
    if (nl >= 0) {
      if (node.nodeType === Node.TEXT_NODE) node.textContent = t.slice(0, nl + 1);
      else (node as HTMLElement).textContent = t.slice(0, nl + 1);
      return;
    }
    node.remove();
  }
}
