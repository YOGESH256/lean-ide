import React from 'react';
import { AbsoluteFill, Img, OffthreadVideo, staticFile } from 'remotion';
import { C, UI } from '../lib/theme';
import { clamp, kick, prog, rng } from '../lib/anim';
import { interpolate } from 'remotion';
import sources from '../lib/sources.json';

export const W = 1352;
export const H = 760;
export type Clip = keyof typeof sources.clips;
export type Still = keyof typeof sources.stills;
export const rateOf = (c: Clip) => (sources.clips[c] as { rate?: number }).rate ?? 1;

// The whole window as a real picture: a still, or a clip (which must sit in its own <Sequence>).
export const Shot: React.FC<{ still?: Still; thumb?: Still; clip?: Clip; rate?: number; style?: React.CSSProperties; children?: React.ReactNode }> = ({ still, thumb, clip, rate, style, children }) => (
  <div style={{ position: 'absolute', left: 0, top: 0, width: W, height: H, borderRadius: 11, overflow: 'hidden', background: '#0c0f14', ...style }}>
    {still ? <Img src={staticFile(`stills/${still}.png`)} style={{ width: W, height: H, display: 'block' }} /> : null}
    {thumb ? <Img src={staticFile(`thumbs/${thumb}.png`)} style={{ width: W, height: H, display: 'block' }} /> : null}
    {clip ? <OffthreadVideo muted src={staticFile(`clips/${clip}.mp4`)} playbackRate={rate ?? rateOf(clip)} style={{ width: W, height: H, display: 'block' }} /> : null}
    <div style={{ position: 'absolute', inset: 0, borderRadius: 11, boxShadow: 'inset 0 0 0 1px rgba(255,255,255,0.13)' }} />
    {children}
  </div>
);

// The two keys. They go down on the save.
export const Keys: React.FC<{ f: number; saves: number[]; x: number; y: number; size?: number; o?: number; color?: string }> = ({ f, saves, x, y, size = 84, o = 1, color = C.accent }) => {
  const hit = Math.max(...saves.map((s) => (f < s - 5 ? 0 : f < s ? (f - s + 5) / 5 : kick(f, s, 20))));
  const cap = (ch: string, font: number) => (
    <div
      style={{
        width: size,
        height: size,
        borderRadius: size * 0.22,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        fontFamily: UI,
        fontWeight: 400,
        fontSize: size * font,
        color: hit > 0.05 ? '#fff' : '#aab2c0',
        background: `linear-gradient(180deg, #20262f, #14181f)`,
        boxShadow: `inset 0 0 0 1.5px rgba(255,255,255,${0.14 + hit * 0.3}), 0 ${size * 0.09 * (1 - hit)}px 0 #090b0f, 0 0 ${60 * hit}px ${color}`,
        transform: `translateY(${size * 0.08 * hit}px)`,
        position: 'relative',
        overflow: 'hidden',
      }}
    >
      <div style={{ position: 'absolute', inset: 0, background: color, opacity: hit * 0.85 }} />
      <span style={{ position: 'relative' }}>{ch}</span>
    </div>
  );
  return (
    <div style={{ position: 'absolute', left: x, top: y, display: 'flex', gap: size * 0.16, opacity: o, transform: `scale(${1 - 0.05 * hit})` }}>
      {cap('⌘', 0.5)}
      {cap('S', 0.44)}
    </div>
  );
};

// The ring a save sends out from the window.
export const Ring: React.FC<{ f: number; at: number; color?: string; len?: number; grow?: number; n?: number; w?: number }> = ({ f, at, color = C.accent, len = 26, grow = 0.28, n = 2, w = 2 }) => {
  if (f < at || f > at + len + 8) return null;
  return (
    <>
      {Array.from({ length: n }, (_, i) => {
        const p = prog(f, at + i * 4, at + len + i * 4, 'soft');
        return (
          <div
            key={i}
            style={{ position: 'absolute', left: 0, top: 0, width: W, height: H, borderRadius: 14, border: `${w}px solid ${color}`, opacity: (1 - p) * (i ? 0.4 : 0.9), transform: `translateZ(${-8 - i * 6}px) scale(${1 + grow * p})` }}
          />
        );
      })}
    </>
  );
};

// Specks of light in the room around the window; they give the camera something to pass.
export const Dust: React.FC<{ seed: number; n?: number; color?: string; f: number; o?: number; spread?: number }> = ({ seed, n = 46, color = '#9fb2ff', f, o = 1, spread = 1 }) => {
  const r = rng(seed);
  return (
    <>
      {Array.from({ length: n }, (_, i) => {
        const x = (r() - 0.5) * 3400 * spread + W / 2;
        const y = (r() - 0.5) * 1900 * spread + H / 2 - f * (0.05 + r() * 0.2);
        const z = (r() - 0.62) * 1500;
        const s = 1 + r() * 2.4;
        const a = (0.15 + r() * 0.6) * o;
        return <div key={i} style={{ position: 'absolute', left: x, top: y, width: s, height: s, borderRadius: s, background: color, opacity: a, transform: `translateZ(${z}px)` }} />;
      })}
    </>
  );
};

export const Glow: React.FC<{ color: string; x?: number; y?: number; r?: number; o?: number }> = ({ color, x = 960, y = 540, r = 1100, o = 1 }) => (
  <div style={{ position: 'absolute', left: x - r, top: y - r, width: r * 2, height: r * 2, background: `radial-gradient(closest-side, ${color}, transparent)`, opacity: o }} />
);

export const Flash: React.FC<{ f: number; at: number; color?: string; o?: number; len?: number }> = ({ f, at, color = '#fff', o = 0.3, len = 12 }) => {
  const k = kick(f, at, len);
  return k > 0.01 ? <AbsoluteFill style={{ background: color, opacity: k * o }} /> : null;
};

// The app's pet, redrawn from its pixels (24 x 28 points).
export const Ghost: React.FC<{ size?: number; f: number; color?: string; style?: React.CSSProperties }> = ({ size = 24, f, color = C.accent, style }) => {
  const blink = f % 150 > 142;
  return (
    <svg viewBox="0 0 24 28" width={size} height={(size * 28) / 24} style={style}>
      <path d="M0 12 A12 12 0 0 1 24 12 V24 A4 4 0 0 1 16 24 A4 4 0 0 1 8 24 A4 4 0 0 1 0 24 Z" fill={color} />
      {blink ? <path d="M7 7.6h5M16 7.6h5" stroke="#0a0d14" strokeWidth="1" /> : <><ellipse cx="9.5" cy="8" rx="1.7" ry="2.3" fill="#0a0d14" /><ellipse cx="18" cy="8" rx="1.7" ry="2.3" fill="#0a0d14" /></>}
    </svg>
  );
};

export const Stars: React.FC<{ f: number; o: number; w?: number; h?: number; n?: number; seed?: number }> = ({ f, o, w = W, h = H, n = 150, seed = 5 }) => {
  const r = rng(seed);
  return (
    <svg width={w} height={h} style={{ position: 'absolute', left: 0, top: 0, opacity: o }}>
      {Array.from({ length: n }, (_, i) => {
        const v = 0.02 + r() * 0.09;
        const x = (((r() * w + f * v) % w) + w) % w;
        const y = (((r() * h - f * v * 0.5) % h) + h) % h;
        return <circle key={i} cx={x} cy={y} r={0.45 + r() * 0.85} fill="#cfd6ff" opacity={0.15 + r() * 0.65} />;
      })}
    </svg>
  );
};

export const fade = (f: number, a: number, b: number, c: number, d: number) => interpolate(f, [a, b, c, d], [0, 1, 1, 0], clamp);
