import React from 'react';
import { Composition } from 'remotion';
import { FPS, TOTAL } from './lib/timing';
import { Showreel } from './Showreel';

export const RemotionRoot: React.FC = () => <Composition id="Lean" component={Showreel} durationInFrames={TOTAL} fps={FPS} width={1920} height={1080} defaultProps={{ sub: 0 }} />;
