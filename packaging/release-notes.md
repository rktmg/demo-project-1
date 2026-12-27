Test build. Each installer brings its own FFmpeg; nothing else has to be installed.

| Computer | File |
|---|---|
| Mac with Apple Silicon (M1 and later) | `…-macos-apple-silicon.dmg` |
| Mac with Intel | `…-macos-intel.dmg` |
| Windows 10/11, 64-bit | `…-windows-x86_64-setup.exe` |
| Ubuntu/Debian | `…-linux-x86_64.deb` |
| Other Linux | `…-linux-x86_64.AppImage` |

The programs are not signed with a paid developer certificate:

- **macOS:** open the DMG, drag YamAarCut to Applications, start it once, then allow it under
  System Settings → Privacy & Security → **Open Anyway**.
- **Windows:** if SmartScreen appears, choose **More info → Run anyway**.
- **AppImage:** `chmod +x YamAarCut-*.AppImage` first.
