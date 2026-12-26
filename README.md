# YamAarCut

A video editor in Rust, for macOS, Linux and Windows. It is a rewrite from scratch of the ideas in
[Kinoklip](https://github.com/SeniorMatt/kinoklip) (C++ and Qt 6). Its editing behaviour and default shortcuts follow
Kinoklip's; its name, icon and artwork are not used here. It is not affiliated with Kinoklip.

![The Edit page](docs/edit.png)

## Build and run

You need [Rust](https://rustup.rs) and FFmpeg (the programs `ffmpeg` and `ffprobe`).

| System | Before the first build |
|---|---|
| macOS | `xcode-select --install` and `brew install ffmpeg` |
| Debian, Ubuntu | `sudo apt install build-essential pkg-config libasound2-dev ffmpeg` |
| Windows | `winget install ffmpeg` and the Visual Studio C++ build tools |

```sh
cargo run --release          # the window
cargo test --workspace       # all tests
```

If FFmpeg is somewhere unusual, set `YAMAARCUT_FFMPEG` and `YAMAARCUT_FFPROBE` to the two programs, or put them
next to `yamaarcut`.

Without a window:

```sh
yamaarcut info clip.mp4
yamaarcut export film.yacut film.mp4 --format h264 --quality high
```

## What works

| Area | State |
|---|---|
| Editing | insert, overwrite, replace, place on top, append, three-point edits, blade, join, ripple delete, lift and extract, trim, ripple trim, roll, slip, slide, gaps, snapping, linked clips, sync lock, track targets, copy and paste, paste attributes, speed and reverse, markers, several timelines, undo (500 steps) |
| Picture | transform, crop, opacity, nine blend modes, eight effects, eight transitions, titles, solids, adjustment clips, keyframes with easing |
| Color | lift, gamma, gain and offset wheels, temperature, tint, contrast, saturation, hue, shadows, highlights, curves, four scopes |
| Sound | clip volume line, fades, pan, crossfades, track mixer with mute, solo and meters, waveforms |
| Export | H.264, H.265, AV1, ProRes 422 HQ, DNxHR HQ, WAV, PNG frame; queue, cancel, in/out range |
| Safety | atomic saving with a backup, crash recovery, relinking of moved media |

Built and tested on Linux so far. The macOS and Windows code is there but has not been compiled yet.

## What Kinoklip has and this does not, yet

Node compositing and 3D, power windows, qualifiers and tracking, LUTs, sound effects, automation and buses,
voice-over recording, multicam, compound clips, subtitles, proxies and render cache, GPU rendering, hardware decoding,
OpenFX, LV2 and CLAP plug-ins, timeline interchange (OTIO, FCPXML, EDL), Vim keys, themes and translations,
and opening Kinoklip's own project files. Other limits:

- Pictures are drawn on the processor in 8 bits. Sources in 10 bits or HDR are read, but reduced.
- Changing the speed changes the pitch.
- Timecode is non-drop.

## How it is made

| Crate | What |
|---|---|
| `crates/core` | project, timelines, clips, edit operations, undo, files. Pure data, no I/O but the project file |
| `crates/media` | FFmpeg as a child process: probing, frame-exact decoding, sound cache, waveforms, thumbnails |
| `crates/render` | compositor, effects, grade, titles, mixer, scopes, export |
| `crates/app` | window, player, sound device, command line |

Rules worth knowing before changing something:

- Every edit is a method of `Timeline` that succeeds completely or returns an `EditError`. `Document::edit` runs it on
  a copy, so a failed command leaves nothing behind. `Timeline::check` states the rules that always hold; the tests
  run 100,000 random edits against it.
- A mouse drag starts over from the project as it was at the press on every movement (`Document::begin`, `update`,
  `commit`), and is one undo step.
- Viewer and export use the same renderer and mixer.
- The name is `APP_NAME` in `crates/core/src/lib.rs`.

## Licence

[GPL-3.0-or-later](LICENSE.md). FFmpeg is a separate program with its own licence and is not part of this repository.
