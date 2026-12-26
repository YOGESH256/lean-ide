import { Easing, interpolate, spring } from 'remotion';
import { FPS } from './timing';

export const clamp = { extrapolateLeft: 'clamp', extrapolateRight: 'clamp' } as const;
export const EASE = {
  out: Easing.bezier(0.16, 1, 0.3, 1),
  inOut: Easing.bezier(0.65, 0, 0.35, 1),
  in: Easing.bezier(0.7, 0, 0.84, 0),
  snap: Easing.bezier(0.8, 0, 0.1, 1),
  soft: Easing.bezier(0.33, 1, 0.68, 1),
  linear: (t: number) => t,
};
export type Ease = keyof typeof EASE;
export const prog = (f: number, a: number, b: number, e: Ease = 'out') => interpolate(f, [a, b], [0, 1], { ...clamp, easing: EASE[e] });
export const sp = (f: number, start: number, cfg: { damping?: number; stiffness?: number; mass?: number } = {}) =>
  f < start ? 0 : spring({ frame: f - start, fps: FPS, config: { damping: 15, stiffness: 150, mass: 0.8, ...cfg } });
export const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
// 1 at `at`, dying away: used for the kick a save gives the camera.
export const kick = (f: number, at: number, len = 16) => (f < at || f > at + len ? 0 : Math.pow(1 - (f - at) / len, 3));
export const rng = (seed: number) => {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
};
