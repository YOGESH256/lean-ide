#!/usr/bin/env python3
"""Lean launch film: original music and sound effects, all synthesised here.
Run:  python3 make_music.py      writes music.wav and sfx/*.wav next to this file.
Grid: 120 BPM, 4/4, bar = 2 s = 96000 samples, bar 1 beat 1 = sample 0. Deterministic.
"""
import os, sys, wave
import numpy as np
from scipy.signal import butter, sosfilt, sosfiltfilt, fftconvolve, resample_poly, lfilter
from scipy.ndimage import minimum_filter1d

HERE = os.path.dirname(os.path.abspath(__file__))
SR, BAR, S16 = 48000, 96000, 6000
N = 63 * SR
SWING = 420                      # off 16ths come 8.75 ms late; beats and 8ths are exact
TARGET_LUFS, CEIL = -14.0, 10 ** (-1.4 / 20)

# ------------------------------------------------------------------ helpers
def rng(seed): return np.random.default_rng(seed)
def hz(m): return 440.0 * 2 ** ((m - 69) / 12)
def db(x): return 10 ** (x / 20)
def T(bar, step=0):
    """Sample position of a 16th step in a 1-based bar."""
    s = int(round((bar - 1) * BAR + step * S16))
    return s + (SWING if step == int(step) and int(step) % 2 else 0)
def filt(x, kind, fc, order=2, zero=False):
    sos = butter(order, np.array(fc) / (SR / 2), kind, output='sos')
    return (sosfiltfilt if zero else sosfilt)(sos, x, axis=-1)
def edges(x, a=0.001, r=0.005):
    """Tiny fades so that nothing starts or stops with a click."""
    x = x.copy(); na, nr = max(1, int(a * SR)), max(1, int(r * SR))
    x[..., :na] *= np.sin(np.linspace(0, np.pi / 2, na)) ** 2
    x[..., -nr:] *= np.cos(np.linspace(0, np.pi / 2, nr)) ** 2
    return x
def adsr(n, a, d, s, r):
    """n = held samples; the release comes on top."""
    t = np.arange(n + int(r * SR)) / SR
    e = np.minimum(1, t / a) * (s + (1 - s) * np.exp(-np.maximum(0, t - a) / d))
    k = np.arange(len(t) - n) / max(1, len(t) - n)
    e[n:] *= (1 - k) ** 2
    return e
def buf(): return np.zeros((2, N))
def put(bus, at, x, g=1.0, pan=0.0):
    if at >= N: return
    if x.ndim == 1:
        a = (pan + 1) * np.pi / 4
        x = np.stack([x * np.cos(a), x * np.sin(a)]) * np.sqrt(2) * 0.85
    if at < 0: x = x[:, -at:]; at = 0
    n = min(x.shape[1], N - at)
    bus[:, at:at + n] += x[:, :n] * g
def curve(points):
    """Breakpoints (bar, value) -> one value per sample, straight lines between."""
    b, v = zip(*points)
    return np.interp(np.arange(N), [(q - 1) * BAR for q in b], v)
def logcurve(points): return np.exp(curve([(b, np.log(v)) for b, v in points]))

def tv_lowpass(x, fc, slope=4):
    """Moving low-pass, zero phase, done on short spectra (no zipper noise)."""
    W, H = 2048, 512
    win = np.sqrt(np.hanning(W + 1)[:-1]); f = np.fft.rfftfreq(W, 1 / SR)
    out = np.zeros_like(x)
    for c in range(2):
        p = np.pad(x[c], (W, W + H)); cnt = (len(p) - W) // H + 1
        idx = np.arange(W)[None] + H * np.arange(cnt)[:, None]
        F = np.fft.rfft(p[idx] * win, axis=1)
        ctr = np.clip(np.arange(cnt) * H - W // 2, 0, N - 1)
        F *= 1 / np.sqrt(1 + (f[None] / fc[ctr][:, None]) ** (2 * slope))
        y = np.fft.irfft(F, W, axis=1) * win; o = np.zeros(len(p))
        for k in range(4):                          # every 4th frame does not overlap
            fr = y[k::4]; s = k * H; o[s:s + fr.size] += fr.ravel()
        out[c] = o[W:W + N] / 2
    return out

# ------------------------------------------------------------- oscillators
_tab = {}
def saw_table(f):
    k = int(16500 / f)
    if k not in _tab:
        S = np.zeros(4097, complex); h = np.arange(1, min(k, 1400) + 1)
        S[h] = -1j / h * np.cos(h / len(h) * np.pi / 2.2)
        t = np.fft.irfft(S, 8192) * 8192 / 2 * 0.6
        _tab[k] = np.append(t, t[0])
    return _tab[k]
def saw(f, n, ph=0.0):
    t = saw_table(f); p = ((ph + np.arange(n) * f / SR) % 1) * 8192
    i = p.astype(int); w = p - i
    return t[i] * (1 - w) + t[i + 1] * w
def additive(f, n, fc, res=0.0, odd=1.0, kmax=48):
    """Saw-like tone, one sine per harmonic, through a moving low-pass (fc per sample)."""
    ph = 2 * np.pi * f * np.arange(n) / SR; out = np.zeros(n)
    for h in range(1, min(kmax, int(15000 / f)) + 1):
        r = h * f / fc
        g = 1 / np.sqrt(1 + r ** 6)
        if res: g = g + res * np.exp(-(np.log2(r) ** 2) / 0.10)
        out += np.sin(h * ph) / h * (odd if h % 2 == 0 else 1) * g
    return out

# ------------------------------------------------------------- instruments
def kick(v=1.0, long=False):
    n = int((0.42 if long else 0.30) * SR); t = np.arange(n) / SR
    f = 47 + 105 * np.exp(-t / 0.021) + 190 * np.exp(-t / 0.0045)
    b = np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t / (0.17 if long else 0.115))
    b = np.tanh(1.7 * b) / 0.94
    c = filt(rng(11).normal(size=n), 'band', (2200, 7500)) * np.exp(-t / 0.0028) * 0.33
    return edges(b + c, 0.0003, 0.05) * v
def clap(seed=0, bright=1.0):
    n = int(0.30 * SR); t = np.arange(n) / SR; o = []
    for c in range(2):
        z = rng(100 + seed * 2 + c).normal(size=n); e = np.zeros(n)
        for d, a in ((0, .75), (.0095, .7), (.0195, 1)):
            e += a * (t >= d) * np.exp(-np.maximum(0, t - d) / (0.0045 if d < .015 else 0.062))
        o.append(filt(z, 'band', (950, 6000 * bright), 1) * e)
    o = np.stack(o); m = o.mean(0)
    return edges((0.65 * m + 0.5 * o), 0.0003, 0.05) * 0.62
def snare(v=1.0, tune=192):
    n = int(0.24 * SR); t = np.arange(n) / SR
    b = np.sin(2 * np.pi * np.cumsum(tune * (1 + .6 * np.exp(-t / .008))) / SR) * np.exp(-t / .055)
    z = filt(rng(7).normal(size=n), 'high', 1500) * np.exp(-t / .062)
    return edges(0.62 * b + 0.27 * z, 0.0003, 0.04) * v
