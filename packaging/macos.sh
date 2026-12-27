#!/usr/bin/env bash
# macos.sh BINARY FFMPEG_DIR VERSION OUTPUT.dmg
set -euo pipefail
bin=$1 ff=$2 version=$3 out=$4
root=$(mktemp -d)
app="$root/YamAarCut.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources"
cp "$bin" "$app/MacOS/yamaarcut"
cp "$ff/ffmpeg" "$ff/ffprobe" "$app/MacOS/"
cp assets/icon.icns "$app/Resources/"
cp LICENSE.md "$ff/FFMPEG-LICENSE.txt" "$ff/FFMPEG-SOURCE.txt" "$app/Resources/"
cp crates/render/fonts/OFL.txt "$app/Resources/FONT-LICENSE.txt"
cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>YamAarCut</string>
  <key>CFBundleDisplayName</key><string>YamAarCut</string>
  <key>CFBundleIdentifier</key><string>io.github.rktmg.yamaarcut</string>
  <key>CFBundleExecutable</key><string>yamaarcut</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>YamAarCut records voice-overs with the microphone.</string>
</dict></plist>
PLIST
# Signed without a developer certificate: macOS asks the first time the app is opened.
codesign --force --sign - "$app/MacOS/ffmpeg" "$app/MacOS/ffprobe"
codesign --force --sign - "$root/YamAarCut.app"
codesign --verify --deep --strict "$root/YamAarCut.app"
ln -s /Applications "$root/Applications"
rm -f "$out"
for i in 1 2 3; do hdiutil create -volname YamAarCut -srcfolder "$root" -ov -format UDZO "$out" && break; sleep 10; done
test -f "$out"
