import React from 'react';
import { AbsoluteFill, Img, interpolate, OffthreadVideo, Sequence, staticFile, useCurrentFrame } from 'remotion';
import { Cam, camAt, Key, Plane, Stage } from '../components/Stage';
import { Caret, Json, Typed } from '../components/Code';
import { Dust, Flash, Ghost, Glow, H, Keys, Ring, Stars, Still, W } from '../components/Bits';
import { C, CH, MONO, UI } from '../lib/theme';
import { clamp, kick, lerp, prog, rng, sp } from '../lib/anim';
import { fileAt } from '../lib/script';
import { at, PICK_AT, PICKS, SAVE } from '../lib/timing';
import sources from '../lib/sources.json';

// Bars 1-15. One window, one file, one camera that never cuts: the file is typed, and every save drops something in.
const FS = 13;
const LH = 21;
const CW = FS * CH;
const HERO: Cam = { fx: W / 2, fy: H / 2, s: 1.2 };

// line centre in window points, once the panes are there (bare look: 95.5 is the top of the first line)
const bareY = (n: number) => 95.5 + (n - 0.5) * LH;
const glassY = (n: number) => 114 + (n - 0.5) * LH;

const CAM: Key[] = [
  // the cold open: one line of the file, as big as the frame
  [0, { fx: 187, fy: bareY(5), s: 9.0 }],
  [SAVE.window - 2, { fx: 190, fy: bareY(5), s: 8.6 }, 'linear'],
  [SAVE.window + 26, { ...HERO, ry: -9, rx: 5 }, 'out'],
  [SAVE.window + 32, { ...HERO, ry: -8, rx: 4.5 }, 'linear'],
  [SAVE.files - 40, { fx: 238, fy: bareY(5), s: 6.1 }, 'snap'],
  [SAVE.files - 2, { fx: 242, fy: bareY(5), s: 5.9 }, 'linear'],
  [SAVE.files + 26, { ...HERO, ry: 11, rx: 4 }, 'out'],
  [SAVE.files + 34, { ...HERO, ry: 10, rx: 4 }, 'linear'],
  [SAVE.terminal - 34, { fx: 432, fy: bareY(8), s: 5.7 }, 'snap'],
  [SAVE.terminal - 2, { fx: 436, fy: bareY(8), s: 5.5 }, 'linear'],
  [SAVE.terminal + 28, { ...HERO, s: 1.16, rx: 9 }, 'out'],
  // title: the window sinks back
  [at(4) - 8, { ...HERO, s: 1.12, rx: 9 }, 'linear'],
  [at(4) + 34, { ...HERO, s: 0.74, rx: 16, ry: -14 }, 'inOut'],
  [at(5) - 10, { ...HERO, s: 0.71, rx: 17, ry: -18 }, 'linear'],
  // Blocks: round the open window
  [at(5) + 22, { ...HERO, s: 1.06, rx: 13, ry: -33, cy: 440 }, 'out'],
  [at(6), { ...HERO, s: 1.08, rx: 12, ry: -24, cy: 440 }, 'linear'],
  [at(6, 3), { ...HERO, s: 1.02, rx: 16, ry: 16, cy: 440 }, 'inOut'],
  [at(7), { ...HERO, s: 0.98, rx: 24, ry: 24, cy: 410 }, 'inOut'],
  [at(7, 4), { ...HERO, s: 0.98, rx: 34, ry: 6, cy: 385 }, 'linear'],
  [SAVE.open, { ...HERO, s: 0.99, rx: 32, ry: -4, cy: 390 }, 'linear'],
  [SAVE.open + 30, { ...HERO, s: 1.13, cy: 488 }, 'out'],
  [at(9) - 6, { ...HERO, s: 1.16, cy: 488 }, 'linear'],
  // the look
  [at(9) + 16, { fx: 440, fy: bareY(15), s: 4.3 }, 'snap'],
  [SAVE.sky - 2, { fx: 446, fy: bareY(15), s: 4.2 }, 'linear'],
  [SAVE.sky + 22, { fx: 560, fy: 395, s: 2.0, ry: -6, rx: 3 }, 'out'],
  [SAVE.stars - 2, { fx: 560, fy: 396, s: 2.0, ry: -5, rx: 3 }, 'linear'],
  [SAVE.stars + 14, { fx: 580, fy: 392, s: 1.8, ry: -3, rx: 3 }, 'out'],
  [SAVE.panes - 28, { fx: 552, fy: bareY(17), s: 3.05 }, 'snap'],
  [SAVE.panes - 2, { fx: 556, fy: bareY(17), s: 3.0 }, 'linear'],
  [SAVE.panes + 22, { fx: 660, fy: 390, s: 1.5, ry: 8, rx: 5 }, 'out'],
  [SAVE.ghost - 30, { fx: 656, fy: 393, s: 1.52, ry: 7, rx: 5 }, 'linear'],
  [SAVE.ghost - 12, { fx: 570, fy: glassY(18), s: 3.1 }, 'snap'],
  [SAVE.ghost - 2, { fx: 574, fy: glassY(18), s: 3.05 }, 'linear'],
  [SAVE.ghost + 22, { fx: 880, fy: 596, s: 2.5, ry: 5 }, 'out'],
  [SAVE.video - 74, { fx: 866, fy: 598, s: 2.6, ry: 2 }, 'linear'],
  [SAVE.video - 52, { fx: 616, fy: glassY(19), s: 2.85 }, 'snap'],
  [SAVE.video - 2, { fx: 622, fy: glassY(19) + 3, s: 2.8 }, 'linear'],
  [SAVE.video + 30, { ...HERO, s: 1.2, cy: 520, rx: 7, ry: -8 }, 'out'],
  [at(13) - 14, { ...HERO, s: 1.26, cy: 540, rx: 5, ry: 4 }, 'soft'],
  // hush: into line two
  [at(13) + 34, { fx: 372, fy: glassY(2), s: 7.6 }, 'snap'],
  [SAVE.drop, { fx: 380, fy: glassY(2), s: 9.2 }, 'linear'],
];

