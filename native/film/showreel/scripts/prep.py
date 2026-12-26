#!/usr/bin/env python3
"""Cuts every real picture of the film out of the recordings, as src/lib/sources.json says.
   python3 scripts/prep.py            everything
   python3 scripts/prep.py stills     only stills (or: clips, blocks)
Writes public/stills/*.png, public/clips/*.mp4, public/slices/*.png."""
import json, os, subprocess, sys
import numpy as np, cv2
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FF = '/opt/homebrew/bin/ffmpeg'
T = json.load(open(f'{ROOT}/src/lib/sources.json'))
os.makedirs(f'{ROOT}/public/thumbs', exist_ok=True)
want = set(sys.argv[1:]) or {'stills', 'clips', 'blocks'}

def frames(take, at, length=None):
    t = T['takes'][take]; x, y, w, h = t['window']
    cut = ['-frames:v', '1'] if length is None else ['-t', str(length)]
    p = subprocess.Popen([FF, '-v', 'error', '-ss', str(at), '-i', os.path.join(ROOT, t['file']), *cut,
        '-vf', f'fps=30,crop={w}:{h}:{x}:{y}', '-f', 'rawvideo', '-pix_fmt', 'bgr24', '-'], stdout=subprocess.PIPE)
    while True:
        b = p.stdout.read(w * h * 3)
        if len(b) < w * h * 3: break
        yield np.frombuffer(b, np.uint8).reshape(h, w, 3).copy()
    p.wait()

def fix(a, how):
    if not how: return a
    if isinstance(how, list):
        for h in how: a = fix(a, h)
        return a
    (mode, v), = how.items()
    x0, x1, y0, y1 = v[:4]
    if mode == 'lerp':      # straight blend between the columns left and right of the caption, row by row
        l = a[y0:y1, x0 - 6:x0].astype(np.float32).mean(1, keepdims=True)
        r = a[y0:y1, x1:x1 + 6].astype(np.float32).mean(1, keepdims=True)
        k = np.linspace(0, 1, x1 - x0, dtype=np.float32)[None, :, None]
        flat = l * (1 - k) + r * k
        # what the picture just above the hole has on top of that blend fades out downwards, so no seam shows
        top = a[y0 - 8:y0, x0:x1].astype(np.float32).mean(0)
        over = cv2.GaussianBlur((top - flat[0])[None], (0, 0), 24)[0]
        v = np.linspace(1, 0, y1 - y0, dtype=np.float32)[:, None, None]
        a[y0:y1, x0:x1] = np.clip(flat + over * v * v + 0.5, 0, 255).astype(np.uint8)
    return a

def no_code(a, box):        # empties the code area: rows are even, so a smooth fit of their medians is the ground
    x0, y0, x1, y1 = box
    med = np.median(a[y0:y1, x0:x1].astype(np.float32), axis=1)
    ys = np.arange(y1 - y0); out = np.empty_like(med)
    for c in range(3):
        keep = np.ones(len(ys), bool)
        for _ in range(4):
            fit = np.polyval(np.polyfit(ys[keep], med[keep, c], 2), ys)
            keep = np.abs(med[:, c] - fit) < 2.0
        out[:, c] = fit
    a[y0:y1, x0:x1] = np.clip(out + 0.5, 0, 255).astype(np.uint8)[:, None]
    return a

if 'stills' in want:
    for n, s in T['stills'].items():
        a = fix(next(frames(s['take'], s['at'])), s.get('fix'))
        if 'noCode' in s: a = no_code(a, s['noCode'])
        cv2.imwrite(f'{ROOT}/public/stills/{n}.png', a)
        cv2.imwrite(f'{ROOT}/public/thumbs/{n}.png', cv2.resize(a, (1014, 570), interpolation=cv2.INTER_AREA)); print('still', n)

if 'blocks' in want:        # every Block as a card of its own
    for n, s in T['blocks'].items():
        x, y, w, h = T['panes'][s['pane']]
        cv2.imwrite(f'{ROOT}/public/slices/{n}.png', next(frames(s['take'], s['at']))[y:y + h, x:x + w]); print('block', n)

if 'clips' in want:
    for n, s in T['clips'].items():
        x, y, w, h = s.get('crop', [0, 0, 2704, 1520])
        p = subprocess.Popen([FF, '-v', 'error', '-y', '-f', 'rawvideo', '-pix_fmt', 'bgr24', '-s', f'{w}x{h}', '-r', '30', '-i', '-',
            '-c:v', 'libx264', '-preset', 'medium', '-crf', '13', '-g', '6', '-pix_fmt', 'yuv420p', '-vf', 'scale=out_color_matrix=bt709',
            '-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709', f'{ROOT}/public/clips/{n}.mp4'], stdin=subprocess.PIPE)
        k = 0
        for a in frames(s['take'], s['at'], s['len']):
            p.stdin.write(fix(a, s.get('fix'))[y:y + h, x:x + w].tobytes()); k += 1
        p.stdin.close(); p.wait(); print('clip', n, k, 'frames')