def hat(d, seed):
    n = int(min(0.4, d * 6) * SR); t = np.arange(n) / SR; r = rng(300 + seed)
    m = sum(np.sin(2 * np.pi * f * t + r.uniform(0, 6)) for f in (5870, 7130, 8290, 9340, 10910, 12370)) / 6
    x = filt(0.55 * r.normal(size=n) + 0.55 * m, 'high', 6800)
    x = filt(x, 'low', 15000, 1)
    return edges(x * np.exp(-t / d), 0.0004, 0.01) * 0.5
def shaker(seed):
    n = int(.075 * SR); t = np.arange(n) / SR
    return edges(filt(rng(400 + seed).normal(size=n), 'band', (4800, 11500)) * np.sin(np.pi * np.minimum(1, t / .070)) ** 2, .002, .01) * .3
def tom(m):
    n = int(.34 * SR); t = np.arange(n) / SR; f = hz(m)
    b = np.sin(2 * np.pi * np.cumsum(f * (1 + .55 * np.exp(-t / .018))) / SR) * np.exp(-t / .10)
    return edges(b + .12 * filt(rng(m).normal(size=n), 'band', (900, 4000)) * np.exp(-t / .012), .0005, .05)
def crash(seed, d=0.9, lo=3200):
    n = int(d * 4 * SR); t = np.arange(n) / SR; o = []
    for c in range(2):
        r = rng(500 + seed * 2 + c); z = r.normal(size=n)
        m = sum(np.sin(2 * np.pi * r.uniform(3000, 11000) * t + r.uniform(0, 6)) for _ in range(22)) / 6
        x = filt(z * .7 + m * .5, 'band', (lo, 13500), 1)
        o.append(x * (.55 * np.exp(-t / d) + .6 * np.exp(-t / .07)))
    return edges(np.stack(o), .0006, .2) * .32
def bass(m, n, v=1.0, bright=1.0):
    """Rubbery: the filter snaps open and falls, the pitch bends in from just above."""
    tot = n + int(.05 * SR); t = np.arange(tot) / SR; f = hz(m)
    fc = f * 1.5 + (240 + 1500 * bright * v) * np.exp(-t / .055) + 130 * bright
    x = additive(f, tot, fc, res=.38, odd=.75, kmax=36)
    x = x + .22 * np.interp(np.arange(tot) * 1.004, np.arange(tot), x)
    return np.tanh(edges(x * adsr(n, .003, .16, .55, .05)[:tot], .001, .01) * 1.15) * v
def sub(m, n, v=1.0):
    tot = n + int(.04 * SR); t = np.arange(tot) / SR; f = hz(m)
    x = np.sin(2 * np.pi * f * t) + .12 * np.sin(4 * np.pi * f * t)
    return edges(x * adsr(n, .006, .5, .85, .04)[:tot], .004, .015) * v
_pl = {}
def pluck(m, v=1.0, d=1.0, glass=1.0):
    """Glassy pluck: struck-bar partials, each dying at its own speed, and an FM tick."""
    key = (m, round(v, 2), d, glass)
    if key in _pl: return _pl[key]
    f = hz(m); n = int(min(2.6, 1.5 * d) * SR); t = np.arange(n) / SR; x = np.zeros(n)
    for r, a, k in ((1, 1, .42), (2, .42, .25), (3, .20, .15), (4.01, .17 * glass, .12), (5.02, .07 * glass, .08), (6.80, .09 * glass, .05), (9.2, .05 * glass, .03)):
        if r * f < 15000:
            x += a * (.45 + .55 * v) ** (r - 1) * np.sin(2 * np.pi * r * f * t + r) * np.exp(-t / (k * d))
    x += .22 * v * glass * np.sin(2 * np.pi * f * t + 2.2 * np.exp(-t / .02) * np.sin(2 * np.pi * 3.5 * f * t)) * np.exp(-t / .05)
    _pl[key] = edges(x, .0012, .2) * v * .5
    return _pl[key]
def lead(m, n, v=1.0):
    """The motif's body for the big sections: two detuned saws and a sine, short filter pluck."""
    tot = n + int(.12 * SR); t = np.arange(tot) / SR; f = hz(m); o = []
    fc = 1500 + 5200 * v * np.exp(-t / .11)
    for c, dt in enumerate((.9968, 1.0032)):
        o.append(additive(f * dt, tot, fc, .15, kmax=26) + .5 * additive(f, tot, fc, 0, kmax=16))
    return edges(np.stack(o) * adsr(n, .003, .22, .5, .12)[:tot], .001, .02) * v * .34
def ghost(notes, v=1.0):
    """The pet ghost: one gliding whistle with a slow wobble. notes = [(bar, step, len16, midi)]"""
    a = T(notes[0][0], notes[0][1]); e = T(notes[-1][0], notes[-1][1] + notes[-1][2]); n = e - a + SR // 2
    p = np.zeros(n); g = np.zeros(n)
    for b, s, l, m in notes:
        i = T(b, s) - a; p[i:] = m; g[i:i + l * S16 - 900] = 1
    al = 1 - np.exp(-1 / (.028 * SR)); p = lfilter([al], [1, al - 1], p - p[0]) + p[0]
    al = 1 - np.exp(-1 / (.045 * SR)); g = lfilter([al], [1, al - 1], g)
    t = np.arange(n) / SR
    p += (.05 + .20 * np.clip(g, 0, 1) ** 3) * np.sin(2 * np.pi * 5.3 * t + .6 * np.sin(t * 2.1))
    ph = 2 * np.pi * np.cumsum(hz(p)) / SR
    x = np.sin(ph) + .16 * np.sin(2 * ph) + .07 * np.sin(3 * ph)
    air = filt(rng(77).normal(size=n), 'band', (2500, 6000)) * .025
    return a, edges((x + air) * g, .005, .1) * v * .5
def chord_saw(ms, n, a, r, seed, voices=5, spread=.0060):
    n = int(n); tot = n + int(r * SR); o = np.zeros((2, tot)); R = rng(int(seed))
    for m in ms:
        for k in range(voices):
            u = (k / (voices - 1) * 2 - 1) if voices > 1 else 0
            s = saw(hz(m) * (1 + spread * u + R.normal() * 3e-4), tot, R.uniform())
            pn = (u * (1 if R.uniform() > .5 else -1) * .85 + 1) * np.pi / 4
            o += np.stack([s * np.cos(pn), s * np.sin(pn)])
    t = np.arange(tot); e = np.minimum(1, t / (a * SR)) * np.where(t > n, np.maximum(0, 1 - (t - n) / (r * SR)), 1)
    return edges(o * np.sin(e * np.pi / 2) ** 2, .001, .01) / (len(ms) * voices) ** .5 * .3
def stab(ms, seed, d=.16, top=6500):
    n = int(.6 * SR); t = np.arange(n) / SR
    x = chord_saw(ms, n - 2400, .0015, .05, seed, 5, .0075)[:, :n]
    dark = filt(x, 'low', 750); mid = filt(x, 'low', top)
    e = np.exp(-t / .05)
    return edges((mid * e + dark * (1 - e)) * np.exp(-t / d), .001, .05)
