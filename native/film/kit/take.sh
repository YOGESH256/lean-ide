#!/bin/sh
# One take: opens the editor IN FRONT with the showcase script and records the screen until
# the script has ended. Usage: take.sh <project folder> <name of the take> [clean]
# A clean take has no captions, titles or drawn pointer, more shots, and a black window of my
# own test copy behind the editor, so that nothing of the desktop shows around or through it.
# K is this folder (scripts, templates); S is a work folder outside the repository that
# holds the two copies of the app (LeanEditor.app, Drag.app) and, in takes/, what is recorded.
K=$(cd "$(dirname "$0")" && pwd); S=${LEAN_FILM_WORK:?set LEAN_FILM_WORK to a folder for the takes and the two copies of the app}; V=$S/takes; mkdir -p $V
PROJ="$1"; NAME="${2:-take}"; CLEAN="$3"
HOME_DIR=$HOME/lean-demo/.lean; rm -rf $HOME_DIR; cp -R $K/home-src $HOME_DIR
printf '{"template": "mine.json"}' > $HOME_DIR/state.json
# GEN names another script maker (make_short.py for the short second take).
python3 $K/${GEN:-make_script.py} "$PROJ" "$HOME_DIR/templates/mine.json" $V/showcase.json all $CLEAN
for pid in $(pgrep -f "$S/LeanEditor.app/Contents/MacOS/editor"); do kill $pid; done
for pid in $(pgrep -f "$S/Drag.app/Contents/MacOS/editor"); do kill $pid; done
sleep 0.5
# BIN names the program to film (the fast build, target/release/editor, draws cheaper and so plays films smoother).
cp ${BIN:-$K/../../target/debug/editor} $S/LeanEditor.app/Contents/MacOS/editor
cp $K/../../target/debug/editor $S/Drag.app/Contents/MacOS/editor
rm -f $V/$NAME.mp4 $V/$NAME.log
if [ -n "$CLEAN" ]; then
  # The backdrop: a window with nothing but black in it, as large as the screen.
  B=$S/backdrop-home; rm -rf $B; mkdir -p $B/templates
  cp $K/black.json $B/templates/black.json; printf '{"template": "black.json"}' > $B/state.json
  open -n $S/Drag.app --env LEAN_DIR=$B --env LEAN_WINDOW=1440x900 --args "$B/templates"
  sleep 2.5
fi
# The whole screen, thirty pictures a second.
ffmpeg -hide_banner -loglevel error -y -f avfoundation -framerate 30 -capture_cursor 0 -i "1:none" -c:v h264_videotoolbox -b:v 30M -pix_fmt yuv420p $V/$NAME.mp4 &
FF=$!
sleep 1.5
open -n $S/LeanEditor.app --stdout $V/$NAME.log --stderr $V/$NAME.log --env LEAN_DIR=$HOME_DIR --env LEAN_DEMO=$V/showcase.json --env LEAN_WINDOW=1352x760 --env ZDOTDIR=$K/zdot --args "$PROJ"
# Until the script says it is over (or eight minutes at most). The pack for SQL is put into
# the packs folder when the script says so.
PACKED=""
for i in $(seq 1 960); do
  sleep 0.5
  if [ -z "$PACKED" ] && grep -q "DEMO .* pack now" $V/$NAME.log 2>/dev/null; then cp $K/home-src/staged/sql.json $HOME_DIR/packs/sql.json; PACKED=1; fi
  grep -q "DEMO .* stop" $V/$NAME.log 2>/dev/null && break
done
sleep 1
kill -INT $FF; wait $FF 2>/dev/null
for pid in $(pgrep -f "$S/LeanEditor.app/Contents/MacOS/editor"); do kill $pid; done
for pid in $(pgrep -f "$S/Drag.app/Contents/MacOS/editor"); do kill $pid; done
ls -la $V/$NAME.mp4 | awk '{print $5, $9}'; cat $V/$NAME.log
