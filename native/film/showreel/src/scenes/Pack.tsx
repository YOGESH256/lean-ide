import React from 'react';
import { AbsoluteFill, Img, Sequence, staticFile, useCurrentFrame } from 'remotion';
import { Clip, Dust, Flash, Glow, H, Keys, Ring, Shot, W } from '../components/Bits';
import { camAt, Key, Plane, Stage } from '../components/Stage';
import { Caret, Json } from '../components/Code';
import { C, CH, MONO, UI } from '../lib/theme';
import { kick, lerp, prog } from '../lib/anim';
import { PACK, S } from '../lib/timing';
import sources from '../lib/sources.json';

// Bars 24-25. A language is a file too: a plain SQL file, a small pack typed in front of it, Cmd+S, and the SQL has colours.
const REAL = Object.keys(sources.clips).includes('sql'); // the second take's clip; without it the window below is drawn: a PLACEHOLDER

const FILE = [
  '{ "name": "SQL", "files": [".sql"],',
  '  "comment": "--", "strings": ["\'"],',
  '  "keywords": ["select", "from", "where", "group", "by",',
  '               "having", "order", "as", "desc"],',
  '  "builtins": ["sum", "count", "avg", "min", "max"] }',
];
const SQL = ['-- Orders that ship free', 'select customer, sum(price * quantity) as total', 'from orders', "where status = 'paid'", 'group by customer', 'having total >= 500', 'order by total desc;'];
const KEYWORDS = ['select', 'from', 'where', 'group', 'by', 'having', 'order', 'as', 'desc'];
const BUILTINS = ['sum', 'count', 'avg', 'min', 'max'];
const PLAIN = '#c9d0da';
const colour = (w: string) => (w.startsWith('--') ? '#66707f' : w.startsWith("'") ? C.string : /^\d/.test(w) ? C.number : KEYWORDS.includes(w) ? C.word : BUILTINS.includes(w) ? '#6fd3dc' : C.text);
const cut = (l: string) => (l.startsWith('--') ? [l] : l.match(/'[^']*'|\w+|\s+|[^\w\s']+/g) ?? []);

// The Mine look with query.sql in front. `f` is the frame inside the scene.
export const SqlWindow: React.FC<{ f: number }> = ({ f }) => {
  const done = f >= PACK.save + 14;
  return (
    <div style={{ position: 'absolute', left: 0, top: 0, width: W, height: H, borderRadius: 11, overflow: 'hidden' }}>
      <Img src={staticFile('stills/glass.png')} style={{ position: 'absolute', left: 0, top: 0, width: W, height: H, maxWidth: 'none' }} />
      <div style={{ position: 'absolute', left: 74, top: 4, width: 420, height: 28, background: '#151228', font: `500 13px ${UI}`, lineHeight: '28px', color: C.text, paddingLeft: 4 }}>
        query.sql&nbsp;&nbsp;<span style={{ color: '#7d8595', fontWeight: 400, fontSize: 12 }}>~/lean-demo/shop/data</span>
      </div>
      <div style={{ position: 'absolute', left: 225, top: 49, width: 756, height: 472, borderRadius: 14, overflow: 'hidden', background: 'linear-gradient(180deg,#151229,#10121f)', boxShadow: 'inset 0 0 0 1px rgba(190,200,255,0.075)' }}>
        <div style={{ position: 'absolute', left: 21, top: 9.5, font: `500 11.3px ${UI}`, color: C.text, lineHeight: '16px' }}>Editor</div>
        <div style={{ position: 'absolute', left: 0, right: 0, top: 31, height: 1, background: 'rgba(255,255,255,0.05)' }} />
        <div style={{ position: 'absolute', left: 9, top: 35, width: 95, height: 24, borderRadius: 12, background: 'rgba(255,255,255,0.075)' }} />
        <div style={{ position: 'absolute', left: 0, right: 0, top: 64, height: 1, background: 'rgba(255,255,255,0.05)' }} />
        <div style={{ position: 'absolute', left: 21, top: 38.5, font: `400 12.4px ${UI}`, color: C.text, lineHeight: '17px' }}>query.sql&nbsp;&nbsp;<span style={{ color: C.dim }}>×</span></div>
        <div style={{ position: 'absolute', left: 0, top: 65, fontFamily: MONO, fontSize: 13, lineHeight: '21px', whiteSpace: 'pre' }}>
          {SQL.map((l, i) => {
            let col = 0;
            return (
              <div key={i} style={{ position: 'relative', height: 21, width: 756 }}>
                <span style={{ position: 'absolute', left: 0, width: 37, textAlign: 'right', color: C.dim }}>{i + 1}</span>
                <span style={{ position: 'absolute', left: 61 }}>
                  {cut(l).map((w, j) => {
                    const t = PACK.save + 2 + i * 2 + col * 0.12;
                    col += w.length;
                    const hot = kick(f, t, 26);
                    return <span key={j} style={{ color: f >= t ? colour(w) : PLAIN, textShadow: hot > 0.02 ? `0 0 ${10 * hot}px ${colour(w)}, 0 0 ${3 * hot}px #fff` : undefined }}>{w}</span>;
                  })}
                </span>
              </div>
            );
          })}
          <span style={{ position: 'absolute', left: 37, top: 147, transform: 'translateX(-100%)', color: C.dim }}>8</span>
        </div>
      </div>
      <div style={{ position: 'absolute', left: 1230, top: 737, width: 114, height: 21, background: '#0c101c', font: `400 11px ${UI}`, lineHeight: '21px', color: '#7d8595', textAlign: 'right' }}>{done ? 'SQL' : 'Plain text'}&nbsp;&nbsp;&nbsp;Saved</div>
      <div style={{ position: 'absolute', left: 50, top: 737, width: 90, height: 21, background: '#0c101c', font: `400 11px ${UI}`, lineHeight: '21px', color: '#7d8595', paddingLeft: 14 }}>Ln 1, Col 1</div>
      <div style={{ position: 'absolute', inset: 0, borderRadius: 11, boxShadow: 'inset 0 0 0 1px rgba(255,255,255,0.13)' }} />
    </div>
  );
};

