#!/usr/bin/env bash
# linux.sh BINARY FFMPEG_DIR VERSION OUTPUT_DIR: a .deb and an AppImage.
set -euo pipefail
bin=$1 ff=$2 version=$3 out=$4
work=$(mktemp -d)
mkdir -p "$out"
fill() { # fill PREFIX
  local u=$1/usr
  mkdir -p "$u/bin" "$u/lib/yamaarcut" "$u/share/applications" "$u/share/icons/hicolor/256x256/apps" "$u/share/doc/yamaarcut"
  cp "$bin" "$ff/ffmpeg" "$ff/ffprobe" "$u/lib/yamaarcut/"
  chmod 755 "$u/lib/yamaarcut/"*
  ln -s ../lib/yamaarcut/yamaarcut "$u/bin/yamaarcut"
  cp assets/icon-256.png "$u/share/icons/hicolor/256x256/apps/yamaarcut.png"
  cp packaging/yamaarcut.desktop "$u/share/applications/"
  cp LICENSE.md "$ff/FFMPEG-LICENSE.txt" "$ff/FFMPEG-SOURCE.txt" "$u/share/doc/yamaarcut/"
  cp crates/render/fonts/OFL.txt "$u/share/doc/yamaarcut/FONT-LICENSE.txt"
}

fill "$work/deb"
mkdir -p "$work/deb/DEBIAN"
cat > "$work/deb/DEBIAN/control" <<CONTROL
Package: yamaarcut
Version: $version
Section: video
Priority: optional
Architecture: amd64
Maintainer: rktmg <noreply@github.com>
Depends: libc6 (>= 2.35), libasound2 | libasound2t64, libgl1, libegl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0
Recommends: libvulkan1, libwayland-client0, libwayland-egl1
Description: Video editor with colour, compositing and audio pages
 A non-linear video editor written in Rust. It brings its own FFmpeg.
CONTROL
dpkg-deb --root-owner-group --build "$work/deb" "$out/YamAarCut-$version-linux-x86_64.deb"

fill "$work/AppDir"
cp assets/icon-256.png "$work/AppDir/yamaarcut.png"
cp packaging/yamaarcut.desktop "$work/AppDir/"
cat > "$work/AppDir/AppRun" <<'RUN'
#!/bin/sh
exec "$(dirname "$(readlink -f "$0")")/usr/lib/yamaarcut/yamaarcut" "$@"
RUN
chmod 755 "$work/AppDir/AppRun"
tool_tag=1.9.0
want=$(gh api "repos/AppImage/appimagetool/releases/tags/$tool_tag" --jq '.assets[] | select(.name == "appimagetool-x86_64.AppImage") | .digest // ""')
curl -fsSL --retry 3 -o "$work/appimagetool" "https://github.com/AppImage/appimagetool/releases/download/$tool_tag/appimagetool-x86_64.AppImage"
if [ -n "$want" ]; then echo "${want#sha256:}  $work/appimagetool" | sha256sum -c -; fi
chmod +x "$work/appimagetool"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$work/appimagetool" "$work/AppDir" "$out/YamAarCut-$version-linux-x86_64.AppImage"
