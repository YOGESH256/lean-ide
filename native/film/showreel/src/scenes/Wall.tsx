import React from 'react';
import { AbsoluteFill, Sequence, useCurrentFrame } from 'remotion';
import { Clip, Dust, Flash, Glow, H, Shot, Still, W } from '../components/Bits';
import { camAt, Key, Plane, Stage } from '../components/Stage';
import { Typed } from '../components/Code';
import { C, MONO } from '../lib/theme';
import { SHUFFLES, WALL } from '../lib/timing';
import { SqlWindow } from './Pack';
import { EASE, kick, lerp, prog, rng } from '../lib/anim';

// Bars 26-28. The window we were in is one of many. Then all of them go back into what they are: one file.
const COLS = 7;
const ROWS = 5;
const GX = W + 150;
const GY = H + 190;
// [picture, the file it is]. The shuffled ones are the person's own file.
const ALL: [Still, string][] = [
  ['shuffle1', 'mine'], ['blueprint', 'blueprint'], ['matrix', 'matrix'], ['lava', 'lava'], ['seaglass', 'sea-glass'], ['greenbar', 'greenbar'], ['midnight', 'midnight'],
  ['amber', 'amber'], ['studio', 'studio'], ['console', 'console'], ['codeeditor', 'default'], ['mine', 'mine'], ['shuffle2', 'yours'], ['shuffle3', 'yours'],
];
// rows of the wall, by index into ALL; the middle one is where we come from
const PLAN = [
  [3, 8, 5, 6, 1, 7, 2],
  [6, 1, 12, 2, 4, 3, 10],
  [4, 9, 3, 0, 1, 11, 8],
  [2, 5, 6, 5, 7, 4, 13],
  [7, 13, 4, 9, 3, 2, 6],
];
const LIVE: Partial<Record<Still, Clip>> = { matrix: 'matrix', lava: 'lava', midnight: 'midnight' };
const CAM: Key[] = [
  [0, { fx: W / 2, fy: H / 2, s: 1.36, ry: -2, rx: 1 }],
  [54, { fx: W / 2 + 60, fy: H / 2, s: 0.4, ry: -20, rx: 8, rz: -2 }, 'out'],
  [150, { fx: W / 2 - 40, fy: H / 2, s: 0.35, ry: 14, rx: 6, rz: 1 }, 'inOut'],
  [236, { fx: W / 2, fy: H / 2, s: 0.3, ry: 20, rx: 10, rz: 2 }, 'linear'],
  [300, { fx: W / 2, fy: H / 2, s: 0.34, ry: 0, rx: 0 }, 'inOut'],
];
const IN = WALL.collapse;
const SHUT = WALL.shut;

export const Wall: React.FC = () => {
  const f = useCurrentFrame();
  const cam = camAt(f, CAM);
  const gone = prog(f, SHUT - 8, SHUT + 4, 'linear');
  return (
    <AbsoluteFill style={{ background: '#020309' }}>
      <Glow color="#3350c8" r={1300} o={0.3 * (1 - gone)} />
      <Stage cam={cam} persp={1500}>
        <Dust seed={21} f={f * 2} n={60} spread={2.4} o={1 - gone} />
        {PLAN.flatMap((row, y) =>
          row.map((k, x) => {
            const flips = SHUFFLES.filter((s) => f >= s).length;
            const [still, file]: [Still, string] = x === 3 && y === 2 && flips ? [(['shuffle1', 'shuffle2', 'shuffle3'] as const)[(flips - 1) % 3], 'mine'] : ALL[k];
            const cx = x - (COLS - 1) / 2;
            const cy = y - (ROWS - 1) / 2;
            const mid = cx === 0 && cy === 0;
            const d = Math.hypot(cx, cy);
            const r = rng(y * 10 + x + 3);
            const show = mid ? 1 : prog(f, d * 3, d * 3 + 18);
            // a wave of light goes out through the wall on every beat
            const wave = [30, 60, 90, 120, 150, 180, 210].reduce((s, b) => s + kick(f, b + d * 5, 18), 0);
            const start = IN + (3.6 - Math.min(3.6, d)) * 5 * 0.6 + r() * 6;
            const c = EASE.in(Math.min(1, Math.max(0, (f - start) / (SHUT - start))));
            const ang = c * 1.5;
            const px = cx * GX * (1 - c);
            const py = cy * GY * (1 - c);
            const X = px * Math.cos(ang) - py * Math.sin(ang);
            const Y = px * Math.sin(ang) + py * Math.cos(ang);
            const Z = -Math.abs(cx) * Math.abs(cx) * -110 * (1 - c) + wave * 60 * (1 - c) - (1 - show) * 2200;
            const near = Math.abs(cx) <= 1 && Math.abs(cy) <= 1;
            const clip = near ? LIVE[still] : undefined;
            return (
              <Plane
                key={`${x}-${y}`}
                w={W} h={H} k={mid && f < 40 ? 2 : 1}
                style={{ opacity: Math.min(1, show * 1.4) * (1 - gone) }}
                tf={`translate3d(${X}px,${Y}px,${Z}px) rotateY(${-cx * 13 * (1 - c)}deg) rotateZ(${c * 70 * (cx >= 0 ? 1 : -1)}deg) scale(${lerp(1, 0.03, c)})`}
              >
                {mid && f < SHUFFLES[0] ? <SqlWindow f={999} /> : mid || near ? <Shot still={still} style={{ filter: `brightness(${1.06 + wave * 0.5})` }} /> : <Shot thumb={still} style={{ filter: `brightness(${1.06 + wave * 0.5})` }} />}
                {clip ? <Sequence from={0} durationInFrames={290} layout="none"><Shot clip={clip} rate={clip === 'midnight' ? 0.33 : 0.28} /></Sequence> : null}
                <div style={{ position: 'absolute', left: 6, top: H + 22, fontFamily: MONO, fontSize: 40, color: '#c4cde0', opacity: prog(f, 20, 40) * (1 - c * 3 > 0 ? 1 - c * 3 : 0) }}>{file ? `${file}.json` : ''}</div>
              </Plane>
            );
          }),
        )}
      </Stage>
      <div style={{ position: 'absolute', inset: 0, background: 'radial-gradient(60% 34% at 50% 50%, rgba(0,0,0,0.78), transparent)', opacity: prog(f, WALL.text - 8, WALL.text + 16, 'inOut') * (1 - prog(f, WALL.textOut, WALL.textOut + 16, 'inOut')) }} />
      <div style={{ position: 'absolute', left: 0, right: 0, top: 482, display: 'flex', justifyContent: 'center', opacity: 1 - prog(f, WALL.textOut, WALL.textOut + 14, 'in') }}>
        <Typed text="One file each." f={f} from={WALL.text} per={2} size={92} />
      </div>
      <Spark f={f} />
      <div style={{ position: 'absolute', left: 0, right: 0, top: 482, display: 'flex', justifyContent: 'center', opacity: 1 - prog(f, 348, 358, 'in') }}>
        <Typed text="yours.json" f={f} from={SHUT} per={2.4} size={92} color={C.string} />
      </div>
      <Flash f={f} at={SHUT - 2} o={0.35} color="#cfdcff" len={14} />
    </AbsoluteFill>
  );
};

const Spark: React.FC<{ f: number }> = ({ f }) => {
  const a = prog(f, 262, SHUT, 'in') * (1 - prog(f, SHUT, SHUT + 22));
  return a < 0.01 ? null : <Glow color="#dfe8ff" r={60 + a * 420} o={a} />;
};
