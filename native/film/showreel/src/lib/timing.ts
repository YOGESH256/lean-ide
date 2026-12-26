// 120 BPM at 60 fps: a beat is 30 frames, a bar 120. The film is 30 bars = 3600 frames.
export const FPS = 60;
export const BEAT = 30;
export const BAR = 120;
export const TOTAL = 3600;
// Frame of a bar (1-based) and a beat in it (1-based, may be a fraction).
export const at = (bar: number, beat = 1) => Math.round((bar - 1) * BAR + (beat - 1) * BEAT);

export const S = {
  file: [0, at(16)], // bars 1-15: one camera, one file
  drop: [at(16), at(20)],
  works: [at(20), at(24)],
  pack: [at(24), at(26)],
  wall: [at(26), at(29)],
  end: [at(29), TOTAL],
} as const;

// Inside a scene, in frames from its start: the looks of the drop, the cuts of "it all works", the wall, the end card.
export const LOOK_AT = [0, 60, 120, 210, 240, 330, 360, 420];
export const WORK = { terminal: 0, typing: 60, outline: 120, problems: 180, output: 270, preview: 300, history: 330, notes: 390, end: 480 };
export const DROPPED = 450; // the dragged Block lands
export const PACK = { from: 28, to: 112, save: 120 }; // a language: the file is typed, then saved
export const SHUFFLES = [30, 60, 90, 120, 150, 180, 210]; // in the wall: the window in the middle changes on the beat
export const WALL = { text: 150, textOut: 210, collapse: 240, shut: 292 };
export const ENDTEXT = 100;
// The hush: the names of the ten looks go past, one step each, and stop at the one that is saved.
export const PICKS = ['Mine', 'Code editor', 'Studio', 'Midnight', 'Amber', 'Console', 'Sea Glass', 'Lava', 'Matrix', 'Greenbar', 'Blueprint'];
export const PICK_AT = [1530, 1545, 1560, 1575, 1590, 1605, 1620, 1635, 1650, 1680];

// Every Cmd+S of the first half. One thing drops at each.
export const SAVE = {
  window: at(2),
  files: at(2, 4),
  terminal: at(3, 3),
  outline: at(5, 2),
  minimap: at(5, 3),
  search: at(5, 4),
  history: at(6),
  preview: at(6, 2),
  look: at(6, 3),
  output: at(6, 4),
  problems: at(7),
  docs: at(7, 2),
  changes: at(7, 3),
  notes: at(7, 4),
  open: at(8),
  sky: at(9, 3),
  stars: at(9, 4),
  panes: at(10, 2),
  ghost: at(10, 4),
  video: at(12),
  drop: at(16),
} as const;
