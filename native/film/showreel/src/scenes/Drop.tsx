import React from 'react';
import { AbsoluteFill, Sequence, useCurrentFrame } from 'remotion';
import { Clip, Dust, Flash, Glow, H, Keys, Ring, Shot, Still, W } from '../components/Bits';
import { Plane, Stage } from '../components/Stage';
import { Caret } from '../components/Code';
import { CH } from '../lib/theme';
import { kick, lerp, prog, rng } from '../lib/anim';
import { at, LOOK_AT } from '../lib/timing';

// Bars 16-19. Every save is another file, so another editor. The camera falls through them, one behind the other.
type Look = { name: string; still: Still; clip?: Clip; from: number; font: string; color: string; glow: string; fx?: number; fy?: number; punch?: number };
const T0 = at(16);
export const LOOKS: Look[] = [
  { name: 'Blueprint', still: 'blueprint', from: LOOK_AT[0], font: '"Andale Mono", Menlo', color: '#ffd84d', glow: '#1f56b4', punch: 0.16, fx: 520, fy: 250 },
  { name: 'Greenbar', still: 'greenbar', from: LOOK_AT[1], font: 'Courier, monospace', color: '#8fd39c', glow: '#5b7a66', punch: 0.2, fx: 560, fy: 300 },
  { name: 'Matrix', still: 'matrix', clip: 'matrix', from: LOOK_AT[2], font: 'Monaco, Menlo', color: '#3dff7f', glow: '#0c7a35', punch: 0.5, fx: 640, fy: 400 },
  { name: 'Amber', still: 'amber', from: LOOK_AT[3], font: 'Monaco, Menlo', color: '#ffb000', glow: '#8a5a00', punch: 0.12, fx: 560, fy: 260 },
  { name: 'Lava', still: 'lava', clip: 'lava', from: LOOK_AT[4], font: 'Menlo', color: '#ff8a5c', glow: '#b8321a', punch: 0.4, fx: 880, fy: 380 },
  { name: 'Midnight', still: 'midnight', clip: 'midnight', from: LOOK_AT[5], font: 'Menlo', color: '#ffd866', glow: '#2c2f9a', punch: 0.12, fx: 700, fy: 300 },
  { name: 'Sea Glass', still: 'seaglass', from: LOOK_AT[6], font: 'Menlo', color: '#5fc9bd', glow: '#5fb8ae', punch: 0.14, fx: 560, fy: 260 },
  { name: 'Mine', still: 'mine', clip: 'mine', from: LOOK_AT[7], font: 'Monaco, Menlo', color: '#7f9dff', glow: '#4a32c0', punch: 0.1 },
];
const END = 480;
const FALL = 13; // frames a window takes to pass the camera

