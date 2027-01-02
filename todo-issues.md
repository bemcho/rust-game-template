# Open defects

Known limits and bugs in this repository. Delete an entry in the commit that fixes it.

## gt_settings: Settings stays open after a window close or a state change

- **What:** the Settings screen closes only when its root entity is despawned (`close_screen` reacts to the removal of
  `SettingsScreen`). Nothing despawns the root when its window closes or the game leaves the state it was opened in.
- **Shows:** an app that stays alive after closing the window, or that changes state with Settings open, keeps the
  screen, its `GameTabArea` nodes and `SettingsOpen`; the next request to open Settings is ignored
  (`crates/gt_settings/src/plugin/screen.rs`, the `open_screen` guard, about line 518 on `task/gt-settings-game-tabs`).
- **Where:** `crates/gt_settings/src/plugin/screen.rs` (`open_screen`, `close_screen`, the screen root's lifetime).
- **Found:** 2026-12-18 by the independent review of `task/gt-settings-game-tabs` (report
  `/home/bemcho/Projects/RustWorld/aetherfall.worktrees/reports/launch-gt-settings-game-tabs-attempt1-144148-sq5l5gak/result.md`);
  it predates that task, which left it unchanged.
- **Suggested fix:** despawn the screen root when its target window closes, and give `SettingsPlugin` an optional
  state (or a `CloseSettings` message) whose exit despawns it; test both paths reopen Settings afterwards.

## gt_collision: a held roll may miss its end by one rounding step

- **What:** `RollClock::advance` ends a held roll by adding the rest of the tap distance. For some speeds the sum rounds
  one step below it, so `finished()` stays false and the roll moves 0 m until the key is let go. At other speeds
  `clip_share` ends a hair over 1. The same clock takes a negative `dt`, and a `tap_window` over a third of `clip_seconds`
  lets a tap overshoot; neither is said in the docs.
- **Shows:** `WalkerRules::default().scaled(1.8)`, key held past 2 s. The default rules and a tap distance of 2 or 6 are safe.
- **Where:** `crates/gt_collision/src/walker.rs` (`RollClock::advance`, `finished`, `clip_share`).
- **Found:** 28/12/2026 by the review of `task/roll-clock`; the sum is older than that task.
- **Suggested fix:** end a held roll exactly at `tap_metres()` once `full_hold_seconds` is reached, test it over a row of
  scales, and state the two limits on `RollRules`. After `task/body-in-air` is merged, as both hold the same file.

## starters/rts: the motor lets a unit into a cell closed to its size class

- **What:** the motor refuses a step only into a `BLOCKED` cell (`cost_at`), as the movement rule says. A large unit
  pushed by the crowd can enter a cell that is open but closed to its class (a lane mouth, the ring round a house).
  There the field has no distance for its class, and the unit rejoins it from up to 2 cells away, or is lost and asks
  for a replan. Beside a snapped goal (a click inside a solid), the rejoin from such a closed cell picks the cell of
  the least field distance within 2 cells, the goal's own: the unit brakes into the goal's centre, where a crowd
  keeps it, and the 2026-12-08 steering fix does not reach it.
- **Shows:** `cargo test -p rts town_diagnostic -- --ignored --nocapture` before the 2026-12-08 steering fix: 1 of the
  3 stranded radius-2 units (54v0, at (268.3, -267.0)) stood in such a cell. In the rule-on town test before that
  fix, 6 of the 12 held-back units stood in the closed rows beside the snapped goal.
- **Where:** `starters/rts/src/units.rs` (the motor), `crates/gt_path/src/field.rs` (`rejoin`); the rule is in
  `.superpowers/sdd/2026-12-08-rts-starter/global-constraints.md` ("Movement rule").
- **Found:** 2026-12-08, the town diagnostic of the RTS starter's integration fixes.
- **Suggested fix:** refuse a step that enters a cell closed to the unit's class (`NavGrid::passable(at, radius)`)
  from one open to it, as a `BLOCKED` cell is refused now, and slide along the axis that stays open. That changes
  the movement rule, so it needs the controller's ruling first. Or, in gt_path, have `rejoin` from a closed cell
  take the nearest reached cell instead of the one of least distance; that changes the spec's rejoin rule.

## starters/rts: one town unit in 60 sometimes gives up

- **What:** in the rts-town walk, one unit of 60 is sometimes held back for 10 s and ends its order short of its slot.
- **Shows:** 2 of 4 walk runs of 2026-12-08 ended "59 arrived, 1 held back"; the other 2 and two earlier runs ended
  with all 60. The walk accepts at most 1 held back until this is fixed. The headless town test (fixed frame time)
  still allows none.
- **Where:** `pwq.json` (rts-town log check); likely cause the two entries here about the motor and giving way.
- **Found:** 2026-12-08, verifying the RTS HUD, sound and intro.
- **Suggested fix:** run `town_diagnostic` with varying frame times to catch the unit, then fix its cause and restore
  `0 held back` in the walk.

## gt_path: nothing gives way between units

- **What:** units do not avoid each other; only the game's separation push keeps them apart. Units whose ways cross
  head-on in a passage push against each other until one is shoved aside, or until `held_back_s` ends their orders
  with `Arrived { held_back: true }` (the backstop). The spec keeps avoidance out of scope.
- **Shows:** no lasting jam seen since the 2026-12-08 steering fix: after it, all 60 town units arrived with the
  rule off (in 43 s). With the rule on at 3 s, 6 of them gave up in a queue that would have cleared, so the default is
  now 10 s. Before the fix, the town's 3 stranded units were not a head-on jam but a steering gap (they all waited at
  the goal's centre for a sight of their slots; fixed).
- **Where:** `crates/gt_path/src/plugin.rs` (`steer`).
- **Found:** 2026-12-08, first playtest walks of the RTS starter.
- **Suggested fix:** only once a jam is shown: give way by priority, or sidestep when pushed against the steering
  direction.

## gt_path: progress is measured by displacement, so a swirling unit never ends its order

- **What:** the held-back rule ends an order only when its unit stays within its radius of one place for
  `held_back_s`. A unit that keeps moving more than that (circling, shoved to and fro) without getting nearer its slot
  keeps its order for good, as arch-readme's "An order does not always end" says.
- **Shows:** no case seen yet; it follows from the rule.
- **Where:** `crates/gt_path/src/plugin.rs` (`steer`, `since_moved`).
- **Found:** 2026-12-08, the fix 3 review (item 3).
- **Suggested fix:** measure progress by the field's distance of the unit's cell to the goal (or the distance to the
  slot once it is in sight) instead of displacement.

## starters/rts: the arrival line's counts run from the start of the game

- **What:** `Arrivals` is never reset, so the line counts every order that ever ended, not the units of the order that
  just finished. A unit ordered twice is counted twice.
- **Shows:** the 1,000-unit load test logs "Every unit has arrived: 1760 arrived, 0 held back, 0 failed".
- **Where:** `starters/rts/src/units.rs` (`note_arrivals`, `Arrivals`).
- **Found:** 2026-12-08, the RTS starter's frame-trace runs.
- **Suggested fix:** zero the three counts when the first order of a new batch starts (`under_way` going from false
  to true), keeping `announced`.

## gt_hud: the pointer follows the hover in the frame a button is released

- **What:** the spec says a held press owns the pointer through its release frame. Bevy's `pointer_events` empties
  `PointerState` in that frame before `gt_hud` reads it (`HudSystems::Input` is after `PickingSystems::Hover`), so
  `WorldInput::pointer` is decided by what is hovered then.
- **Shows:** a system gated on `pointer_on_world()` that acts on `just_released` misses a press begun on the world and
  let go over a panel. The RTS `select` asks at the press only because of this. The crate's tests empty `PointerState`
  by hand and expect the hover to decide, so they do not show it.
- **Where:** `crates/gt_hud/src/plugin.rs` (`read_pointer`).
- **Found:** 2026-12-08, the RTS starter's HUD (read in the Bevy 0.20.1 source, not seen in a run).
- **Suggested fix:** keep the held presses of the frame before, and let them decide the frame they all end; or change
  the spec and the doc comment to "until the release frame".

## starters/rts: stopping every unit logs "Every unit has arrived"

- **What:** `note_arrivals` announces whenever no unit has an order left, also when the player's Stop removed them.
- **Shows:** the `rts-orders` walk's log has "Every unit has arrived: 0 arrived, 0 held back, 0 failed" after Stop.
- **Where:** `starters/rts/src/units.rs` (`note_arrivals`), `starters/rts/src/hud.rs` (`stop`).
- **Found:** 2026-12-08, the RTS starter's HUD (by reading).
- **Suggested fix:** announce only when an `Arrived` or `PathFailed` was read since the last announcement.

## starters/rts: keys and clicks still act in the intro's first frame

- **What:** `play_intro` runs in `Update` and `CutscenePlaying` only appears in `PostUpdate`, so the first `Playing`
  frame is not held. Escape there opens the settings with the intro starting under them, and `--script` events at
  time 0 run before the scene overrides them.
- **Shows:** rare, only with input in that one frame; no case seen in a run.
- **Where:** `starters/rts/src/scene.rs` (`add_intro`, `play_intro`).
- **Found:** 2026-12-08, the final review of the RTS polish (by reading).
- **Suggested fix:** start the scene in `OnEnter(Playing)`, after the camera is spawned.

## starters/rts: Stop and the panel's Deselect have no sound

- **What:** every other command has a cue. Stop is silent from H and from its button, and the Deselect button is
  silent, though clearing the selection with a click on empty ground plays the Select cue.
- **Shows:** order units, press H: only the notice answers.
- **Where:** `starters/rts/src/hud.rs` (`stop`, `run_command`), `starters/rts/src/cues.rs` (`CueKind`).
- **Found:** 2026-12-08, the final review of the RTS polish.
- **Suggested fix:** write `Cue::flat` from both: `Select` when Deselect empties a selection, and a stop cue (or
  `Order`) when Stop took at least one order.

## gt_npc: the ignored timing test measures only the body grid, not steering

- **What:** the crate's one ignored timing test times the index's rebuild and its `near` queries. Nothing times the
  steering systems, though the design asks for "index and steer for 1,000 NPCs among 5,000 bodies" and its cost
  targets are for the whole of `NpcSystems`.
- **Shows:** `cargo test -p gt_npc --release -- --ignored timing --nocapture` prints rebuild and query times only.
- **Where:** `crates/gt_npc/src/grid.rs` (`timing`).
- **Found:** 2026-12-08, writing the crate's docs.
- **Suggested fix:** a second ignored timing test that steers a crowd of 1,000 NPCs among 5,000 bodies in a headless
  app and prints the mean and max of `NpcStats::ms`.

## gt_stream: a pinned model can never be released

- **What:** `StreamedModels::pin` (`crates/gt_stream/src/plugin/models.rs:189`, ledger `pin` at `crates/gt_stream/src/ledger.rs:558`)
  is one-way. There is no public `unpin` or `release_all`; `unload` is `pub(crate)` (`models.rs:284`) and only
  out-of-memory recovery calls it.
- **Shows:** a game that pins a whole set (Aetherfall pins all 190 parts of the new Rock City) and then gives it up keeps
  every part in the budget and on the card: after a failed load (the game falls back to its old scene, but the ledger keeps
  admitting and holding the parts as room appears), and when the game leaves the state that uses them (a battle after
  Home keeps the pinned city resident, so a 4 GB card can hit out-of-memory in the battle).
- **Where:** `crates/gt_stream/src/plugin/models.rs` (`pin`, `unload`) and `crates/gt_stream/src/ledger.rs` (`pin`, `unload`).
- **Found:** 2026-12-18 by the independent review of Aetherfall `task/city-visit` (report
  `/home/bemcho/Projects/RustWorld/aetherfall.worktrees/reports/city-visit-review.md`, finding 4). The game works around it
  by despawning the parts on failure; the memory stays held.
- **Suggested fix:** `StreamedModels::unpin(path)` (the model becomes evictable like an unpinned one) and
  `release(path)` (unpin and unload now), with ledger tests; then Aetherfall calls them in its city's failure path and on
  leaving Home.

## gt_stream: out-of-memory recovery leaves a dropped model's parts in the upload queue

- **What:** `recover_from_out_of_memory` unloads every resident model and clears each from `ModelResidency`
  (`residency.forget(path)`), but not from `UploadQueue`. An ordinary eviction in `admit_models` does both
  (`residency.forget` and `uploads.forget`).
- **Shows:** after a recovery with a model mid-upload, the next frames still hand its meshes and images to the render
  world (not shown, since `scene` is `None`, but they cost upload time and VRAM until the main world's copies drop); if
  the model is admitted again meanwhile its parts are queued twice. Never seen in play: recoveries are rare. Roadside's
  own handler (before it moved here) had the same gap.
- **Where:** `crates/gt_stream/src/plugin/recovery.rs` (the loop at the end of `recover_from_out_of_memory`) and
  `plugin/upload.rs`.
- **Found:** 2026-12-09, the independent review of `gt_stream`.
- **Suggested fix:** fetch `UploadQueue` beside `ModelResidency` in the handler and call `uploads.forget(path)` for each
  dropped path (both are `pub(crate)` in the crate), with a test beside `recovers_from_running_out_of_memory_a_few_times_only`
  that queues a model's parts, recovers and finds the queue empty. Then bump Roadside's pin.

## gt_map: the pointer gestures rest on `RelativeCursorPosition`

- **What:** the full map's pins, pen and notes read the pointer from the frame's `RelativeCursorPosition`
  (`MapHit::Bounds`, which `marks` requires), as the crate's wheel and clicks do. Its updater, `ui_focus_system`, also
  drives the deprecated `Interaction` (Bevy 0.20.1 marks it deprecated, `bevy_ui-0.20.1/src/focus.rs:61-65`, and
  `ui_focus_system` carries an `expect(deprecated)` for its removal, `:163-167`).
- **Shows:** nothing today. The component may stop being written at a later Bevy (not checked against one); the
  pointer would then read as off the frame and the map's gestures go dead.
- **Where:** `crates/gt_map/src/plugin/gestures.rs` (`FramePointer`), `crates/gt_map/src/plugin/input.rs`
  (`UnderMouse::within`, `:88`); the component is inserted at `crates/gt_map/src/plugin/full.rs:150` and
  `crates/gt_map/src/plugin/layers.rs:177`.
- **Found:** 2026-12-09, writing the marks' pointer gestures (`gt_map` step 2, Task 5).
- **Suggested fix:** at the upgrade, read the frame's rectangle from `ComputedNode` and `UiGlobalTransform` and the
  cursor from the primary window, in one place both files share.

## gt_synth: the 512-sample prime stands in for a Bevy ordering fix

- **What:** `bevy_audio` 0.20.1 makes a `Player` on the mixer and only then appends the decoder, so rodio 0.22.2 sets up its
  rate converter on the empty queue (`Empty`'s fixed 512 samples at 48,000 Hz, whatever the output's rate) and handles the
  first 512 samples of a 22,050 Hz clip as if they were 48 kHz. `gt_synth` leads every one-shot with `PRIME_SAMPLES` silent
  samples (10.7 ms, 1,024 bytes a clip) to hide it.
- **Shows:** a one-shot is right, but 10.7 ms late on a 48 kHz output and about 11 ms late on a 44.1 kHz one; a loop keeps a fast first 512
  samples (about 10 ms), as no lead can be put before a seam; without the prime a one-shot starts about 2.2 times too fast
  on a 48 kHz output.
- **Where:** `crates/gt_synth/src/wav.rs` (`PRIME_SAMPLES`, `primed`); the investigation is
  `~/Projects/Hobby/rp-wt/reports/audio-rate-investigation.md`.
- **Found:** 2026-12-10, the menu-sounds walk, then the audio-rate investigation.
- **Suggested fix:** report it upstream (`play_queued_audio_system`: `Player::new`, the appends, then `Mixer::add`), or
  `[patch]` `bevy_audio` with that order. The spatial branch needs the same reorder (build the `SpatialPlayer`'s `Player`
  first; investigation §5). Then delete `primed` and the primes, and re-record Roadside's one-shot clip rows.

## gt_settings: an earlier `Dialog` add hook that clears `DialogStyle::mono_font` skips the theme

- **What:** an implicit dialog style is recognised by a private tag stored in `mono_font` (`crates/gt_settings/src/plugin/dialog.rs`, `resolve_dialog_defaults`). Bevy runs an explicit component's add hook before the required marker's, so a game hook on `Dialog` that sets `mono_font` to `None` (or another handle) first makes the marker return early, and `Add`/`Insert` observers see the stock look instead of `DialogDefaults`.
- **Found:** 2026-12-11, narrow check of fix round 2 of the UI style hooks (Aetherfall's template prerequisite), by source tracing; not reproduced.
- **Why it is left:** it needs a downstream hook that edits the style's font before the theme resolves, which no starter or game does; redesigning the explicit/implicit split again would add more machinery than the case is worth.
- **Fix if it ever matters (directions, not a finished design):** carry the implicit flag in the private marker itself instead of in a public field, or move explicit overrides to a separate `DialogStyleOverride` component. Either must still tell an explicit style from an implicit one (today the marker is required even when a `DialogStyle` is given) and keep the theme resolved before the `Add`/`Insert` observers.

## gt_settings and gt_hud: real-time tween sampling is duplicated

Template UI elevation Task 3 added private tweens in
`crates/gt_settings/src/plugin/motion.rs` and
`crates/gt_hud/src/plugin/notice.rs`. Both translate elapsed real time through
Bevy's cubic Bézier easing and resolve their own endpoints. A change to sampling
or completion can diverge between dialogs and buttons, and HUD notices. Keep
the two small implementations aligned when changing motion. If another crate
needs this primitive, consider a shared Bevy-facing helper that preserves the
independence of the two plugins.

## starters/rts: one Escape closes the full map and skips the intro

- **What:** with the intro playing and the full map open, `close_on_escape` reads the raw Escape key and
  `skip_intro` reads the same press through `Actions`. Both respond.
- **Shows:** run with the default intro and `--script "0 map open"`, then press Escape while both are active.
  The map key is ignored during the intro, so use the script to open it.
- **Where:** `crates/gt_map/src/plugin/full.rs` (`close_on_escape`) and `starters/rts/src/scene.rs` (`skip_intro`).
- **Found:** 2026-12-16, the B015 review. Already present at `ad66bbb`.
- **Suggested fix:** run `skip_intro` only while the full map is closed.

## gt_map: a fresh press can inherit the previous pointer owner

- **What:** `track_pointer` can give a fresh press to the previous owner because `Hold` remembers the owner
  but not which button began the hold.
- **Shows:** press left over the world and release it while map input is held. On the update that resumes
  input, tap middle over the minimap and press and hold right. The world owns the right press until release.
- **Where:** `crates/gt_map/src/plugin/input.rs` (`track_pointer`) and `crates/gt_map/src/pointer.rs` (`Hold`, `owner`).
- **Found:** 2026-12-16, the B015 review. Already present at `ad66bbb`.
- **Suggested fix:** have `Hold` remember the button that began the hold.

## gt_collision: how fast a crowd spreads depends on the frame time

- **What:** `strength` closes a share of each overlap per frame, not per second. A slow frame closes no more than a
  fast one, so a crowd spreads slower and shakes more at a low frame rate. No fix is in: three were dropped (below).
- **Shows:** the rts-stack walk can exceed its 0.05 overlap limit at 19.5 s now and then, whatever was changed last.
  Seen in the game: 0.051 in 1 of 8 runs at `ad66bbb`, 0.067 in 1 of 10 at `00aa7ab`, 0.000 to 0.023 in the others.
  Simulated median at 19.5 s: 0.072 at 30 fps, 0.163 at 20, 0.345 at 10. A crowd of 200 steered to one point shook
  by 23 mm a frame at 30 fps and 64 mm at 20 (simulation).
- **Where:** `crates/gt_collision/src/units.rs` (`separation`); the limit is in `pwq.json` (rts-stack log check).
- **Found:** 2026-12-17, the B015 playtest. Branch `task/separation-frame-time` keeps the code and the tests. The
  journal is in superpowers-docs, `rust-game-template/reviews/2026-12-17-separation-frame-time-factory`.
- **Tried:**
  1. `5c7ffd5`, strength raised to a power of the frame time. Rejected in review: a small unit between two large
     ones oscillates, and at 10 fps it spreads no better than now (0.314).
  2. `bdefd3f`, up to six steps of 1/60 s at full strength. Rejected in review: two units steered together shake by
     17 mm when frame times alternate around 18.3 ms, where the second step switches on (now 0.4 mm). One unit of
     the gate's town test gave up.
  3. `9c4c25d` (`diag/separation-scaled`), the same with `strength * min(1, step_seconds * 60)` on split frames.
     The simulated stack ends below 0.0001 at 10 to 60 fps and that shake falls to 2.2 mm. Dropped for the town
     order at 12 fixed frame times from 16.7 to 50 ms: units gave up at 3 of 12 with the rule as it is, 5 with
     `bdefd3f` and 6 with this one. The limit set beforehand was 6. The sample is small.
     Cost was not the reason. Median time of one collision update on several cores (job `f140eab4`, 5 runs each, now
     against this rule): 2,000 units 0.49 to 0.97 ms at 40 fps and 0.48 to 1.44 ms at 20, 5,000 units 1.01 to 2.01 ms
     at 40 fps. No real difference at 60 fps, where a frame is one step in both.
- **Suggested fix:** first fix the town units that give up (the first three entries of this file), so that the town
  order can judge a change here. Then try the third rule again, with the tests of the branch and a per-unit limit on
  the shake, and time it with `bevy/multi_threaded`, as the games run it.

## gt_collision: separation can use units that changed after the index was filled

- **What:** `refill_units` and `separate_units` are two systems. A unit despawned, moved or resized between them
  still pushes its neighbours from its old place for that frame.
- **Shows:** by reading the code. It needs a game system that does this between the two in `PreUpdate`.
- **Where:** `crates/gt_collision/src/plugin.rs` (`refill_units`, `separate_units`).
- **Found:** 2026-12-17, the review of `bdefd3f`. Already present at `ad66bbb`.
- **Suggested fix:** fill the index and compute the pushes in one system.

## gt_collision: two of the collision stats leave cases out

- **What:** `CollisionStats::max_overlap` ignores an overlap between two units that both lack `Separation`, and
  `pair_tests` counts checks while time is paused, though nothing is pushed.
- **Shows:** by reading the code. Two such units at one point give `max_overlap` 0.
- **Where:** `crates/gt_collision/src/plugin.rs` (`separate_units`, `CollisionStats`).
- **Found:** 2026-12-17, the review of `bdefd3f`. Already present at `ad66bbb`.
- **Suggested fix:** say so in the field docs, or count both cases.

## gt_settings: the cursor stops on a disabled dialog row and no row is lit

- **What:** `DialogCursor` steps onto a row with `enabled: false` like onto any other. The drawing gives a disabled row no
  highlight, so a keyboard player sees no lit row until the next key. Confirm on it does nothing.
- **Shows:** Aetherfall, Pause moved off Escape to P, the Home news panel open (Settings is disabled then): P, Down. Frame
  `pause-down` of the queued walk 7199be9a72e542c6b82e326482634e5c.
- **Where:** `crates/gt_settings/src/dialog.rs` (`DialogCursor::input`, `go`, `step`); the highlight is in
  `crates/gt_settings/src/plugin/dialog/draw.rs`.
- **Found:** 2026-12-17, hand playtest of Aetherfall B017.
- **Suggested fix:** let `go` step to the next enabled row, and stay where it is when there is none. `fit` should then also leave
  a row that was disabled under the cursor. Or light a disabled row with an outline only. Check the dialogs whose disabled rows
  carry a detail text the player has to reach to read.

## gt_settings: at UI scale 1.25 a key step can scroll a list one row too far

- **What:** with 38 px rows and 12 px gaps, pixel rounding can make a row that just fits count as 1 px too tall, so the
  list scrolls on to the next row. The lit row is still whole.
- **Shows:** by reading the code. At UI scale 1.25, a key step onto the last row that fits.
- **Where:** `crates/gt_settings/src/plugin/row_scroll.rs` (`RowScroll::offset`, the `visible` check, about line 67).
  The settings screen and the dialogs both use it; Settings behaves like this already at `99b13586`.
- **Found:** 2026-12-17, the review of `17810a1`.
- **Suggested fix:** compare in physical pixels with 1 px of tolerance.

## gt_settings: a cancelled question shows the top of a scrolled list for one frame

- **What:** when a question closes, the list is drawn again and shows its top for one frame. The next frame jumps to the lit
  row.
- **Shows:** by reading the code: the Load window of Aetherfall's saves at 720x400, a row from the fourth on lit, Delete, then
  Cancel. Aetherfall gives the viewport `Display::None` while the question is asked. A list that stays drawn keeps its place
  (`a_question_opens_and_closes_over_a_list_that_stays_where_it_was`).
- **Where:** `crates/gt_settings/src/plugin/dialog.rs` (`reveal_lit_rows`): a hidden viewport has no size, so the offset
  becomes 0, and `draw_dialogs` (`dialog/draw.rs`) copies that to the new list. The right offset comes after its first layout.
- **Found:** 2026-12-17, the review of Aetherfall's `task/save-games` (finding 4).
- **Suggested fix:** let `reveal_lit_rows` leave a viewport without a size alone, so that its offset survives the question.

## gt_settings: the stock Delete below a dialog's list deletes the wrong row for a mouse

- **What:** a dialog's Delete stands below the list by default (`DeletePlace::BelowRows`) and acts on the lit row.
  Moving the pointer over a row lights it, so a mouse on its way from the chosen row down to Delete crosses the rows
  below and lights the last one crossed, or an empty one: Delete then deletes another row or seems dead.
- **Shows:** a save window with several saves; pick one with the mouse, move down to Delete and click. The keys work.
- **Where:** `crates/gt_settings/src/plugin/dialog.rs` (`hover_row`) and `dialog/draw.rs` (`spawn_buttons`).
- **Found:** 2026-12-17, task `gt-dialog-row-delete`, which added `DeletePlace::OnLitRow`: a Delete on each row,
  seen on the lit one.
- **Suggested fix:** games with long lists (Aetherfall's and Roadside's save windows) set
  `DialogStyle::delete_place = DeletePlace::OnLitRow`. Whether the stock place should change for every game, or
  `BelowRows` should stop following the pointer once a row was clicked, is the owner's call: the default stays as it
  was, so no game changes without its own walk.

## gt_settings: a click that opens a question and a key in the same frame answer it in that frame

- **What:** `run_dialogs` runs a frame's queued inputs in order, the pointer's first, then the keys'. A click that opens a
  question (a row's Delete, the stock Delete, a row with `confirm`) and Enter or Space in the same frame answer that
  question in the same frame. With `AnswerOrder::YesFirst` the answer is yes, so a delete happens without the player
  having seen the question.
- **Shows:** by reading the code; both inputs are deliberate, so it needs a click and a key press within one frame
  (about 16 ms). No test covers it.
- **Where:** `crates/gt_settings/src/plugin/dialog.rs` (`run_dialogs`, the loop over `DialogInputs`).
- **Found:** 2026-12-18, the review of `task/gt-dialog-row-delete` at `2b0bc0e6` (finding 3). Older than that branch.
- **Suggested fix:** if a question must see at most one input per frame, end a dialog's batch once one of its inputs
  opens a question: drop the dialog's remaining inputs of that frame (`DialogInputs::discard`), so the answer waits for
  the next frame.

## starters/rts: a stacked crowd opens slower at a low frame rate

- **What:** the rts-stack walk's 200 units on one point open into a disc within 19.5 s at the queue's frame rate, but
  not at 5 FPS: the soft separation seems to push per frame rather than per second, so the crowd's spread depends on the
  frame rate.
- **Shows:** GitHub Actions run 50252009331 of the first CI round (a playtest job on mesa lavapipe, since dropped;
  about 200 ms a frame, game time keeping pace with wall time):
  `max_overlap` 0.565 at 19.5 s (the walk wants < 0.05), still 0.294 at 89 s; `in_blocked` and `stuck` 0.
- **Where:** the separation push in `crates/gt_collision` as `starters/rts/src/units.rs` applies it; the check is the
  rts-stack line of `pwq.json`.
- **Found:** 2026-12-18, building the GitHub Actions CI (`task/gt-ci`).
- **Suggested fix:** confirm with a headless test that steps the stack at 16 ms and at 200 ms for the same game time;
  if the overlap differs, scale the push by the time step (or run it on the fixed clock).

## gt_settings: a preset the game sets while Settings is open is lost to the open menu

- **What:** the open menu keeps the preset it opened with and sends `SetPreset` only when its own copy changed. If the
  game sends `SetPreset` meanwhile and the player then applies a row the new preset governs, the plugin takes that
  preset's other values over: they replace the saved ones, and the menu still shows the old preset.
- **Shows:** by reading the code. Saved: Auto and `game.ao = high`. The menu opens, the game sets Low (`bloom = off`,
  `ao = off`), the player turns bloom on and applies: `game.ao` becomes `off`, under Custom.
- **Where:** `crates/gt_settings/src/menu.rs` (`apply`), `crates/gt_settings/src/presets.rs` (`change`).
- **Found:** 2026-12-22, the review of `task/gt-graphics-rows` at `063c61e` (nit 3). No game known here sends
  `SetPreset` itself.
- **Suggested fix:** once presets carry values, send the staged preset with any game value, or refresh the open menu on
  `PresetChanged`.

## gt_settings: two small gaps in the Settings tooltips

- **What:** (1) the tooltip systems run only while `RowHelps` holds a description, so a box on screen stays when a game empties
  `RowHelps` while Settings is open. (2) The box is placed in the window; a UI camera whose viewport does not begin at the
  window's corner would shift it from its row.
- **Shows:** by reading the code (second reader of `41b6ce8`). No game here empties the descriptions or draws Settings into such a
  viewport.
- **Where:** `crates/gt_settings/src/plugin/tooltip.rs` (the run condition on `RowHelps`; the placement's window size),
  `crates/gt_settings/src/placement.rs`.
- **Found:** 2026-12-22, the review of `task/settings-tooltips`.
- **Suggested fix:** (1) let the condition also hold while a box is shown. (2) Place the box in the UI camera's logical viewport.

## gt_settings: a tooltip's box is always `tooltip_width` wide, also round a short line

- **What:** the box should be as wide as its longest line, `ScreenStyle::tooltip_width` at most.
- **Shows:** Aetherfall's city at 1280x720: "Picks this job for the Bench." stands in a box of 420 px, half of it empty, and covers
  more of the window under it than it needs.
- **Where:** `crates/gt_settings/src/plugin/tooltip/tip_box.rs`, `frame_node`: `width` is fixed on purpose, so that where the box
  stands never changes how its words wrap.
- **Found:** 2026-12-23, pictures of Aetherfall's `tooltips-city`; the game's lead asked for it.
- **Suggested fix:** `width: auto` with `max_width: px(tooltip_width)`. An absolute box shrinks to the room right of its `left`, so
  the wrap would then depend on the place: measure once at `left: 0`, keep that width, then place. Test a short and a wrapping line
  near the window's right edge.
- **Needs this first:** the box of a list's row lies over the words of the row below it (Aetherfall's Pause menu, 02/01/2027:
  "Goes back to the game." for Resume covers "Save game"). It should stand beside the panel, level with its row, and where it is
  today when no side has room. At 1280x720 a panel of 520 px leaves 380 px beside it, too few for a box that is always 420 px wide.

## gt_stream: a shared map's bytes leave the books with the model they count for

- **What and how it shows:** an image counts for the first model measured with it (`ImageOwners`). When that model is
  dropped and others still wear the map, `make_room` counts the map as freed and the driver keeps it. The bytes become
  stuck frees after 30 s; until then too much may load. Where the driver gives no reading they are never counted again.
  A game that only pins its models (Aetherfall) does not meet it.
- **Also:** such a model that loads again cannot be measured, as its map has no pixels left. It keeps its old size, but
  the log says "it counts at its estimate", and a new map that it brings has no owner.
- **Missing test:** two models with one image, both loaded in one frame, through `measure_models` itself.
- **Where:** `crates/gt_stream/src/plugin/residency.rs`, `ledger.rs` (`drop_model`, `make_room`).
- **Found:** 26/12/2026, by the review of `shared-maps-count-once`.
- **Suggested fix:** keep the byte size beside the owner, and pass both to a wearer that stays when the owner leaves.

## gt_collision: stairs along an overhanging wall stop a walker who presses into it

- **What:** `SolidMesh::step` lifts the body straight up before it goes over a step. Beside a wall whose top leans
  over the stairs (5 degrees was enough) the head meets the wall on the way up, so the riser is not cleared.
- **Shows:** the walker stops on the stairs until the person steers away from the wall. Walls that lean away are fine.
- **Where:** `crates/gt_collision/src/sweep.rs` (`raise`, `piece_raised_by`).
- **Found:** 26/12/2026 while mending the second review of `task/collision-sweep`, by a test at -5 degrees.
- **Suggested fix:** let `raise` give way aside from a wall it meets, as `slide` does; add -5 degrees to
  `stairs_are_climbed_along_a_leaning_side_wall`.

## gt_collision: thin leaning sheets close together before a kerb, or in a row

- **What:** `step` still stops before a kerb 0.12 high whose foot lies 0.41 behind a sheet that leans 2 cm on 20 cm (0.42 passes),
  because the whole step aside is shortened in eighths and none fits. A row of such sheets every 0.53 gives about 10 % more ground
  than asked for: each step aside lands on the next sheet.
- **Where:** `crates/gt_collision/src/sweep.rs` (`land_beside_the_wall`).
- **Found:** 26/12/2026 by the sixth review of `task/collision-sweep`, by calculation. The game's owner accepted both on the same day: 810,000 steps
  in a real city of 1.47 million triangles stopped nowhere.
- **Fix:** bisect between the last step aside that is still held and the first that is refused; let the leaving edge of a low sheet
  carry the body while it descends. Tests: the kerb at 1.41 in `a_low_sheet_before_a_kerb_does_not_hold_the_body`, and a row with an upper bound.

## gt_collision: small limits of `step` under a low door and at a high leaning sheet

- **What:** 1. A sill of 0.25 m under a lintel only 1.75 m over it stops a walker of 1.74 m: the lift of half a step ends
  below the sill, the full lift meets the lintel. 2. Over a facet of 60 degrees or steeper `rise_off_the_floor` lifts by
  the whole radius, which can lose the one try that fits under a lintel.
  3. A thin sheet nearly as high as a step that leans away by more than about 10 degrees (0.30 m high, 0.10 m lean, limit
  0.35 m) stops the walker: it meets the steep face just below the edge, between two of the tread probes.
- **Shows:** the walker stops before such a door or sheet. No door of that kind is known in a game that uses the crate.
- **Where:** `crates/gt_collision/src/sweep.rs` (`step`, `rise_off_the_floor`).
- **Found:** 26/12/2026 by the third review of `task/collision-sweep`.
- **Suggested fix:** 1. also try a lift just over the sill. 2. add the rest only on a walkable normal. 3. find the edge by a
  cast from behind it instead of by probes at fixed places; then take the exception out of the test of leaning sheets.

## Natural walk and ragdoll: four small points left open

- **What:** 1. With a stance of 60 % of the cycle a stepping foot on stairs can fall up to 12 cm short, once about 10 cm
  inside a tread, and feet reach about 9 m/s (a model's figures, not measured in a game). 2. The rise envelope reaches
  up to 5 cm past a trunk's front and back: a body lying closer to a wall may stay down. 3. `ragdoll::resolve` now gives
  the sleep speed in world units; a game with another `PhysicsLengthUnit` that uses it directly must know. 4. The test
  `the_envelope_covers_every_corner_of_a_box_part` also passes on the old sphere.
- **Shows:** a foot in or above a step, a body that waits beside a wall.
- **Where:** `crates/gt_anim/src/plugin/walk.rs:339`, `crates/gt_ragdoll/src/plugin/rise.rs:257`, `rig.rs:311`,
  `response_tests.rs:665`.
- **Found:** 26/12/2026 by the worker and the confirming review of `task/natural-walk`. Not yet seen in a game.
- **Suggested fix:** watch stairs with the game's own clip first; then a landing foot aimed at the tread's middle, and
  bars cut to the box's own faces.

## gt_collision: a `BodySize` lower than it is wide reaches below its feet

- **What:** `BodySize::capsule` puts the capsule's ends at `radius` and `height - radius`. With a height under twice the
  radius they cross, and the body reaches from below the feet to above the height. `WalkerRules::default().rolling`
  (radius 0.82, height 1.15) would reach 0.49 m under the floor.
- **Shows:** `step` and `is_clear` answer for another body than the one stated: a roll that cannot move, or a posture
  that never fits. `step_in_air` refuses such a body.
- **Where:** `crates/gt_collision/src/sweep.rs` (`BodySize`).
- **Found:** 28/12/2026 while writing `task/body-in-air`, by calculation.
- **Suggested fix:** have `step` report `blocked` and `is_clear` answer `false` for it, or build `BodySize` through a
  constructor that returns a typed error.

## gt_collision: a body that starts deep inside a floor comes out slowly, or sinks

- **What:** `SolidMesh::step_in_air` lifts a body whose feet are more than 5 mm inside a floor by only half a
  millimetre a piece, about 3 cm a second at 60 pieces a second and 7 cm at 144, and reports `Air` until it is out.
  Deeper than its radius inside a sloping floor it does not come out: the middle of its round end lies under the
  face, which then counts as a roof and pushes it about 2 mm down each piece. On a level floor the direction is
  rounding noise there.
- **Shows:** a game that places or teleports a body into the ground sees it hang there for seconds, or sink.
- **Where:** `crates/gt_collision/src/sweep/air.rs` (`run_into`, `way_off`, `floor_to_come_down_on`).
- **Found:** 28/12/2026 by two reviews of `task/body-in-air`, by reading. Not run.
- **Suggested fix:** look for the floor from the body's middle height when a piece starts in penetration, or state
  that the caller places a body clear of the mesh (`is_clear`).

## gt_collision: a single landing beside a steep face may come late, up to 14 ms on level floor

- **What:** beside a steep face `way_off` can name that face for the floor under the body, and a piece uses all its
  `TURNS` without getting on. Just over the floor that counts as landed (`HANG_M`). Well over it, in the middle of a
  slide, the rest of the piece's way is dropped and the body falls on from there.
- **Shows:** 13 of 2,400 measured landings come more than 5 ms late, the worst 13.95 ms, less than one picture
  at 60 a second. The test allows 30 ms. All of them are on level floor. On a sloping floor the body rests higher
  over the floor under its middle, by calculation out of `HANG_M`'s reach from about 4 degrees on for a radius of
  0.9: there a landing may still hang as long as before the rule, once 0.5 s. Not measured.
- **Where:** `crates/gt_collision/src/sweep/air.rs` (`way_off`, `glide`, `fly_piece`), test
  `a_body_lands_in_the_time_of_a_fall_beside_a_face_and_walks_on_where_it_was_stuck`.
- **Found:** 28/12/2026 by the measurements of `task/body-in-air`.
- **Way out in play:** steer off the face (by reading).
- **Not covered by a test (review 6):** `limits.down_m.min(HANG_M)`, the rule's place before `is_held`, a stuck body that
  walks INTO the face (it stays up, about 3 mm at 3 units to the metre), landings at 20 steps a second.
- **Suggested fix:** measure the same landings on a floor of 10 and 30 degrees first; a likely cure is `rest_on_slope`
  (`sweep.rs`) added to the reach in `floor_to_hang_over`. On level floor none is needed
  while it cannot be seen. Another source for the normal and reckoning near the mesh
  were tried and did not cure it.

## gt_collision: a body in exact touch with a wall may be unable to walk away from it

- **What:** `SolidMesh::step` answers `blocked` and moves nothing where a body landed in touch with a wall. By
  reading, not traced: in exact touch the side of the wall is not known (the comment in `slide`), and `step_in_air`
  puts a body that comes down on floor where it touches, without the `GAP` that it keeps after a wall.
- **Shows:** 1 of 2,400 measured landings: pressed against a wall at (900, 1600, 900), a mesh of 3 units to the metre,
  144 steps a second. The body stands at the wall without a gap. `step` straight and slantwise off the
  wall and one way along it is `blocked`, the other way along it is free.
- **Where:** `crates/gt_collision/src/sweep.rs` (`slide`), `crates/gt_collision/src/sweep/air.rs` (`glide`, the
  `Contact::Floor` arm). The landing is the same without `HANG_M`: none of its pieces used all its turns.
- **Found:** 28/12/2026 by the measurements of the sixth repair of `task/body-in-air` (case 3, place 5).
- **Way out in play:** jump and steer off the wall (by reading: `way_off` then takes the right side and the body gets its
  `GAP` back). A jump straight up may keep the touch.
- **Suggested fix:** leave a landed body `GAP` off a wall that it touches, or have `slide` take the side from the
  nearest point of the wall. Then ask every landing of the test above to walk on, not only the stuck ones.

## gt_collision: `SolidMesh::over` can climb higher than `highest_m` from a sunken floor, crosses any gap, and refuses slowly

- **What:** heights count from the feet that asked, while the climb begins at `start`, which may lie lower. Where the floor
  before the thing is missing, the way over the gap is free and nobody is told. A refusal looks at every height again, also
  after a crossing that was free to the end.
- **Shows:** by reckoning, with a body of 1.74: a wall 1.55 high behind a floor that sinks by 0.3 is climbed from 1.85 below its
  top. A bottomless gap of 0.95 before a wall of 0.9 is crossed. A thing of 0.45 with ground behind that is too steep asks the
  mesh about 3,300 times.
- **Where:** `crates/gt_collision/src/sweep/over.rs` (`over`, `crossings`, `places`).
- **Found:** 28/12/2026 by the third review of `task/body-over`, by reading. Not run.
- **Suggested fix:** also bound the rise by `start.y + highest_m`; refuse where a place before the thing has no ground within
  `deepest_m`; try no higher level after a crossing that was free all the way. Tests still missing: a post beside a low thing
  met aslant, a `start` below the feet, and the wider body in `standing_at`.

## gt_collision: a stride whose end is refused is not tried shorter, so a held key can stand still for good

- **What:** `piece` takes a whole piece of a stride or none of it. Where its end has no floor within `down_m`, a shorter piece
  of the same way may have one. The next picture asks for the same stride again.
- **Shows:** on a winding stair with treads of 16.5 cm and 19.5 degrees round a column of 0.10 m radius, walking down at
  20 pictures a second with the body along the column. The round foot rests on the edge of the step above, at 9.660 m. One
  stride of 7 cm on the floor is at 9.240 m: 42 cm lower, `down_m` is 40. The body stood for 50 s. At 60 pictures a second
  the stride is shorter and it walks on.
- **Where:** `crates/gt_collision/src/sweep.rs` (`piece`, `land`: `Refusal::NoFooting`).
- **Found:** 31/12/2026 by the camera trial for Aetherfall's lantern towers (branch `trial/tower-stair-camera`, test
  `w_alone_leads_up_and_down_the_winding_stair`). The towers get a thicker column and do not wait for this.
- **Suggested fix:** where a piece finds no footing, try half and a quarter of it before refusing. First test: the stair above,
  body at 9.660 m, stride of 7 cm. It must also still refuse the lip of a real drop, and every walk that is not refused today
  has to stay the same to the bit.
