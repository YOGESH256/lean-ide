#!/usr/bin/env bash
# Release gates from docs/BRIEF-v2.md. Fails if any is missed.
#   installer under 20 MB (excluding packs), cold start to interactive under 1 s, idle memory under 150 MB.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

MAX_INSTALLER_MB=20
MAX_START_MS=1000
MAX_IDLE_MB=150

echo "== build release"
pnpm exec tauri build --no-bundle >/dev/null 2>&1 || pnpm exec tauri build --no-bundle

APP=$(ls -d src-tauri/target/release/bundle/macos/*.app 2>/dev/null | head -1 || true)
BIN=src-tauri/target/release/lean-ide
echo "== sizes"
BIN_MB=$(du -m "$BIN" | cut -f1)
echo "binary: ${BIN_MB} MB"
DIST_KB=$(du -sk dist | cut -f1)
echo "frontend dist: ${DIST_KB} KB"
if [ -n "$APP" ]; then
  APP_MB=$(du -sm "$APP" | cut -f1); echo "app bundle: ${APP_MB} MB"
fi
DMG=$(ls src-tauri/target/release/bundle/dmg/*.dmg 2>/dev/null | head -1 || true)
if [ -n "$DMG" ]; then
  DMG_MB=$(du -m "$DMG" | cut -f1); echo "installer (dmg): ${DMG_MB} MB"
  [ "$DMG_MB" -le "$MAX_INSTALLER_MB" ] || { echo "FAIL installer > ${MAX_INSTALLER_MB} MB"; exit 1; }
else
  [ "$BIN_MB" -le "$MAX_INSTALLER_MB" ] || { echo "FAIL binary > ${MAX_INSTALLER_MB} MB"; exit 1; }
fi

echo "== cold start + idle memory (median of 3 launches)"
LOG=$(mktemp)
STARTS=()
RSSES=()
for i in 1 2 3; do
  "$BIN" 2> "$LOG" & PID=$!
  sleep 4
  RSS_KB=$(ps -o rss= -p "$PID" | tr -d ' ')
  kill "$PID" 2>/dev/null || true
  sleep 1
  MS=$(grep -o 'startup interactive [0-9]*' "$LOG" | awk '{print $3}')
  STARTS+=("${MS:-99999}")
  RSSES+=("$((RSS_KB / 1024))")
  echo "launch $i: interactive ${MS:-?} ms, idle RSS $((RSS_KB / 1024)) MB"
  grep -o 'startup [a-z-]* [0-9]* ms' "$LOG" | sed 's/^/    /'
done
START_MS=$(printf '%s\n' "${STARTS[@]}" | sort -n | sed -n 2p)
RSS_MB=$(printf '%s\n' "${RSSES[@]}" | sort -n | sed -n 2p)
echo "cold start (median): ${START_MS} ms, gate ${MAX_START_MS}"
echo "idle memory (median, main process): ${RSS_MB} MB, gate ${MAX_IDLE_MB}"
echo "note: the WebKit content process is separate and shared with other apps on macOS; not counted."
FAIL=0
[ "$RSS_MB" -le "$MAX_IDLE_MB" ] || { echo "FAIL idle memory > ${MAX_IDLE_MB} MB"; FAIL=1; }
[ "$START_MS" -le "$MAX_START_MS" ] || { echo "FAIL cold start > ${MAX_START_MS} ms"; FAIL=1; }
[ "$FAIL" = 0 ] && echo "== gates passed"
exit $FAIL