export const Drop: React.FC = () => {
  const f = useCurrentFrame();
  const cur = LOOKS.reduce((a, l, i) => (f >= l.from ? i : a), 0);
  const L = LOOKS[cur];
  const next = LOOKS[cur + 1]?.from ?? END;
  const r = rng(cur + 11);
  const tilt = [(r() - 0.5) * 16, (r() - 0.5) * 26, (r() - 0.5) * 9];
  const beats = Array.from({ length: 16 }, (_, i) => i * 30);
  const beat = beats.reduce((s, b) => s + kick(f, b, 14), 0);

  return (
    <AbsoluteFill style={{ background: '#000' }}>
      <Glow color={L.glow} r={1250} o={0.55 + 0.4 * kick(f, L.from, 26)} />
      <Stage cam={{ fx: W / 2, fy: H / 2, s: 1.22, rx: 0, ry: 0, rz: 0, cx: 960, cy: 496 }}>
        <Tunnel f={f} color={L.color} />
        {LOOKS.map((l, i) => {
          const end = LOOKS[i + 1]?.from ?? END + 60;
          if (f < l.from - 16 || f > end + FALL) return null;
          const last = i === LOOKS.length - 1;
          // arrives out of the depth, holds and drifts, then passes the camera
          const inn = i === 0 ? 0.35 + 0.65 * prog(f, 0, 18) : prog(f, l.from - 14, l.from + 14);
          const hold = prog(f, l.from, end, 'linear');
          const out = last ? 0 : prog(f, end - 7, end + FALL, 'inOut'); // it swings open like a door, and the next one is behind it
          const z = lerp(i === 0 ? -420 : -5200, 0, inn) + hold * 60 + out * 420;
          const long = end - l.from > 60;
          const mid = long ? prog(f, l.from + 60, l.from + 78) : 0; // a second snap in the long ones
          const s = 1 + (l.punch ?? 0) * (long ? 0.18 * hold + 0.9 * mid : hold) + 0.05 * beat;
          const k = 1 - inn;
          const R = rng(i + 11);
          const t = [(R() - 0.5) * 16, (R() - 0.5) * 26, (R() - 0.5) * 9];
          const fx = l.fx ?? W / 2;
          const fy = l.fy ?? H / 2;
          const o = Math.min(1, inn * 3) * (1 - prog(f, end + 7, end + FALL, 'linear'));
          const side = i % 2 ? 1 : -1;
          return (
            <Plane
              key={l.name}
              w={W} h={H} z={z} k={2} ox={fx} oy={fy} style={{ opacity: o }}
              tf={`translateX(${side * out * 760}px) rotateY(${side * out * 104}deg) rotateX(${t[0] * k * 3 + t[0] * 0.35 * (1 - hold)}deg) rotateY(${t[1] * k * 3 + t[1] * 0.45 * (0.6 - hold)}deg) rotateZ(${t[2] * k * 4 + out * 12 + (Math.floor(f / 30) % 2 ? 0.7 : -0.7) * beat}deg) scale(${s})`}
            >
              <Ring f={f} at={l.from} color={l.color} grow={0.55} n={3} w={2.4} />
              <Shot still={l.still} />
              {l.clip ? (
                <Sequence from={l.from - 14} durationInFrames={end - l.from + 14 + FALL} layout="none">
                  <Shot clip={l.clip} rate={{ matrix: 0.68, lava: 0.68, midnight: 0.9, mine: 0.75 }[l.clip as 'matrix']} />
                </Sequence>
              ) : null}
            </Plane>
          );
        })}
        <Dust seed={cur + 40} f={f * 6} color={L.color} n={40} o={0.9} />
      </Stage>
      <Flash f={f} at={0} o={0.42} len={12} color="#bcd2ff" />
      {LOOKS.slice(1).map((l) => <Flash key={l.name} f={f} at={l.from} o={0.22} color={l.color} />)}
      <Name f={f} l={L} next={next} />
      <Keys f={f + T0} saves={LOOKS.map((l) => l.from + T0)} x={1648} y={934} color={L.color} />
      <div style={{ display: 'none' }}>{tilt.join()}</div>
    </AbsoluteFill>
  );
};

// The second line of each file, in that look's own letters.
const Name: React.FC<{ f: number; l: Look; next: number }> = ({ f, l }) => {
  const size = 50;
  const n = Math.min(l.name.length, Math.max(1, Math.floor((f - l.from + 8) / 1.6)));
  return (
    <>
      <div style={{ position: 'absolute', left: 0, right: 0, bottom: 0, height: 260, background: 'linear-gradient(180deg, transparent, rgba(0,0,0,0.85) 60%)' }} />
      <div style={{ position: 'absolute', left: 110, top: 944, fontFamily: l.font, fontSize: size, whiteSpace: 'pre', color: '#dfe6ee' }}>
        <span style={{ opacity: 0.55 }}>"name": </span>
        <span style={{ color: l.color }}>"{l.name.slice(0, n)}</span>
        <Caret size={size * 0.9} on color={l.color} />
        <span style={{ color: l.color }}>"</span>
      </div>
      <div style={{ width: CH }} />
    </>
  );
};

// Window frames, empty, rushing past: the walls of the fall.
const Tunnel: React.FC<{ f: number; color: string }> = ({ f, color }) => (
  <>
    {Array.from({ length: 9 }, (_, i) => {
      const span = 7200;
      const fall = f * 26 + beatPush(f) * 700;
      const z = (((i * (span / 9) + fall) % span) + span) % span - span + 1000;
      const a = Math.min(1, (z + span - 1000) / 2600) * (z > 300 ? Math.max(0, 1 - (z - 300) / 600) : 1);
      return <div key={i} style={{ position: 'absolute', left: -260, top: -170, width: W + 520, height: H + 340, borderRadius: 26, border: `2px solid ${color}`, opacity: a * 0.32, transform: `translateZ(${z}px) rotateZ(${(z / span) * 14}deg)` }} />;
    })}
  </>
);
const beatPush = (f: number) => Math.floor(f / 30) + prog(f % 30, 0, 22);
