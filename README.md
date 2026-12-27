# YamAarCut

A video editor in Rust, for macOS, Linux and Windows. It is a rewrite from scratch of the ideas in
[Kinoklip](https://github.com/SeniorMatt/kinoklip) (C++ and Qt 6). Its editing behaviour and default shortcuts follow
Kinoklip's; its name, icon and artwork are not used here. It is not affiliated with Kinoklip.

![The Edit page](docs/edit.png)

[Compositing](docs/composite.png), [Color](docs/color.png), [Audio](docs/audio.png), [in Nepali](docs/nepali.png)

## Download

Installers for macOS, Windows and Linux are on the [releases page](https://github.com/rktmg/demo-project-1/releases).
They bring their own FFmpeg.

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
| Editing | insert, overwrite, replace, place on top, append, three-point edits, blade, join, ripple delete, lift and extract, trim, ripple trim, roll, slip, slide, gaps, snapping, linked clips, sync lock, track targets, copy and paste, paste attributes, speed, speed curves and reverse, freeze frames, markers, several timelines, compound clips, multicam, undo (500 steps) |
| Picture | 32 bits per channel, on the graphics card or the processor; transform, crop, zoom move, stabiliser, eighteen blend modes, 49 effects, 30 transitions, titles with motion, generators, adjustment clips, keyframes with easing and a curve editor |
| Color | node graph (serial, parallel, layer), primary and log wheels, curves, hue curves, qualifier, power windows with a tracker, LUTs, camera colour spaces, gallery of stills and looks, scopes |
| Compositing | node graph per clip: merge, masks, keys, particles, paint, tracker, formulas; 3D text, shapes, lights and cameras |
| Sound | mixer with buses, sends and ducking, 17 effects, automation, recording, kept pitch, loudness meter (EBU R128), CLAP plug-ins |
| Subtitles | subtitle track with its own look, SRT and WebVTT in and out |
| Exchange | OpenTimelineIO, FCPXML and EDL in and out; opens Kinoklip projects |
| Export | H.264, H.265, AV1, ProRes, DNxHR, FFV1, GIF, WAV, FLAC, MP3, AAC, PNG, TIFF and JPEG sequences; queue, cancel, in/out range, loudness target |
| Interface | English and Nepali, four looks, own shortcuts, Premiere-like, Final-Cut-like and Vim keys, command palette, edit index |
| Safety | atomic saving with a backup, crash recovery, relinking of moved media, proxies |

Where it was tried: on Linux with a software graphics driver, and the Windows program under Wine (window and export).
The macOS code compiles but has never run. No real graphics card, loudspeaker or microphone was at hand.
`.github/workflows/build.yml` builds, tests and packages all three systems.

## What is not there

- Plug-ins: CLAP effects work, with their parameters shown as knobs; their own windows are not opened. LV2 and OpenFX
  are not supported.
- FFmpeg runs as a separate program. That keeps the build simple and a broken file cannot take the editor down, but
  jumping around in long-GOP footage is slower than with an in-process decoder. Proxies help.
- Unusual names (technical terms, some effect settings) stay English in the Nepali interface.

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
The Devanagari font in `crates/render/fonts` is Noto Sans Devanagari, under the SIL Open Font License.
