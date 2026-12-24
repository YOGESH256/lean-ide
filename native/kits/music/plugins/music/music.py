"""Music by code, as a plugin for the Lean editor.

A plugin is an ordinary program. It never draws anything. It reads one JSON message per line
from its input (what the person did) and writes one JSON message per line to its output (what
to show). The editor does the drawing.

A song is a few lines of text in a .song file, written in the editor block:

    // Twinkle, twinkle
    tempo 110
    wave triangle

    lead: c4 c4 g4 g4 | a4 a4 g4:2
    bass: c3:2 e3:2   | f3:2 e3:2

- A line that begins with a name and a colon is a voice. Lines with the same name follow one
  another; different voices sound together.
- A note is a letter from a to g and the octave it is in (c4 is the middle c). "#" after the
  letter raises it, "b" lowers it: f#3, bb2. Without an octave, the one before it counts.
- ":2" after a note makes it two beats long, ":0.5" half a beat. Without it, one beat.
- "-" is a rest. "[c4 e4 g4]" is a chord: notes that sound together. "|" is only for the eye.
- "tempo" is in beats a minute, "volume" from 0 to 100, and "wave" is the sound the voices
  after it are made of: sine, square, saw or triangle.

The block shows the notes as bars (higher notes higher up) and, below them, the sound itself.
Play makes the sound: the plugin works out every moment of it, writes it to a sound file, and
hands that file to the program the system has for playing sound. While it plays, a line moves
through the notes and the wave under it moves along. A click into the picture plays from there.
"""

import array
import json
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import wave

RATE = 22050  # moments of sound a second
LONGEST = 180  # seconds: a longer song is not played
MOST_SOUND = 1800  # seconds of single notes, all voices and chords added up, that are worked out
TABLE = 2048  # how finely one swing of a wave is worked out, once
MOST_SONGS = 100  # more song files than this are not listed
MOST_FOLDERS = 2000  # more folders than this are not looked into
DEEPEST = 5  # folders inside folders, this far down
MOST_BARS = 1500  # more notes than this are not drawn
SKIPPED = {"node_modules", "target", "dist", "build", "venv", "__pycache__"}
WAVES = ("sine", "square", "saw", "triangle")
STEPS = {"c": 0, "d": 2, "e": 4, "f": 5, "g": 7, "a": 9, "b": 11}
# The colours of the voices: names from the template's look, so the picture follows the theme.
TONES = ("accent", "good", "warn", "error")
# The drawing's own size. Every number below is counted in it; the editor scales the whole.
WIDTH, HEIGHT = 600, 250
ROLL_TOP, ROLL_BOTTOM = 20, 160
SCOPE_TOP, SCOPE_BOTTOM = 176, 246
# Under test nothing is played out loud: the sound is worked out and timed, that is all.
SILENT = bool(os.environ.get("LEAN_PLUGIN_TEST"))

STARTER = """// {name}
tempo 110
wave triangle

lead: c4 c4 g4 g4 | a4 a4 g4:2
lead: f4 f4 e4 e4 | d4 d4 c4:2
bass: c3:2 e3:2   | f3:2 e3:2
bass: d3:2 c3:2   | g2:2 c3:2
"""

home = None  # the folder the songs are in; None until the editor has said
data = None  # the folder that belongs to this plugin
own_temp = None  # a folder of its own for the sound file, when the editor gave none
songs = []  # the .song files
song = None  # the song that Play plays: its file
read = None  # that song as `parse` read it
sound = None  # its sound, once worked out: {"text": the file's text, "moments": array of floats}
playing = None  # {"process", "began", "from", "seconds"} while it plays
working = False  # the sound is being worked out
asked = 0  # counts every Play and every Stop: a sound that was worked out for an older one is not played
trouble = ""
lock = threading.RLock()  # the reader of messages and the workers never speak at once


def say(message):
    """Sends one message to the editor: one line of JSON."""
    line = json.dumps(message, ensure_ascii=False)
    # Half a character (from a file name the system could not read as text) would make the
    # editor refuse the whole message.
    sys.stdout.buffer.write(line.encode("utf-8", "replace") + b"\n")
    sys.stdout.buffer.flush()


