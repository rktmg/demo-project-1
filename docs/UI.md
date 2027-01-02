# The interface

## How it is built

```
 core (Project, Timeline, edits, undo)      no window, no files but the project
   ^
 media, render (decoding, pictures, sound)  no window
   ^
 app
   app.rs        App: the one Document, what is chosen, the players, the jobs
   commands.rs   every command: id, name, key, when it is possible, what it does
   tools.rs      longer jobs: pauses, beats, loudness, captions, other shapes, versions
   recovery.rs   copies of unsaved work, one file for each window
   prefs.rs      what is remembered between sessions, the layout of the panels included
   theme.rs      colours, sizes, fonts
   ui/           draws App, and calls commands or App methods
```

- **One project.** `App::doc` holds the only `Project`. Panels read it while they draw and keep no copy. What a panel
  remembers itself is view state: an open section, a search text, a scroll position.
- **One way to change it.** A click ends in `Document::edit`, a drag in `begin`, `update`, `commit`. So every change can
  be undone, and a failed one leaves nothing behind.
- **One table of commands.** Menus, toolbar buttons, keys and the command search all run the same entry of
  `commands.rs`. Ids never change, because own shortcuts are saved under them.
- **Slow work runs beside the window.** Decoding, rendering, mixing, analyses and exports run on other threads
  (`App::run_job`, the players, `previews.rs`). The window takes finished results once per frame. Their progress stands
  in the status bar.
- **Some short work still runs on the window's thread:** loading and saving a project (10 to 70 ms with 4,800 clips),
  asking the disk whether a file is there, and the first look for CLAP plug-ins. On a slow or sleeping network disk the
  window waits for these.
- **Immediate mode.** egui draws only when something changes. There is no second tree of widgets that has to be kept in
  line with the project.

## Parts of the window

| Part | File | What is in it |
|---|---|---|
| Top bar | `ui/top.rs` | menus, project name and whether it is saved, undo and redo, workspaces, command search, layout, project settings, Export |
| Rail and browser | `ui/browser.rs`, `ui/pool.rs` | Media, Audio, Titles, Transitions, Effects, Filters, Graphics, Captions; search, folders, stars, previews |
| Viewer | `ui/viewer.rs` | picture with handles, time, transport, quality, guides, full screen, first steps of an empty film |
| Inspector | `ui/inspector.rs`, `ui/extras.rs`, `ui/rack.rs` | Video, Speed, Effects, Color, Audio of the chosen clip; facts of the film when nothing is chosen |
| Timeline | `ui/timeline.rs` | tools, tracks, ruler, markers, keyframes and curves, overview |
| Status bar | `ui/top.rs` | what can be done now, messages, jobs with progress and a stop button |
| Compositing, Color, Audio, Export | `ui/composite.rs`, `ui/color.rs`, `ui/mixer.rs`, `ui/deliver.rs` | the workspaces for these tasks |

Every panel edge can be dragged. Browser, inspector and overview fold away (Ctrl+1, Ctrl+4, View menu). Sizes and
folded panels are saved; *Put All Panels Back* restores the first layout.

## From the old interface to the new one

| Before | Now |
|---|---|
| Page bar at the bottom | Workspaces in the top bar; Export is a button of its own |
| Media page | *Large Media Browser* in the layout menu |
| Cut page | *Fast Cutting* in the layout menu |
| Media Pool and Library tabs | Eight places in the rail |
| Library lists with names only | Cards with a real picture of the effect; it moves under the mouse |
| Looks only on the Color page | Also under Filters, for the chosen clip |
| Inspector: Video, Effects, Audio | Also Speed and Color; the full colour tools stay on the Color page |
| Zoom X, Zoom Y | Scale X, Scale Y, linked with a chain button |
| Dynamic zoom and stabiliser always open | Sections that open |
| Status and progress in the page bar | Status bar |
| Undo only in menu and keys | Also in the top bar and the timeline toolbar |
| Deliver page with a timeline below | Kinds at the left, settings at the right, exports below |

No command, key, page or setting was taken away, and the project file format is the same.

## Design rules

- **Colours** come from `theme::t()`. A look is one hue in even steps of lightness: back, panel, header, button, hover.
  Panels part by lightness and a one-pixel line. The accent marks what is on or chosen and the one main action of a
  place; amber marks the chosen clip; red is the playhead, green is good, red text is trouble. There are no gradients
  but those of real pictures.
- **Sizes**: bars 34, lines 26, rows 22, edges 12, corners 5, cards 6 points (`theme::size`).
- **Type**: the first of Inter, SF Pro, Segoe UI and Noto Sans that the computer has, else the font of egui; 11, 12.5
  and 16 points, bold only for titles and the main action, equal-width figures for times.
- **Icons** are drawn in `ui/widgets.rs` from lines of one weight on one grid. Each icon button has a tooltip and a
  name for screen readers. Scroll bars, the auto-select switch of tracks and the colours of markers have no
  name yet.
- **Cards** in the browser are used with a double click, by dragging, or with the plus sign. A single click does
  nothing.
- **Empty places** say what belongs there and offer the first step.
- **A control exists only when it does something.** What cannot be used now is greyed out, or says why when it is
  pressed, as a keyframe button does while the playhead is beside the clip.
- **Texts** go through `tr()`; the Nepali words are in `lang/ne.tsv`. Messages with numbers or names in them, and some
  technical names, stay English in the Nepali interface. Two tests look for messages that lack a translation and for
  texts that do not fit.

To add a panel: draw it with the parts in `ui/widgets.rs`, give it to `dock()` in `ui/mod.rs`, which saves its size. To
add an action: one line in `commands.rs`, and it is in the command search and can get a key.
