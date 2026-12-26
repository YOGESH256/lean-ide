"""Speaks the film's voice-over with Kokoro (hexgrad/Kokoro-82M, Apache-2.0), one file a line.

Run with the Python of the earlier video project, which has Kokoro installed:
    HF_HUB_OFFLINE=1 ~/video-project/tts/.venv/bin/python make_vo.py
Nothing is downloaded: only voices already on this Mac are used.
"""
import json, os, sys
import numpy as np
import soundfile as sf
from kokoro import KPipeline

HERE = os.path.dirname(os.path.abspath(__file__))
SR = 24000

# (name, second the line starts in the film, words). The film is 60 s at 120 beats a minute:
# a bar is 2 s. No words during the drop (0:30 to 0:38): the music and the picture carry it.
LINES = [
    ("01_settings", 0.9, "Every editor has a settings file."),
    ("02_the_file", 4.2, "In Lean, the file is the editor."),
    ("03_write", 8.6, "Write a block's name. Save. It's there."),
    ("04_fifteen", 13.4, "Fifteen blocks. Zero extensions."),
    # one line for each save, so that every word lands on what it names
    ("05a_look", 16.1, "Now the look."),
    ("05b_sky", 17.1, "A night sky."),
    ("05c_panes", 18.55, "Floating panes."),
    ("05d_ghost", 19.6, "A ghost."),
    ("06_film", 21.7, "Even a film, behind your terminal."),
    ("07_or", 25.2, "Or don't write anything."),
    ("08_pick", 27.7, "Pick one."),
    ("09_real", 38.3, "And it is a real editor."),
    ("10a_outline", 40.0, "Outline."),
    ("10b_problems", 41.0, "Problems, as you type."),
    ("10c_run", 42.5, "Run."),
    ("10d_preview", 43.0, "Preview."),
    ("10e_history", 43.55, "History."),
    ("10f_move", 44.45, "Move a block, and the file follows."),
    ("11a_language", 46.45, "A new language?"),
    ("11b_file", 47.35, "That's a file, too."),
    ("11c_restart", 48.8, "No restart."),
    ("12_each", 50.5, "Every one of these is one file."),
    ("13_friend", 53.5, "Send yours to a friend."),
    ("14_lean", 56.6, "Lean. The editor you write yourself."),
]

def speak(pipe, text, voice, speed):
    parts = [np.asarray(audio, dtype=np.float32) for _, _, audio in pipe(text, voice=voice, speed=speed) if audio is not None]
    return np.concatenate(parts)

def trim(wav, floor=0.004):
    """Cuts the silence before the first and after the last sound, keeping a short breath."""
    loud = np.flatnonzero(np.abs(wav) > floor)
    if len(loud) == 0:
        return wav
    return wav[max(loud[0] - 240, 0): min(loud[-1] + 2400, len(wav))]

for voice in sys.argv[1:] or ["af_heart", "bm_george"]:
    pipe = KPipeline(lang_code=voice[0], repo_id="hexgrad/Kokoro-82M")
    out = os.path.join(HERE, voice)
    os.makedirs(out, exist_ok=True)
    cues = []
    for name, start, text in LINES:
        wav = trim(speak(pipe, text, voice, 1.0))
        sf.write(os.path.join(out, name + ".wav"), wav, SR)
        cues.append({"file": name + ".wav", "start": start, "length": round(len(wav) / SR, 3), "words": text})
        print(voice, name, start, round(len(wav) / SR, 2), "s")
    json.dump(cues, open(os.path.join(out, "cues.json"), "w"), indent=1)