def tilde(path):
    user = os.path.expanduser("~")
    return "~" + path[len(user):] if path.startswith(user + os.sep) else path


# ---------------------------------------------------------------- reading a song


class Mistake(Exception):
    """Something in a song that cannot be played, said so that it can be put right."""


NOTE = re.compile(r"^([a-g])(#|b)?(\d)?$")
PIECE = re.compile(r"\[[^\]]*\]\S*|\S+")


def beats_of(text, line):
    try:
        beats = float(text)
    except ValueError:
        beats = 0
    if not 0 < beats <= 64:
        raise Mistake('Line %d: ":%s" is not a length. A length is a number of beats, like :2 or :0.5.' % (line, text))
    return beats


def pitch_of(word, octave, line):
    """The pitch of a note as a number (60 is the middle c), and the octave it is in."""
    found = NOTE.match(word)
    if not found:
        raise Mistake('Line %d: "%s" is not a note. A note is a letter from a to g with its octave, like c4, f#3 or bb2. A rest is -.' % (line, word))
    letter, turn, written = found.groups()
    octave = int(written) if written else octave
    return 12 * (octave + 1) + STEPS[letter] + {"#": 1, "b": -1, None: 0}[turn], octave


def number_of(words, least, most, line):
    try:
        number = float(words[1])
    except (IndexError, ValueError):
        number = None
    if number is None or not least <= number <= most:
        raise Mistake('Line %d: "%s" needs a number from %d to %d after it.' % (line, words[0], least, most))
    return number


def parse(text):
    """Reads a song.

    Returns {"tempo", "volume", "voices", "beats", "seconds", "problem"}. A voice is
    {"name", "wave", "notes"}, and a note is (the beat it starts on, how many beats it
    lasts, its pitches). `problem` says what is wrong, when something is; the rest is then
    what could be read up to there.
    """
    found = {"tempo": 120.0, "volume": 80.0, "voices": [], "beats": 0.0, "seconds": 0.0, "problem": ""}
    by_name, ends, octaves, sound_now = {}, {}, {}, "sine"
    try:
        for line, raw in enumerate(text.splitlines(), 1):
            words = raw.split("//")[0].split()
            if not words:
                continue
            first = words[0].lower()
            if first == "tempo":
                found["tempo"] = number_of(words, 20, 400, line)
            elif first == "volume":
                found["volume"] = number_of(words, 0, 100, line)
            elif first == "wave":
                if len(words) < 2 or words[1].lower() not in WAVES:
                    raise Mistake('Line %d: "wave" needs one of: %s.' % (line, ", ".join(WAVES)))
                sound_now = words[1].lower()
            else:
                # A voice: "lead: c4 d4". Notes without a name in front are the voice "tune".
                rest = raw.split("//")[0].strip()
                name = "tune"
                named = re.match(r"^([^\s:\[\]|]+):(\s|$)", rest)
                if named:
                    name, rest = named.group(1), rest[named.end():]
                if name not in by_name:
                    by_name[name] = {"name": name, "wave": sound_now, "notes": []}
                    found["voices"].append(by_name[name])
                    ends[name], octaves[name] = 0.0, 4
                for piece in PIECE.findall(rest.lower()):
                    if piece == "|":
                        continue
                    what, _, length = piece.rpartition(":") if ":" in piece else (piece, "", "")
                    beats = beats_of(length, line) if length or piece.endswith(":") else 1.0
                    if what in ("-", "_", "r"):
                        pitches = []
                    elif what.startswith("["):
                        if not what.endswith("]") or not what[1:-1].split():
                            raise Mistake('Line %d: "%s" is not a chord. A chord is notes in square brackets: [c4 e4 g4].' % (line, piece))
                        pitches = []
                        for word in what[1:-1].split():
                            pitch, octaves[name] = pitch_of(word, octaves[name], line)
                            pitches.append(pitch)
                    else:
                        pitch, octaves[name] = pitch_of(what, octaves[name], line)
                        pitches = [pitch]
                    if pitches:
                        by_name[name]["notes"].append((ends[name], beats, pitches))
                    ends[name] += beats
    except Mistake as mistake:
        found["problem"] = str(mistake)
    found["beats"] = max(ends.values(), default=0.0)
    found["seconds"] = found["beats"] * 60 / found["tempo"]
    if not found["problem"] and found["seconds"] > LONGEST:
        found["problem"] = "This song is %d seconds long. Up to %d seconds are played." % (found["seconds"], LONGEST)
    # Every note of every chord is worked out moment by moment. A chord of a thousand notes
    # would keep the plugin busy for an hour.
    sounding = sum(beats * len(chord) for voice in found["voices"] for _, beats, chord in voice["notes"]) * 60 / found["tempo"]
    if not found["problem"] and sounding > MOST_SOUND:
        found["problem"] = "This song has too many notes sounding at once to work out its sound. Fewer voices or smaller chords will do."
    return found


