#!/bin/sh
# Makes the download: one zip with Lean.app inside, for the kind of Mac this runs on.
#   native/target/dist/Lean-mac-<arm64 or x86_64>.zip
#
# Different from install.sh in three ways:
#   - The program is built in a folder of its own, with the paths of this Mac taken out.
#     A plain build keeps hundreds of them (the builder's home folder, so their name).
#   - The licences of everything built in are put inside the app.
#   - Nothing is installed. The zip is checked and its checksum printed.
#
# The app is signed "ad hoc": enough to start, not enough for macOS to open it without a
# question after a download (see "Opening a downloaded Lean" in the README).
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
NATIVE=$(cd "$HERE/../.." && pwd)
OUT="$NATIVE/target/dist"
ARCH=$(uname -m)
case "$ARCH" in
  arm64) TARGET=aarch64-apple-darwin ;;
  x86_64) TARGET=x86_64-apple-darwin ;;
  *) echo "This Mac ($ARCH) is not one the download is made for." >&2; exit 1 ;;
esac

# Where a file of this Mac would be named inside the program, a made-up folder is named
# instead. When several of these fit a path, the last one wins: the general one comes first.
REGISTRY="${CARGO_HOME:-$HOME/.cargo}/registry/src"
RUSTFLAGS="--remap-path-prefix=$HOME=/home --remap-path-prefix=$REGISTRY=/crates --remap-path-prefix=$NATIVE=/lean"
CFLAGS="-ffile-prefix-map=$HOME=/home"
export RUSTFLAGS CFLAGS CXXFLAGS="$CFLAGS"

echo "Building the download (a build of its own: some minutes) ..."
(cd "$NATIVE" && CARGO_TARGET_DIR="$OUT/build" cargo build --release --locked -p editor)
PROGRAM="$OUT/build/release/editor"

# Checked, not assumed: a download that names the builder's home folder is not made.
if grep -a -q -F "$HOME" "$PROGRAM"; then
  echo "The built program still names this Mac's home folder. No download was made." >&2
  exit 1
fi

APP="$OUT/Lean.app"
"$HERE/bundle.sh" "$PROGRAM" "$APP"
python3 "$HERE/licenses.py" "$TARGET" "$APP/Contents/Resources/THIRD-PARTY-LICENSES.txt"
codesign --force --sign - "$APP" 2>/dev/null
codesign --verify --deep --strict "$APP"

ZIP="$OUT/Lean-mac-$ARCH.zip"
rm -f "$ZIP"
# ditto keeps what makes an app an app (the signature, the program's permission to run).
(cd "$OUT" && ditto -c -k --keepParent Lean.app "$ZIP")

echo "Made $ZIP"
echo "Size:     $(du -h "$ZIP" | cut -f1 | tr -d ' ')"
echo "Checksum: $(shasum -a 256 "$ZIP" | cut -d' ' -f1)"
