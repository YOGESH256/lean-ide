#!/usr/bin/env python3
"""python3 scripts/strip.py video out.png columns width f1,f2,...   stills of a video, side by side, frame number on each."""
import sys, cv2, numpy as np
v, out, cols, w = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
fr = []
for p in sys.argv[5].split(','):
    if '-' in p:
        a, rest = p.split('-'); b, s = (rest.split(':') + ['1'])[:2]; fr += list(range(int(a), int(b) + 1, int(s)))
    else: fr.append(int(p))
c = cv2.VideoCapture(v); im = []
for f in fr:
    c.set(cv2.CAP_PROP_POS_FRAMES, f); ok, a = c.read()
    if not ok: print('no frame', f); continue
    a = cv2.resize(a, (w, w * 9 // 16), interpolation=cv2.INTER_AREA); cv2.putText(a, str(f), (6, 20), 0, .6, (0, 255, 255), 2); im.append(a)
while len(im) % cols: im.append(np.zeros_like(im[0]))
cv2.imwrite(out, np.vstack([np.hstack(im[i:i + cols]) for i in range(0, len(im), cols)]))