def boom(f0=95, f1=38, d=.55, n=1.6):
    n = int(n * SR); t = np.arange(n) / SR
    x = np.sin(2 * np.pi * np.cumsum(f1 + (f0 - f1) * np.exp(-t / .05)) / SR) * np.exp(-t / d)
    z = filt(rng(21).normal(size=n), 'low', 900) * np.exp(-t / .06) * .5
    return edges(np.tanh(1.3 * x) + z, .0005, .3)
def sweep(n, f0, f1, seed, power=2.0, q=.5):
    """Noise through a rising (or falling) band, in stereo; loudness follows t^power."""
    o = np.zeros((2, n)); t = np.linspace(0, 1, n); W, H = 1024, 256
    f = np.fft.rfftfreq(W, 1 / SR); win = np.sqrt(np.hanning(W + 1)[:-1])
    for c in range(2):
        z = rng(600 + seed * 2 + c).normal(size=n + 2 * W); y = np.zeros(n + 2 * W)
        for i in range(0, n + W, H):
            u = min(1, max(0, (i - W / 2) / n)); fc = f0 * (f1 / f0) ** u
            g = np.exp(-(np.log2(np.maximum(f, 20) / fc) ** 2) / (2 * q * q))
            y[i:i + W] += np.fft.irfft(np.fft.rfft(z[i:i + W] * win) * g) * win * np.sqrt(1500 / fc)
        o[c] = y[W:W + n]
    return edges(o * t ** power, .002, .004)
def riser_tone(n, m0, m1, power=1.7):
    t = np.linspace(0, 1, n); m = m0 + (m1 - m0) * t ** 1.6; o = []
    for dt in (-.07, .07):
        ph = 2 * np.pi * np.cumsum(hz(m + dt)) / SR
        o.append(sum(np.sin(h * ph) / h * (.25 + .75 * t) ** (h - 1) for h in range(1, 7)))
    return edges(np.stack(o) * t ** power, .01, .004) * .3

def ir(length, seed, lo, hi, pre):
    """Room: decaying noise, highs dying sooner, a few early reflections, left and right different."""
    n = int(length * 1.25 * SR); t = np.arange(n) / SR; o = []
    for c in range(2):
        r = rng(900 + seed * 2 + c); z = r.normal(size=n)
        x = filt(z, 'low', 900, 1) * np.exp(-6.9 * t / length) * 1.3 \
          + filt(z, 'band', (900, 4500), 1) * np.exp(-6.9 * t / (length * .72)) \
          + filt(z, 'high', 4500, 1) * np.exp(-6.9 * t / (length * .36)) * .8
        x *= np.minimum(1, t / .012)
        for _ in range(9): x[int(r.uniform(.004, .045) * SR)] += r.choice([-1, 1]) * r.uniform(2, 5)
        o.append(np.pad(filt(x, 'band', (lo, hi), 1), (int(pre * SR), 0)))
    o = np.stack(o); return edges(o / np.sqrt((o ** 2).sum(1, keepdims=True)), .0001, .1)
def verb(x, h): return np.stack([fftconvolve(x[c], h[c])[:N] for c in range(2)])
def pingpong(x, step, fb=.45, taps=6):
    """Echoes jumping left and right, duller every time."""
    o = np.zeros_like(x); m = filt(x.mean(0), 'high', 350)
    for k in range(1, taps + 1):
        m = filt(m, 'low', 5200, 1); d = k * step
        l = (.9, .25) if k % 2 else (.25, .9)
        for c in range(2): o[c, d:] += m[:N - d] * fb ** (k - 1) * l[c]
    return o

# ------------------------------------------------------------------ score
# D minor, resolving to F major at the end. Voicings for pads, bass root per chord.
CH = {'Dm': ([53, 57, 60, 64, 69], 38), 'Bb': ([53, 57, 60, 62, 69], 34), 'F': ([53, 57, 60, 67, 69], 29),
      'C': ([52, 55, 60, 62, 67], 36), 'A7': ([52, 55, 61, 64, 69], 33), 'Gm': ([53, 58, 62, 65, 69], 31),
      'Am': ([52, 55, 60, 64, 67], 33), 'Csus': ([53, 55, 60, 65, 70], 36), 'C7': ([52, 55, 60, 64, 70], 36)}
SONG = {5: 'Dm', 6: 'Bb', 7: 'F', 8: 'C', 9: 'Bb', 10: 'C', 11: 'Am', 12: 'Dm', 13: 'Gm', 14: 'Bb', 15: 'Csus',
        16: 'Dm', 17: 'Bb', 18: 'F', 19: 'C', 20: 'Dm', 21: 'Bb', 22: 'F', 23: 'C', 24: 'Bb', 25: 'C',
        26: 'Bb', 27: 'Gm', 28: 'Csus', 29: 'F'}
def chord_at(bar, step=0):
    if bar == 19 and step >= 8: return CH['A7']
    if bar == 28 and step >= 8: return CH['C7']
    return CH[SONG[bar]]
# The motif: A D E F E C -> D, and its answer C F G A G E -> G. Only the ending lands the answer on F.
CALL = [(0, 69), (3, 74), (6, 76), (8, 77), (11, 76), (14, 72)]
ANSWER = [(0, 72), (3, 77), (6, 79), (8, 81), (11, 79), (14, 76)]
VEL = {0: .92, 3: .74, 6: .80, 8: 1.0, 11: .76, 14: .82}

B = {k: buf() for k in 'kick drums hats perc bass sub motif lead arp blocks pad stab ghost fx sky room hit'.split()}
kicks = []
def K(bar, step, v=1.0, long=False):
    kicks.append((T(bar, step), v)); put(B['kick'], T(bar, step), kick(v, long))
def motif_bar(bar, notes, inst, g=1.0, oct=0, d=1.0):
    for i, (s, m) in enumerate(notes):
        at = T(bar, s); v = VEL[s]
        if 'p' in inst: put(B['motif'], at, pluck(m + oct, v, d), g, (-.22, .18)[i % 2])
        if 'l' in inst: put(B['lead'], at, lead(m + oct, int(2.2 * S16), v), g)
def land(bar, m, inst, g=1.0, oct=0, d=1.6, hold=6):
    if 'p' in inst: put(B['motif'], T(bar), pluck(m + oct, .95, d), g)
    if 'l' in inst: put(B['lead'], T(bar), lead(m + oct, hold * S16, .95), g)
def arp(bar, g, steps=range(16), up=12):
    ORD = (0, 2, 4, 1, 3, 2, 4, 3, 1, 4, 2, 3, 0, 3, 4, 2)
    for s in steps:
        v = (.62, .34, .50, .40)[s % 4] * rng(bar * 40 + s).uniform(.86, 1.1)
        put(B['arp'], T(bar, s), pluck(chord_at(bar, s)[0][ORD[s]] + up, round(v, 2), .5, .7), g, .62 * np.sin(s * 1.9 + bar))
def bassline(bar, pat, g=1.0, bright=1.0, subg=1.0):
    for i, (s, o, l) in enumerate(pat):
        r = chord_at(bar, s)[1]; v = (.98, .8, .88, .76)[i % 4]
        m = r + o if r + o > 30 or o else r + 12
        put(B['bass'], T(bar, s), bass(m, int(l * S16 * .86), v, bright), g)
        if o in (0, 12) and l >= 1: put(B['sub'], T(bar, s), sub(r, int(l * S16 * .92), .9), g * subg * (1 if o == 0 else .7))