const CAM: Key[] = [
  [0, { fx: 470, fy: 210, s: 2.4, ry: -8, rx: 3 }],
  [16, { fx: 478, fy: 212, s: 2.9, ry: -3, rx: 1 }, 'out'],
  [24, { fx: 480, fy: 212, s: 2.92, ry: -3, rx: 1 }, 'linear'],
  [46, { fx: 560, fy: 214, s: 2.25, ry: 13, rx: 14, cy: 300 }, 'snap'],
  [PACK.save - 2, { fx: 550, fy: 212, s: 2.35, ry: 7, rx: 11, cy: 300 }, 'linear'],
  [PACK.save + 22, { fx: 505, fy: 208, s: 3.3, ry: 4, rx: 1 }, 'out'],
  [239, { fx: 510, fy: 212, s: 3.5, ry: -3 }, 'linear'],
];

export const Pack: React.FC = () => {
  const f = useCurrentFrame();
  const cam = camAt(f, CAM);
  cam.s *= 1 - 0.03 * kick(f, PACK.save, 14);
  const total = FILE.reduce((s, l) => s + l.length, 0);
  let left = Math.max(0, Math.round((total * (f - PACK.from)) / (PACK.to - PACK.from)));
  const size = 42;
  const away = prog(f, PACK.save, PACK.save + 12, 'in');
  const show = prog(f, 26, 42) * (1 - away);
  const back = prog(f, 28, 46, 'inOut') * (1 - prog(f, PACK.save - 1, PACK.save + 8));
  const label = '"SQL"';
  const n = Math.min(label.length, Math.floor((f - PACK.save - 8) / 1.6));
  return (
    <AbsoluteFill style={{ background: '#04050c' }}>
      <Glow color="#3a2a9a" r={1300} o={0.75} />
      <Stage cam={cam}>
        <Dust seed={31} f={f * 2} n={34} o={0.8} />
        <Ring f={f} at={PACK.save} grow={0.4} n={3} color="#b68cf7" />
        <Plane w={W} h={H} k={3} inner={{ filter: `brightness(${1 - 0.12 * back})` }}>
          {REAL ? (
            <Sequence durationInFrames={241} layout="none"><Shot clip={'sql' as Clip} /></Sequence>
          ) : (
            <SqlWindow f={f} />
          )}
        </Plane>
      </Stage>
      <div style={{ position: 'absolute', left: 0, right: 0, bottom: 0, height: 660, background: 'linear-gradient(180deg, transparent, rgba(2,3,8,0.95) 34%)', opacity: show }} />
      <div style={{ position: 'absolute', left: 110, top: 604, opacity: show, transformOrigin: '30% 0', transform: `translateY(${lerp(60, 0, prog(f, 26, 44)) - 300 * away}px) scale(${1 - 0.55 * away})` }}>
        <div style={{ fontFamily: MONO, fontSize: 26, color: '#8590aa', marginBottom: 14 }}>~/.lean/packs/sql.json</div>
        {FILE.map((l, i) => {
          const take = Math.min(l.length, left);
          const here = left >= 0 && (left < l.length || i === FILE.length - 1);
          left = left >= l.length && i < FILE.length - 1 ? left - l.length : here ? -1 : left;
          return (
            <div key={i} style={{ position: 'relative', fontFamily: MONO, fontSize: size, lineHeight: '66px', height: 66, whiteSpace: 'pre' }}>
              {take > 0 ? <Json text={l.slice(0, take)} /> : null}
              {here ? <span style={{ position: 'absolute', left: Math.max(0, take) * size * CH, top: 0 }}><Caret size={size} on /></span> : null}
            </div>
          );
        })}
      </div>
      <div style={{ position: 'absolute', left: 0, right: 0, bottom: 0, height: 300, background: 'linear-gradient(180deg, transparent, rgba(2,3,8,0.9) 62%)', opacity: prog(f, PACK.save + 6, PACK.save + 20) }} />
      {n > 0 ? (
        <div style={{ position: 'absolute', left: 110, top: 922, fontFamily: MONO, fontSize: 64, color: C.string, whiteSpace: 'pre' }}>
          {label.slice(0, n)}<span style={{ position: 'absolute', left: n * 64 * CH, top: 0 }}><Caret size={64} on /></span>
        </div>
      ) : null}
      <Flash f={f} at={0} o={0.12} color="#8fa6ff" len={9} />
      <Flash f={f} at={PACK.save} o={0.16} color="#c9b3ff" />
      <Keys f={f + S.pack[0]} saves={[S.pack[0] + PACK.save]} x={1648} y={912} o={prog(f, 90, 104) * (1 - prog(f, PACK.save + 16, PACK.save + 32))} />
    </AbsoluteFill>
  );
};
