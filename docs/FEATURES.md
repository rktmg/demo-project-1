# Features and how they are checked

Taken from the source and checked by pressing and running things, not from a plan. "Test" names a test that uses the feature; `cargo test --workspace` runs them all.

## What was there before the new interface, and still is

| Feature | Where | Test |
|---|---|---|
| Insert, overwrite, replace, place on top, append, three-point edits | `core/edit.rs` | `three_point_rules`, `place_on_top_append_and_replace` |
| Blade, join, delete, ripple delete, lift, extract, gaps | `core/edit.rs` | `blade_split_join_and_deletes` |
| Trim, ripple trim, roll, slip, slide, snapping | `core/edit.rs`, `ui/timeline.rs` | `roll_slip_and_slide`, `edges_trim_roll_and_ripple`, `moves_snap_and_escape_takes_them_back` |
| Linked clips, sync lock, track lock, targets | `core/edit.rs` | `ripple_delete_keeps_other_tracks_in_sync_when_they_have_room`, `locked_tracks_never_change` |
| Multicam, compound clips | `core/nest.rs`, `ui/multicam.rs` | `multicam_lines_up_and_cuts`, `a_compound_clip_opens_up_to_what_it_was` |
| Speed, speed curves, reverse, freeze frame | `core/edit.rs`, `ui/extras.rs` | `a_speed_curve_covers_the_right_media`, `reversed_clips_keep_their_picture_when_cut` |
| Keyframes, easing, curve editor | `core/anim.rs`, `ui/keyframes.rs` | `keyframes_are_moved_and_shaped` |
| 49 effects, 30 transitions, generators, titles | `render/` | `every_effect_runs_on_any_size_and_stays_finite`, `every_transition_is_the_same`, `every_kind_starts_and_ends_clean_and_stays_solid` |
| Grading: node graph, wheels, curves, qualifier, windows with tracker, LUTs, stills, scopes | `ui/color.rs`, `ui/nodes.rs`, `ui/windows.rs` | `grading_with_nodes_windows_tracker_and_stills` |
| Compositing nodes, particles, paint, tracker, 3D | `core/comp.rs`, `ui/composite.rs`, `ui/nodeview.rs` | `a_picture_is_built_from_nodes`, `shapes_brushes_tracks_and_scenes_in_the_node_viewer` |
| Mixer, buses, sends, ducking, automation, recording | `render/`, `ui/mixer.rs` | `solo_mute_and_sends_follow_the_desk`, `a_ducker_hears_the_other_track` |
| CLAP plug-ins | `render/clap.rs`, `ui/rack.rs` | `a_plug_in_is_found_shown_and_heard` |
| Subtitles, SRT and WebVTT | `core/subtitles.rs` | `reads_srt_and_vtt`, `overlapping_captions_get_a_second_track` |
| OpenTimelineIO, FCPXML, EDL | `core/exchange/` | `otio_brings_everything_back`, `fcpxml_keeps_the_cut_and_the_basics` |
| Graphics card and processor | `render/gpu` | `drawing_is_the_same`, `grades_are_the_same` |
| Export queue, all formats, range, loudness target | `render/export.rs`, `ui/deliver.rs` | `every_format_makes_a_file_that_opens`, `export_from_the_deliver_page` |
| Save, load, old project formats | `core/document.rs` | `projects_survive_saving`, `grades_of_the_first_format_move_into_a_node` |
| Undo and redo | `core/document.rs` | `undo_redo_and_gestures`, `random_edits_keep_every_rule` |
| Shortcuts, Vim keys, command search | `commands.rs`, `vim.rs` | `every_shortcut_names_a_command_and_a_key`, `vim_keys_edit_the_timeline` |
| Proxies, relinking, stabiliser, scene cuts, noise reduction | `app/`, `media/`, `render/` | `deep_colour_and_proxies`, `folders_stars_and_missing_files`, `stabilizing_takes_the_shake_out`, `finds_cuts_and_lines_up_sound`, `noise_goes_and_tones_stay` |
| Crash recovery, now with a file for each window | `app/recovery.rs` | `work_survives_a_crash_and_a_start_with_a_project`, `windows_leave_the_work_of_others_alone`, `a_copy_on_its_way_does_not_come_back`, `the_file_of_earlier_versions_is_found` |
| Copy of the last saved project (`.bak`) | `core/document.rs` | `the_copy_of_a_project_is_never_half_written` |

