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
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "build-voice: $app"
