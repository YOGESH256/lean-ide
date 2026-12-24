"""The parts of the music plugin that need no editor and make no sound: reading a song, working
out its sound, writing the sound file, and the picture. Run with: python3 song_test.py"""

import importlib.util
import math
import os
import tempfile
import wave

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("music", os.path.join(here, "..", "..", "..", "..", "kits", "music", "plugins", "music", "music.py"))
music = importlib.util.module_from_spec(spec)
spec.loader.exec_module(music)


def notes(text, voice=0):
    return music.parse(text)["voices"][voice]["notes"]


def a_song_is_read_note_by_note():
    song = music.parse("// a tune\ntempo 120\nlead: c4 d e:2 - [c4 e4 g4]:0.5 | f#3 bb2 // the end\n")
    assert song["problem"] == "", song["problem"]
    # Each note: the beat it starts on, how long it lasts, its pitches (60 is the middle c).
    # A note without an octave is in the octave of the one before it; a rest takes its beat.
    assert song["voices"][0]["notes"] == [(0.0, 1.0, [60]), (1.0, 1.0, [62]), (2.0, 2.0, [64]), (5.0, 0.5, [60, 64, 67]), (5.5, 1.0, [54]), (6.5, 1.0, [46])]
    assert (song["beats"], song["seconds"]) == (7.5, 3.75)
    # "b" after a letter lowers it, also after the letter b itself; "#" is not a comment.
    assert notes("x: b3 bb3 ab3 c#4") == [(0.0, 1.0, [59]), (1.0, 1.0, [58]), (2.0, 1.0, [56]), (3.0, 1.0, [61])]
    assert notes("C4 E4") == [(0.0, 1.0, [60]), (1.0, 1.0, [64])] and music.parse("C4")["voices"][0]["name"] == "tune"


def voices_sound_together_and_lines_of_one_voice_follow_one_another():
    song = music.parse("wave square\nlead: c4 d4\nwave saw\nbass: c2:4\nlead: e4 f4\n")
    assert [(voice["name"], voice["wave"]) for voice in song["voices"]] == [("lead", "square"), ("bass", "saw")]
    assert [start for start, _, _ in song["voices"][0]["notes"]] == [0.0, 1.0, 2.0, 3.0]
    assert song["voices"][1]["notes"] == [(0.0, 4.0, [36])]
    assert song["beats"] == 4.0
    empty = music.parse("// nothing yet\n\ntempo 90\n")
    assert empty["voices"] == [] and empty["beats"] == 0 and empty["problem"] == ""


def a_mistake_names_its_line_and_what_would_be_right():
    def problem(text):
        return music.parse(text)["problem"]

    assert problem("tempo 100\nlead: c4 h4") == 'Line 2: "h4" is not a note. A note is a letter from a to g with its octave, like c4, f#3 or bb2. A rest is -.'
    assert problem("lead: c4:0") == 'Line 1: ":0" is not a length. A length is a number of beats, like :2 or :0.5.'
    assert problem("lead: c4:") .startswith('Line 1: ":" is not a length.')
    assert problem("\n\nwave organ") == 'Line 3: "wave" needs one of: sine, square, saw, triangle.'
    assert problem("tempo fast") == 'Line 1: "tempo" needs a number from 20 to 400 after it.'
    assert problem("volume 300") == 'Line 1: "volume" needs a number from 0 to 100 after it.'
    assert problem("lead: [c4 e4").startswith('Line 1: "[c4" is not a chord.') or problem("lead: [c4 e4").startswith('Line 1:')
    # What could be read before the mistake is still there to be shown.
    assert len(music.parse("lead: c4 d4\nlead: zz")["voices"][0]["notes"]) == 2
    assert problem("tempo 20\nlead: " + "c4:64 " * 2).startswith("This song is 384 seconds long.")
    # A chord of very many notes would take an hour to work out: it is refused, not begun.
    assert problem("lead: [" + "c4 " * 4000 + "]:4").startswith("This song has too many notes sounding at once")
    assert problem("lead: [" + "c4 " * 40 + "]:4") == ""


