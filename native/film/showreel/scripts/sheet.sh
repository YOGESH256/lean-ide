#!/bin/bash
# Quick look: scripts/sheet.sh 80,130,900 [columns] -> out/sheet.png (stills at half size, side by side)
cd "$(dirname "$0")/.."
node scripts/stills.mjs Lean "$1" 0.5 || exit 1
IN=(); n=0; for f in ${1//,/ }; do IN+=(-i "out/stills/Lean_$(printf %04d $f).png"); n=$((n+1)); done
/opt/homebrew/bin/ffmpeg -v error -y "${IN[@]}" -filter_complex "concat=n=$n:v=1,scale=800:-1,tile=${2:-3}x$(( (n + ${2:-3} - 1) / ${2:-3} )):padding=4:color=gray" -frames:v 1 out/sheet.png