# ---------------------------------------------------------------- making the sound


def swing(kind):
    """One swing of a wave, worked out once: the sound of a voice is this, again and again."""
    if kind == "square":
        return [0.55 if place < TABLE / 2 else -0.55 for place in range(TABLE)]
    if kind == "saw":
        return [0.55 * (2 * place / TABLE - 1) for place in range(TABLE)]
    if kind == "triangle":
        return [1 - 4 * abs(place / TABLE - 0.5) for place in range(TABLE)]
    return [math.sin(2 * math.pi * place / TABLE) for place in range(TABLE)]


def render(read_song):
    """Works out the sound of a song: one number for every moment, from -1 to 1."""
    per_beat = 60 / read_song["tempo"] * RATE
    moments = array.array("f", bytes(4 * (int(read_song["beats"] * per_beat) + RATE // 8)))
    for voice in read_song["voices"]:
        shape = swing(voice["wave"])
        for start, beats, pitches in voice["notes"]:
            first, count = int(start * per_beat), int(beats * per_beat)
            # A note comes in and goes out over a moment. Cut off sharply it would click.
            rise, fall = min(count // 4, RATE // 120), min(count // 3, RATE // 25)
            for pitch in pitches:
                # How far through the swing one moment goes: 440 swings a second for the a
                # above the middle c, and twice as many for every octave up.
                step = 440 * 2 ** ((pitch - 69) / 12) * TABLE / RATE
                place = 0.0
                for moment in range(count):
                    if moment < rise:
                        loud = moment / rise
                    elif moment >= count - fall:
                        loud = (count - moment) / fall
                    else:
                        loud = 1.0
                    moments[first + moment] += shape[int(place) % TABLE] * loud * 0.25
                    place += step
    # Voices that sound together add up. Louder than the sound file can hold would crackle.
    loudest = max((abs(moment) for moment in moments), default=0.0)
    scale = (0.95 / loudest if loudest > 0.95 else 1.0) * read_song["volume"] / 100
    for number, moment in enumerate(moments):
        moments[number] = moment * scale
    return moments


def write_sound(path, moments):
    """Writes moments of sound as a sound file that any player understands (WAV)."""
    with wave.open(path, "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        file.writeframes(array.array("h", (int(max(-1.0, min(1.0, moment)) * 32767) for moment in moments)).tobytes())


def player_for(path):
    """The system's own program for playing a sound file, as the words to start it with."""
    for program, more in (("afplay", []), ("paplay", []), ("aplay", ["-q"]), ("ffplay", ["-nodisp", "-autoexit", "-loglevel", "quiet"])):
        found = shutil.which(program)
        if found:
            return [found, *more, path]
    if sys.platform == "win32":
        return ["powershell", "-NoProfile", "-Command", "(New-Object Media.SoundPlayer '%s').PlaySync()" % path.replace("'", "''")]
    return None


# ---------------------------------------------------------------- the picture


def picture(read_song, moments, now):
    """The marks of the drawing: the notes as bars, the sound under them, and where it is."""
    marks = [{"rect": [0, ROLL_TOP, WIDTH, ROLL_BOTTOM - ROLL_TOP], "fill": "panel", "radius": 4}, {"rect": [0, SCOPE_TOP, WIDTH, SCOPE_BOTTOM - SCOPE_TOP], "fill": "panel", "radius": 4}]
    beats = read_song["beats"] or 1.0
    # A faint line every four beats.
    for beat in range(4, int(beats), 4):
        marks.append({"line": [beat / beats * WIDTH, ROLL_TOP, beat / beats * WIDTH, ROLL_BOTTOM], "stroke": "line"})
    pitches = [pitch for voice in read_song["voices"] for _, _, chord in voice["notes"] for pitch in chord]
    low, high = (min(pitches), max(pitches)) if pitches else (60, 60)
    row = min(10.0, (ROLL_BOTTOM - ROLL_TOP - 8) / (high - low + 1))
    drawn = 0
    for number, voice in enumerate(read_song["voices"]):
        tone = TONES[number % len(TONES)]
        # The voice's name, in its colour, above the notes.
        marks.append({"text": voice["name"][:16], "at": [4 + number * 80, 4], "size": 11, "color": tone})
        for start, length, chord in voice["notes"]:
            for pitch in chord:
                if drawn >= MOST_BARS:
                    break
                drawn += 1
                left, wide = start / beats * WIDTH, max(2.0, length / beats * WIDTH - 1.5)
                marks.append({"rect": [round(left, 2), round(ROLL_BOTTOM - 4 - (pitch - low + 1) * row, 2), round(wide, 2), round(max(2.0, row - 1), 2)], "fill": tone, "radius": 2, "opacity": 0.9})
    middle, reach = (SCOPE_TOP + SCOPE_BOTTOM) / 2, (SCOPE_BOTTOM - SCOPE_TOP) / 2 - 4
    if moments and now is not None:
        # While it plays: the wave itself, as it is at this very moment (a fiftieth of a second of it).
        at = int(now * RATE)
        points = []
        for number in range(151):
            moment = at + number * (RATE // 50) // 150
            points.append([round(number * WIDTH / 150, 1), round(middle - (moments[moment] if moment < len(moments) else 0.0) * reach, 2)])
        marks.append({"path": points, "stroke": "accent", "width": 1.5})
    elif moments:
        # At rest: how loud the whole song is from start to end.
        share = max(1, len(moments) // 150)
        for number in range(150):
            loud = max((abs(moment) for moment in moments[number * share:(number + 1) * share:8]), default=0.0) * reach
            marks.append({"line": [number * 4 + 2, round(middle - loud, 2), number * 4 + 2, round(middle + loud + 0.5, 2)], "stroke": "accent", "width": 2, "opacity": 0.6})
    else:
        marks.append({"text": "Play shows the sound here.", "at": [WIDTH / 2, middle - 6], "size": 11, "color": "faint", "align": "center"})
    if now is not None and read_song["seconds"]:
        # Where the playing is: a line through the notes.
        place = min(1.0, now / read_song["seconds"]) * WIDTH
        marks.append({"line": [round(place, 1), ROLL_TOP, round(place, 1), ROLL_BOTTOM], "stroke": "ink", "width": 1.5, "opacity": 0.85})
    return marks


def show(empty_the_input=False):
    new = {"input": "Name of a new song…", "id": "new"}
    if empty_the_input:
        new["value"] = ""  # without "value", what the person has typed so far stays
    shapes = [{"row": [new, {"button": "New", "id": "create"}]}]
    if song and read:
        about = "%s  ·  %g beats  ·  %.1f s" % (os.path.relpath(song, home), read["beats"], read["seconds"])
        shapes.append({"row": [{"button": "Stop" if playing or working else "Play", "id": "play"}, {"text": about}]})
        if read["problem"]:
            shapes.append({"text": read["problem"]})
        elif not read["voices"]:
            shapes.append({"text": "No notes yet. A line like  lead: c4 e4 g4  is a start.", "quiet": True})
        else:
            if working:
                shapes.append({"text": "Working out the sound…", "quiet": True})
            # Never past the end: the player may take a moment longer than the song.
            now = min(read["seconds"], playing["from"] + time.monotonic() - playing["began"]) if playing else None
            fresh = sound["moments"] if sound and sound["text"] == read["text"] else None
            shapes.append({"draw": picture(read, fresh, now), "width": WIDTH, "height": HEIGHT, "id": "roll"})
            shapes.append({"text": "A click into the picture plays from there. Save the file to hear a change.", "quiet": True})
    else:
        shapes.append({"text": "No song yet. Type a name above and press Enter.", "quiet": True})
    if songs:
        shapes.append({"list": [{"item": os.path.relpath(path, home), "icon": "play" if path == song else "note", "id": number} for number, path in enumerate(songs)]})
    if home:
        shapes.append({"text": "Songs are .song files in %s" % tilde(home), "quiet": True})
    say({"show": shapes})
    say({"status": trouble or (read["problem"] if song and read else "")})


# ---------------------------------------------------------------- what the person did


def find_songs(also=()):
    """The song files under the folder, the nearest first."""
    found, waiting, looked = [], [(home, 0)] if home else [], 0
    while waiting and len(found) < MOST_SONGS and looked < MOST_FOLDERS:
        here, depth = waiting.pop(0)
        looked += 1
        try:
            entries = sorted(os.scandir(here), key=lambda entry: entry.name)
        except OSError:
            continue
        for entry in entries:
            if entry.name.startswith("."):
                continue
            try:
                if entry.is_dir(follow_symlinks=False):
                    if depth < DEEPEST and entry.name not in SKIPPED:
                        waiting.append((entry.path, depth + 1))
                elif entry.is_file() and entry.name.lower().endswith(".song") and len(found) < MOST_SONGS:
                    found.append(entry.path)
            except OSError:
                continue
    return found + [path for path in also if path and path not in found and os.path.isfile(path)]


def load(also=()):
    """Looks for the songs again and reads the picked one from its file."""
    global songs, song, read
    first_look = not songs and song is None
    songs = find_songs([song, *also])
    if song not in songs:
        song = songs[0] if first_look and songs else None
    read = None
    if song:
        try:
            with open(song, encoding="utf-8", errors="replace") as file:
                text = file.read(1024 * 1024)
        except OSError as problem:
            text = ""
            read = dict(parse(""), problem="Could not read the song: %s" % problem)
        read = read or parse(text)
        read["text"] = text


def stop():
    """Ends the playing, and the program that plays. A sound still being worked out is not played."""
    global playing, asked
    asked += 1
    if playing and playing["process"]:
        try:
            playing["process"].terminate()
        except OSError:
            pass
    playing = None


def play(share=0.0):
    """Works out the sound when it is not known yet, then plays it from `share` of its length (0 to 1)."""
    global working, sound
    if not (song and read) or read["problem"] or not read["voices"]:
        return
    stop()
    if sound and sound["text"] == read["text"]:
        return begin(share)
    working = True
    wanted, mine = read, asked

    def work():
        global working, sound
        moments = render(wanted)
        with lock:
            working = False
            sound = {"text": wanted["text"], "moments": moments}
            # Only if nothing was asked since: Stop was not pressed, and the song is still
            # the one whose sound this is.
            if asked == mine and read is wanted:
                begin(share)
            else:
                show()

    threading.Thread(target=work, daemon=True).start()


def begin(share):
    """Starts the playing: the sound from there on goes into a file, and the file to the system's player."""
    global playing, own_temp, trouble
    moments = sound["moments"]
    start = int(len(moments) * max(0.0, min(0.98, share)))
    job = {"process": None, "began": 0.0, "from": start / RATE, "seconds": (len(moments) - start) / RATE}
    if not SILENT:
        try:
            # In the plugin's own folder; without one, in a folder only this person can read.
            folder = data or own_temp or tempfile.mkdtemp(prefix="lean-music-")
            own_temp = None if data else folder
            os.makedirs(folder, exist_ok=True)
            path = os.path.join(folder, "playing.wav")
            write_sound(path, moments[start:])
            words = player_for(path)
            if words:
                job["process"] = subprocess.Popen(words, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            else:
                trouble = "No program to play sound with was found, so the song is shown without its sound."
        except OSError as problem:
            trouble = "The sound could not be played: %s" % problem
    # The clock starts when the sound does: writing the file and starting the player take a
    # moment, and the line through the notes must not run ahead of what is heard.
    job["began"] = time.monotonic()
    playing = job

    def follow():
        global playing, trouble
        # More pictures a second for a short song, fewer for one with very many notes.
        notes = sum(len(voice["notes"]) for voice in read["voices"]) if read else 0
        while True:
            time.sleep(0.12 if notes < 400 else 0.3)
            with lock:
                if playing is not job:
                    return
                spent = time.monotonic() - job["began"]
                player = job["process"]
                if player is None:
                    # No sound: the song is over when its time is.
                    over, gave_up = spent >= job["seconds"], False
                else:
                    # With sound: the song is over when the player says so. It is never cut
                    # off for being a little late; only one that hangs long after the end is.
                    ended = player.poll()
                    over, gave_up = ended is not None or spent >= job["seconds"] + 5, ended not in (None, 0)
                if over:
                    stop()
                    if gave_up:
                        trouble = "The program that plays sound gave up, so there was nothing to hear."
                    show()
                    return
                show()

    threading.Thread(target=follow, daemon=True).start()
    show()


def create(name):
    """Makes a new song file with that name and opens it; one that is there is only opened."""
    global song, trouble
    name = name.strip()
    if not name:
        return False
    if not home:
        trouble = "There is no folder to keep songs in."
        return False
    file_name = "-".join("".join(" " if letter in '/\\:*?"<>|' or ord(letter) < 32 else letter for letter in name).split()).lstrip(".")[:80] or "song"
    if not file_name.lower().endswith(".song"):
        file_name += ".song"
    path = os.path.join(home, file_name)
    try:
        os.makedirs(home, exist_ok=True)
        # "x": only when there is no such file yet. A file of that name is never written over.
        with open(path, "x", encoding="utf-8") as file:
            file.write(STARTER.format(name=name))
    except FileExistsError:
        pass
    except OSError as problem:
        trouble = "Could not make the file: %s" % problem
        return False
    stop()
    song = path
    load([path])
    say({"open": path, "line": 5})
    return True


def handle(event):
    global home, data, song, trouble
    kind, id = event.get("event"), event.get("id")
    trouble = ""
    if kind == "start":
        if home is None:
            # The folder that is open holds the songs. Opened on no folder in particular (the
            # whole disk, or the home folder), the songs are kept in the plugin's own folder.
            data = event.get("data") or None
            project = os.path.realpath(event["project"]) if event.get("project") else ""
            is_a_place = project and project != os.path.dirname(project) and project != os.path.realpath(os.path.expanduser("~"))
            home = project if is_a_place else os.path.realpath(data) if data else None
        load()
    elif kind == "input" and id == "new":
        return show(create(event.get("text") or ""))
    elif kind == "click" and id == "create":
        return show(create((event.get("inputs") or {}).get("new") or ""))
    elif kind == "click" and id == "play":
        if playing or working:
            stop()
        else:
            load()  # what is in the file now is what is played
            return play() or show()
    elif kind == "click" and id == "roll":
        at = event.get("at") or [0, 0]
        load()
        return play(float(at[0]) / WIDTH) or show()
    elif kind == "click" and isinstance(id, int) and 0 <= id < len(songs):
        stop()
        song = songs[id]
        load()
        say({"open": song})
    elif kind == "save":
        saved = os.path.realpath(str(event.get("file") or ""))
        if not saved.lower().endswith(".song"):
            return
        # The file just saved is the one being worked on. What plays is out of date now.
        stop()
        song = saved
        load([saved])
    else:
        return  # an event this plugin has no use for
    show()


def main():
    for line in sys.stdin:
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if isinstance(event, dict):
            with lock:
                handle(event)
    # The editor has closed the conversation: nothing goes on sounding after it.
    with lock:
        stop()


if __name__ == "__main__":
    main()
