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
# instead: for the home folder, for cargo's folder of libraries and for this project, which
# need not lie inside the home folder. When several fit a path, the last one wins for Rust,
# so the general one comes first.
REGISTRY="${CARGO_HOME:-$HOME/.cargo}/registry/src"
# These go to the compilers as one line that is cut at spaces: a path with a space in it
# would be cut in two and the build would fail with an error about something else.
for path in "$HOME" "$REGISTRY" "$NATIVE"; do
  case "$path" in
    *[[:space:]]*) echo "The download cannot be built here: \"$path\" has a space in it. Build from a folder without one." >&2; exit 1 ;;
  esac
done
RUSTFLAGS="--remap-path-prefix=$HOME=/home --remap-path-prefix=$REGISTRY=/crates --remap-path-prefix=$NATIVE=/lean"
CFLAGS="-ffile-prefix-map=$HOME=/home -ffile-prefix-map=$REGISTRY=/crates -ffile-prefix-map=$NATIVE=/lean"
export RUSTFLAGS CFLAGS CXXFLAGS="$CFLAGS"

# Built for the kind of Mac named above, said out loud: left to itself cargo builds for
# whatever its own tools are made for, which in a translated terminal is not what uname says.
echo "Building the download (a build of its own: some minutes) ..."
(cd "$NATIVE" && CARGO_TARGET_DIR="$OUT/build" cargo build --release --locked --target "$TARGET" -p editor)
PROGRAM="$OUT/build/$TARGET/release/editor"

# Checked, not assumed: a download that names one of this Mac's folders is not made.
for path in "$HOME" "$REGISTRY" "$NATIVE"; do
  if grep -a -q -F "$path" "$PROGRAM"; then
    echo "The built program still names a folder of this Mac ($path). No download was made." >&2
    exit 1
  fi
done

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
