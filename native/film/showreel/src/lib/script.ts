import { SAVE, at } from './timing';
// The template file as the film types it. A line is a row of pieces; a piece with frames is typed between them
// (or erased, when `out` is given). A line is there from the moment its first piece starts.
export type Piece = { t: string; a?: number; b?: number; out?: [number, number]; gone?: number };
export type Line = { id: string; p: Piece[] };
const T = (t: string, a: number, b: number): Piece => ({ t, a, b });

export const LINES: Line[] = [
  { id: 'open', p: [{ t: '{' }] },
  { id: 'name', p: [{ t: '  "name": "Mine",' }] },
  { id: 'layout', p: [{ t: '  "layout": { "split": "column", "parts": [' }] },
  { id: 'row', p: [{ t: '    { "split": "row", "parts": [' }] },
  {
    id: 'files',
    p: [
      T('      { "tabs": ["files"', at(2, 2.7), at(2, 3.4)),
      T(', "search"', SAVE.search - 24, SAVE.search - 6),
      T(', "history"', SAVE.history - 24, SAVE.history - 6),
      T('], "size": 200 },', at(2, 3.4), at(2, 3.85)),
    ],
  },
  { id: 'editor', p: [T('      { "tabs": ["editor"] }', at(1, 1.9), at(1, 4.3)), T(',', SAVE.outline - 27, SAVE.outline - 26)] },
  {
    id: 'outline',
    p: [
      T('      { "tabs": ["outline"', SAVE.outline - 26, SAVE.outline - 12),
      T(', "preview"', SAVE.preview - 24, SAVE.preview - 6),
      T(', "look"', SAVE.look - 24, SAVE.look - 6),
      T('], "size": 250 }', SAVE.outline - 12, SAVE.outline - 4),
      T(',', SAVE.minimap - 26, SAVE.minimap - 25),
    ],
  },
  { id: 'minimap', p: [T('      { "tabs": ["minimap"], "size": 84 }', SAVE.minimap - 25, SAVE.minimap - 4)] },
  { id: 'rowend', p: [{ t: '    ] }' }, T(',', at(3, 1.5), at(3, 1.6))] },
  { id: 'terminal', p: [T('    { "tabs": ["terminal"', at(3, 1.7), at(3, 2.3)), T(',', SAVE.output - 26, SAVE.output - 25), { ...T('], "size": 190 }', at(3, 2.3), at(3, 2.8)), gone: SAVE.output - 24 }] },
  {
    id: 'more',
    p: [
      T('      "output"', SAVE.output - 24, SAVE.output - 6),
      T(', "problems"', SAVE.problems - 24, SAVE.problems - 6),
      T(', "docs"', SAVE.docs - 24, SAVE.docs - 6),
      T(', "changes"', SAVE.changes - 24, SAVE.changes - 6),
      T(', "notes"', SAVE.notes - 24, SAVE.notes - 6),
      T(', "open"', SAVE.open - 24, SAVE.open - 6),
      T('], "size": 190 }', SAVE.output - 24, SAVE.output - 23),
    ],
  },
  { id: 'layoutend', p: [{ t: '  ] },' }] },
  { id: 'look', p: [{ t: '  "look": {' }] },
  { id: 'accent', p: [{ t: '    "accent": "#3b6bff"' }, T(',', at(9, 1.5), at(9, 1.55))] },
  { id: 'gradient', p: [T('    "gradient": ["#1b1440", "#070b1f"]', at(9, 1.6), at(9, 2.8)), T(',', at(9, 3.2), at(9, 3.22))] },
  { id: 'motion', p: [T('    "motion": { "kind": "stars" }', at(9, 3.25), at(9, 3.9)), T(',', at(9, 4.4), at(9, 4.42))] },
  { id: 'gap', p: [T('    "gap": 12, "radius": 14, "block_opacity": 0.45, "tabs": "pill"', at(9, 4.45), at(10, 1.85)), T(',', at(10, 2.5), at(10, 2.52))] },
  { id: 'pet', p: [T('    "pet": "ghost", "cursor_trail": true, "typing_sparks": true', at(10, 2.55), at(10, 3.85)), T(',', at(11, 2.6), at(11, 2.62))] },
  { id: 'blocks', p: [T('    "blocks": { "terminal": { "image": "waves.mp4", "image_opacity": 0.5 } }', at(11, 2.7), at(11, 4.8))] },
  { id: 'lookend', p: [{ t: '  }' }] },
  { id: 'close', p: [{ t: '}' }] },
];

export type Live = { id: string; text: string; parts: string[]; caret: number | null; n: number };
const pieceText = (p: Piece, f: number) => {
  if (p.gone !== undefined && f >= p.gone) return '';
  if (p.out) return p.t.slice(0, Math.round(p.t.length * (1 - Math.min(1, Math.max(0, (f - p.out[0]) / (p.out[1] - p.out[0]))))));
  if (p.a === undefined || p.b === undefined) return p.t;
  if (f < p.a) return '';
  return p.t.slice(0, Math.max(1, Math.ceil(p.t.length * Math.min(1, (f - p.a) / (p.b - p.a)))));
};
// The file at a frame, with the caret where the last typing was.
export const fileAt = (f: number): Live[] => {
  let best = -1;
  let caretId = 'editor';
  let caretPiece = 0;
  for (const l of LINES)
    l.p.forEach((p, i) => {
      const s = p.out ? p.out[0] : p.a;
      if (s !== undefined && s <= f && s > best) [best, caretId, caretPiece] = [s, l.id, i];
    });
  const out: Live[] = [];
  for (const l of LINES) {
    if (l.p[0].a !== undefined && f < l.p[0].a && l.id !== 'editor') continue;
    let text = '';
    const parts: string[] = [];
    let caret: number | null = null;
    l.p.forEach((p, i) => {
      const s = pieceText(p, f);
      text += s;
      parts.push(s);
      if (l.id === caretId && i === caretPiece) caret = text.length;
    });
    out.push({ id: l.id, text, parts: l.id === 'name' ? [text] : parts, caret, n: out.length + 1 });
  }
  return out;
};
export const lineOf = (f: number, id: string) => fileAt(f).find((l) => l.id === id);

// One entry per key press that is heard (for the sound).
export const KEYS: number[] = LINES.flatMap((l) =>
  l.p.flatMap((p) => {
    const [a, b] = p.out ?? [p.a, p.b];
    if (a === undefined || b === undefined || b - a < 4) return [];
    const n = Math.min(p.t.trim().length, Math.floor((b - a) / 3.4));
    return Array.from({ length: n }, (_, i) => Math.round(a + ((b - a) * i) / n));
  }),
).sort((x, y) => x - y);
