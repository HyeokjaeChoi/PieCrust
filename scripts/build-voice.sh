#!/usr/bin/env bash
# Builds PieCrustVoice.app, the helper for voice input, and signs it ad hoc. macOS only, with the
# Swift compiler and SDK 26 or later. Without them it says so and builds nothing: voice input is
# then left out, and the UI says why.
#
# Usage: scripts/build-voice.sh <folder>   for a development build: target/debug
set -euo pipefail
cd "$(dirname "$0")/.."
folder=${1:?usage: scripts/build-voice.sh <folder>}

sdk=$(xcrun --sdk macosx --show-sdk-version 2>/dev/null) || sdk=0
if ! xcrun --find swiftc >/dev/null 2>&1 || [ "${sdk%%.*}" -lt 26 ]; then
  echo "build-voice: no Swift compiler with the macOS 26 SDK, voice input is not built" >&2
  exit 0
fi

app=$folder/PieCrustVoice.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
# No source paths of this machine in the program (scripts/bundle-macos.sh checks for them).
xcrun --sdk macosx swiftc -O -gnone -warnings-as-errors -swift-version 5 -parse-as-library \
  -target "$(uname -m)-apple-macos26.0" -file-prefix-map "$PWD=/piecrust" \
  -o "$app/Contents/MacOS/piecrust-voice" helpers/Voice.swift
strip -S -x "$app/Contents/MacOS/piecrust-voice"

cat >"$app/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>ko</string>
  <key>CFBundleExecutable</key><string>piecrust-voice</string>
  <key>CFBundleIdentifier</key><string>dev.piecrust.voice</string>
  <key>CFBundleName</key><string>PieCrustVoice</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>26.0</string>
  <key>LSUIElement</key><true/>
  <key>NSMicrophoneUsageDescription</key>
  <string>받아쓰기를 켠 동안에만 마이크를 씁니다. 소리는 이 Mac에서만 글로 바꾸며 저장하거나 보내지 않습니다.</string>
</dict>
</plist>
EOF
plutil -lint -s "$app/Contents/Info.plist"
entitlements=$(mktemp)
trap 'rm -f "$entitlements"' EXIT
cat >"$entitlements" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>com.apple.security.device.audio-input</key><true/>
</dict>
</plist>
EOF
codesign --force --options runtime --entitlements "$entitlements" --sign - "$app"
codesign --verify --strict "$app"

# The helper holds the permission for the microphone, so no other code may run inside it: the
# hardened runtime, with that one entitlement and no more.
signed() {
  echo "build-voice: the helper $1" >&2
  exit 1
}
# Read in whole: with a pipe, the one that stops reading early would fail the other.
grep -q '^CodeDirectory .*(.*runtime.*)' <<<"$(codesign --display --verbose "$app" 2>&1)" ||
  signed "has no hardened runtime"
held=$(codesign --display --entitlements - --xml "$app" 2>/dev/null | plutil -convert json -o - -) || held=none
[ "$held" = '{"com.apple.security.device.audio-input":true}' ] || signed "has these entitlements: $held"
# dyld ends a program that may be given a library and does not find it. This one does not look for
# it, and says how to call it: it gets no further without arguments, so no microphone. macOS holds a
# program to this only with System Integrity Protection on, which is off on GitHub's runners.
sip=$(csrutil status 2>&1) || sip="csrutil: $sip"
if grep -q 'status: enabled\.' <<<"$sip"; then
  code=0
  DYLD_INSERT_LIBRARIES=/nonexistent "$app/Contents/MacOS/piecrust-voice" >/dev/null 2>&1 || code=$?
  [ "$code" = 2 ] || signed "takes a library that another names (exit $code)"
else
  echo "build-voice: not tried whether the helper ignores a library that another names," \
    "because macOS does not enforce it here: $sip" >&2
fi
echo "build-voice: $app"
