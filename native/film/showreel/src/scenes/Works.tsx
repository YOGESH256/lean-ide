import React from 'react';
import { AbsoluteFill, Sequence, useCurrentFrame } from 'remotion';
import { Clip, Dust, Flash, Glow, H, Ring, Shot, W } from '../components/Bits';
import { Cam, camAt, Key, Plane, Stage } from '../components/Stage';
import { Caret } from '../components/Code';
import { C, CH, MONO } from '../lib/theme';
import { kick, prog } from '../lib/anim';
import { DROPPED, WORK } from '../lib/timing';

// Bars 20-23. The Blocks at work: real footage, one moment after the other, the camera inside it.
type M = { id: string; clip?: Clip; from: number; to: number };
const ORDER: [string, Clip, keyof typeof WORK][] = [
  ['terminal', 'terminal', 'terminal'], ['editor', 'typing', 'typing'], ['outline', 'outline', 'outline'], ['problems', 'problems', 'problems'],
  ['output', 'output', 'output'], ['preview', 'preview', 'preview'], ['history', 'history', 'history'], ['notes', 'drag', 'notes'],
];
const MOMENTS: M[] = ORDER.map(([id, clip, k], i) => ({ id, clip, from: WORK[k], to: i + 1 < ORDER.length ? WORK[ORDER[i + 1][2]] : WORK.end }));

// a cut on the beat, a snap in, a slow creep
const shot = (from: number, to: number, a: Cam, b: Cam, c: Cam): Key[] => [[from, a], [from + 16, b, 'out'], [to - 1, c, 'linear']];
const CAM: Key[] = [
  ...shot(0, 60, { fx: 640, fy: 470, s: 1.5, ry: 8, rx: 9 }, { fx: 420, fy: 606, s: 2.3, ry: 4, rx: 5 }, { fx: 426, fy: 610, s: 2.42, ry: 0, rx: 3 }),
  ...shot(60, 120, { fx: 560, fy: 440, s: 1.9, ry: -10 }, { fx: 490, fy: 486, s: 3.0, ry: -5 }, { fx: 520, fy: 488, s: 3.1, ry: -2 }),
  ...shot(120, 180, { fx: 700, fy: 340, s: 1.6, ry: -12, rx: 5 }, { fx: 850, fy: 350, s: 2.0, ry: -5, rx: 2 }, { fx: 870, fy: 356, s: 2.08 }),
  [180, { fx: 560, fy: 440, s: 2.2, ry: 9 }],
  [194, { fx: 520, fy: 470, s: 2.95, ry: 4 }, 'out'],
  [216, { fx: 526, fy: 472, s: 3.0, ry: 2 }, 'linear'],
  [234, { fx: 330, fy: 570, s: 2.9, ry: -6, rx: 3 }, 'snap'],
  [269, { fx: 334, fy: 574, s: 3.0, ry: -4, rx: 2 }, 'linear'],
  [270, { fx: 340, fy: 590, s: 2.7, ry: 8, rx: 3 }],
  [282, { fx: 290, fy: 620, s: 3.1, ry: 4, rx: 1 }, 'out'],
  [299, { fx: 292, fy: 620, s: 3.15, ry: 3 }, 'linear'],
  [300, { fx: 930, fy: 300, s: 2.0, ry: -12 }],
  [312, { fx: 1000, fy: 268, s: 2.4, ry: -6 }, 'out'],
  [329, { fx: 1004, fy: 270, s: 2.44, ry: -5 }, 'linear'],
  ...shot(330, 390, { fx: 420, fy: 400, s: 1.9, ry: 13 }, { fx: 316, fy: 392, s: 2.6, ry: 6 }, { fx: 322, fy: 400, s: 2.72, ry: 3 }),
  [390, { fx: 600, fy: 440, s: 1.6, ry: -8, rx: 6 }],
  [406, { fx: 640, fy: 446, s: 1.75, ry: -4, rx: 4 }, 'out'],
  [446, { fx: 740, fy: 320, s: 1.85, ry: 2, rx: 2 }, 'inOut'],
  [479, { fx: 750, fy: 312, s: 1.88, ry: 3, rx: 1 }, 'linear'],
];

export const Works: React.FC = () => {
  const f = useCurrentFrame();
  const m = MOMENTS.find((x) => f >= x.from && f < x.to) ?? MOMENTS[MOMENTS.length - 1];
  const cam = camAt(f, CAM);
  const cuts = MOMENTS.map((x) => x.from);
  cam.s *= 1 + 0.03 * cuts.reduce((s, c) => s + kick(f, c, 12), 0);
  const size = 64;
  const label = `"${m.id}"`;
  const n = Math.min(label.length, Math.floor((f - m.from) / 1.5) + 2);
  return (
    <AbsoluteFill style={{ background: '#04050c' }}>
      <Glow color="#3a2a9a" r={1300} o={0.75} />
      <Stage cam={cam}>
        <Dust seed={9} f={f * 2} n={30} o={0.7} />
        <Ring f={f} at={DROPPED} grow={0.12} />
        {MOMENTS.map((x) => (
          <Sequence key={x.id} from={x.from} durationInFrames={x.to - x.from} layout="none">
            <Plane w={W} h={H}><Shot clip={x.clip} /></Plane>
          </Sequence>
        ))}
      </Stage>
      {cuts.slice(1).map((c) => <Flash key={c} f={f} at={c} o={0.12} color="#8fa6ff" len={9} />)}
      <div style={{ position: 'absolute', left: 0, right: 0, bottom: 0, height: 300, background: 'linear-gradient(180deg, transparent, rgba(2,3,8,0.9) 62%)', opacity: prog(f, 0, 14) }} />
      <div style={{ position: 'absolute', left: 110, top: 922, fontFamily: MONO, fontSize: size, color: C.string, whiteSpace: 'pre' }}>
        {label.slice(0, n)}
        <span style={{ position: 'absolute', left: n * size * CH, top: 0 }}><Caret size={size} on /></span>
      </div>
    </AbsoluteFill>
  );
};
