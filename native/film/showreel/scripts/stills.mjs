// Bundle once, render many stills: node scripts/stills.mjs <compId> <frame,frame,...> [scale]
import { bundle } from '@remotion/bundler';
import { renderStill, selectComposition } from '@remotion/renderer';
import path from 'path';
import fs from 'fs';

const [compId, framesArg, scaleArg] = process.argv.slice(2);
const frames = framesArg.split(',').map(Number);
const scale = Number(scaleArg ?? 0.5);
const serveUrl = await bundle({ entryPoint: path.resolve('src/index.ts'), rspack: true });
const chromiumOptions = { gl: 'angle' };
const composition = await selectComposition({ serveUrl, id: compId, chromiumOptions });
fs.mkdirSync('out/stills', { recursive: true });
for (const frame of frames) {
  const output = `out/stills/${compId}_${String(frame).padStart(4, '0')}.png`;
  await renderStill({ composition, serveUrl, output, frame, scale, chromiumOptions, overwrite: true });
  console.log('still', output);
}
