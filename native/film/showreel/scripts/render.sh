#!/bin/bash
# The whole film: one picture (four sub-frame passes, averaged: that is the motion blur), two sound mixes, two files.
#   scripts/render.sh                        everything -> renders/lean-launch-v2.mp4 and renders/lean-launch-v2-vo.mp4
#   FRAMES=205-365 scripts/render.sh patch   renders only these frames again and puts them into the last full picture
#   scripts/render.sh sound                  only the sound again, on the picture that is there
set -euo pipefail
cd "$(dirname "$0")/.."
FF=/opt/homebrew/bin/ffmpeg; NAME=${NAME:-lean-launch-v2}; WHAT=${1:-all}; mkdir -p out renders
if [ "$WHAT" != sound ]; then
  [ -d out/bundle ] && mv out/bundle "out/bundle-old-$(date +%s)"
  npx remotion bundle src/index.ts --out-dir=out/bundle --log=error
  IN=(); CHAIN=""; MIX=""; i=0
  for s in 0 0.125 0.25 0.375; do
    OUT="out/pass_$s.mp4"; [ "$WHAT" = patch ] && OUT="out/patch_$s.mp4"
    npx remotion render out/bundle Lean "$OUT" --props="{\"sub\":$s}" ${FRAMES:+--frames=$FRAMES} --concurrency=${JOBS:-4} --codec=h264 --crf=9 --x264-preset=fast --muted --log=error
    echo "pass $s done $(date +%H:%M:%S)"
    if [ "$WHAT" = patch ]; then
      a=${FRAMES%-*}; b=$(( ${FRAMES#*-} + 1 )); IN+=(-i "out/pass_$s.mp4" -i "$OUT")
      CHAIN+="[$((i*2)):v]split[a$i][b$i];[a$i]trim=end_frame=$a,setpts=PTS-STARTPTS[h$i];[b$i]trim=start_frame=$b,setpts=PTS-STARTPTS[t$i];[$((i*2+1)):v]setpts=PTS-STARTPTS[m$i];[h$i][m$i][t$i]concat=n=3:v=1[p$i];"
    else IN+=(-i "$OUT"); CHAIN+="[$i:v]null[p$i];"; fi
    MIX+="[p$i]"; i=$((i+1))
  done
  # Remotion's passes are full range BT.601; the film is limited range BT.709. Fine grain keeps the dark gradients from banding.
  $FF -v error -y "${IN[@]}" -filter_complex "${CHAIN}${MIX}mix=inputs=4:weights='1 1 1 1',scale=in_range=pc:in_color_matrix=bt601:out_range=tv:out_color_matrix=bt709,noise=c0s=3:c0f=t+u,format=yuv420p[v]" -map "[v]" \
    -c:v libx264 -preset slow -crf 16 -profile:v high -r 60 -x264-params aq-mode=3 -color_range tv -color_primaries bt709 -color_trc bt709 -colorspace bt709 -movflags +faststart out/picture.mp4
fi
python3 scripts/mix.py
$FF -v error -y -i out/picture.mp4 -i out/mix.wav -map 0:v -map 1:a -c:v copy -c:a aac -b:a 320k -t 60 -movflags +faststart "renders/$NAME.mp4"
$FF -v error -y -i out/picture.mp4 -i out/mix-vo.wav -map 0:v -map 1:a -c:v copy -c:a aac -b:a 320k -t 60 -movflags +faststart "renders/$NAME-vo.mp4"
ls -la renders/*.mp4