type Rect = [number, number, number, number];
const mix = (a: Rect, b: Rect, t: number): Rect => [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t), lerp(a[3], b[3], t)];
const BARE: Record<string, Rect> = { left: [0, 35, 200, 510], right: [1017, 35, 250, 510], map: [1268, 35, 84, 510], bottom: [0, 545, 1352, 190] };
const GLASS: Record<string, Rect> = { left: [13, 49, 198, 472], right: [995, 49, 248, 472], map: [1257, 49, 82, 472], bottom: [13, 535, 1326, 188] };

const Pic: React.FC<{ still: Still; from: Rect; o: number }> = ({ still, from, o }) =>
  o <= 0.002 ? null : (
    <div style={{ position: 'absolute', left: 0, top: 0, width: from[2], height: from[3], overflow: 'hidden', opacity: o }}>
      <Img src={staticFile(`stills/${still}.png`)} style={{ position: 'absolute', left: -from[0], top: -from[1], width: W, height: H, maxWidth: 'none' }} />
    </div>
  );

type Side = 'left' | 'right' | 'map' | 'bottom';
type CardId = keyof typeof sources.blocks;
const CARDS: [CardId, Side, number][] = [
  ['outline', 'right', 0],
  ['minimap', 'map', 0],
  ['search', 'left', 0],
  ['history', 'left', 1],
  ['preview', 'right', 1],
  ['look', 'right', 2],
  ['output', 'bottom', 0],
  ['problems', 'bottom', 1],
  ['docs', 'bottom', 2],
  ['changes', 'bottom', 3],
  ['notes', 'bottom', 4],
  ['open', 'bottom', 5],
];
const FROM: Record<Side, string> = {
  left: 'translate3d(-900px,-160px,900px) rotateY(95deg) rotateZ(-14deg)',
  right: 'translate3d(900px,-220px,900px) rotateY(-95deg) rotateZ(14deg)',
  map: 'translate3d(700px,-420px,900px) rotateY(-120deg) rotateX(40deg)',
  bottom: 'translate3d(60px,560px,1000px) rotateX(96deg) rotateZ(6deg)',
};
// a pane that has just arrived glows until it has docked
const hot = (f: number, save: number) => (f < save + 12 ? 1 : kick(f, save + 12, 40));
const parse = (s: string) => {
  const m = [...s.matchAll(/-?\d+(?:\.\d+)?(?=px|deg)/g)].map((x) => Number(x[0]));
  const k = [...s.matchAll(/rotate([XYZ])/g)].map((x) => x[1]);
  return { t: m.slice(0, 3), r: k.map((a, i) => [a, m[3 + i]] as const) };
};
const fly = (side: Side, q: number) => {
  const { t, r } = parse(FROM[side]);
  return `translate3d(${t.map((v, i) => `${v * (i === 2 ? Math.max(0, q) : q)}px`).join(',')}) ${r.map(([a, d]) => `rotate${a}(${d * q}deg)`).join(' ')}`;
};

