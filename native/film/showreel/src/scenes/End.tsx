import React from 'react';
import { AbsoluteFill, useCurrentFrame } from 'remotion';
import { Flash, Ghost, Glow, Stars } from '../components/Bits';
import { Caret, Typed } from '../components/Code';
import { C, CH, MONO } from '../lib/theme';
import { ENDTEXT } from '../lib/timing';
import { prog, sp } from '../lib/anim';

// Bars 29-30. The word lands on the last hit; one quiet line after it.
export const End: React.FC = () => {
  const f = useCurrentFrame();
  const size = 210;
  const inn = prog(f, 0, 26);
  const out = 1 - prog(f, 220, 239, 'inOut');
  const g = sp(f, 60, { damping: 11 });
  const wide = 4 * size * CH;
  return (
    <AbsoluteFill style={{ background: '#000' }}>
      <div style={{ position: 'absolute', inset: 0, background: 'linear-gradient(180deg,#120d2c,#04060f)', opacity: 0.9 * inn * out }} />
      <Glow color="#3b4fd0" y={500} r={900} o={(0.5 - 0.26 * prog(f, 0, 60)) * out} />
      <div style={{ opacity: inn * out }}><Stars f={f * 3} o={0.8} w={1920} h={1080} n={170} seed={8} /></div>
      <div style={{ position: 'absolute', left: 960 - wide / 2, top: 332, fontFamily: MONO, fontSize: size, lineHeight: '280px', color: C.text, whiteSpace: 'pre', opacity: out, transform: `scale(${1.1 - 0.1 * inn})` }}>
        Lean
        <span style={{ position: 'absolute', left: wide + 10, top: 0 }}><Caret size={size * 0.86} on={f < 20 || Math.floor(f / 30) % 2 === 0} /></span>
        <div style={{ position: 'absolute', left: wide - 88, lineHeight: 0, top: 30 + (1 - g) * 60 + Math.sin(f / 15) * 3, opacity: Math.min(1, g * 1.5) }}><Ghost f={f} size={48} /></div>
      </div>
      <div style={{ position: 'absolute', left: 0, right: 0, top: 640, display: 'flex', justifyContent: 'center', opacity: out }}>
        <Typed text="Your Blocks. Your look. Your languages. Just files." f={f} from={ENDTEXT} per={0.7} size={40} color="#c3ccda" hideCaretAt={ENDTEXT + 40} />
      </div>
      <Flash f={f} at={0} o={0.55} color="#dbe4ff" len={18} />
    </AbsoluteFill>
  );
};
