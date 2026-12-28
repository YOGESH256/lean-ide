# The films

Two films show Lean. This folder holds what they were made with, so that either can be made
again after the app has changed. The films themselves, the screen recordings they are cut
from and the sound files are not in the repository: they are large, and a raw screen
recording can show more than the app. Two things made from the launch film are kept: the
short silent clip at the top of the project's README (`assets/lean-preview.webp`), and the
film itself. The README links to a copy on Google Drive, which plays in the browser; the
same file is attached to the release named `film` on GitHub, from where it can only be
downloaded. That release is marked as a
pre-release and has to stay one: the README's download link asks for the newest full
release, and that must be the app, never the film.

## The plain film (2 min 45 s)

The app plays a script by itself (demo mode, see `DESIGN.md`) while the screen is recorded:
a template file is typed line by line, every save makes a Block or a part of the look
appear, then every Block is used once.

- `kit/make_script.py` writes the script. It keeps a model of the template file, so every
  place it types at is known beforehand. With `clean` it writes the same run without
  captions, with a mark for every shot and more shots.
- `kit/make_short.py` writes a short run of single shots.
- `kit/take.sh` records one take: it opens the app in front with the script and records the
  screen until the script says it is over.
- `kit/dry.sh` plays the typed part in a background copy of the app, without the screen, and
  checks every state the template file goes through.
- `kit/sheet.sh` puts four frames of a take on one sheet, to look at a take quickly.
- `kit/home-src/` is the settings folder a take starts from: the starting template, the
  templates for single shots, a small film (`waves.mp4`), a pack for JSON, and a pack for SQL
  that a take drops in while the app runs.
- `kit/*-marks.txt` are the marks of the takes the films were cut from (seconds of the script).

The scripts want `LEAN_FILM_WORK` to name a work folder outside the repository. It holds two
copies of the app's bundle (`LeanEditor.app` for the take, `Drag.app` for background trials
and the black backdrop) and, in `takes/`, what is recorded.

A take takes over the screen. Whoever sits at the Mac has to keep their hands off until it
has ended, or their own windows end up in the recording.

## The launch film (60 s)

`showreel/` is a Remotion project (React, three.js): the camera lives inside the template
file, and every Cmd+S is a cut on the beat. Its own `README.md` says what each scene is, what
is real footage and what is drawn, and how to render. The one table of footage is
`showreel/src/lib/sources.json`. `npm i --legacy-peer-deps` brings its packages.

## The sound

`audio/make_music.py` writes the music and the sound effects by code (no recording is used);
`audio/cues.md` says what is where. `audio/vo/make_vo.py` speaks the voice-over with Kokoro,
and `audio/vo/mix_preview.py` lays it over the music to hear it in place.
