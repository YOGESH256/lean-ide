#!/bin/sh
# A dry run without a screen: my own test copy (Drag.app) plays the typed part of the film in
# the background; every state the template file goes through is kept and checked.
# K is this folder (scripts, templates); S is a work folder outside the repository that
# holds the two copies of the app (LeanEditor.app, Drag.app) and, in takes/, what is recorded.
K=$(cd "$(dirname "$0")" && pwd); S=${LEAN_FILM_WORK:?set LEAN_FILM_WORK to a folder for the takes and the two copies of the app}; V=$S/takes; mkdir -p $V
H=$S/test-home
for pid in $(pgrep -f "$S/Drag.app/Contents/MacOS/editor"); do kill $pid; done
sleep 0.6
rm -rf $H && cp -R $K/home-src $H && printf '{"template": "mine.json"}' > $H/state.json
python3 $K/make_script.py "$HOME/lean-demo/shop" "$H/templates/mine.json" $V/dry.json typing
cp $K/../../target/debug/editor $S/Drag.app/Contents/MacOS/editor
rm -rf $V/snaps && mkdir $V/snaps && : > $S/test-run.log
open -g -n $S/Drag.app --stdout $S/test-run.log --stderr $S/test-run.log --env LEAN_DIR=$H --env LEAN_STAY_BEHIND=1 --env LEAN_DEMO=$V/dry.json --env LEAN_WINDOW=1240x760 --env ZDOTDIR=$K/zdot --args "$HOME/lean-demo/shop"
n=0; last=""
for i in $(seq 1 900); do
  sleep 0.2
  F=$(lsappinfo info -only name $(lsappinfo front) 2>/dev/null)
  case "$F" in *DragTest*) for pid in $(pgrep -f "$S/Drag.app/Contents/MacOS/editor"); do kill $pid; done; echo "came to the front after about $((i/4)) s: closed"; break;; esac
  now=$(md5 -q $H/templates/mine.json 2>/dev/null)
  if [ -n "$now" ] && [ "$now" != "$last" ]; then n=$((n+1)); cp $H/templates/mine.json $V/snaps/$(printf %02d $n).json; last=$now; fi
  grep -q "DEMO .* stop" $S/test-run.log 2>/dev/null && break
  if [ $i -gt 15 ] && [ -z "$(pgrep -f "$S/Drag.app/Contents/MacOS/editor")" ]; then echo "the app was gone after about $((i/4)) s"; break; fi
done
sleep 1.5
for pid in $(pgrep -f "$S/Drag.app/Contents/MacOS/editor"); do kill $pid; done
cat $S/test-run.log | cut -c1-160
python3 - <<PY
import json, glob
ok = True
for f in sorted(glob.glob("$V/snaps/*.json")):
    try:
        t = json.load(open(f))
        def names(n):
            return n["tabs"] if "tabs" in n else [x for p in n["parts"] for x in names(p)]
        print(f[-7:], "ok ", len(names(t["layout"])), "blocks,", len(t.get("look", {})), "look settings")
    except Exception as e:
        ok = False; print(f[-7:], "BROKEN", e)
want = open("$V/dry.json.expected").read(); got = open("$H/templates/mine.json").read()
print("final text as expected:", want == got)
if want != got:
    import difflib
    print("".join(list(difflib.unified_diff(want.splitlines(1), got.splitlines(1), "expected", "got"))[:40]))
PY