BASS_A = [(0, 0, 2.6), (3, 0, 1), (6, 12, 1.4), (8, 0, 2.4), (11, 0, 1.2), (14, 10, 1.4)]
BASS_A2 = [(0, 0, 2.6), (3, 0, 1), (6, 12, 1.4), (8, 0, 1.6), (10, 7, 1), (11, 12, 1.2), (14, 0, 1.2), (15, 7, .8)]
BASS_D = [(0, 0, 1.7), (2, 0, 1), (3, 12, .8), (6, 0, 1), (7, 12, .8), (8, 0, 1.7), (10, 0, 1), (11, 12, .8), (14, 0, 1), (15, 10, .8)]
BASS_G = [(0, 0, 4.5), (6, 0, 1), (7, 12, 1), (10, 0, 2.2), (13, 10, .8), (14, 12, 1.2)]
def hats(bar, g=1.0, opens=True, sh=True, closed=(2, 6, 10, 14), skip=()):
    for s in range(16):
        if s in skip: continue
        r = rng(bar * 100 + s)
        if s in closed: put(B['hats'], T(bar, s), hat(.10 if opens else .035, s % 5), g * r.uniform(.85, 1.05), .22)
        elif s % 4: put(B['hats'], T(bar, s), hat(.020, 5 + s % 3), g * .42 * r.uniform(.7, 1.1), -.30 if s % 2 else .30)
        if sh: put(B['perc'], T(bar, s) - 1200, shaker(s % 7), g * (.75, .4, 1, .5)[s % 4] * r.uniform(.8, 1.1), .45)
def C(bar, step, g=1.0, sn=.0):
    put(B['drums'], T(bar, step), clap((bar + step) % 4), g)
    if sn: put(B['drums'], T(bar, step), snare(sn), g)
def pad(bar, bars, ms, g=1.0, a=.25, r=.6, up=0):
    put(B['pad'], T(bar), chord_saw([m + up for m in ms], bars * BAR, a, r, bar * 7 + up), g)
def swell(bar_end, beats, g, seed, lo=700, hi=9000):
    """A backwards breath that ends exactly on a downbeat."""
    n = int(beats * SR / 2); put(B['fx'], T(bar_end) - n, sweep(n, lo, hi, seed, 3.0, .8), g)
def stars(bar, pcs, g=.2, count=5, seed=0, start=0, span=16):
    r = rng(1200 + bar + seed)
    for s in sorted(r.choice(np.arange(start, start + span), count, replace=False)):
        put(B['sky'], T(bar, int(s)), pluck(int(r.choice(pcs)) + 24, .5, .5, 1.2), g * r.uniform(.6, 1), r.uniform(-.85, .85))

# --- bars 1-4: cold open. Air, a breath of D and A, a heartbeat from bar 3.
t = np.arange(8 * SR + 24000) / SR
air = np.stack([filt(filt(rng(31 + c).normal(size=len(t)), 'low', 500, 1), 'high', 90, 1) for c in range(2)])
put(B['room'], 0, edges(air * np.interp(t, [0, .35, 7.4, 8.4], [0, 1, 1, 0]), .05, .05), .020)
put(B['room'], 0, chord_saw([50, 57, 62], 8 * SR - 4800, 3.5, .5, 3, 3, .003), .20)
put(B['room'], 4 * SR, chord_saw([64, 69], 4 * SR - 4800, 3.2, .5, 4, 3, .003), .13)
for b in (3, 4):
    for q in range(4):
        put(B['sub'], T(b, q * 4), edges(sub(38, 7000, .5) * np.exp(-np.arange(7000 + 1920) / 3000), .01, .02), .38 + .08 * q + .30 * (b - 3))
put(B['motif'], T(4, 8), pluck(69, .35, 1.4), .34, -.2); put(B['motif'], T(4, 11), pluck(74, .35, 1.4), .38, .2); put(B['motif'], T(4, 14), pluck(76, .4, 1.4), .44)
swell(5, 2, .34, 1)

# --- bars 5-8: lift. One wooden "block" note on every beat, climbing.
for b in range(5, 9):
    for q in range(4):
        if not (b == 8 and q == 3): K(b, q * 4)
        put(B['blocks'], T(b, q * 4), pluck(chord_at(b)[0][(0, 1, 2, 4)[q]] + 0, .95, .55, 1.6), .95, (-.35, .35, -.15, .15)[q])
    bassline(b, BASS_A if b % 2 else BASS_A2, .95, .75)
    for s in (4, 12): C(b, s, .62 if b < 7 else .85)
    hats(b, .55 if b < 7 else .8, opens=b >= 7, sh=b >= 7)
    if b >= 7: arp(b, .32)
    pad(b, 1, chord_at(b)[0][:4], .34 if b < 7 else .5, .02, .15)
motif_bar(5, CALL, 'p'); land(6, 74, 'p'); motif_bar(7, ANSWER, 'p'); land(8, 79, 'p')
put(B['motif'], T(6, 8), pluck(69, .6), .7, .3); put(B['motif'], T(6, 11), pluck(72, .55), .7, -.3); put(B['motif'], T(6, 14), pluck(67, .5), .6, .3)
put(B['hit'], T(5), boom(90, 44, .28, .9), .42); put(B['fx'], T(5), crash(0, .5), .42)
for s, m in ((12, 50), (13, 50), (14, 45), (15, 41)): put(B['drums'], T(8, s), tom(m), .55 + .08 * (s - 12), (s - 13.5) * .3)
put(B['drums'], T(8, 14), snare(.7), .7); swell(9, 2, .5, 2)

# --- bars 9-12: the look. Colour and sky: wide pad, stars, the ghost sings.
for b in range(9, 13):
    for q in range(4):
        if not (b == 12 and q == 3): K(b, q * 4)
        put(B['blocks'], T(b, q * 4), pluck(chord_at(b)[0][(4, 2, 3, 1)[q]], .8, .55, 1.4), .55, (-.35, .35, -.15, .15)[q])
    bassline(b, BASS_A2 if b % 2 else BASS_A, .95, .95)
    for s in (4, 12): C(b, s, .85, .28)
    hats(b, .9); arp(b, .52)
    pad(b, 1, chord_at(b)[0], .95, .05, .5); pad(b, 1, chord_at(b)[0][1:], .42, .10, .6, up=12)
    stars(b, chord_at(b)[0], .30, 6)
a, x = ghost([(9, 0, 6, 77), (9, 6, 6, 74), (9, 12, 4, 77), (10, 0, 10, 79), (10, 10, 3, 76), (10, 13, 3, 79),
              (11, 0, 6, 84), (11, 6, 6, 79), (11, 12, 4, 76), (12, 0, 12, 77)]); put(B['ghost'], a, x, .62)
for s, m in ((3, 69), (6, 72), (8, 76)): put(B['motif'], T(10, s), pluck(m, .6), .6, .3)
motif_bar(12, CALL[:4], 'p', .75)
put(B['hit'], T(9), boom(90, 40, .32, 1), .45); put(B['fx'], T(9), crash(1, .8), .55)
for s, m in ((10, 53), (11, 50), (12, 48), (13, 45), (14, 41), (15, 38)): put(B['drums'], T(12, s), tom(m), .5 + .05 * (s - 10), (13 - s) * .2)

