#!/usr/bin/env python3
"""The two sound mixes. python3 scripts/mix.py -> out/mix.wav (music + effects), out/mix-vo.wav (with the voice).
Frames of the effects come from src/lib/cues.ts, the voice lines from its own cues.json. Nothing is played."""
import json, os, re, subprocess
import numpy as np
from scipy.io import wavfile
from scipy.signal import resample_poly, butter, sosfilt
from scipy.ndimage import minimum_filter1d, uniform_filter1d

VOICE = 'af_heart'          # or 'bm_george'
MUSIC_DB, VOICE_DB, DUCK_DB = -3.0, 2.0, -6.0
TARGET, CEIL_DB = -14.0, -1.6
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
AUDIO = os.path.join(ROOT, '..', 'showreel-audio')
FF = '/opt/homebrew/bin/ffmpeg'
SR, N = 48000, 60 * 48000
LANDS = {'whoosh_in': 0.345, 'whoosh_out': 0.117, 'riser': 3.837}
db = lambda x: 10 ** (x / 20)

def load(path):
    raw = subprocess.run([FF, '-v', 'error', '-i', path, '-f', 'f32le', '-ac', '2', '-ar', str(SR), '-'], capture_output=True, check=True).stdout
    return np.frombuffer(raw, np.float32).reshape(-1, 2).astype(np.float64)

def put(bus, at, x):
    a = int(round(at * SR)); s = max(0, -a); a = max(0, a); n = min(len(x) - s, N - a)
    if n > 0: bus[a:a + n] += x[s:s + n]

def loudness(x):
    p = subprocess.run([FF, '-nostats', '-f', 'f32le', '-ar', str(SR), '-ac', '2', '-i', '-', '-af', 'loudnorm=print_format=json', '-f', 'null', '-'],
                       input=x.astype(np.float32).tobytes(), capture_output=True).stderr.decode()
    return float(re.search(r'"input_i" : "([-\d.]+)"', p)[1]), float(re.search(r'"input_tp" : "([-\d.]+)"', p)[1])

def limit(x):
    """Look-ahead limiter on the 4 times oversampled peak."""
    pk = np.abs(resample_poly(x, 4, 1, axis=0)).max(1)[:len(x) * 4].reshape(-1, 4).max(1)
    g = np.minimum(1, db(CEIL_DB) / np.maximum(pk, 1e-9))
    w = int(0.004 * SR) | 1
    g = uniform_filter1d(minimum_filter1d(g, 2 * w + 1), w)
    return x * g[:, None]

def finish(x, name):
    y = x
    gain = 0.0
    for _ in range(4):                      # gain, limit, measure, correct
        y = limit(x * db(gain)); i, tp = loudness(y); gain += TARGET - i
        if abs(TARGET - i) < 0.1: break
    print(f'{name}: {i:.1f} LUFS, true peak {tp:.1f} dBTP, gain {gain:+.1f} dB')
    wavfile.write(os.path.join(ROOT, 'out', name), SR, (np.clip(y, -1, 1) * 2147483000).astype(np.int32))

subprocess.run([f'{ROOT}/node_modules/.bin/esbuild', 'src/lib/cues.ts', '--bundle', '--format=cjs', '--outfile=out/cues.cjs', '--log-level=error'], cwd=ROOT, check=True)
cues = json.loads(subprocess.run(['node', '-e', "console.log(JSON.stringify(require('./out/cues.cjs').CUES))"], cwd=ROOT, capture_output=True, check=True).stdout)

music = load(f'{ROOT}/public/audio/music.wav')[:N] * db(MUSIC_DB)
t = np.arange(N) / SR
music *= np.clip((60 - t) / 0.7, 0, 1)[:, None]
fx = np.zeros((N, 2)); bank = {}
for f, name, level in cues:
    if name not in bank: bank[name] = load(f'{ROOT}/public/audio/sfx/{name}.wav')
    put(fx, f / 60 - LANDS.get(name, 0), bank[name] * db(level))
# the silence before the drop stays silent
hush = (t >= 29.875) & (t < 30.0); fx[hush] = 0
finish(music + fx, 'mix.wav')

vo = np.zeros((N, 2)); lines = json.load(open(f'{AUDIO}/vo/{VOICE}/cues.json')); talk = np.zeros(N)
hp = butter(2, 80 / (SR / 2), 'high', output='sos')
for q in lines:
    w = sosfilt(hp, load(f'{AUDIO}/vo/{VOICE}/{q["file"]}'), axis=0)
    e = np.sqrt((w[:, 0] ** 2).reshape(-1)[:len(w) // 480 * 480].reshape(-1, 480).mean(1)); e = np.sqrt((e[e > 0.1 * e.max()] ** 2).mean())
    w = w * (0.13 / e)                      # every line equally loud
    put(vo, q['start'], w)
    talk[(t > q['start'] - 0.04) & (t < q['start'] + len(w) / SR - 0.08)] = 1
# close gaps, then slow edges: down in 80 ms, up in 250 ms
gap = np.flatnonzero(np.diff(talk)); 
for a, b in zip(gap[1::2], gap[2::2]):
    if b - a < 0.35 * SR: talk[a:b + 1] = 1
env = np.zeros(N); v = 0.0; dn, up = 1 / (0.08 * SR), 1 / (0.25 * SR)
for i in range(N):
    v = min(1, v + dn) if talk[i] else max(0, v - up); env[i] = v
vo *= db(VOICE_DB)
duck = db(DUCK_DB * env)[:, None]
bed = (music + fx) * duck
finish(bed + vo, 'mix-vo.wav')
on = env > 0.99
r = lambda x: 20 * np.log10(np.sqrt((x[on] ** 2).mean()))
print(f'under the voice: voice {r(vo):.1f} dB, music and effects {r(bed):.1f} dB (rms)')
for q in lines:
    s = (t > q['start']) & (t < q['start'] + q['length'] - .1); rr = lambda x: 20*np.log10(np.sqrt((x[s]**2).mean())+1e-9)
    print(f"  {q['start']:5.2f}-{q['start']+q['length']:5.2f}  voice over bed {rr(vo)-rr(bed):+5.1f} dB  {q['words']}")
