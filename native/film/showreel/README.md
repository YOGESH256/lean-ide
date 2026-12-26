# Lean: 60-second launch film

Remotion 4.0.529, 1920x1080, 60 fps, 3600 frames. 120 beats a minute: a beat is 30 frames, a bar 120, and every cut is on a beat.

**The idea.** The film is typed. The camera lives inside the one file that is the editor, the film's type is that file's text,
and every cut is a Cmd+S: something drops into the world. Few words, no logo.

## Structure (`src/lib/timing.ts`)

| Bars | Time | Scene | What happens |
| --- | --- | --- | --- |
| 1-4 | 0:00 | `FileWorld` | One line typed as big as the frame. Cmd+S: the bare window. Files, Terminal. Title. |
| 5-8 | 0:08 | `FileWorld` | A name a beat; each Block flies in and docks on the open window. 15 Blocks, then it closes. |
| 9-12 | 0:16 | `FileWorld` | The look: sky, stars, floating panes, ghost, a video behind the terminal. |
| 13-15 | 0:24 | `FileWorld` | Hush. The names of the ten looks go past and stop at one. |
| 16-19 | 0:30 | `Drop` | Every Cmd+S opens a look like a door; the next editor is behind it. |
| 20-23 | 0:38 | `Works` | Terminal, typing, Outline, Problems, Output, Preview, History, a Block dragged. |
| 24-25 | 0:46 | `Pack` | A language is a file too: a plain SQL file, a small pack typed, Cmd+S, colours. |
| 26-28 | 0:50 | `Wall` | The wall of editors, the middle one shuffled on every beat; all fall into one file name. |
| 29-30 | 0:56 | `End` | Lean. Your Blocks. Your look. Your languages. Just files. |

## Make it

```bash
npm i --legacy-peer-deps
python3 scripts/prep.py             # cuts all footage out of the takes (needs numpy and opencv)
bash scripts/render.sh              # picture (4 sub-frame passes, averaged = motion blur), 2 mixes, 2 files in renders/
bash scripts/render.sh sound        # only the sound again
FRAMES=205-365 bash scripts/render.sh patch   # only these frames again, put into the last full picture (needs its out/pass_*.mp4)
bash scripts/sheet.sh 80,700,1923   # a few frames, side by side, in out/sheet.png
```

`lean-launch-v2.mp4` has music and effects, `lean-launch-v2-vo.mp4` also the voice. The voice is `VOICE` in `scripts/mix.py`;
its words and times are in `../showreel-audio/vo/`. Effects are listed with their frames in `src/lib/cues.ts`.

## The footage: one table

`src/lib/sources.json` maps every still, clip and Block picture to (take, second, length, speed, crop). Change the seconds, run
`prep.py`, render. Read `_never` there first: two spots of take 3 show private things and must stay out.

Shots of the second take wait under `waiting`. For the SQL shot: fill in `at`, move the entry into `clips`, run `prep.py`; the film
then uses it by itself instead of the drawn window.

## Real and drawn

- **Real app footage or stills:** everything in `Drop` and `Works`, and `Wall` but for its first half second; every flying Block; the Files, Outline and Minimap panes;
  title and status bars; the video behind the terminal.
- **Drawn, after the app's own pixels:** the text of the template (so it is sharp at any zoom), the editor pane around it, the row of
  names of the bottom Block in close-ups, the stars and ghost of bars 9-12 and the end card, the two keys, rings, light.
- **Placeholder, drawn:** the window with `query.sql` in `Pack.tsx`, until the second take is here.
- **Staged:** 3D, camera, the door swing between looks, the rolling list of names. In the app a look is picked from a list or a file.
