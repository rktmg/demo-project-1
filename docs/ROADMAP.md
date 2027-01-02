# What editors need, and what comes next

Needs were collected in January 2027 from what users ask other editors for:
the feature requests in Adobe's [Premiere community](https://community.adobe.com/), the
[Kdenlive ideas page](https://community.kde.org/Kdenlive/Development/Ideas), reports on
[CapCut moving tools behind a subscription](https://www.androidauthority.com/i-am-ditching-capcut-3545614/) and what
Final Cut Pro added in 2026. Asked for again and again: captions and the removal of
silence without a subscription, upright and square films, search for effects, undo where the eyes are, a program that
does not overwhelm at first, and above all one that is stable.

Size: S is days, M one to three weeks, L more.

## Done with the new interface

| Kind | Feature | Problem | How it works | Needs | Size | Built on |
|---|---|---|---|---|---|---|
| Essential | Browser with search and previews | nobody knows an effect by its name | each item is rendered on a small landscape, in the background | none | M | the renderer |
| Essential | Inspector with Speed and Color | simple changes needed another page | the same parameters, fewer at once | none | S | inspector, grade |
| Professional | Earlier versions | a mistake is often noticed a day later | copies with every save and every ten minutes; the oldest go | none | S | atomic saving |
| Professional | Fit to fill, ripple overwrite, swap | known from other editors | edits that the core had, now as commands | none | S | `core/edit.rs` |
| Creative | Film in another shape | one film for several places | a copy of the timeline; pictures fill the new frame | none | S | transform |
| Audio | Remove pauses | takes hours by hand | loudness of every frame, room at the ends, marked first and then cut; what lies over it stays in place | none | M | sound cache, ripple edits |
| Audio | Find the beat | cutting on music | onsets in the spectrum, the distance they repeat at, and the chain of onsets that fits it; sound that does not repeat is refused | none | M | sound cache, markers |
| Audio | Even loudness | clips recorded at different levels | EBU R128 per clip, one volume change each, limited by the peaks | none | S | loudness meter |
| Motion graphics | Handles in the viewer | size and turn only by numbers | drag corners and the top handle | none | S | viewer |
| Color | Looks for the chosen clip | hidden on the Color page | the same looks in the browser | none | S | gallery |
| AI-assisted | Captions from speech | typing is slow, services cost money and get the sound | whisper.cpp on this computer, result as a subtitle track | whisper.cpp and a model, by the user | M | subtitles, sound cache |
| Workflow | Folders, stars, filters, finding missing media | large projects get lost | fields that the project file already had | none | S | media pool |
| Export | Kinds of export, own ones, several at once | the right settings are guesswork | named settings in one queue | none | S | export queue |
| Beginners | First steps, hints, names instead of jargon | an empty window helps nobody | an empty place says what belongs there | none | S | `tr()` |
| Accessibility | Names for the buttons, four looks, interface size | symbols say nothing to a screen reader | names through AccessKit | none | S | egui |

## Checked and mended afterwards

An audit in January 2027 found faults in recovery, swapping, removing pauses, speed for several clips, the beat,
loudness, texts in other shapes, keyframe buttons, the `.bak` copy and a test. All have tests now; see
[FEATURES.md](FEATURES.md).

Encoding on the graphics card (NVENC, Quick Sync, AMF, VideoToolbox) was listed here as missing. It was there already:
*Encoder* in the export settings, shown when a trial with the card succeeds. It has not been tried on a real card.

## Next, in this order

Nothing of this has a button in the program yet.

First comes what a program for daily work needs: a sound callback without a lock, plug-ins in a process of their own, a
report after a crash, signed installers for macOS and Windows, and D-Bus libraries without known advisories on Linux.

| Kind | Feature | Problem | How it would work | Needs | Size | Could use |
|---|---|---|---|---|---|---|
| Essential | Decoder inside the program | jumping in long-GOP footage is slow | keep decoders open and read from the nearest key frame | FFmpeg as a library, or the video interfaces of each system | L | `media::Decoder` |
| Professional | Trial on real hardware | only software graphics were tested | a list of checks for three systems | computers | M | `cargo test`, `yamaarcut screenshot` |
| Workflow | Search in what was said | finding a sentence in hours of talk | captions per media file, search in the browser | whisper.cpp | M | `speech.rs`, media pool |
| Workflow | Cutting by text | talk is quicker to read than to hear | deleting words cuts the clip | word times | L | `Timeline::cut_out` |
| Creative | Shape that follows the subject | the middle is not always the point | position keyframes from a tracker | none at first | M | tracker, `reframe` |
| Motion graphics | Own titles to keep and share | the same lower third in each film | a title with its keyframes as a file | none | S | titles, stars |
| Audio | Music that gets quieter under speech, in one step | ducking needs a bus and a send | a command that sets up the ducker that exists | none | S | ducker, sends |
| Color | Matching two clips | two cameras, two colours | levels and balance from the scopes as a grade node | none | M | scopes, grade nodes |
| AI-assisted | Cut-out of people without a green screen | needs a model for pictures | a mask for each frame as a node | an inference library and a free model | L | compositing masks |
| Accessibility | Whole timeline by keyboard with a screen reader | clips are drawn and have no names yet | one AccessKit node per clip | none | M | egui |
| Professional | HDR export, 5.1 sound, AAF | delivery to television and other studios | HDR is read but not written; the mixer is stereo | none | L | colour spaces, mixer, `core/exchange/` |
| Workflow | List of undo steps, match frame, all media into one folder, picture on a second screen | known from other editors | on top of what is there | none | M | `Document`, media pool, viewer |

Not planned: stickers and stock music (they need licences), accounts, cloud storage, and sending films or sound anywhere.
