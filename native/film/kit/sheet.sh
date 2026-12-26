#!/bin/bash
# sheet.sh <take.mp4> <name> t1 t2 t3 t4 : four frames of a take, cut to the window, on one sheet.
V=${LEAN_FILM_WORK:?set LEAN_FILM_WORK to a folder for the takes and the two copies of the app}/takes
take=$1; name=$2; shift 2
mkdir -p $V/f2; args=(); i=0
for t in "$@"; do
  ffmpeg -hide_banner -loglevel error -y -ss $t -i $V/$take -frames:v 1 -vf "crop=2704:1520:88:106,scale=1014:-1" -q:v 5 $V/f2/$name-$i.jpg
  args+=(-i $V/f2/$name-$i.jpg); i=$((i+1))
done
ffmpeg -hide_banner -loglevel error -y "${args[@]}" -filter_complex "[0][1]hstack[a];[2][3]hstack[b];[a][b]vstack" -q:v 5 $V/f2/$name.jpg
