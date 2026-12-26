# Lean launch film: audio cues

**120 BPM, 4/4. Beat = 0.5 s (24 000 samples), bar = 2 s (96 000 samples). Bar 1 beat 1 = sample 0.**
Key: D minor, turning to F major on the last hit. All files 48 kHz, 24-bit, stereo.
Music loudness (ffmpeg): **-14.0 LUFS** integrated, true peak **-1.4 dBTP** (`loudnorm`; `ebur128` reads -1.6), range 6 LU.
Regenerate everything: `python3 ~/lean-demo/showreel-audio/make_music.py` (about 25 s, same result every time; add `--report` for the measurements).

**Motif:** A4 D5 E5 F5 E5 C5 | D5. Answer: C5 F5 G5 A5 G5 E5 | G5. It falls on 16ths 0, 3, 6, 8, 11, 14, then the next downbeat.
The answer stays open on G all film long and comes home to F only at 0:56.

## Music, bar by bar

Drops, stabs and kicks are on exact beats. Only the off 16ths swing (8.75 ms late).

| Bars | Time | What plays | Accents to cut on |
|---|---|---|---|
| 1-2 | 0:00-0:04 | Room air, a very soft D/A pad | none, keys carry it |
| 3-4 | 0:04-0:08 | Low heartbeat on each beat, growing. Bar 4 from beat 3: soft A, D, E. Backwards breath from 0:07 | breath ends exactly at **0:08.000** |
| 5-6 | 0:08-0:12 | Kick on every beat, bass, soft claps on 2 and 4, motif, a wooden "block" note climbing on each beat | **every beat**; soft impact at 0:08 |
| 7-8 | 0:12-0:16 | Answer; shaker, open hats and arpeggio join | every beat; tom fill 0:15.5-0:16 (no kick on that beat) |
| 9-12 | 0:16-0:24 | Same groove, wide pad, stars, full arpeggio, the "ghost" whistle sings the counter-melody. Bar 12: motif start returns | impact at **0:16**; every beat; tom fill 0:23.25-0:24 |
| 13 | 0:24-0:26 | Drums gone, one soft deep impact, pad, slow motif | **0:24** |
| 14-15 | 0:26-0:30 | Filter closes then opens, riser, snare roll from 0:28, faster from 0:29.5 | **silence 0:29.875-0:30.000** (digital zero) |
| 16-19 | 0:30-0:38 | The drop: full drums, sub, chord stab on every beat, motif at full strength | **every beat**; bigger on beats 1 and 3; biggest at **0:30**, next 0:34; snare fill 0:37-0:38 |
| 20-23 | 0:38-0:46 | Broken beat, bass in front, motif thinner, ghost sings from 0:41.25 to 0:45.25 | **one per bar downbeat:** 0:38, 0:40, 0:42, 0:44; tom fill 0:45.5 |
| 24-25 | 0:46-0:50 | Kick on every beat again, lead returns, building | 0:46, 0:48; snare fill 0:49.25-0:50 |
| 26-27 | 0:50-0:54 | Widest section, motif in octaves, high ghost, second riser from 0:52 | 0:50, 0:52 |
| 28 | 0:54-0:56 | Answer climbs, snare roll from 0:55; drums, bass and pads stop about 0:55.9, only echoes ring | 0:54 |
| 29-30 | 0:56-1:00 | One F major hit, then only its tail | **0:56.000**, nothing after |
| tail | 1:00-1:03 | Last reverb, already near -45 dBFS at 1:00, about 30 dB under the hit | silent by 1:03 |

## Effects

"Lands at" is the time inside the file to put on the frame. "Level" is the fader setting with the music at 0 dB.
They are starting points worked out from measurements, so set them by ear.

| File | Length | Lands at | Level | Use |
|---|---|---|---|---|
| `key_1` ... `key_6.wav` | 0.13 s | 0.000 | -8 dB in the cold open, -4 dB over the groove | Typing; do not repeat the same one twice in a row. Peaks near -12 dBFS |
| `cmd_s.wav` | 0.44 s | 0.000 | -3 dB in the cold open, 0 dB on the beat | The save tap. Tiny D6 + A6 tick |
| `drop_small.wav` | 0.60 s | 0.000 (body 0.007) | -6 dB | A block lands. D |
| `drop_big.wav` | 2.20 s | 0.000 (body 0.042) | -9 dB in bars 16-19 | A whole look flips. The music already has an impact on 0:30 |
| `whoosh_in.wav` | 0.45 s | **peak 0.345** | -9 dB | Snap zoom in: start it 0.345 s before the cut |
| `whoosh_out.wav` | 0.40 s | **peak 0.117** | -9 dB | Snap zoom out: start it 0.117 s before the cut |
| `riser.wav` | 4.00 s | **peak 3.837**, silent from 3.875 | -10 dB, or mute | Start at 0:26.000. The music has its own riser, so this doubles it |
| `sparkle.wav` | 0.90 s | 0.000 | -10 dB | Typing sparks, stars. Notes of D minor |
| `final_hit.wav` | 4.00 s | 0.000 (body 0.065) | -10 dB, or mute | End card at 0:56.000. Same F chord as the music's own hit |

**Mixing notes**
- The music alone reaches -1.4 dBTP, so effects on top can clip. Lower the music by about 3 dB under them, or put a limiter on the final mix, then measure again.
- Keep 0:29.875-0:30.000 empty of effects, except perhaps the start of the `cmd_s` tap at 0:30.000.
- For a tap that triggers the drop, put both `cmd_s` and `drop_*` at the beat, or the tap one 16th (0.125 s) before it.
