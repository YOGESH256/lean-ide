import React from 'react';
import { C, MONO, CH } from '../lib/theme';

export type Pal = { string: string; number: string; word: string; text: string; dim: string };
const RE = /("(?:[^"]*)"?)|(-?\d+(?:\.\d+)?)|\b(true|false)\b|(:)|([^"\d:]+?(?=["\d:]|true|false|$))/g;
// JSON in the app's colours.
export const Json: React.FC<{ text: string; pal?: Pal }> = ({ text, pal = C }) => {
  const out: React.ReactNode[] = [];
  let m: RegExpExecArray | null;
  RE.lastIndex = 0;
  let last = 0;
  while ((m = RE.exec(text))) {
    if (m.index > last) out.push(<span key={`g${last}`}>{text.slice(last, m.index)}</span>);
    const color = m[1] ? pal.string : m[2] ? pal.number : m[3] ? pal.word : m[4] ? '#8a93a0' : pal.text;
    out.push(<span key={m.index} style={{ color }}>{m[0]}</span>);
    last = m.index + m[0].length;
    if (m[0].length === 0) RE.lastIndex++;
  }
  if (last < text.length) out.push(<span key="rest">{text.slice(last)}</span>);
  return <span style={{ color: pal.text }}>{out}</span>;
};

export const Caret: React.FC<{ size: number; on: boolean; block?: boolean; color?: string }> = ({ size, on, block, color = C.accent }) => (
  <span
    style={{
      display: 'inline-block',
      width: block ? size * CH : Math.max(1, size * 0.13),
      height: size * 1.34,
      background: color,
      verticalAlign: 'middle',
      marginTop: -size * 0.1,
      marginRight: block ? 0 : -Math.max(1, size * 0.13),
      opacity: on ? 1 : 0,
    }}
  />
);

// A line of quiet type that is typed like everything else in the film.
export const Typed: React.FC<{ text: string; f: number; from: number; per?: number; size: number; color?: string; style?: React.CSSProperties; caret?: boolean; hideCaretAt?: number }> = ({
  text,
  f,
  from,
  per = 2,
  size,
  color = C.text,
  style,
  caret = true,
  hideCaretAt = Infinity,
}) => {
  const n = f < from ? 0 : Math.min(text.length, Math.floor((f - from) / per) + 1);
  const done = n >= text.length;
  return (
    <div style={{ fontFamily: MONO, fontSize: size, color, whiteSpace: 'pre', lineHeight: 1.3, ...style }}>
      {text.slice(0, n)}
      {caret && f >= from && f < hideCaretAt ? <Caret size={size} on={!done || Math.floor((f - from) / 30) % 2 === 0} /> : null}
      <span style={{ opacity: 0 }}>{text.slice(n)}</span>
    </div>
  );
};
