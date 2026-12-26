"""Lays the spoken lines over the music at their times, the music dipping under the voice,
so the voice-over can be heard in place before the film is cut. One preview per voice."""
import json, os, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
MUSIC = os.path.join(HERE, "..", "music.wav")
for voice in sys.argv[1:] or ["af_heart", "bm_george"]:
    cues = json.load(open(os.path.join(HERE, voice, "cues.json")))
    args, parts = ["-i", MUSIC], []
    for i, cue in enumerate(cues):
        args += ["-i", os.path.join(HERE, voice, cue["file"])]
        ms = int(cue["start"] * 1000)
        parts.append(f"[{i + 1}:a]aresample=48000,pan=stereo|c0=c0|c1=c0,adelay={ms}|{ms}[v{i}]")
    names = "".join(f"[v{i}]" for i in range(len(cues)))
    graph = ";".join(parts) + f";{names}amix=inputs={len(cues)}:normalize=0,volume=2.2,asplit[vo][key];" \
        "[0:a]volume=0.5[m];[m][key]sidechaincompress=threshold=0.03:ratio=6:attack=15:release=350[duck];" \
        "[duck][vo]amix=inputs=2:normalize=0,alimiter=limit=0.84,volume=0.94[out]"
    out = os.path.join(HERE, f"vo-preview-{voice}.wav")
    subprocess.run(["/opt/homebrew/bin/ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *args,
                    "-filter_complex", graph, "-map", "[out]", "-t", "61", out], check=True)
    print(out)
