import React from 'react';
import { AbsoluteFill, Sequence } from 'remotion';
import { S, TOTAL } from './lib/timing';
import { FileWorld } from './scenes/FileWorld';
import { Drop } from './scenes/Drop';
import { Works } from './scenes/Works';
import { Pack } from './scenes/Pack';
import { Wall } from './scenes/Wall';
import { End } from './scenes/End';

const seq = (k: keyof typeof S) => ({ from: S[k][0], durationInFrames: S[k][1] - S[k][0] });

// `sub` moves the whole picture by a part of a frame. scripts/render.sh renders a few of those and averages them: that is
// the motion blur.
export const Showreel: React.FC<{ sub: number }> = ({ sub }) => (
  <AbsoluteFill style={{ background: '#000' }}>
   <Sequence from={-sub} durationInFrames={TOTAL + 1} layout="none">
    <Sequence {...seq('file')} name="1-15 · inside the file"><FileWorld /></Sequence>
    <Sequence {...seq('drop')} name="16-19 · the drop"><Drop /></Sequence>
    <Sequence {...seq('works')} name="20-23 · it all works"><Works /></Sequence>
    <Sequence {...seq('pack')} name="24-25 · a language is a file"><Pack /></Sequence>
    <Sequence {...seq('wall')} name="26-28 · wall of editors"><Wall /></Sequence>
    <Sequence {...seq('end')} name="29-30 · end card"><End /></Sequence>
   </Sequence>
    <AbsoluteFill style={{ background: 'radial-gradient(120% 95% at 50% 50%, transparent 60%, rgba(0,0,0,0.4) 100%)' }} />
  </AbsoluteFill>
);
