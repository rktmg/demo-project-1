#!/usr/bin/env bash
# Puts FFmpeg and FFprobe for one platform into a folder: fetch-ffmpeg.sh darwin-arm64|darwin-x64|linux-x64|win32-x64 DIR
# The builds are those of https://github.com/eugeneware/ffmpeg-static (GPL); each download is checked against
# the checksum GitHub holds for it.
set -euo pipefail
platform=$1
dir=$2
tag=b6.1.1
suffix=""
[ "$platform" = win32-x64 ] && suffix=.exe
mkdir -p "$dir"
assets=$(gh api "repos/eugeneware/ffmpeg-static/releases/tags/$tag" --jq '.assets[] | .name + " " + (.digest // "")')
for tool in ffmpeg ffprobe; do
  name="$tool-$platform.gz"
  want=$(printf '%s\n' "$assets" | awk -v n="$name" '$1 == n { sub("sha256:", "", $2); print $2 }' | tr -d '\r')
  [ -n "$want" ] || { echo "no checksum for $name" >&2; exit 1; }
  curl -fsSL --retry 3 -o "$dir/$name" "https://github.com/eugeneware/ffmpeg-static/releases/download/$tag/$name"
  if command -v sha256sum >/dev/null; then got=$(sha256sum "$dir/$name" | cut -d' ' -f1); else got=$(shasum -a 256 "$dir/$name" | cut -d' ' -f1); fi
  [ "$got" = "$want" ] || { echo "checksum of $name does not match" >&2; exit 1; }
  gzip -dc "$dir/$name" > "$dir/$tool$suffix"
  chmod +x "$dir/$tool$suffix"
  rm "$dir/$name"
done
curl -fsSL --retry 3 -o "$dir/FFMPEG-LICENSE.txt" "https://github.com/eugeneware/ffmpeg-static/releases/download/$tag/$platform.LICENSE"
curl -fsSL --retry 3 -o "$dir/FFMPEG-SOURCE.txt" "https://github.com/eugeneware/ffmpeg-static/releases/download/$tag/$platform.README"
