#!/bin/sh
# Builds Lean and installs it on this Mac:
#   Lean.app   into /Applications (into ~/Applications when that cannot be written)
#   lean       the command, into a folder that is on the PATH and can be written
# Run it again after pulling new code: it replaces both.
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
NATIVE=$(cd "$HERE/../.." && pwd)

echo "Building (the first time this takes some minutes) ..."
(cd "$NATIVE" && cargo build --release -p editor)

# The app is a folder with a fixed shape: the program, a description, an icon.
APP="$NATIVE/target/Lean.app"
"$HERE/bundle.sh" "$NATIVE/target/release/editor" "$APP"

# Signed for this Mac only ("ad hoc"), which is what a program built here needs to start.
codesign --force --sign - "$APP" 2>/dev/null

if [ -w /Applications ]; then APPS=/Applications; else APPS="$HOME/Applications"; mkdir -p "$APPS"; fi
rm -rf "$APPS/Lean.app"
cp -R "$APP" "$APPS/Lean.app"
echo "Installed $APPS/Lean.app"

# The command goes into the first folder of these that is on the PATH and can be written.
BIN=""
for dir in "$HOME/.local/bin" /usr/local/bin /opt/homebrew/bin; do
  case ":$PATH:" in
    *":$dir:"*) if [ -d "$dir" ] && [ -w "$dir" ]; then BIN="$dir"; break; fi ;;
  esac
done
# Another program may own the name already (the Lean theorem prover's command is `lean`
# too). Only a command that this script put there before is replaced; anything else is left
# alone, also a link, which a plain copy would write through into the program it points at.
if [ -n "$BIN" ] && { [ -e "$BIN/lean" ] || [ -L "$BIN/lean" ]; }; then
  if [ ! -L "$BIN/lean" ] && grep -q "opens it in Lean" "$BIN/lean" 2>/dev/null; then
    rm -f "$BIN/lean"
  else
    echo "There is already another command called lean at $BIN/lean; it was left alone."
    echo "To have Lean's own, copy $HERE/lean to your PATH under another name, for example leaned."
    exit 0
  fi
fi
if [ -n "$BIN" ]; then
  cp "$HERE/lean" "$BIN/lean"
  chmod +x "$BIN/lean"
  echo "Installed $BIN/lean   (try: lean .)"
  # A command of the same name elsewhere on the PATH may be found first.
  FOUND=$(command -v lean 2>/dev/null || true)
  if [ -n "$FOUND" ] && [ "$FOUND" != "$BIN/lean" ]; then
    echo "Note: typing lean runs $FOUND, which comes earlier on your PATH."
  fi
else
  echo "No folder on the PATH could be written. Copy $HERE/lean somewhere on your PATH by hand."
fi
