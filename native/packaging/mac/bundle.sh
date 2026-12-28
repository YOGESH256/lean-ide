#!/bin/sh
# bundle.sh <program> <app>: puts a built program into the folder shape macOS calls an app.
#   <program>  the built editor
#   <app>      where the app is made, for example target/Lean.app (replaced when it exists)
# Used by install.sh (for this Mac) and package.sh (for the download).
set -e
PROGRAM="$1"
APP="$2"
if [ -z "$PROGRAM" ] || [ -z "$APP" ]; then echo "use: bundle.sh <program> <app>" >&2; exit 2; fi
HERE=$(cd "$(dirname "$0")" && pwd)
NATIVE=$(cd "$HERE/../.." && pwd)
REPO=$(cd "$NATIVE/.." && pwd)

# The app is a folder with a fixed shape: the program, a description, an icon.
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$PROGRAM" "$APP/Contents/MacOS/editor"
cp "$HERE/Info.plist" "$APP/Contents/Info.plist"

# The command that opens a folder from a terminal travels inside the app, so that a
# downloaded app has it too; the licence travels with every copy.
cp "$HERE/lean" "$APP/Contents/Resources/lean"
chmod +x "$APP/Contents/Resources/lean"
if [ -f "$REPO/LICENSE" ]; then cp "$REPO/LICENSE" "$APP/Contents/Resources/LICENSE"; fi

# The icon, drawn from the project's own drawing in every size macOS asks for.
SET="$(dirname "$APP")/Lean.iconset"
rm -rf "$SET"
mkdir -p "$SET"
swift "$HERE/svg_to_png.swift" "$REPO/assets/icon.svg" "$SET/icon_512x512@2x.png" 1024
for size in 16 32 128 256 512; do
  sips -z $size $size "$SET/icon_512x512@2x.png" --out "$SET/icon_${size}x${size}.png" >/dev/null
  if [ $size -ne 512 ]; then
    double=$((size * 2))
    sips -z $double $double "$SET/icon_512x512@2x.png" --out "$SET/icon_${size}x${size}@2x.png" >/dev/null
  fi
done
iconutil -c icns "$SET" -o "$APP/Contents/Resources/Lean.icns"
rm -rf "$SET"
