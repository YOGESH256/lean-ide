import { at, DROPPED, ENDTEXT, LOOK_AT, PACK, PICK_AT, S, SAVE, SHUFFLES, WALL, WORK } from './timing';
import { KEYS } from './script';

// Every effect and the frame it must hit. scripts/mix.py reads this list; it knows where the peak sits inside each file.
export type Cue = [frame: number, file: string, db: number];
const typed = (from: number, n: number, per: number) => Array.from({ length: Math.max(1, Math.floor((n * per) / 4)) }, (_, i) => Math.round(from + i * 4));
const W = S.works[0];
const LABELS: [number, number][] = [[WORK.terminal, 10], [WORK.typing, 8], [WORK.outline, 9], [WORK.problems, 10], [WORK.output, 8], [WORK.preview, 9], [WORK.history, 9], [WORK.notes, 7]];
const P = S.pack[0];
const KEYED = [
  ...KEYS,
  ...typed(at(4) - 4, 4, 4.5), ...typed(at(4) + 27, 33, 1.2), ...typed(at(14, 2), 23, 1.8),
  ...LABELS.flatMap(([m, n]) => typed(W + m, n, 1.5)),
  ...typed(P + PACK.from, PACK.to - PACK.from, 1), ...typed(P + PACK.save + 8, 5, 1.6),
  ...typed(S.wall[0] + WALL.text, 14, 2), ...typed(S.wall[0] + WALL.shut, 10, 2.4), ...typed(S.end[0] + ENDTEXT, 51, 0.7),
].sort((a, b) => a - b).filter((k, i, a) => i === 0 || k - a[i - 1] >= 2);
const keyDb = (k: number) => (k < at(5) ? -8 : k >= at(13) && k < at(16) ? -8 : k >= S.end[0] ? -12 : -7);

export const CUES: Cue[] = [
  ...KEYED.map((k, i): Cue => [k, `key_${1 + ((i * 5 + (i % 3)) % 6)}`, keyDb(k)]),
  ...Object.values(SAVE).map((s): Cue => [s, 'cmd_s', s < at(5) ? -3 : -1]),
  [SAVE.window, 'whoosh_out', -9], [SAVE.window, 'drop_small', -7],
  [SAVE.files + 6, 'drop_small', -5], [SAVE.terminal + 6, 'drop_small', -5],
  ...(['outline', 'minimap', 'search', 'history', 'preview', 'look', 'output', 'problems', 'docs', 'changes', 'notes', 'open'] as const).map((k): Cue => [SAVE[k] + 3, 'drop_small', -7]),
  [SAVE.open + 16, 'whoosh_in', -10],
  [SAVE.sky, 'drop_big', -12], [SAVE.stars, 'sparkle', -9], [SAVE.panes, 'drop_small', -5], [SAVE.ghost, 'sparkle', -12], [SAVE.ghost + 6, 'drop_small', -8], [SAVE.video, 'drop_big', -11],
  // snap zooms
  ...[SAVE.files - 46, SAVE.terminal - 40, at(5) + 8, at(9) + 8, SAVE.panes - 34, SAVE.ghost - 16, SAVE.video - 58, at(13) + 22].map((x): Cue => [x, 'whoosh_in', -12]),
  // the names of the looks, going past
  ...PICK_AT.map((p, i): Cue => [p, `key_${1 + ((i * 5) % 6)}`, -5]), [PICK_AT[9] + 2, 'drop_small', -9],
  // the drop
  ...LOOK_AT.flatMap((l): Cue[] => [[S.drop[0] + l, 'cmd_s', 0], [S.drop[0] + l, 'drop_big', -9], ...(l ? [[S.drop[0] + l, 'whoosh_in', -7] as Cue] : [])]),
  // it all works
  ...Object.values(WORK).filter((x) => x > 0 && x < WORK.end).map((x): Cue => [W + x, 'whoosh_out', -9]),
  [W + 226, 'whoosh_in', -11], [W + DROPPED, 'drop_small', -4],
  // a language: typed, saved, and the other file lights up
  [P, 'whoosh_out', -9], [P + 44, 'whoosh_in', -12], [P + PACK.save, 'cmd_s', 0], [P + PACK.save, 'drop_big', -10], [P + PACK.save + 2, 'sparkle', -6],
  // the wall, and home
  [S.wall[0] + 6, 'whoosh_out', -6], ...SHUFFLES.map((x): Cue => [S.wall[0] + x, 'drop_small', -10]), [S.wall[0] + WALL.shut, 'whoosh_in', -5], [S.wall[0] + WALL.shut, 'drop_small', -4],
  [S.end[0] + 62, 'sparkle', -13],
];