def the_sound_of_a_note_swings_as_often_as_its_pitch_says():
    # The a above the middle c, for two seconds: 440 swings a second.
    moments = music.render(music.parse("tempo 60\nlead: a4:2"))
    assert len(moments) == 2 * music.RATE + music.RATE // 8
    middle = moments[music.RATE // 2 : music.RATE // 2 + music.RATE]
    swings = sum(1 for before, after in zip(middle, middle[1:]) if before < 0 <= after)
    assert 438 <= swings <= 442, swings
    assert 0.2 < max(middle) <= 1.0
    # An octave higher swings twice as often.
    higher = music.render(music.parse("tempo 60\nlead: a5:2"))[music.RATE // 2 : music.RATE // 2 + music.RATE]
    assert 876 <= sum(1 for before, after in zip(higher, higher[1:]) if before < 0 <= after) <= 884
    # A rest is silence, the start of a note comes in softly, and volume 0 is no sound at all.
    rested = music.render(music.parse("tempo 60\nlead: -:1 a4:1"))
    assert max(abs(moment) for moment in rested[: music.RATE - 10]) == 0.0
    assert abs(rested[music.RATE + 2]) < 0.05 < max(abs(moment) for moment in rested[music.RATE + 2000 : music.RATE + 4000])
    assert max(abs(moment) for moment in music.render(music.parse("volume 0\nlead: a4"))) == 0.0
    # Many voices at once never get louder than the sound file can hold.
    loud = music.render(music.parse("\n".join("v%d: [c4 e4 g4 c5]:1" % number for number in range(8))))
    assert max(abs(moment) for moment in loud) <= 0.951


def every_wave_stays_within_bounds():
    for kind in music.WAVES:
        shape = music.swing(kind)
        assert len(shape) == music.TABLE and max(shape) <= 1.0 and min(shape) >= -1.0, kind
        assert abs(sum(shape)) < music.TABLE * 0.01, kind  # as much above the middle as below


def the_sound_is_written_as_a_file_any_player_reads():
    moments = music.render(music.parse("tempo 240\nlead: c4 e4"))
    path = os.path.join(tempfile.mkdtemp(prefix="lean-music-test-"), "sound.wav")
    music.write_sound(path, moments)
    with wave.open(path, "rb") as file:
        assert (file.getnchannels(), file.getsampwidth(), file.getframerate(), file.getnframes()) == (1, 2, music.RATE, len(moments))
    os.remove(path)


def the_picture_has_a_bar_for_every_note_and_a_line_where_the_playing_is():
    song = music.parse("lead: c4 e4 [g4 c5]\nbass: c2:3")
    moments = music.render(song)
    at_rest = music.picture(song, moments, None)
    bars = [mark for mark in at_rest if "rect" in mark and mark.get("fill") in music.TONES]
    assert len(bars) == 5
    # Later notes stand further right, higher notes higher up, and all of them inside the drawing.
    lead = [mark["rect"] for mark in bars if mark["fill"] == "accent"]
    assert lead[0][0] < lead[1][0] < lead[2][0] and lead[0][1] > lead[1][1] > lead[2][1] > lead[3][1]
    for mark in at_rest:
        for number in mark.get("rect", []) + mark.get("line", []) + [n for point in mark.get("path", []) for n in point]:
            assert math.isfinite(number) and -1 <= number <= music.WIDTH + 1, mark
    assert [mark["text"] for mark in at_rest if "text" in mark] == ["lead", "bass"]
    # While it plays: the line through the notes, and the wave as one path.
    playing = music.picture(song, moments, 1.0)
    assert sum(1 for mark in playing if mark.get("stroke") == "ink") == 1
    assert sum(1 for mark in playing if "path" in mark) == 1 and len([mark for mark in playing if "path" in mark][0]["path"]) == 151
    # Before the sound is worked out, the picture says where it will be.
    assert any(mark.get("text") == "Play shows the sound here." for mark in music.picture(song, None, None))


tests = [value for name, value in list(globals().items()) if callable(value) and getattr(value, "__module__", "") == "__main__" and name not in ("notes",)]
for test in tests:
    test()
print("%d tests passed" % len(tests))