How the old and the new version were compared:

- All 139 commands of the old version are in the new one under the same id and name; 23 came in addition.
- All 175 tests of the old version are still there; 44 came in addition. 217 pass, and two are left out as before:
  one needs a sound device, the other writes sample files. Two of the old tests press other things now,
  because the Deliver tab is an Export button and the Media and Cut pages moved into a menu.
- The demo project, exported without loss by both versions, gives the same picture and the same sound bit for bit.
- A project with folders, saved for the new version, opens and exports in the old one.

## What is new

| Feature | Where | Test |
|---|---|---|
| Browser with previews, search, stars | `previews.rs`, `ui/browser.rs` | `the_browser_shows_every_kind_and_finds_things` |
| Media folders, sorting, filters, list and grid | `core/model.rs`, `ui/pool.rs` | `folders_stars_and_missing_files` |
| Finding missing media in a folder, names and lengths compared | `tools.rs` | `folders_stars_and_missing_files` |
| Removing pauses, marked before they are cut; titles, captions and sounds on other tracks stay over their words | `media/silence.rs`, `tools.rs`, `core/edit.rs` | `pauses_are_found_and_cut_out`, `captions_stay_over_their_words_when_pauses_go`, `texts_stay_over_their_words_when_stretches_go` |
| Finding the beat; clips snap to it | `media/beats.rs`, `tools.rs` | `the_beat_becomes_markers_that_things_snap_to`, `slow_and_fast_music_keeps_its_own_tempo`, `noise_and_talk_have_no_beat`, `noise_gets_no_beat_markers` |
| Evening out the loudness of clips | `tools.rs` | `clips_are_brought_to_the_same_loudness`, `high_peaks_are_told_when_loudness_is_evened_out`, `loudness_is_told_as_it_came_out` |
| Captions from speech, with whisper.cpp | `media/speech.rs`, `tools.rs` | `captions_are_made_from_speech` (with a stand-in program) |
| Another shape: 16:9, 9:16, 1:1, 4:5, 21:9 | `core/model.rs` | `a_film_gets_another_shape_on_a_copy`, `texts_in_node_graphs_fit_another_shape` |
| Kinds of export, own ones, several at once | `ui/deliver.rs` | `several_kinds_are_exported_together` |
| Earlier versions of the project | `tools.rs` | `versions_are_kept_and_the_oldest_go` |
| Scaling and turning in the viewer | `ui/viewer.rs` | `the_picture_is_scaled_and_turned_by_its_handles` |
| Speed and colour in the inspector | `ui/inspector.rs` | `quick_speed_and_colour_in_the_inspector`, `speed_goes_to_all_chosen_clips`, `a_keyframe_beside_the_clip_is_explained` |
| Panels that fold, keep their size and go back | `ui/mod.rs` | `panels_fold_keep_their_size_and_go_back` |
| Ripple overwrite, fit to fill, swapping clips | `commands.rs` | `clips_are_swapped_fitted_and_overwritten`, `linked_clips_change_places_together`, `a_swap_keeps_sound_under_its_picture` |
| Texts of the interface fit and are translated | `ui/widgets.rs`, `lang.rs` | `the_texts_of_the_interface_fit`, `messages_are_translated` |

## Limits

- **Captions from speech** need whisper.cpp and one of its model files, which everyone installs for themselves. How
  well the words are heard depends on the model and has not been measured here.
- **Removing pauses** keeps a pause in which a title, caption or sound lies. Music that runs on keeps its length, so it
  no longer meets the same words. Markers of the timeline, locked tracks and tracks without sync lock do not move; the
  message says so when there are such tracks.
- **Finding the beat** expects a steady tempo between 50 and 200 beats a minute and was measured with music made by the
  tests, not with recordings. Free rhythm gives no marks, or wrong ones. Whether a slow piece is counted in whole or in
  half beats is a matter of taste that it can get wrong.
- **Another shape** keeps the middle of each picture. It does not follow faces or movement. Texts in node graphs get
  smaller until they fit; other drawn things in a graph are cut at the sides like the picture.
- **Recovered work** has no file name any more and has to be saved anew. If several windows crashed, each new window asks
  about one of them.
- Not tried on a real graphics card, loudspeaker, microphone or touch screen. The window was tested on Linux with a
  software graphics card.
- Plug-ins are CLAP only, and their own windows are not opened.
- In the Nepali interface some technical names stay English.