export const FileWorld: React.FC = () => {
  const f = useCurrentFrame();
  const lines = fileAt(f);
  const saves = Object.values(SAVE) as number[];

  // ---- state of the window ----
  const pF = sp(f, SAVE.files + 1, { stiffness: 105 });
  const pT = sp(f, SAVE.terminal + 1, { stiffness: 105 });
  const pO = sp(f, SAVE.outline - 2, { damping: 18 });
  const pM = sp(f, SAVE.minimap - 2, { damping: 18 });
  const g = sp(f, SAVE.panes - 1, { damping: 13, stiffness: 130 });
  const sky = prog(f, SAVE.sky, SAVE.sky + 16);
  const stars = prog(f, SAVE.stars, SAVE.stars + 20);
  const ghost = sp(f, SAVE.ghost, { damping: 10 });
  const video = prog(f, SAVE.video, SAVE.video + 14);
  const open = interpolate(f, [at(5), at(5) + 26, SAVE.open, SAVE.open + 20], [0, 1, 1, 0], clamp); // how far the Blocks stand apart
  const e = open * open * (3 - 2 * open);

  const born = f < SAVE.window ? 0 : prog(f, SAVE.window, SAVE.window + 8);
  const title = prog(f, at(4) - 6, at(4) + 20, 'inOut') * (1 - prog(f, at(5) - 6, at(5) + 14, 'inOut'));
  const hush = prog(f, at(13) + 2, at(13) + 44, 'inOut');
  const win = born * (1 - 0.8 * title) * (1 - hush);
  const codeO = (1 - 0.86 * title);

  // a save knocks the camera back a little
  const cam = camAt(f, CAM);
  const knock = saves.reduce((s, x) => s + kick(f, x, 14), 0);
  const inAct2 = f >= at(5) && f < at(8) + 30;
  cam.s *= 1 - (inAct2 ? 0.035 : 0.012) * knock;
  cam.rx += (inAct2 ? 2.2 : 0) * knock;

  // ---- geometry ----
  const bottomY = lerp(735, 545, pT);
  const rBare: Rect = [201 * pF, 35, 1352 - 201 * pF - 252 * pO - 84 * pM, bottomY - 35];
  const ed = mix(rBare, [225, 49, 756, 472], g);
  const ox = ed[0] + lerp(55.7, 61, g);
  const oy = lerp(95.5, 114, g);
  const rad = 14 * g;
  const edge = `inset 0 0 0 1px rgba(190,200,255,${0.075 * g})`;

  const pane = (side: Side, early: Still | null, earlyUntil: number, z: number, o: number, tf: string, body?: React.ReactNode) => {
    const r = mix(BARE[side], GLASS[side], g);
    const h = side === 'bottom' ? r[3] : lerp(bottomY - 35, 472, g);
    const first = early && f < earlyUntil;
    const lit = side === 'left' ? hot(f, SAVE.files) : side === 'bottom' ? hot(f, SAVE.terminal) : 0;
    return (
      <Plane x={r[0]} y={r[1]} w={r[2]} h={h} z={z} tf={tf} k={side === 'bottom' ? 3 : 2} style={{ opacity: o }} inner={{ overflow: 'hidden', borderRadius: rad, background: side === 'bottom' ? C.ground : C.bar }}>
        {side === 'bottom' ? (
          <TermPane g={g} sky={sky} one={Boolean(first)} on={f % 60 < 36} />
        ) : (
          <>
            <Pic still={first ? early : 'bare'} from={BARE[side]} o={1} />
            <Pic still="sky" from={BARE[side]} o={sky} />
            <Pic still="glass" from={GLASS[side]} o={Math.min(1, g * 1.4)} />
          </>
        )}
        {body}
        <div style={{ position: 'absolute', inset: 0, background: C.accent, opacity: 0.42 * lit, boxShadow: `inset 0 0 0 1.5px rgba(150,180,255,${lit})` }} />
        <div style={{ position: 'absolute', inset: 0, borderRadius: rad, boxShadow: `${edge}, inset 0 0 0 0.6px rgba(255,255,255,${0.06 * (1 - g)})` }} />
      </Plane>
    );
  };
  const qF = 1 - pF;
  const qT = 1 - pT;

  // sparks around the caret, once the file says "typing_sparks"
  const live = lines.find((l) => l.caret !== null);
  const focus = f < SAVE.window ? 'editor' : null;

  return (
    <AbsoluteFill style={{ background: '#000' }}>
      <Glow color="rgba(62,96,205,0.72)" o={born * (1 - hush) * (1 - sky)} />
      <Glow color="rgba(76,50,190,0.42)" o={sky * (1 - hush)} />
      <Stage cam={cam}>
        <Dust seed={3} f={f} o={born * (1 - hush) * 0.8} />
        {saves.filter((x) => x !== SAVE.drop && x !== SAVE.window).map((x) => <Ring key={x} f={f} at={x} grow={inAct2 ? 0.2 : 0.14} n={inAct2 ? 1 : 2} w={1.4} />)}
        <Ring f={f} at={SAVE.window} grow={0.5} n={3} />

        {/* the window's ground */}
        <Plane w={W} h={H} style={{ opacity: win }} inner={{ borderRadius: 11, overflow: 'hidden', background: C.ground }}>
          <div style={{ position: 'absolute', inset: 0, background: 'linear-gradient(180deg,#1b1440,#070b1f)', opacity: sky }} />
          <Pic still={f < SAVE.search ? 'bare_ft' : 'bare'} from={[0, 0, 1352, 35]} o={1} />
          <Pic still="sky" from={[0, 0, 1352, 35]} o={sky} />
          <div style={{ position: 'absolute', left: 0, top: 735 }}>
            <Pic still={f < SAVE.search ? 'bare_ft' : 'bare'} from={[0, 735, 1352, 25]} o={1} />
            <Pic still="sky" from={[0, 735, 1352, 25]} o={sky} />
          </div>
          <div style={{ position: 'absolute', inset: 0, borderRadius: 11, boxShadow: 'inset 0 0 0 1px rgba(255,255,255,0.13)' }} />
        </Plane>

        {/* the editor Block: drawn, so that the text stays sharp at any zoom */}
        <Plane x={ed[0]} y={ed[1]} w={ed[2]} h={ed[3]} z={1 + 10 * e} k={2} style={{ opacity: win }} inner={{ borderRadius: rad, overflow: 'hidden', boxShadow: edge }}>
          <div style={{ position: 'absolute', inset: 0, background: C.ground, opacity: 1 - sky }} />
          <div style={{ position: 'absolute', inset: 0, background: 'linear-gradient(180deg,#151229,#10121f)', opacity: Math.min(1, g) }} />
          <div style={{ position: 'absolute', left: 0, right: 0, top: 0, height: 60, background: C.bar, opacity: 1 - sky }} />
          <div style={{ position: 'absolute', left: 0, right: 0, top: lerp(26, 31, g), height: 1, background: 'rgba(255,255,255,0.05)' }} />
          <div style={{ position: 'absolute', left: 0, right: 0, top: lerp(60, 64, g), height: 1, background: 'rgba(255,255,255,0.05)' }} />
          <div style={{ position: 'absolute', left: lerp(12, 21, g), top: lerp(4.5, 9.5, g), font: `500 11.3px ${UI}`, color: C.text, lineHeight: '16px' }}>Editor</div>
          <div style={{ position: 'absolute', left: lerp(0, 9, g), top: lerp(27, 35, g), width: lerp(96, 95, g), height: lerp(33, 24, g), borderRadius: 12 * g, background: g > 0.2 ? 'rgba(255,255,255,0.075)' : sky > 0.5 ? 'rgba(255,255,255,0.06)' : C.ground }} />
          <div style={{ position: 'absolute', left: lerp(12, 21, g), top: lerp(35, 38.5, g), font: `400 12.4px ${UI}`, color: C.text, lineHeight: '17px' }}>mine.json&nbsp;&nbsp;<span style={{ color: C.dim }}>×</span></div>
        </Plane>

        {/* Blocks */}
        {f >= SAVE.files - 3 ? pane('left', 'bare_ft', SAVE.search, 2 + 14 * e, win, `translate3d(${-520 * qF}px,0,${420 * Math.max(0, qF)}px) rotateY(${78 * Math.max(0, qF)}deg)`) : null}
        {f >= SAVE.terminal - 3
          ? pane('bottom', 'bare_ft', SAVE.output, 2 + 14 * e, win, `translate3d(0,${330 * qT}px,${420 * Math.max(0, qT)}px) rotateX(${74 * Math.max(0, qT)}deg)`,
              f >= SAVE.video ? (
                <div style={{ position: 'absolute', left: 0, top: 0, width: 1326, height: 188, opacity: video }}>
                  <Sequence from={SAVE.video} durationInFrames={230} layout="none">
                    <OffthreadVideo muted src={staticFile('clips/waves.mp4')} style={{ width: 1326, height: 188, display: 'block' }} />
                  </Sequence>
                </div>
              ) : null)
          : null}
        {f >= SAVE.outline - 2 ? pane('right', null, 0, 2 + 14 * e, win * Math.min(1, pO), '') : null}
        {f >= SAVE.minimap - 2 ? pane('map', null, 0, 2 + 14 * e, win * Math.min(1, pM), '') : null}

        {/* the text of the file */}
        <Plane w={W} h={H} z={3 + 12 * e} k={3} inner={{ fontFamily: MONO, fontSize: FS, lineHeight: `${LH}px` }}>
          {lines.map((l) => {
            const only = focus ? (l.id === focus ? 1 : 0) : prog(f, SAVE.window, SAVE.window + 10);
            const o = (l.id === 'name' ? (f < at(13) + 30 ? 1 : 0) : 1 - hush) * (l.id === 'editor' && f < SAVE.window + 12 ? 1 : only) * codeO;
            if (o < 0.004) return null;
            const y = oy + (l.n - 1) * LH;
            if (y + LH > ed[1] + ed[3] + 2) return null;
            return (
              <div key={l.id} style={{ position: 'absolute', left: 0, top: y, height: LH, whiteSpace: 'pre', opacity: o }}>
                {l.caret !== null && !focus ? <div style={{ position: 'absolute', left: ed[0], top: 0, width: ed[2], height: LH, background: `rgba(255,255,255,${0.028 * (1 - hush)})` }} /> : null}
                <span style={{ position: 'absolute', left: ed[0], width: lerp(31, 37, g), textAlign: 'right', color: l.caret !== null ? C.text : C.dim, opacity: (focus ? 0 : 1) * (1 - hush) }}>{l.n}</span>
                <span style={{ position: 'absolute', left: ox }}>
                  {l.parts.map((t, i) => <Json key={i} text={t} />)}
                </span>
                {l.caret !== null ? (
                  <span style={{ position: 'absolute', left: ox + l.caret * CW, top: 0 }}>
                    <Caret size={FS} on={f < at(1, 1.9) ? f % 30 < 18 : f > at(15, 4.2) ? f % 24 < 16 : true} />
                  </span>
                ) : null}
              </div>
            );
          })}
          {f > SAVE.ghost && f < at(12) && live && live.caret !== null ? <Sparks f={f} x={ox + live.caret * CW} y={oy + (live.n - 0.4) * LH} /> : null}
        </Plane>

        {/* the Blocks of bars 5-8, each one a real picture of that Block */}
        {f >= SAVE.outline - 6 && f < SAVE.open + 24
          ? CARDS.map(([id, side, i]) => {
              const s0 = SAVE[id as keyof typeof SAVE];
              const t0 = s0 - 7;
              if (f < t0) return null;
              const q = 1 - sp(f, t0, { damping: 14, stiffness: 120, mass: 0.75 });
              const b = BARE[side];
              const [w, h] = [b[2], b[3]];
              const z = 22 + (18 + i * (side === 'bottom' ? 44 : 58)) * e;
              const lit = kick(f, s0 + 3, 26);
              return (
                <Plane
                  key={id}
                  x={b[0]} y={b[1] - i * 5 * e} w={w} h={h} z={z} tf={fly(side, q)}
                  style={{ opacity: Math.min(1, (f - t0) / 4) * (e < 0.25 ? e * 4 : 1) }}
                  inner={{ borderRadius: 9 * e, overflow: 'hidden', filter: `brightness(${1.1 + 0.5 * lit})` }}
                >
                  <Img src={staticFile(`slices/${id}.png`)} style={{ width: w, height: h, display: 'block', maxWidth: 'none' }} />
                  <div style={{ position: 'absolute', inset: 0, background: C.accent, opacity: 0.3 * lit }} />
                  <div style={{ position: 'absolute', inset: 0, borderRadius: 9, boxShadow: `inset 0 0 0 ${1 + lit}px rgba(${lerp(255, 80, lit)},${lerp(255, 130, lit)},255,${0.3 + 0.7 * lit})` }} />
                </Plane>
              );
            })
          : null}

        {/* the sky moves, and somebody lives here */}
        {stars > 0 ? <Plane w={W} h={H} z={5} k={2} style={{ opacity: win }} inner={{ borderRadius: 11, overflow: 'hidden' }}><Stars f={f} o={stars} /></Plane> : null}
        {f >= SAVE.ghost ? (
          <Plane x={1010 - (f - SAVE.ghost) * 0.34} y={705 + (1 - ghost) * 46 + Math.sin(f / 16) * 1.6} w={24} h={28} z={7} k={4} style={{ opacity: Math.min(1, ghost * 2) * (1 - hush) }}>
            <Ghost f={f} />
          </Plane>
        ) : null}
      </Stage>

      <Flash f={f} at={SAVE.window} o={0.1} color="#6f8dff" />

      {/* bars 5-8: the line that is being typed, large, in front of the window */}
      {f >= at(5) && f < SAVE.open + 26 ? <BigLine f={f} /> : null}

      {/* quiet type */}
      <div style={{ position: 'absolute', left: 0, right: 0, top: 418, display: 'flex', justifyContent: 'center', opacity: 1 - prog(f, at(5) - 12, at(5), 'in') }}>
        <Typed text="Lean" f={f} from={at(4) - 4} per={4} size={150} hideCaretAt={at(4) + 26} />
      </div>
      <div style={{ position: 'absolute', left: 0, right: 0, top: 640, display: 'flex', justifyContent: 'center', opacity: 1 - prog(f, at(5) - 12, at(5), 'in') }}>
        <Typed text="A code editor you write yourself." f={f} from={at(4) + 27} per={1.2} size={38} color="#aeb8c8" />
      </div>
      <Counter f={f} />
      {f >= at(13) + 30 ? <Picker f={f} cam={cam} /> : null}
      <div style={{ position: 'absolute', left: 0, right: 0, top: 936, display: 'flex', justifyContent: 'center', opacity: 1 - prog(f, at(15, 1), at(15, 2), 'inOut') }}>
        <Typed text="Ten looks come with it." f={f} from={at(14, 2)} per={1.8} size={36} color="#8b95a6" hideCaretAt={at(14, 4)} />
      </div>

      <Keys f={f} saves={saves} x={1648} y={912} o={keysO(f)} />
      <Flash f={f} at={SAVE.video} o={0.08} />
    </AbsoluteFill>
  );
};