# --- bars 13-15: hush. The motif remembered slowly, the riser, a held breath.
put(B['hit'], T(13), boom(80, 36, .6, 2), .42); put(B['fx'], T(13), crash(2, .9, 2000), .40)
pad(13, 1, CH['Gm'][0], .95, .04, .5); pad(14, 1, CH['Bb'][0], 1.0, .1, .5)
pad(15, .5, CH['Csus'][0], 1.05, .1, .2); pad(15.5, .4375, CH['A7'][0], 1.15, .06, .01)
pad(15, .9375, [81, 88], .45, 1.4, .01)
for b, s, m in ((13, 0, 69), (13, 6, 74), (13, 12, 76), (14, 0, 77), (14, 6, 76), (14, 12, 72), (15, 0, 74)): put(B['motif'], T(b, s), pluck(m, .55, 1.7, .8), .75, (-.2, .2)[s % 4 // 2])
for b, s in ((13, 0), (13, 8), (14, 0), (14, 8)): put(B['sub'], T(b, s), sub(chord_at(b)[1], int(7 * S16), .6), .6)
n = T(15, 15) - T(14)
put(B['fx'], T(14), sweep(n, 350, 10500, 3, 2.1, .6), .72); put(B['fx'], T(14), riser_tone(n, 57, 81), .40)
for s in range(8): put(B['drums'], T(14, s * 2), snare(.5, 170), .10 + .02 * s)
for s in range(12): put(B['drums'], T(15) + s * S16, snare(.6, 180 + 5 * s), .26 + .035 * s)
for s in range(6): put(B['drums'], T(15, 12) + s * S16 // 2, snare(.7, 250 + 14 * s), .62 + .05 * s)

# --- bars 16-19: the drop. A whole-look flip on every beat and half bar.
for b in range(16, 20):
    for q in range(4):
        if not (b == 19 and q == 3): K(b, q * 4, 1.0, q in (0,))
        ms = chord_at(b, q * 4)[0]
        shape = ([m for m in ms], ms[1:] + [ms[1] + 12], ms[1:] + [ms[2] + 12], ms[2:] + [ms[2] + 12])[q]
        put(B['stab'], T(b, q * 4), stab([m + 12 for m in shape] + ms[:2], b * 4 + q, (.26, .11, .20, .11)[q]), (1.0, .66, .88, .66)[q])
    for s in ((10, 14) if b % 2 else (14,)): K(b, s if b != 19 else 7, .62)
    bassline(b, BASS_D, 1.0, 1.35, 1.05)
    for s in (4, 12): C(b, s, 1.0, .62)
    hats(b, 1.05); arp(b, .55); arp(b, .22, range(0, 16, 2), 24)
    pad(b, .5, chord_at(b)[0], .85, .01, .12); pad(b + .5, .5, chord_at(b, 8)[0][1:] + [chord_at(b, 8)[0][1] + 12], .85, .01, .12)
    stars(b, chord_at(b)[0], .30, 5)
    put(B['hit'], T(b, 8), boom(100, 46, .16, .6), .30)
    put(B['fx'], T(b, 8), crash(b, .22, 4500), .30)
    put(B['fx'], T(b), crash(b + 10, .8 if b in (16, 18) else .4), .85 if b == 16 else .55)
motif_bar(16, CALL, 'pl'); land(17, 74, 'pl'); motif_bar(18, ANSWER, 'pl'); land(19, 79, 'pl')
for s, m in ((8, 81), (11, 77), (14, 72)): put(B['lead'], T(17, s), lead(m, 2 * S16, .8), .75); put(B['motif'], T(17, s), pluck(m, .8), .8)
for s, m in ((8, 76), (10, 79), (12, 81), (14, 85)): put(B['lead'], T(19, s), lead(m, int(1.6 * S16), .85), .8); put(B['motif'], T(19, s), pluck(m, .85), .8)
motif_bar(16, CALL, 'p', .42, 12); motif_bar(18, ANSWER, 'p', .36, 12)
put(B['hit'], T(16), boom(120, 36.7, .6, 1.8), .85); put(B['hit'], T(18), boom(110, 43.6, .35, 1.2), .5)
for s, v in ((13, .45), (15, .55)): put(B['drums'], T(17, s), snare(v), .7)
for s in range(8, 16):
    if s % 2 or s > 12: put(B['drums'], T(19, s), snare(.5 + .05 * (s - 8), 190 + 8 * (s - 8)), .75)
swell(18, 1, .4, 4); swell(20, 2, .6, 5)

# --- bars 20-25: groove. Broken beat, bass in front, one marked accent per bar.
for b in range(20, 26):
    four = b >= 24
    for s, v in ([(0, 1), (4, .9), (8, .95), (12, .9)] if four else [(0, 1), (7, .7), (10, .88)]): K(b, s, v, s == 0)
    if b == 23: K(b, 15, .55)
    ms = chord_at(b)[0]
    put(B['stab'], T(b), stab([m + 12 for m in ms] + ms[:2], b * 4, .30, 5500), 1.0)
    put(B['hit'], T(b), boom(110, 42, .26, 1), .55); put(B['fx'], T(b), crash(b, .45), .55)
    bassline(b, BASS_A2 if four else BASS_G, 1.0, 1.15)
    for s in (4, 12): C(b, s, .85, .5)
    if not four: put(B['drums'], T(b, 9), snare(.28), .5, -.2); put(B['drums'], T(b, 15), snare(.24), .5, .2)
    hats(b, .72, closed=(2, 6, 10, 14) if four else (6, 14), sh=True)
    arp(b, .30 if not four else .48, range(2, 16)); pad(b, 1, ms, .42 if not four else .75, .02, .2)
# call and response: bass and ghost answer the motif
motif_bar(20, CALL, 'p', .85); land(21, 74, 'p', .85)
for s, m in ((6, 62), (8, 65), (11, 69)): put(B['blocks'], T(21, s), pluck(m, .9, .6, 1.6), .8, (s - 8) * .12)
a, x = ghost([(21, 10, 3, 77), (21, 13, 3, 79), (22, 0, 10, 81), (22, 10, 3, 79), (22, 13, 3, 77), (23, 0, 10, 79)]); put(B['ghost'], a, x, .55)
for s, m in ((4, 60), (6, 65), (8, 67), (11, 69), (14, 67)): put(B['blocks'], T(22, s), pluck(m, .85, .6, 1.6), .7, (s - 8) * .08)
for s, m in ((10, 67), (12, 72), (14, 76)): put(B['motif'], T(23, s), pluck(m, .75), .75)
motif_bar(24, CALL, 'pl', .72); land(25, 76, 'pl', .72, hold=4)
for s, m in ((6, 74), (8, 76), (11, 79), (14, 84)): put(B['motif'], T(25, s), pluck(m, .8), .85); put(B['lead'], T(25, s), lead(m, 2 * S16, .7), .6)
for s, m in ((12, 53), (13, 50), (14, 48), (15, 45)): put(B['drums'], T(23, s), tom(m), .5, (s - 13.5) * .3)
for s in (10, 12, 13, 14, 15): put(B['drums'], T(25, s), snare(.4 + .06 * (s - 10), 200), .7)
swell(22, 1, .3, 6); swell(24, 2, .4, 7); swell(26, 2, .65, 8)

# --- bars 26-28: lift-out. Everything wide, the motif in octaves, climbing to the last bar.
for b in range(26, 29):
    for q in range(4):
        if b < 28 or q < 3: K(b, q * 4, 1, q == 0)
    bassline(b, BASS_D if b < 28 else BASS_D[:7], 1.0, 1.25)
    for s in (4, 12):
        if (b, s) != (28, 12): C(b, s, .95, .55)
    hats(b, 1.0, skip=(14, 15) if b == 28 else ()); arp(b, .55, range(16) if b < 28 else range(14))
    arp(b, .20 + .08 * (b - 26), range(0, 14, 2), 24)
    h = 1 if b < 28 else .5
    pad(b, h, chord_at(b)[0], 1.0, .03, .3 if b < 28 else .05); pad(b, h, chord_at(b)[0][1:], .65, .05, .3 if b < 28 else .05, up=12)
    stars(b, chord_at(b)[0], .32, 8, span=14)
    ms = chord_at(b)[0]; put(B['stab'], T(b), stab([m + 12 for m in ms] + ms[:2], b * 4, .28), .85)
    put(B['fx'], T(b), crash(b, .9), .75 if b == 26 else .5); put(B['hit'], T(b), boom(110, 42, .35, 1.2), .5)
pad(28.5, .4375, CH['C7'][0], 1.05, .02, .01); pad(28.5, .4375, CH['C7'][0][1:], .75, .02, .01, up=12)
motif_bar(26, CALL, 'pl', .95); motif_bar(26, CALL, 'p', .42, 12); land(27, 74, 'pl', .95)
for s, m in ((6, 77), (8, 79), (11, 81), (14, 82)): put(B['motif'], T(27, s), pluck(m, .85), .9); put(B['lead'], T(27, s), lead(m, int(2.2 * S16), .8), .85)
motif_bar(28, ANSWER, 'pl', 1.05); motif_bar(28, ANSWER, 'p', .5, 12)
a, x = ghost([(26, 0, 10, 81), (26, 10, 6, 84), (27, 0, 10, 86), (27, 10, 6, 82), (28, 0, 8, 84), (28, 8, 6, 88)]); put(B['ghost'], a, x, .40)
n = T(28, 15) - T(27); put(B['fx'], T(27), sweep(n, 500, 11000, 9, 2.4, .7), .75); put(B['fx'], T(27), riser_tone(n, 60, 84), .22)
for s in range(8, 15): put(B['drums'], T(28) + s * S16, snare(.55, 200 + 9 * (s - 8)), .45 + .06 * (s - 8))

# --- bar 29: the end. One F major chord; the answer finally comes home to F.
K(29, 0, 1.0, True); FEND = [41, 48, 53, 57, 60, 67, 69, 72]
put(B['hit'], T(29), boom(130, 43.65, .75, 3), .95); put(B['fx'], T(29), crash(40, 1.3), .95)
put(B['drums'], T(29), clap(1), 1.1); put(B['drums'], T(29), snare(.7), .8)
put(B['stab'], T(29), stab([m + 12 for m in FEND[2:]] + FEND[2:4], 999, .45), 1.6)
x = chord_saw(FEND[1:] + [77, 81], 4 * SR, .002, .5, 998, 5); x *= np.exp(-np.arange(x.shape[1]) / SR / 1.25); put(B['pad'], T(29), x, 1.7)
x = sub(29, 3 * SR, 1.0); put(B['sub'], T(29), edges(x * np.exp(-np.arange(len(x)) / SR / .9), .002, .3), 1.0)
for i, m in enumerate((53, 60, 65, 69, 72, 77, 79, 84, 89)): put(B['motif'], T(29), pluck(m, .9, 2.6, 1.1), .62, (-.6, .5, 0, -.4, .4, 0, .6, -.6, .2)[i])
put(B['lead'], T(29), lead(77, 3 * S16, .9), .7)

# -------------------------------------------------------------------- mix
B['pad'] = tv_lowpass(filt(B['pad'], 'high', 170), logcurve([(1, 700), (5, 900), (6.9, 1700), (9, 2600), (11, 4600), (12.9, 6500), (13, 4200), (14, 900), (14.2, 700), (15.2, 1900), (15.94, 6500), (16, 7500), (19.9, 9000), (20, 2600), (23.9, 3400), (24, 4200), (25.9, 7000), (26, 8000), (28.9, 12000), (29, 10000), (30, 2600), (32, 700)]), 2)
B['arp'] = tv_lowpass(filt(B['arp'], 'high', 260), logcurve([(1, 1500), (7, 1400), (8.9, 4500), (9, 7000), (13, 9000), (16, 12000), (19.95, 12000), (20, 3500), (24, 6000), (26, 12000), (32, 12000)]), 2)
B['motif'] = tv_lowpass(filt(B['motif'], 'high', 200), logcurve([(1, 1800), (4.4, 2200), (4.99, 6000), (5, 11000), (12.9, 12000), (13, 5000), (14.9, 1700), (15.9, 2500), (16, 14000), (32, 14000)]), 2)
B['room'] = tv_lowpass(B['room'], logcurve([(1, 350), (3, 600), (4.9, 1500), (32, 1500)]), 2)
B['stab'] = filt(B['stab'], 'high', 190); B['lead'] = filt(B['lead'], 'high', 260); B['ghost'] = filt(B['ghost'], 'high', 300)
B['bass'] = filt(B['bass'], 'high', 85); B['blocks'] = filt(B['blocks'], 'high', 130)

def dip(x, f0, gain, width=.55):
    """Gentle bell cut, to take the boxiness out of pads and reverb."""
    w = f0 * 2 ** width; return x + (db(gain) - 1) * filt(x, 'band', (f0 / 2 ** width, w), 1, True)
B['pad'] = dip(B['pad'], 360, -4)

def duck(depth, rel):
    """Sidechain: everything named here steps back when the kick lands."""
    g = np.ones(N); n = int(.45 * SR); t = np.arange(n) / SR
    s = np.minimum(1, (t / rel)) ; s = s * s * (3 - 2 * s)
    for at, v in kicks:
        e = 1 - depth * v * (1 - s); m = min(n, N - at); g[at:at + m] = np.minimum(g[at:at + m], e[:m])
    k = 96; return np.convolve(np.pad(g, (k // 2, k - k // 2 - 1), 'edge'), np.ones(k) / k, 'valid')
D_low, D_pad, D_soft = duck(.80, .15), duck(.62, .27), duck(.28, .20)

LEVEL = dict(kick=-6.0, drums=-1.0, hats=-5.5, perc=-7.5, bass=-10.0, sub=-10.0, motif=-6.0, lead=-6.0, arp=-4.5, blocks=-8.0, pad=-2.5, stab=7.5, ghost=-12.5, fx=-9.0, sky=-5.0, room=-6.0, hit=-6.5)
for k in B: B[k] *= db(LEVEL[k])
B['bass'] *= D_low; B['sub'] *= D_low; B['pad'] *= D_pad; B['arp'] *= D_pad ** .7
for k in ('motif', 'lead', 'ghost', 'stab'): B[k] *= D_soft
B['hit'][:, :T(29)] *= (D_low ** .5)[:T(29)]

room_ir, hall_ir = ir(.55, 1, 250, 9500, .006), ir(2.7, 2, 280, 8500, .024)
echo = pingpong(B['motif'] + .55 * B['lead'] + .7 * B['ghost'] + .5 * B['sky'], 3 * S16)
echo *= D_soft
send = lambda **k: sum(B[n] * g for n, g in k.items())
fx_room = verb(send(drums=.42, blocks=.38, stab=.22, hats=.12, arp=.15, motif=.18), room_ir)
hall_amt = curve([(1, 1.2), (5, .8), (9, 1.1), (13, 1.5), (15.9, 1.6), (16, .85), (20, .7), (26, 1.1), (28.99, 1.1), (29, 1.3), (32, 1.3)])
fx_hall = verb((send(motif=.34, lead=.22, ghost=.65, pad=.22, stab=.20, arp=.22, sky=.7, fx=.22, blocks=.10, drums=.07, room=.3) + .35 * echo) * hall_amt, hall_ir)
fx_hall = dip(filt(fx_hall, 'high', 220), 400, -4) * D_pad ** .6
echo_amt = curve([(1, .5), (5, .30), (9, .42), (13, .6), (16, .30), (20, .42), (24, .30), (29, .5), (32, .5)])
B['echo'], B['room_verb'], B['hall'] = echo * echo_amt, fx_room * .75, fx_hall * .85

# section rides, and a pulled-back moment before each big arrival
ride = db(curve([(1, 2), (5, -.6), (8.99, -.4), (9, .2), (12.99, .3), (13, -1.5), (15.94, -.5), (16, 1.6), (19.99, 1.6), (20, -.6), (23.99, -.5), (24, 0), (25.99, .2), (26, .2), (29, .6), (32, .6)]))
mix = sum(B.values()) * ride

def lufs(x):
    """Integrated loudness, BS.1770 with both gates (48 kHz filter values)."""
    y = lfilter([1.53512485958697, -2.69169618940638, 1.19839281085285], [1, -1.69065929318241, .73248077421585], x, axis=1)
    y = lfilter([1, -2, 1], [1, -1.99004745483398, .99007225036621], y, axis=1)
    c = np.cumsum(np.pad((y ** 2).sum(0), (1, 0))); i = np.arange(0, x.shape[1] - 19200, 4800)
    p = (c[i + 19200] - c[i]) / 19200; p = p[p > 10 ** ((-70 + .691) / 10)]
    q = p[p > p.mean() * .1]; return -.691 + 10 * np.log10(q.mean()) if len(q) else -99.
def glue(x, thr=-17, ratio=2.0, att=.012, rel=.16):
    """Slow, gentle compressor for the whole mix."""
    H = 48; m = filt(x, 'high', 90); p = (m ** 2).mean(0).reshape(-1, H).mean(1)
    a, r = np.exp(-H / SR / att), np.exp(-H / SR / rel); e = 0; g = np.zeros(len(p))
    for i, v in enumerate(p):
        k = a if v > e else r; e = k * e + (1 - k) * v
        g[i] = min(0, (thr - 10 * np.log10(e + 1e-12)) * (1 - 1 / ratio))
    return x * db(np.interp(np.arange(x.shape[1]), np.arange(len(p)) * H + H, g))
def limiter(x, ceil=CEIL, rel=.07):
    """Looks 2 ms ahead at the 4x oversampled peak; delays nothing."""
    H = 12; o = np.abs(resample_poly(x, 4, 1, axis=1)).max(0).reshape(-1, H * 4).max(1)
    need = minimum_filter1d(np.minimum(1, ceil / np.maximum(o, 1e-9)), 17); k = np.exp(-H / SR / rel)
    g = np.empty(len(need)); c = 1.
    for i, v in enumerate(need): c = min(v, 1 - (1 - c) * k); g[i] = c
    g = np.convolve(np.pad(g, 4, 'edge'), np.ones(9) / 9, 'valid')
    return x * np.interp(np.arange(x.shape[1]), np.arange(len(g)) * H + H / 2, g), g
def soft(x, drive):
    """Soft clip at 4x so the new harmonics do not fold back."""
    u = resample_poly(x, 4, 1, axis=1) * drive
    return resample_poly(np.tanh(u) / drive, 1, 4, axis=1)

def master(m):
    m = filt(m, 'high', 26)
    mid, side = m.mean(0), (m[0] - m[1]) / 2
    side = filt(side, 'high', 140)                      # low end in the middle
    m = np.stack([mid + side, mid - side]); m = glue(m)
    m = m + .10 * filt(m, 'high', 4500, 1)              # a little air
    m[:, T(15, 15):T(16)] *= 0                          # the held breath before 0:30 (exact)
    f = int(.012 * SR); m[:, T(15, 15) - SWING - f:T(15, 15) - SWING] *= np.linspace(1, 0, f) ** 2
    m[:, T(15, 15) - SWING:T(16)] = 0
    f = int(1.6 * SR); m[:, -f:] *= np.cos(np.linspace(0, np.pi / 2, f)) ** 2
    g = db(TARGET_LUFS - lufs(m))
    for _ in range(6):
        y, gr = limiter(soft(m * g, .85)); y[:, T(15, 15) - SWING:T(16)] = 0
        g *= db(TARGET_LUFS - lufs(y))
    return y, gr

# ---------------------------------------------------------- files, effects
def write(name, x, peak=None):
    if x.ndim == 1: x = np.stack([x, x])
    if peak is not None: x = x / np.abs(x).max() * db(peak)
    d = np.round(np.clip(x, -1, 1) * (2 ** 23 - 1)).astype('<i4').T.ravel()
    b = d.view(np.uint8).reshape(-1, 4)[:, :3].tobytes()
    with wave.open(os.path.join(HERE, name), 'wb') as w:
        w.setnchannels(2); w.setsampwidth(3); w.setframerate(SR); w.writeframes(b)
def tail(x, h, wet, extra):
    x = np.pad(np.atleast_2d(x) * np.ones((2, 1)), ((0, 0), (0, int(extra * SR))))
    w = np.stack([fftconvolve(x[c], h[c])[:x.shape[1]] for c in range(2)])
    return edges(x + wet * w, .0001, min(.3, extra * .6))

def key(seed, body=230, size=1.0, up=.052):
    r = rng(2000 + seed); n = int(.13 * SR); t = np.arange(n) / SR; f = body * r.uniform(.9, 1.12)
    def hit(d, a, lo, hi, dec):
        z = filt(r.normal(size=n), 'band', (lo, hi)) * np.exp(-t / dec); k = int(d * SR)
        return np.pad(z, (k, 0))[:n] * a
    x = hit(0, .9, 1700 * r.uniform(.9, 1.1), 5200 * r.uniform(.9, 1.1), .0032) + hit(.0045, .5, 700, 2600, .006)
    x += .62 * size * np.sin(2 * np.pi * f * t * (1 + .10 * np.exp(-t / .01))) * np.exp(-t / (.014 * size))
    x += .14 * np.sin(2 * np.pi * f * 4.7 * t) * np.exp(-t / .006)
    x += hit(up * r.uniform(.85, 1.2), .20, 2300, 6000, .0028)
    return edges(filt(x, 'low', 7500, 1), .0003, .02)

def effects():
    for i in range(6): write(f'sfx/key_{i + 1}.wav', key(i), -12 + rng(i).uniform(-1.2, .8))
    n = int(.32 * SR); t = np.arange(n) / SR
    x = np.zeros(n); k = key(40, 150, 2.1, .075); x[:len(k)] += k
    x += .38 * np.sin(2 * np.pi * np.cumsum(82 + 90 * np.exp(-t / .010)) / SR) * np.exp(-t / .038)
    tick = np.zeros(n)
    for m, a, d in ((86, .26, .060), (93, .15, .045), (98, .06, .025)): tick += a * np.sin(2 * np.pi * hz(m) * t) * np.exp(-t / d)
    write('sfx/cmd_s.wav', tail(edges(x + np.pad(tick, (96, 0))[:n], .0003, .08), room_ir, .10, .12), -5)
    n = int(.4 * SR); t = np.arange(n) / SR
    x = .9 * np.sin(2 * np.pi * np.cumsum(73.4 + 120 * np.exp(-t / .014)) / SR) * np.exp(-t / .075)
    x += .55 * filt(rng(3).normal(size=n), 'band', (500, 3500)) * np.exp(-t / .009)
    p = pluck(62, .9, .4, 1.6)[:n]; x += .75 * np.pad(p, (0, n - len(p)))
    write('sfx/drop_small.wav', tail(edges(x, .0003, .1), room_ir, .16, .2), -5)
    b = boom(150, 36.7, .42, 1.5); x = np.stack([b, b]) * .62
    c = crash(60, .28, 1800); x[:, :c.shape[1]] += c[:, :x.shape[1]] * 1.5
    s = stab([50, 57, 62, 69, 74], 61, .16); x[:, :s.shape[1]] += s * 2.6
    kk = kick(.8, True); x[:, :len(kk)] += kk * .8
    x = np.tanh(x * .9)
    write('sfx/drop_big.wav', tail(edges(x, .0003, .3), hall_ir, .16, .7), -2)
    def whoosh(n, pk, seed, f0, f1, f2):
        t = np.arange(n) / n; o = []
        up = sweep(int(n * pk), f0, f1, seed, 2.6, .75); dn = sweep(n - int(n * pk), f2, f1, seed + 1, 2.0, .75)[:, ::-1]
        e = int(.004 * SR); x = np.concatenate([up, dn], 1)
        j = up.shape[1]; y = x.copy(); r = min(.012 * SR, n - j); r = int(r)
        # overlap the two halves so the peak has no gap
        w = np.sin(np.linspace(0, np.pi, 2 * r)) ** 2
        z = np.stack([filt(rng(700 + seed + c).normal(size=2 * r), 'band', (f1 * .55, min(15000, f1 * 1.7)), 1) for c in range(2)])
        y[:, j - r:j + r] += z * w * np.abs(x[:, j - 4 * r:j - r]).std() / z.std() * .9
        return edges(y, .003, .02)
    write('sfx/whoosh_in.wav', whoosh(int(.45 * SR), .78, 1, 350, 4200, 900), -8)
    write('sfx/whoosh_out.wav', whoosh(int(.40 * SR), .25, 5, 1100, 3800, 260), -8)
    n = 4 * SR - 6000
    x = sweep(n, 350, 10500, 13, 1.9, .6) * .9 + riser_tone(n, 57, 81) * .9
    write('sfx/riser.wav', np.pad(x, ((0, 0), (0, 6000))), -6)
    n = int(.5 * SR); x = np.zeros((2, n)); r = rng(88)
    for i, (d, m) in enumerate(((0, 98), (.028, 105), (.052, 101), (.085, 110))):
        tt = np.arange(n - int(d * SR)) / SR; f = hz(m)
        y = (np.sin(2 * np.pi * f * tt) + .3 * np.sin(2 * np.pi * f * 2.01 * tt) * (f < 7000)) * np.exp(-tt / .045) * (1, .6, .5, .35)[i]
        a = (r.uniform(-.6, .6) + 1) * np.pi / 4; x[:, n - len(tt):] += edges(y, .0008, .05) * np.array([[np.cos(a)], [np.sin(a)]])
    write('sfx/sparkle.wav', tail(x, hall_ir, .18, .4), -10)
    b = boom(130, 43.65, .7, 3); x = np.stack([b, b]) * .8; kk = kick(1, True); x[:, :len(kk)] += kk * .7
    c = crash(70, .9, 2500)[:, :x.shape[1]]; x[:, :c.shape[1]] += c * .55
    for i, m in enumerate((53, 60, 65, 69, 72, 79, 84)):
        p = pluck(m, .9, 2.6, 1.1)[:x.shape[1]]; a = ((-.6, .5, 0, -.4, .4, .6, -.5)[i] + 1) * np.pi / 4
        x[:, :len(p)] += p * .32 * np.array([[np.cos(a)], [np.sin(a)]])
    write('sfx/final_hit.wav', tail(edges(np.tanh(x * .8), .0003, .6), hall_ir, .30, 1.0), -2)

def report(y, gr):
    names = [('open', 1, 5), ('lift', 5, 9), ('look', 9, 13), ('hush', 13, 16), ('drop', 16, 20), ('groove', 20, 26), ('out', 26, 29), ('end', 29, 31)]
    bands = [(20, 60), (60, 120), (120, 300), (300, 800), (800, 2500), (2500, 6000), (6000, 16000)]
    print('master LUFS %.2f  peak %.2f dBFS  max limiting %.1f dB' % (lufs(y), 20 * np.log10(np.abs(y).max()), 20 * np.log10(gr.min())))
    print('section  LUFS  rms   side/mid | band energy dB ' + ' '.join('%d-%d' % b for b in bands) + ' | mean limiting')
    for nm, a, b in names:
        s = y[:, T(a):T(b)]; P = np.abs(np.fft.rfft(s.mean(0))) ** 2; f = np.fft.rfftfreq(s.shape[1], 1 / SR); tot = P.sum()
        g = 20 * np.log10(gr[T(a) // 12:T(b) // 12]).mean(); sd, md = (s[0] - s[1]).std(), (s[0] + s[1]).std()
        print('%-7s %6.1f %5.1f  %5.1f | ' % (nm, lufs(s), 20 * np.log10(s.std()), 20 * np.log10(sd / md)) + ' '.join('%6.1f' % (10 * np.log10(P[(f >= l) & (f < h)].sum() / tot)) for l, h in bands) + ' | %.1f' % g)
    print('stem rms dB per section:'); print(' ' * 10 + ' '.join('%7s' % q[0] for q in names))
    for k in B: print('%-10s' % k + ' '.join('%7.1f' % (20 * np.log10((B[k] * ride)[:, T(a):T(b)].std() + 1e-6)) for _, a, b in names))

if __name__ == '__main__':
    os.makedirs(os.path.join(HERE, 'sfx'), exist_ok=True)
    y, gr = master(mix)
    write('music.wav', y); effects()
    if '--report' in sys.argv: report(y, gr)
