#!/usr/bin/env bash
# Builds PieCrust.app from this checkout: the window, the session process, piecrust-inside, pi with
# what it loads, fonts (part of the window) and the licences. Signed ad hoc and not notarised, for
# the machine that builds it (master plan, section 1: users build from source). Nothing in the app
# points to this checkout, so it can be moved. node, git and the user's tools come from the machine.
#
# Usage: scripts/bundle-macos.sh [folder]   default: target/bundle
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
out=${1:-target/bundle}
mkdir -p "$out"
out=$(cd "$out" && pwd)
app=$out/PieCrust.app
contents=$app/Contents
resources=$contents/Resources
for tool in node corepack sips iconutil codesign strip; do
  command -v "$tool" >/dev/null || {
    echo "bundle: $tool is not in PATH" >&2
    exit 1
  }
done
. scripts/toolchain.sh

echo "bundle: building the programs"
# The paths of this machine stay out of what is built, and the programs do not look for pi here.
export PIECRUST_BUNDLE=1
unset RUSTFLAGS
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/builder"$'\x1f'"--remap-path-prefix=$root=/piecrust"
# Stripped below with the system's strip: the one that comes with rustup may not start.
export CARGO_PROFILE_RELEASE_DEBUG=false CARGO_PROFILE_RELEASE_STRIP=none
export CARGO_TARGET_DIR=$root/target/bundle-build
cargo build --release --locked -p piecrust-gui -p piecrust-session -p piecrust-sandbox

rm -rf "$app"
mkdir -p "$contents/MacOS" "$resources/pi/packages/pi-extension" "$resources/licenses"
for program in piecrust-gui piecrust-session piecrust-inside; do
  cp "$CARGO_TARGET_DIR/release/$program" "$contents/MacOS/$program"
  strip -S -x "$contents/MacOS/$program"
done

echo "bundle: installing pi"
# Only what pi needs to run, as the lockfile pins it, and not what this checkout has installed.
cp package.json pnpm-workspace.yaml pnpm-lock.yaml "$resources/pi/"
cp packages/pi-extension/package.json "$resources/pi/packages/pi-extension/"
(cd "$resources/pi" &&
  corepack pnpm install --frozen-lockfile --prod --prefer-offline --filter @piecrust/pi-extension)
# pnpm writes where it was run and where its store is. Nothing needs that to run pi.
rm -f "$resources"/pi/node_modules/.modules.yaml "$resources"/pi/node_modules/.pnpm-workspace-state*
find "$resources/pi" -name .bin -type d -prune -exec rm -rf {} +
# No examples, one of which is a game built from code under the GPL, and no pictures.
node scripts/prune-pi.mjs "$resources/pi/node_modules"

echo "bundle: licences"
cp LICENSE-MIT LICENSE-APACHE "$resources/licenses/"
cp apps/gui/fonts/LICENSE-*.txt apps/gui/fonts/SOURCES.txt apps/gui/LICENSE-Lucide.txt "$resources/licenses/"
cargo metadata --format-version 1 --locked --filter-platform "$(rustc -vV | sed -n 's/^host: //p')" |
  node scripts/notices.mjs "$resources/pi" >"$resources/licenses/THIRD-PARTY.txt"

echo "bundle: icon"
icons=$(mktemp -d)/PieCrust.iconset
mkdir "$icons"
sips -s format png apps/gui/assets/icon.svg --out "$icons/../icon.png" >/dev/null
for size in 16 32 128 256 512; do
  sips -z $size $size "$icons/../icon.png" --out "$icons/icon_${size}x$size.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) "$icons/../icon.png" --out "$icons/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns -o "$resources/PieCrust.icns" "$icons"
rm -rf "$(dirname "$icons")"

version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
cat >"$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>ko</string>
  <key>CFBundleExecutable</key><string>piecrust-gui</string>
  <key>CFBundleIconFile</key><string>PieCrust</string>
  <key>CFBundleIdentifier</key><string>dev.piecrust.app</string>
  <key>CFBundleName</key><string>PieCrust</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
plutil -lint -s "$contents/Info.plist"

# Voice input, signed by its own script. It is left out where it cannot be built.
scripts/build-voice.sh "$contents/Helpers"

echo "bundle: signing ad hoc"
# Inside first: the signature of the app seals them.
codesign --force --sign - "$contents/MacOS/piecrust-inside" "$contents/MacOS/piecrust-session"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"

# The promise at the top, checked.
if grep -rqaF -e "$root" -e "$HOME/" "$app"; then
  echo "bundle: the app names a folder of this machine:" >&2
  grep -rlaF -e "$root" -e "$HOME/" "$app" >&2
  exit 1
fi
# pi as it lies in the app, without what was left out above.
if [ -n "$(find "$app" \( -path '*/examples/*' -o -name doom.wasm \))" ]; then
  echo "bundle: the app holds examples of a package" >&2
  exit 1
fi
HOME=$(mktemp -d) node "$resources/pi/packages/pi-extension/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js" --version >/dev/null
echo "bundle: $app"
echo "bundle: before you give this app to others, see to what has no licence text:"
sed -n '/^What has no licence text here/,/^npm packages/p' "$resources/licenses/THIRD-PARTY.txt" | grep -v -e '^npm packages' -e '^=*$' -e '^$'