// The bottom Block while the camera is close to it: the app's own row of names, drawn so that it stays sharp.
const NAMES: [string, number, number][] = [['Terminal', 12, 21], ['Output', 93, 104], ['Problems', 166, 179], ['Docs', 252, 267], ['Changes', 315, 332], ['Notes', 398, 417], ['Open files', 465, 486]];
const TermPane: React.FC<{ g: number; sky: number; one: boolean; on: boolean }> = ({ g, sky, one, on }) => (
  <>
    <div style={{ position: 'absolute', inset: 0, background: 'linear-gradient(180deg,#0c0f24,#080c1e)', opacity: sky }} />
    <div style={{ position: 'absolute', inset: 0, background: 'linear-gradient(180deg,#0f1320,#0c121b)', opacity: Math.min(1, Math.max(0, g)) }} />
    <div style={{ position: 'absolute', left: 0, right: 0, top: 0, height: 26, background: C.bar, opacity: 1 - sky }} />
    <div style={{ position: 'absolute', left: 9 * g, right: 9 * g, top: lerp(26, 30, g), height: 1, background: 'rgba(255,255,255,0.05)' }} />
    {one ? null : <div style={{ position: 'absolute', left: 0, top: 25, width: 81, height: 2, background: C.accent, opacity: 1 - g * 1.5 }} />}
    <div style={{ position: 'absolute', left: 9, top: 7, width: 81, height: 21, borderRadius: 11, background: 'rgba(255,255,255,0.08)', opacity: g }} />
    {NAMES.slice(0, one ? 1 : 7).map(([n, a, b], i) => (
      <span key={n} style={{ position: 'absolute', left: lerp(a, b, g), top: lerp(4.5, 9.5, g), font: `400 11.3px ${UI}`, lineHeight: '16px', color: i ? C.dim : C.text }}>{n}</span>
    ))}
    <span style={{ position: 'absolute', left: lerp(16, 21, g), top: lerp(37, 41, g), font: `13px ${MONO}`, lineHeight: '20px', color: C.text, whiteSpace: 'pre' }}>
      <span style={{ color: '#7fd6e0' }}>shop</span> % <span style={{ display: 'inline-block', width: 7, height: 15, border: `1px solid ${C.accent}`, verticalAlign: -3, opacity: on ? 1 : 0.35 }} />
    </span>
  </>
);

