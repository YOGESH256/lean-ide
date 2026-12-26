import React from 'react';
import { AbsoluteFill } from 'remotion';
import { EASE, Ease, lerp } from '../lib/anim';

// The camera looks at a point (fx, fy) of the window, in window points, from a distance given by s (pixels a point).
export type Cam = { fx: number; fy: number; s: number; rx?: number; ry?: number; rz?: number; cx?: number; cy?: number };
export type Key = [number, Cam, Ease?];
const F0 = { rx: 0, ry: 0, rz: 0, cx: 960, cy: 540 };
export const camAt = (f: number, keys: Key[]): Required<Cam> => {
  const full = (c: Cam) => ({ ...F0, ...c });
  if (f <= keys[0][0]) return full(keys[0][1]);
  for (let i = 0; i < keys.length - 1; i++) {
    const [a, ca] = keys[i];
    const [b, cb, e = 'inOut'] = keys[i + 1];
    if (f <= b) {
      const t = EASE[e]((f - a) / Math.max(1, b - a));
      const A = full(ca);
      const B = full(cb);
      const s = Math.exp(lerp(Math.log(A.s), Math.log(B.s), t));
      // move the focus in screen space, so that a zoom stays on its target
      const u = Math.abs(B.s - A.s) < 0.01 ? t : (1 / s - 1 / A.s) / (1 / B.s - 1 / A.s);
      return { s, fx: lerp(A.fx, B.fx, u), fy: lerp(A.fy, B.fy, u), rx: lerp(A.rx, B.rx, t), ry: lerp(A.ry, B.ry, t), rz: lerp(A.rz, B.rz, t), cx: lerp(A.cx, B.cx, t), cy: lerp(A.cy, B.cy, t) };
    }
  }
  return full(keys[keys.length - 1][1]);
};

// A flat thing in the room. A browser paints a tilted layer at the size it has in the page, whatever the camera does, so
// the content is laid out k times larger and shrunk by the same amount: it stays sharp when the camera is close.
export const Plane: React.FC<{ x?: number; y?: number; w: number; h: number; z?: number; tf?: string; ox?: number; oy?: number; k?: number; style?: React.CSSProperties; inner?: React.CSSProperties; children?: React.ReactNode }> = ({
  x = 0, y = 0, w, h, z = 0, tf = '', ox = w / 2, oy = h / 2, k = 2, style, inner, children,
}) => (
  <div
    style={{
      position: 'absolute', left: x, top: y, width: w * k, height: h * k, transformOrigin: '0 0', ...style,
      transform: `translateZ(${z}px) translate(${ox}px,${oy}px) ${tf} translate(${-ox}px,${-oy}px) scale(${1 / k})`,
    }}
  >
    <div style={{ position: 'absolute', left: 0, top: 0, width: w, height: h, zoom: k, ...inner }}>{children}</div>
  </div>
);

export const Stage: React.FC<{ cam: Required<Cam>; children: React.ReactNode; persp?: number }> = ({ cam, children, persp = 1800 }) => (
  <AbsoluteFill style={{ perspective: persp, perspectiveOrigin: `${cam.cx}px ${cam.cy}px`, overflow: 'hidden' }}>
    <div
      style={{
        position: 'absolute',
        left: 0,
        top: 0,
        width: 0,
        height: 0,
        transformStyle: 'preserve-3d',
        transformOrigin: '0 0',
        transform: `translate(${cam.cx}px, ${cam.cy}px) rotateX(${cam.rx}deg) rotateY(${cam.ry}deg) rotateZ(${cam.rz}deg) scale3d(${cam.s},${cam.s},${cam.s}) translate(${-cam.fx}px, ${-cam.fy}px)`,
      }}
    >
      {children}
    </div>
  </AbsoluteFill>
);