// The keys are in the picture only around a save.
// The names of the looks that ship go past where the name stands in the file, and stop at one.
const Picker: React.FC<{ f: number; cam: { fx: number; fy: number; s: number } }> = ({ f, cam }) => {
  const pos = PICK_AT.reduce((s, a, i) => s + prog(f, a - 3, a + (i === PICK_AT.length - 1 ? 16 : 9), 'out'), 0);
  const size = FS * cam.s;
  const cw = size * CH;
  const x = 960 + (286 + 2 * CW - cam.fx) * cam.s; // where the word "name" stands in the file
  const y = 540 + (glassY(2) - cam.fy) * cam.s;
  const row = size * 1.55;
  const wheel = prog(f, PICK_AT[0] - 26, PICK_AT[0] - 4) * (1 - prog(f, PICK_AT[9] + 8, PICK_AT[9] + 34, 'inOut'));
  const text = (left: number, top: number, s: string, o: number, color: string) => (
    <div key={s} style={{ position: 'absolute', left, top: top - size * 0.67, fontFamily: MONO, fontSize: size, lineHeight: `${size * 1.34}px`, whiteSpace: 'pre', color, opacity: o }}>{s}</div>
  );
  const near = PICKS[Math.round(pos)];
  return (
    <>
      {text(x, y, '"name"', 1, C.string)}
      {text(x + 6 * cw, y, ':', 1, '#8a93a0')}
      {PICKS.map((n, i) => {
        const d = i - pos;
        if (Math.abs(d) > 2.6) return null;
        const mine = Math.max(0, 1 - Math.abs(d) * 1.6);
        const o = mine + (1 - mine) * wheel * Math.max(0, 0.34 - Math.abs(d) * 0.11);
        return text(x + 8 * cw, y + d * row, `"${n}",`, o, C.string);
      })}
      {f > PICK_AT[9] + 10 || f < PICK_AT[0] - 10 ? <div style={{ position: 'absolute', left: x + (9 + near.length) * cw, top: y - size * 0.7 }}><Caret size={size} on={f % 24 < 16} /></div> : null}
    </>
  );
};

const keysO = (f: number) => {
  let o = 0;
  for (const s of Object.values(SAVE)) o = Math.max(o, interpolate(f, [s - 26, s - 12, s + 14, s + 30], [0, 1, 1, 0], clamp));
  return o * (f > at(15) && f < at(15, 4) ? 0 : 1);
};

const Sparks: React.FC<{ f: number; x: number; y: number }> = ({ f, x, y }) => {
  const out: React.ReactNode[] = [];
  for (let k = 0; k < 18; k++) {
    const r = rng(Math.floor(f - k) * 97 + 5);
    const t = k / 18;
    for (let j = 0; j < 2; j++) {
      const a = r() * Math.PI * 2;
      const v = 6 + r() * 20;
      out.push(<div key={`${k}-${j}`} style={{ position: 'absolute', left: x - k * 0.9 + Math.cos(a) * v * t, top: y + Math.sin(a) * v * t + 10 * t * t, width: 1.5, height: 1.5, borderRadius: 1, background: '#7f9dff', opacity: (1 - t) * 0.9 }} />);
    }
  }
  return <>{out}</>;
};

const BigLine: React.FC<{ f: number }> = ({ f }) => {
  const l = fileAt(f).find((x) => x.caret !== null && x.id !== 'editor') ?? null;
  if (!l || l.caret === null || f < SAVE.outline - 26) return null;
  const size = 78;
  const cw = size * CH;
  const x = Math.min(150, 1240 - l.caret * cw);
  const o = prog(f, SAVE.outline - 26, SAVE.outline - 20) * (1 - prog(f, SAVE.open + 2, SAVE.open + 12, 'inOut'));
  return (
    <AbsoluteFill style={{ opacity: o }}>
      <div style={{ position: 'absolute', left: 0, right: 0, bottom: 0, height: 420, background: 'linear-gradient(180deg, transparent, rgba(0,0,0,0.88) 62%)' }} />
      <div style={{ position: 'absolute', left: 0, right: 0, top: 868, height: 130, overflow: 'hidden', WebkitMaskImage: 'linear-gradient(90deg, transparent, #000 14%, #000 74%, transparent 86%)' }}>
        <div style={{ position: 'absolute', left: x, top: 8, fontFamily: MONO, fontSize: size, lineHeight: '110px', whiteSpace: 'pre' }}>
          {l.parts.map((t, i) => <Json key={i} text={t} />)}
          <span style={{ position: 'absolute', left: l.caret * cw, top: 0 }}><Caret size={size} on /></span>
        </div>
      </div>
    </AbsoluteFill>
  );
};

const ORDER = ['window', 'files', 'terminal', 'outline', 'minimap', 'search', 'history', 'preview', 'look', 'output', 'problems', 'docs', 'changes', 'notes', 'open'] as const;
const Counter: React.FC<{ f: number }> = ({ f }) => {
  if (f < at(5) + 10 || f > at(9) + 10) return null;
  const n = ORDER.filter((k) => f >= SAVE[k]).length;
  const m = prog(f, SAVE.open + 2, SAVE.open + 30, 'inOut'); // from the corner to under the window
  const size = lerp(30, 46, m);
  const last = Math.max(...ORDER.map((k) => kick(f, SAVE[k], 12)));
  const text = `${n} Blocks`;
  const all = `${text}   0 extensions`;
  return (
    <div
      style={{
        position: 'absolute', left: lerp(110, 960 - (all.length * size * CH) / 2, m), top: lerp(1004, 972, m), fontFamily: MONO, fontSize: size, color: C.text, whiteSpace: 'pre',
        opacity: prog(f, at(5) + 10, at(5) + 24) * (1 - prog(f, at(9) - 6, at(9) + 6, 'in')),
      }}
    >
      <span style={{ color: `rgb(${lerp(232, 120, last)},${lerp(237, 150, last)},255)` }}>{text}</span>
      <span style={{ color: '#7c8799' }}>{'   0 extensions'}</span>
    </div>
  );
};
