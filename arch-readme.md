# Architecture

The crate map and the recipes. Workspace rules, commands and the playtest
contract are in [CLAUDE.md](CLAUDE.md).

## Crate map

Add the crates' plugins **after `DefaultPlugins`**: several log while they are
added, and a log line written before logging exists is lost. The one exception
is `gt_stream::RamFillPlugin`, which registers an asset source and so must come
before. `from_args` takes
the whole command line, reads only its own flags and ignores the rest; `new`
reads none.

A plugin that runs with the game flow takes the game's state value under its own
name: `active_in` (playtest), `run_in` (governor, streaming) and `in_game`
(saves).

Inside each crate, `lib.rs` lists the public surface, the logic modules are
plain Rust, and `plugin.rs` (with `plugin/`, once it grows) is the Bevy side.
The doc comments there are the reference; this is the map.

### `gt_playtest`: the agent playtest contract

| | |
|---|---|
| Plugins | `AgentPlaytestPlugin { enabled, active_in, ready_line }` (`new(active_in)`), `FrameTracePlugin { path, columns, header, active_in, warnings }` |
| Hooks | `active_in` (your state value); `TraceColumns::set(name, value)` fills a column before the `FrameTraceSystems` set |
| Also | `QUIT_SHORTCUT_LINE`, `DEFAULT_READY_LINE`, `csv_header`, `csv_row`; `golden` (`print_recording`, `read_fixture`, `assert_lines_match`, `parse_rows`, `assert_rows_match`, `fnv1a`); `dump` (native: `source_commit`, `csv_with_source`) |
| Flags | `--agent-playtest`, `--trace-frames <FILE>` |

- `ready_line` is logged on entering `active_in`, with or without
  `--agent-playtest`. F12 quits only with it.
- A trace row is `frame_index,elapsed_s` and then your columns. The plugin fills
  `frame_ms` if you declare it; a column you do not set is empty. Cells are not
  quoted, so no commas or newlines.
- The writer runs in `Last`, in `FrameTraceSystems`. Fill your columns in an
  earlier schedule, or in `Last` with `.before(FrameTraceSystems)`; a cell
  filled after it lands in the next row.
- **Golden traces.** Before moving code into a crate, record what it does: an
  `#[ignore]` test prints `print_recording(tag, rows)`, the fixture is cut from
  its log with `grep -h '^TRACE <tag> ' | cut -d' ' -f3-` and committed, and a
  test compares every run with `read_fixture` and `assert_lines_match` (exact)
  or `parse_rows` and `assert_rows_match` (your tolerances, your NaN rule).
  After the move only the code that reads the old or new types changes.

### `gt_gpu`: know the GPU, stay within the frame budget

| | |
|---|---|
| Plugins | `GpuCheckPlugin { allow_slow, messages }`, `GpuGovernorPlugin<S>` (`new(run_in)`), `PipelineBacklogPlugin` |
| Hooks | `CheckMessages` (your texts); `ladder` of `Rung`s, `start`, `ceiling`, `pin`, `target_fps`, `run_in`, `size_shadow_maps`, `log_noun`, `log_noun_plural`; `QualityStart { start, ceiling }`, `QualityCeiling`, `QualityPin`, `QualityStepped { from, to }`; the `GovernorSystems` set |
| Read | `GpuQuality { level, name }`, `GpuFrameTime { ms, fresh }`, `PipelineBacklog::pending()` |
| Settings | `gt_gpu::recommended_wgpu_settings()` |
| At the end of `main` | `finish_pipeline_builds(limit)` |
| Also | The pure rules: `verdict`, `machine_gpus`, `Governor`, `frame_budget_ms`, `DEFAULT_LADDER`; `WarmUp`, `WarmUpRules` |
| Flags | `--allow-slow-gpu`, `--target-fps N`, `--gpu-quality N` (pins the level) |

- **Render scale.** Set `RenderScaleRules { factor, max_side }` from the requested
  supersampling and the device's maximum 2D texture dimension. Call
  `rules.fit([width, height], dpi)?` with physical pixels and the window scale
  factor (1 for a capture). Keep the old image on `None`. For a window,
  `size.is_native()` means draw directly. Otherwise use `size.pixels` for the
  image and `size.scale_factor` on its `ImageRenderTarget` to preserve logical
  coordinates within pixel rounding. The game presents the image and draws UI.
- To reduce the risk of running out of graphics memory on 4 GB cards at the
  cost of occasional slower loads, pass the returned `WgpuSettings` (32..128 MiB
  device memory blocks, pipeline statistics off) to `RenderPlugin`, changing
  individual fields as needed.
- The check refuses a CPU renderer, or a non-discrete GPU while the machine has
  an NVIDIA device it is not using (read from sysfs, Linux only). Its refusal
  also goes to a desktop dialog: zenity, else kdialog, else `notify-send`.
- `GpuFrameTime` comes with the governor plugin, not the check. Without
  timestamp queries it stays `None`, and GPU time does not move the level; only
  a `QualityCeiling` or `QualityPin` change does.
- GPU time moves the level only while in `run_in`, so leaving that state (a
  pause) freezes it. A `QualityCeiling` change applies in any state, so during
  a pause it still steps the level and sends `QualityStepped`.
- A start level you only know at run time (say, from the GPU you found) is
  `QualityStart { start, ceiling }`, inserted by the end of `Startup`
  (`ceiling: None` is the top rung). The governor starts over from it in
  `PostStartup`; a pinned one ignores it and warns. That start sends no
  `QualityStepped`: if you start high, do the starting rung's side effects by
  reading `GpuQuality` in `PostStartup`, after `GovernorSystems`.
- The log lines are `GPU: <log_noun> starts at <rung>` (in `PostStartup`) and
  `GPU: <log_noun> <from> -> <to> (<reason>)`; `log_noun` is `quality` unless
  you set it. For a plural noun set `log_noun_plural`, and the first line says
  `start at`.
- Every governor system is in `GovernorSystems`, in `First`, `PostStartup`,
  `Update`, `PostUpdate` and `Last`: order yours before or after it.
- Lower `QualityCeiling` to step down at once, raise it to allow a climb: that
  is how a game gates a rung on its own condition. Do the side effects of a
  step on `QualityStepped`.
- **Pinning at run time.** The plugin inserts `QualityPin(Option<usize>)` from
  its `pin` field. `Some(level)` holds that level, or the ceiling while that is
  lower, and GPU time does not move it; a number past the ladder means its top
  rung. A change applies at once in any state, sizes the shadow maps, sends
  `QualityStepped` and logs a reason that says `pinned`. `None` keeps the level
  where it is, under the ceiling, and measuring starts afresh with no rung
  barred. A pin that is set ignores `QualityStart`, as `--gpu-quality` does.
- The plugin sizes only the directional shadow maps. Cascades, other settings
  and what else a rung means are the game's.
- Turn off `PIPELINE_STATISTICS_QUERY` unless you read those counts yourself:
  `RenderDiagnosticsPlugin` would otherwise collect them every frame. It is a
  `RenderPlugin` setting, so it belongs in `main`
  ([starters/dataviz/src/main.rs](starters/dataviz/src/main.rs)).
- **Warm-up.** A loading screen over a fresh world: each frame call
  `WarmUp::step(dt, busy, rules)` with `busy` true while
  `PipelineBacklog::pending() > 0` or anything of yours is still arriving; lift
  it when `step` returns true (quiet for `settle_s`, or `max_s` in all). The
  crate draws nothing. Add `PipelineBacklogPlugin` after `DefaultPlugins`;
  without a renderer the count stays 0.
- **Quit.** Dropping the app does not stop a pipeline build that is inside the
  driver, and Bevy never joins that thread. If `main` returns first, the driver
  can crash (seen with NVIDIA 620.73.04: exit 139 after a clean quit). So keep
  what `App::run` returns, call `finish_pipeline_builds(limit)`, then return it.
  The window is closed by then, so a limit of 10 s costs a player little. It
  waits for every task that runs on `AsyncComputeTaskPool`, and logs
  `Pipeline builds finished N ms after the app`, or a warning when the limit
  passed.

### `gt_save`: save slots

| | |
|---|---|
| Plugin | `SavePlugin<T, C, S>`: `new(game_id, codec, snapshot, in_game)`, `from_args(args, game_id, codec, snapshot, in_game)`; fields `player_slots` (6), `autosave_every` (off), `dir` (`with_dir`, the save folder itself) |
| Hooks | `SaveCodec<T>` (`RonCodec` is the stock one, for serde types); `snapshot: fn(&mut World) -> Option<T>` |
| Send | `SaveTo(Slot)`, `LoadFrom(Slot)` |
| Receive | `Saved`, `SaveFailed`, `Loaded<T>` (apply it yourself), `LoadFailed` |
| Resources | `SaveSlots` (`list()`, `delete(slot)`, `newest_loadable(codec)`, for menus; `new(store)` for tests and tools), `StartChoice`, `AutosaveHold`, `SavesOff` |
| Also | `Slot::{Autosave, Player(n)}`, `SaveStore` (`read`, `write`, `delete`, `list`), `data_folder`, `SlotRow`, `save_rows`, `load_rows`, `civil_date` |
| Flags | `--new`, `--continue` (loads the newest save that decodes, on entering `in_game`) |

- Files are `autosave.txt` and `save-N.txt` in `<data>/<game_id>/saves/`, where
  `<data>` is `$XDG_DATA_HOME` or `~/.local/share`, `%APPDATA%`, or
  `~/Library/Application Support`. Writes are atomic. With `with_dir(dir)` the
  files go straight into `dir`, with no `saves/` inside.
- `SaveCodec::encode` returns `Result<String, String>`: serializing can fail
  (RON does), and a failure must reach the game as `SaveFailed` and leave the
  slot's old save, not panic or overwrite it.
- A snapshot that returns `None` declines the save, for a world that has not
  spawned what a save holds: nothing is written, neither `Saved` nor
  `SaveFailed` is sent, and a declined autosave restarts the timer.
- The autosave runs on a timer and on quitting, only while in `in_game`. To
  **hold** it for a moment a save cannot capture (the player dead, a cut
  scene), insert `AutosaveHold` and remove it afterwards; a `SaveTo` you send
  is still written, and an autosave you send restarts the timer. `SavesOff`
  stops every write, for playtest fixtures.
- The quit autosave runs in `Last`'s `OnAppExitSystems`: it sees an `AppExit`
  sent in or before `Last`'s exit systems, a closed window's included.
- `--continue` loads on `OnEnter(in_game)`, so `Loaded<T>` arrives the frame
  after entering. A game that must restore before entering uses
  `StartChoice::Ask` and continues itself with `SaveSlots::newest_loadable`.
- **A save or load menu:** list the slots (`SaveSlots::list`), decode them,
  build the rows with `save_rows` or `load_rows` and show them in a list of
  your own (`gt_settings`' `DialogState` runs the cursor and the yes/no
  question, `menu_keys` reads the keys); send `SaveTo` or `LoadFrom` on the
  chosen row. The crates do not know each other: your system wires them.

### `gt_camera`: orbit rig

| | |
|---|---|
| Plugin | `OrbitCameraPlugin { turn_keys, schedule }` |
| Component | `OrbitCamera(Orbit)`, on a camera the game spawns; `OrbitControls` and `OrbitView` on the same entity (added by default) |
| Hooks | `Orbit`'s focus, angles, distance, their limits, zoom settings and turn helpers; `OrbitControls`; `OrbitView`; the `OrbitCameraSystems`, `OrbitCameraMouse`, `OrbitCameraPan`, `OrbitCameraAdjust`, `OrbitCameraPlace` and `OrbitCameraFloor` sets |
| Flags | none |

- **Walking camera.** Keep an `Eye::behind(yaw, EyeRules::default())?` per
  character. Hold the orbit rig while walking. Each frame call
  `zoom(wheel_lines, max_m)`; then, while right-click is held, give the mouse
  motion to `look_aside(mouse)`, otherwise call `look_ahead_again(dt, reduced)`
  and give the motion to `turn(mouse)`. Walk along `way_yaw()`. Write the
  transform from `position(pivot, units_per_m, sweep, floor, dt, reduced)`. From
  the eye-height pivot, sweep a sphere for a clear fraction, zero when it starts
  inside an obstacle (e.g. `|a,b,r| mesh.ball_way(a,b,r)`), and supply minimum eye
  Y or `None` at the target. Use `hides_figure()` for body visibility. `angles()`
  and `arm_m()` retain the requested view through a wall hit. A value that is not
  finite or out of range is an `EyeError::Input` and leaves the eye as it was.
- **Roof clearance.** Build `RoofMap::new(&triangles, &crowns, RoofRules::default())?`
  from world geometry when it changes. The map cannot know which roofs are meant
  to stay overhead (indoors, arcades, a walkable square): the game says so, or a
  clear first-person eye is lifted onto the roof. For the walking camera pass
  `|at| if under_cover(at) { None } else { map.height(at) }` to `Eye::position`.
  For the orbit rig set `view.clearance = Some(0.0)` (the default `None` never
  lifts) and, in `OrbitCameraFloor`, set `view.floor` to
  `map.height(view.eye().into()).map_or(low, |roof| roof.max(low))`, where `low`
  is the ground there plus a small gap for the near plane: beside a house the
  map falls far below the ground. The walking `floor` needs the same when the
  swept geometry holds no ground. The height includes the map's clearance, so
  avoid adding it twice. Sampling and interpolation make this
  an approximate overhead floor. Use a sphere sweep for close walls.
- By default left-drag rotates, middle or Shift+left drag pans, the wheel
  zooms. With `turn_keys` (off by default, so a game can keep WASD) A and D
  turn too.
- Settings on `Orbit`:

  | Field | Default | Effect |
  |---|---|---|
  | `zoom_step` | 0.9 | The distance is multiplied by this per wheel line in |
  | `zoom_pitch` | `None` | `Some(ZoomPitch::new(knots)?)`: a wheel line also sets the pitch from the distance, within the pitch limits. Three `[distance, pitch]` knots, straight over `ln(distance)`, ends held; `pitch_at(distance)` gives the start pitch too. A drag turns freely until the next line |
  | `focus_bounds` | `None` | Low and high `[x, z]` corners every pan (`pan`, `pan_ground`) keeps the focus within |

- `OrbitControls` is per camera:

  | Field | Default | Effect |
  |---|---|---|
  | `rotate_button` | left | Dragging it rotates |
  | `pan_button` | `Some(middle)` | Dragging it pans |
  | `drag_pan` | `DragPan::Screen` | `Screen` pans across the screen, `pan_button` wins over `rotate_button` when they are the same (a game that rotates with the middle button sets it to `None`) and Shift+rotate pans. `DragPan::Ground` pans level, the ground following the cursor; rotate and pan drags are independent, Shift changes nothing and the edge does not pan while the pan button is held |
  | `drag_pan_rate` | 0.001 | Drag pan per unit of mouse motion, as a share of the distance |
  | `pan_keys` | `None` | `Some(PanKeys)` (W, S, A and D by default) pan level over the ground; with `turn_keys` on, A and D would turn as well, so give the pan other keys |
  | `edge_pan` | `None` | `Some(margin)` pans while the cursor is within `margin` logical pixels of the focused window's edge; `edge_direction` is the plain function behind it, and a cursor outside the window asks for no pan. A walker's mouse rests at the window's edge, so a game turns it off under `--agent-playtest` |
  | `pan_rate` | 1.0 | Distances per second that keys and the edge pan |
  | `round_pan` | `false` | The sum of keys and edge is capped to length 1. Without it each axis is capped on its own, so a diagonal is √2 times as fast |
  | `grab_cursor` | `false` | Locks and hides the primary window's cursor while the rotate button is held and ignores the drag of the press frame; a held rig frees it, as does despawning the camera mid-drag. With no camera asking, the rig writes `CursorOptions` only to free a cursor it had locked |

- `OrbitView` is how one camera shows its orbit. It has private fields, so a
  game changes a default one (`let mut view = OrbitView::default();`):

  | Field | Default | Effect |
  |---|---|---|
  | `lag` | `None` | `Some(Lag { focus_rate, max_lag, distance_rate })`: the shown focus closes in per axis at `focus_rate`, never more than `max_lag` behind, and the shown distance at `distance_rate`. Angles do not lag |
  | `clearance` | `None` | `Some(gap)` keeps the camera at least `gap` above `floor`; it still looks at the shown focus |
  | `floor` | 0.0 | The ground's height under the eye. The crate knows no ground: a game writes it in `OrbitCameraFloor`, from `eye()` |
  | `turn_rate` | 10.0 | How fast a pending turn eases in |

  `snap()` makes the next placement show the orbit as it is (after a jump or a
  cut); `eye()` (before the floor lift) and `focus()` are what the last
  placement showed. With no lag and no clearance the camera sits on
  `Orbit::eye()` and looks at `Orbit::focus`.
- Eased turns: `orbit.turn_to(yaw)` takes the short way, `add_turn` adds to
  it, `cancel_turn` drops it; the placement eases it in (`ease_turn`) and keeps
  a wrapped yaw within ±π. Holding the rotate button drops it. `response(rate,
  dt)` is the share of a gap an exponential approach closes, for a game's own
  easing.
- Order inside the rig: the A/D turn, `OrbitCameraMouse` (drag and wheel),
  `OrbitCameraPan` (ground drag, then keys and edge), `OrbitCameraAdjust`, then
  `OrbitCameraPlace` (ease turns and take up the orbit, `OrbitCameraFloor`,
  move the camera). Every pan follows the same frame's turn, by key or by
  mouse, and zoom.
- The rig runs in `schedule`, `PostUpdate` by default; a game that must read
  this frame's view in `Update` passes `Update.intern()` and orders its systems
  after `OrbitCameraSystems`. Hold the rig while UI, a menu or a pause wants
  the input, with a run condition in the plugin's `schedule`:
  `app.configure_sets(schedule, OrbitCameraSystems.run_if(...))`. A held rig
  neither drags, zooms, nor pans, and leaves the camera transform alone. Hold
  just `OrbitCameraMouse` to stop drag and wheel without stopping key/edge pan
  or placement, just `OrbitCameraPan` to stop the pans alone (a
  `DragPan::Screen` drag is part of `OrbitCameraMouse`), and just
  `OrbitCameraPlace` to leave the camera and a pending turn where they are.
- Put game-specific orbit constraints, and the focus a camera follows, in
  `OrbitCameraAdjust`: it runs after all camera input and before camera
  placement, inside the same held-rig condition. In `PostUpdate`, systems that
  read the placed camera's local transform can run after `OrbitCameraSystems`
  and before transform propagation.

### `gt_terrain`: the ground of a big map, and open ground

| | |
|---|---|
| Plugin | `TerrainPlugin { layout, height, ground, fine_uploads_per_frame, fine_casts_shadows }`, built with `TerrainPlugin::new(height_fn)` |
| Resources | `TerrainHeights` (the ready signal and the queries), `TerrainStats { fine_tiles, fine_pending }` |
| Components | `TerrainFocus { radius }` on a marker the game moves; `TerrainChunk { tile, tier }` on the chunks the plugin spawns |
| Hooks | `height`, a function of the world `[x, z]`; `Layout`; `Ground`; the `TerrainSystems` set; `Added<TerrainChunk>` for a game's own material (with `ground: None`) |
| Material | `GroundMaterial` (`ExtendedMaterial<StandardMaterial, GroundExtension>`), `ground.wesl`: colour by height and slope, clustered decals |
| Also | `noise::{value_noise, fbm, smoothstep, lattice_hash}` for height functions |
| Open ground (no plugin) | `Rings`, `OpenGround`, `GroundPatch`, `TileGrid`, `TileGeometry`, `TileVertex`, `Stitch` |
| Flags | none |

- At `Startup` one background job samples `height` over the whole map (one
  task per row) on Bevy's `AsyncComputeTaskPool`, stitches the grid and builds
  every coarse mesh. Then one frame spawns a `TerrainChunk` per tile and
  inserts `TerrainHeights`, and logs `Terrain: N samples built in M ms`. The
  presence of `TerrainHeights` is the ready signal; `height` is not called
  after that. Fine tiles are built on the same pool, so a game that sets the
  pool's size (the rts starter gives it 4 threads) sets the streaming's too.
- `TerrainHeights` derefs to a `Heightfield`: `height_at`, `normal_at`,
  `slope_at`, `bounds`, `height_range` and `raycast(origin, dir, max_distance)`.
  They read the surface the fine meshes draw, each cell split on the diagonal from
  `(x1, z0)` to `(x0, z1)`. A point off the map reads the nearest point of its
  edge, and a ray only hits ground over the map: past its edge is nothing.
  `max_distance` may be `+inf`; NaN or `-inf` gives `None`.
- Every tile has a coarse mesh from the start and a fine one while a
  `TerrainFocus` is within its radius (with half a tile of hysteresis, so a
  focus resting on a line does not load and drop a tile). At most
  `fine_uploads_per_frame` fine meshes are uploaded a frame; coarse chunks
  never cast shadows. A radius of 0 wants none. `TerrainSystems` runs after
  transform propagation (so marker positions are current) and before
  `AssetEventSystems` (so new mesh handles and their assets reach Bevy's
  visibility and render extraction in the same frame).
- **The stitch.** Every sample on a 128 m tile line that is not on the coarse
  lattice becomes the straight line between its two coarse neighbours, so a
  fine tile meets a coarse one with no crack. The cost: detail finer than the
  coarse cell (8 m) is flattened on those lines, so **keep cuts and ramps off
  128 m lines**.
- Chunks live for the whole run; despawning one is not supported.
- Adding the plugin panics on a `Layout` that fails `validate`, a `Ground`
  that fails `validate` or `fine_uploads_per_frame` 0. A height that is not
  finite becomes 0, with one warning that names the first. Accepted layout
  ratios are rounded to whole counts: tile and coarse lengths are snapped to
  whole fine cells, and map size to whole tiles. The heightfield exposes this
  snapped layout; sampling, tile placement, streaming and queries use that
  same grid, including decimal cell sizes.
- With a `ground`, the plugin adds its material, so add it after Bevy's own
  plugins. Meshes carry positions and normals only.
- In the RTS starter, `OrbitCameraAdjust` clamps the focus to the terrain and
  updates its height and fine-tile marker; the ring reads the placed camera
  before propagation. M frames the map centred and nearly top-down, fitting
  its height bounds to the current perspective viewport (extending zoom and
  far-plane limits if needed; no distance fog). M again restores the prior
  orbit and projection far plane.

#### Open ground

A second model in the same crate, for a world that reaches past any map you
would sample whole, or whose height function is costly and read only near the
player. It samples nothing up front: the game passes its own height function,
a pure function of the world `[x, z]` in metres, and the crate answers where
the ground is drawn. A game uses one model or the other: the frozen one is
faster per query, and the two can differ in the last bit on the same function
(open ground is `f32`, the frozen queries are `f64`).

- `Rings` cuts the ground: fine tiles near the middle, a coarse ring round
  them and a far ring out to the horizon. Every tile line is drawn as the
  segment between the coarser ring's vertices, so a fine tile meets a coarse
  one with no crack. Those vertices are matched bit for bit, so
  `Rings::validate` (which `OpenGround::new` calls) demands binary fractions
  and exactly whole ratios, and rejects a decimal ring spacing.
- `Rings::surface_height` is the drawn height anywhere: the fine lattice
  within `fine_reach()`, else the coarse one, and the far one where the larger
  of |x| and |z| is more than `far_from` while `stitch` takes the far step
  from `far_from` on (`>=`, one step earlier than the surface reads it).
- `Rings::sampled_patch` samples the fine vertices over a box now, for many
  queries there, into a `GroundPatch` (drawn height, grade, `covers`, steep
  rims). `OpenGround` keeps the fine-tile cache: each fine tile's vertex
  heights, sampled once a session, when its mesh is built or when a patch
  first reads it. Nothing invalidates them, so the height function must be
  pure and fixed for the session. `OpenGround::patch` reads that cache;
  `small_patch` refuses a box that is too big or leaves the fine tiles. A
  patch is always the fine lattice: where a box reaches past the fine reach,
  `height_at` there is not the drawn ground (`Rings::surface_height` is).
- `OpenGround::tile` builds one tile's geometry: a `TileGeometry` (world
  positions, unit normals, a `u16` triangle list) and a `TileVertex` per
  vertex, whose `sample` is the game's own data there, and whose `stitch` (a
  `Stitch`) has the two coarse vertices' heights and samples to lerp it with
  on a tile line. Normals come from a halo of unstitched samples; on a tile
  coarser than the fine lattice, the tile's edge normals use the fine spacing.
  `into_mesh` makes the render asset; insert the game's own attributes
  (colours, water) after it.
- There is no plugin, no system, no resource and no material (the game brings
  its own): the game owns its terrain resource, chooses which tiles to build
  and when, and streams them itself.

### `gt_settings`: player settings and rebindable keys

| | |
|---|---|
| Plugin | `SettingsPlugin<A>` (`A` is your actions enum, `()` for none): `new(game_id)`, `from_args(args, game_id)`; builders `file`, `action`, `action_in`, `also_conflicts_with`, `reserve`, `reserve_except`, `label`, `volume_channel`, `graphics_presets`, `graphics_preset_values`, `defaults`, `screen(ScreenStyle)`, `reduce_motion_row(bool)`, `no_screen`; `DialogPlugin` (feature `screen`, added only by a game that has dialogs); optional `PauseMenuPlugin` alongside it; `TooltipPlugin` (feature `screen`, added only by a game that puts `Tooltip` on its own UI nodes); `MenuSoundPlugin` (`on_channel`, added only by a game that wants a sound on every `MenuMoved`) |
| Before the app | `startup_window(game_id, base)`: the window as the stored settings have it |
| Hooks | Your actions and default bindings, volume channels, preset labels, `Defaults`; the `GameRows` (Game and Graphics tab rows) and `ScreenStyle` resources, and `ScreenTexts`; the components `VolumeChannel`, `BaseVolume`, `ManualVolume`; `settings_closed()` for your input systems; the `SettingsSystems::{Apply, Actions}` sets (`PreUpdate`); the `DialogDefaults` resource, the components `Dialog`, `DialogStyle` (with `DeletePlace`), `DialogCursor` and the markers `DialogPanel`, `DialogTitle`, `DialogHint`, `DialogRowNode`, `DialogAnswer`, `DialogBack`, `DialogDelete`, `DialogViewport`; the sets `DialogSystems::{Keys, Input, Draw}` (`Update`, chained); the component `Tooltip` and the resources `TooltipSelection` and `TooltipsEnabled`, with `TOOLTIP_Z`; the resource `MenuSounds` and the set `MenuSoundSystems` |
| Read | `Actions<A>` (`pressed`, `just_pressed`, `just_released`; `consume` on a `ResMut`), `Settings` (`display`, `volume`, `gain`, `preset`, `preset_labels`, `channels`, `game_value`), `Bindings<A>` (`binding`, `iter`), `PendingDisplay`, `SettingsOpen` |
| Send | `OpenSettings`, `SetDisplay`, `KeepDisplay`, `RevertDisplay`, `SetVolume`, `SetPreset`, `SetGameValue`, `Rebind<A>`, `ResetBindings<A>` |
| Receive | `PresetChanged` (also once at startup), `SettingsChanged`, `Rebound<A>`, `SettingsClosed`, `DialogChosen`, `PauseMenuAction`, `MenuMoved`, `WidgetMoved` |
| Controls, Game and Graphics layout | Lists (the Graphics tab's once it has game rows) scroll with the wheel and follow keyboard selection. The tab bar, Apply/Back and the note stay fixed. Short lists keep their natural height. Set `ScreenStyle::whole_rows` to snap scrolling to rows. |
| Also | For a screen of your own: `CaptureStart`, `capture_binding`, `display_name`, `display_choices`, `resolution_choices`, `windowed_size_choices`; `Capture`, `BoundAction`, `CONFIRM_SECONDS`, `WINDOWED_SIZES`; `data_folder`; for a menu of your own, `MenuKey`, `menu_keys`, `step`, `MenuMove`; for a list's logic of your own (the dialogs run on it), `DialogState` (`with_answers`, `input`, `moved`, `fit`, `question`), `DialogRow`, `Question`, `AnswerOrder`, `DialogDirection`, `DialogInput`, `DialogChoice`, `Asked` |
| Feature | `screen` (on by default): the built-in settings screen, with Bevy's `bevy_ui`, `bevy_text`, `ui_picking` and `bevy_input_focus` |
| Flags | `--settings <FILE>` |

**What the game supplies**

- **Actions** with a name (their key in the file) and a default binding. Read
  `Actions<A>` instead of `ButtonInput`. Bindings live in `Bindings<A>`, not
  inside `Settings`. The display group (`action_in`) is also a conflict scope.
- **Overlapping scopes.** `.also_conflicts_with("action.name", &["Other group"])`
  adds scopes to an already declared action without changing its display group.
  Actions clash if they share any scope. A unique conflicting holder swaps
  keys if both resulting bindings are valid; multiple holders or a conflicting
  or reserved swapped-out key cause the rebind (or single reset) to be refused.
  Reset all always restores the defaults. Two stored keys that clash reset the
  shared scope with a warning, repeating if a reset causes a clash in another
  scope. An action that the file does not name makes room for a stored key: see
  "Keys of new actions" in `crates/gt_settings/README.md`.
  The screen applies a valid draft together if replaying individual rebinds
  would require an invalid intermediate swap; in that case `Rebound` reports
  each changed action without a swap partner.
- **Reserved keys.** `.reserve(&[Binding::Key(..)])` names the keys the game's
  own menus read raw (Esc, Enter, the arrows, say), on top of F12. No action may
  have one: the screen refuses it, a stored one is ignored with a warning, and
  a declared default among them panics when the plugin is built.
  Calls add up.
- **Per-action reservation exceptions.** `.reserve_except(binding, &[Action::Foo])`
  reserves a key for every other action; the listed actions may keep it as a
  default, load it or rebind to it. Every reservation of that key must permit
  the action: neither `reserve` nor the crate's F12 reservation can be overridden.
  Swaps check the reservation of both resulting keys.
- **A press that one reader takes.** `Actions` are read once in `PreUpdate`, so
  `ButtonInput::clear_just_pressed` no longer hides a press from the readers
  after it. The one that acts takes `ResMut<Actions<A>>` and calls
  `consume(action)`: `just_pressed` and `just_released` read false for the rest
  of the frame, `pressed` stays, and the next frame reads the input afresh. Order
  the readers (`.chain()` or `.before`/`.after`); an undeclared action is left
  alone.
- **The way in.** Nothing opens the screen by itself: send `OpenSettings`, say
  from an action of your own. While it is open `Actions` read as released; put
  `.run_if(settings_closed())` on whatever else reads input (dataviz holds the
  orbit camera that way). It pauses nothing.
- **Pause menu** (feature `screen`). Add `PauseMenuPlugin` beside one
  `DialogPlugin` and the settings plugin with its screen enabled. Call
  `PauseMenu::spawn(&mut commands, texts, game_rows, styles)` and tag the
  returned entity for cleanup. `PauseTexts` supplies all eight strings.
  Pass `None` to inherit `DialogDefaults` or `Some(PauseStyles { menu,
  confirm_quit })` for separate looks. The list starts on Resume, followed by
  the game's `Vec<DialogRow>`, Settings and Quit. Quit switches the same root
  to a horizontal question with Cancel selected. Cancel or Escape restores
  the list at Quit. `PauseMenu::page()` reports `Menu` or `ConfirmQuit`.
  Read `PauseMenuAction { menu, action }` after `PauseSystems::Action` in
  `Update`. `PauseAction` gives you `Resume` (also Escape from the list),
  confirmed `Quit` or `GameRow(index)` counting from zero within your rows.
  The first choice owns the update. A higher dialog can cover Pause.
  Settings opens internally next update and accepts that update's fresh
  keys immediately, before any later hover. Direct `OpenSettings` skips
  opening input as usual. Pause ignores old row clicks and stays covered
  through the update that closes Settings.
  The game owns spawning, despawning, simulation and world input gates.
  Consume only the accepted opening shortcut before `DialogSystems::Keys`
  so a simultaneous Down still moves the cursor. Resolve pending Resume
  before the next shortcut check and retain world blocking on close frames.
- **The screen's look.** Set `ScreenStyle` with `.screen(style)` or change the
  resource before sending `OpenSettings`. `panel`, `panel_border` and
  `panel_border_width` set the panel's fill and border. `button_background`
  gives Apply and Keep a fill that stays as focus moves. `on_accent` sets their
  text color on that fill, and `selected` draws the focus outline. `heading_font`
  is for tabs and group headings. `button_font` is for button labels and the other click targets (arrows, Reset). `mono_font`
  is for numbers, bindings and the `{n}` in `texts.confirm`. The rest of the
  countdown uses `font`. Each role falls back to `font`, which defaults to
  Bevy's default font. The stock look has a dark 560 px panel, no border,
  20 px gray text and 6 px between rows. The gold selection has a faint row
  fill at 6% opacity. By default `button_background` is `None` and `on_accent`
  is the stock selection color.
  `button` sets the secondary material for Back, clickable tabs and the small
  buttons. `button_primary` sets Apply and Keep. With `button_background` set,
  Apply and Keep use `on_accent` ink under a primary gradient as well as over a
  flat fill. Both roles use `button_pressed` unless the primary role supplies
  `button_primary_pressed`. Set `button_hover` and `button_primary_hover` for
  hover. Removing an override restores the caller's styling.
  Set `tab_padding`, `arrow_padding`, `reset_padding` and `row_padding` to pad tabs,
  value arrows, binding resets and value or binding rows. Use
  `button_node.padding` for the closing actions. The padding counts toward the
  hit area.
- **Depth and focus are opt-in.** A stock game writes nothing. On `ScreenStyle`
  and `DialogStyle`, `raised` dresses the panel. It and the button looks use
  `Raised` (back-to-front `shadows`, optional `fill` and `border` gradients and
  `radius`, all empty by default). Set `selection` to
  `Some(SelectionLook { raised, background, text })` for a surface and ink that
  persist on the active Settings tab and selected row, action or dialog answer
  through hover and press. `background` is the solid fill under the gradient.
  With a selection look, `focus_outline` draws a separate keyboard focus ring.
  On its own, `focus_outline` replaces the usual row highlight. The template
  tracks Bevy's `Pressed` on eligible buttons by pointer, clearing it on primary
  release, drag end or cancellation even elsewhere. Click still activates the
  button.
- **Motion.** Both styles' `motion` takes `Motion`. Durations default to zero.
  On `Time<Real>`, `quick` lifts a non-pickable visual child on hover or focus
  (`lift_px`) and sinks it on press (`press_px`). The hit target stays still.
  Over `standard` the dialog scrim fades in while the panel rises by `rise_px`
  and scales from `scale_from`. The panel itself never fades.
  `ReduceMotion::on()` (`setting || forced`, both initially false) finishes
  even active transitions instantly. `.reduce_motion_row(true)` adds the
  Display choice after VSync. Apply saves `display.reduce_motion` through
  `SetReduceMotion(bool)`. See `gt_hud` below for notices.
- **Tooltips.** `RowHelps::describe(RowId, RowHelp)` in a startup system gives a
  row a text, and each of its choices one. The screen then shows one box, by the
  resting pointer or beside the row the keys selected; a row without a text shows
  none. `rows_without_help` and `RowHelps::problems` let a game's test demand a
  text for every row. The look is `ScreenStyle`'s `tooltip_*`. See the crate's
  [README](crates/gt_settings/README.md#tooltips). `help.rs`, `placement.rs` and
  `dwell.rs` hold the logic, `plugin/tooltip/` draws: `tip_box.rs` the one box,
  `screen_rows.rs` the screen's rows and `nodes.rs` any node.
- **Tooltips on the game's own UI.** With `TooltipPlugin`, a `Tooltip { about,
  detail }` on any UI node gets the same box, for the pointer or for the node
  the game names in `TooltipSelection`; `TooltipsEnabled` switches these boxes
  off (the Settings screen's own stay). `TooltipKeepsClear` on a row of buttons
  keeps the box of each off its neighbours. The crate has no text and registers no
  row for the switch. See the crate's
  [README](crates/gt_settings/README.md#tooltips-on-any-ui-node).
- **Rows that need another row.** `RowConditions::enable_when(key, RowCondition
  { row, values, reason })` in a startup system greys the game row `key`, with
  the reason in it, while `row` shows none of `values`; its stored value stays.
  See the crate's
  [README](crates/gt_settings/README.md#rows-that-need-another-row).
  `condition.rs` holds the rules, `menu.rs` refuses the change.
- **What a preset means.** The crate stores the choice (by its label; `Auto` is
  always first, at index 0) and sends `PresetChanged`. In dataviz a named preset
  caps `gt_gpu`'s `QualityCeiling` and `Auto` lifts it.
- **Presets that carry row values.** `.graphics_preset_values(label, values)`,
  once per preset (`Auto` too), gives row keys (without `game.`) and stored
  values. The preset *governs* those keys:

  ```rust
  SettingsPlugin::<Action>::new("my-game")
      .graphics_presets(&["Low", "High"])
      .graphics_preset_values("Low", &[("bloom", "off"), ("shadows", "low")])
      .graphics_preset_values("High", &[("bloom", "on"), ("shadows", "high")])
  ```

  `Settings::game_value` returns the preset's value for a governed key and
  leaves the saved `game.<key>` line as it was, so a tuned preset reaches every
  player. Keys the current preset does not govern (a `clouds` row here) keep
  their saved value. Once any preset has values the crate adds a last preset,
  `Custom` (not translatable), which governs nothing. Changing a governed row,
  in the menu or with `SetGameValue`, takes over every value the preset holds,
  applies the change and moves to `Custom`; `PresetChanged` says so. The menu
  stages this until Apply and shows a preset's values as the Preset row moves.
  `build` panics on an unknown label, values for `Custom`, a game preset named
  `Custom`, a label or key given twice, and a key or value one line of the file
  cannot hold. Rows come later, so a preset value its row does not offer (the
  row shows its default) or a preset key without a row is warned about once,
  when the screen first opens.
- **Game choices.** With the `screen` feature, take `ResMut<GameRows>` in a
  startup system and call `register_game_row(GameRow { key, label, choices, default })`.
  Give each row a unique settings-file key without the `game.` prefix, nonblank
  labels and at least one `GameChoice { value, label }`. Choice values must be
  unique, survive a settings file round trip and include the default. Rows
  appear in registration order in the Game tab, which appears when there is
  at least one row. Set `ScreenTexts::game` to change the tab label. The screen
  shows the default when the stored value is absent or unrecognized. Apply
  sends `SetGameValue` for each changed choice and saves it under `game.<key>`.
  Read the saved choice through `Settings::game_value(key)`. Back and Esc
  discard pending choices. `register_graphics_row` takes the same rows, under
  the same checks, onto the Graphics tab below Preset; keys are unique across
  both kinds, and these rows bring no Game tab.
- **The first window.** Give it in `.defaults(..)` and pass `main`'s window
  through `startup_window`. With no settings file the first frame applies
  `.defaults()` over that base window's mode, size and vsync. `startup_window`
  reads the data folder's file only, not the one `--settings` names.

**What it needs**

- Bevy's `InputPlugin` (the `ButtonInput` resources) and the window and audio
  plugins of `DefaultPlugins`. The built-in screen also needs UI rendering (the
  `bevy_ui_render` feature, which the `3d` profile lacks) and a font (Bevy's
  `default_font`, or `ScreenStyle::font`).
- The screen's clicks are picking's. The crate adds no plugin for them: with
  `screen` on, `DefaultPlugins` has `DefaultPickingPlugins`, and its `UiPlugin`
  the UI picking backend. A game without `DefaultPlugins` adds `UiPlugin` and
  `DefaultPickingPlugins` itself (without them the screen takes keys only).
- Input focus comes the same way: with `screen` on, `DefaultPlugins` has
  `InputFocusPlugin` and `InputDispatchPlugin`. A game without them gets the
  same screen, which then takes no focus and reads every key.
- `bevy_audio`, so on Linux the build needs the ALSA development package and
  the game `libasound.so.2`.

**Behaviour**

- The file is `<data>/<game_id>/settings.txt` (`<data>` as for saves), one
  `key = value` per line, written only on a change. A missing file means the
  defaults, a bad entry is reset with a warning, and an unknown key is kept.
- Key names in the file are Bevy's `KeyCode` names (`KeyW`, `Space`, `F5`), and
  `Mouse:Left` and the like. F12 can never be bound: it quits the agent
  playtest.
- Only a fixed list of keys and mouse buttons can be bound
  ([keys.rs](crates/gt_settings/src/plugin/keys.rs)): no `NumpadAdd`,
  `CapsLock`, Super keys and the like. An action that defaults to another key
  panics when the plugin is built.
- Escape cannot be captured (it cancels the capture), so an action moved off Esc
  gets it back through Reset, not by pressing it.
- **Display changes need a confirm** within 10 s, or they revert. The confirm
  starts on Revert, and the new display is stored only on Keep (other changes
  made during the countdown are written at once, with the previous display).
  Sizes are physical pixels.
- On the screen: arrows, Tab and Shift+Tab, Enter, Delete (an action's default
  key), Esc and the mouse, none of them rebindable. The keys are `menu_keys`,
  the one scheme a game's own menus read too (`MenuKey`; `step` moves a cursor
  round a list). Changes take effect on
  Apply; volumes are heard at once, and Back puts back what was not applied.
- **The focus moved: `MenuMoved { kind: MenuMove }`**, for a cue or a flash of
  your own. `Step` is a key lighting another row (a dialog's other answer too),
  `Hover` the pointer moving onto another row or answer of a dialog or row of
  the settings screen, or onto a tab, a value's arrow, a Reset, a dialog's
  back or delete button or any game node that wears `Hoverable` (see below), `Tab` the
  settings screen showing another tab, `Confirm` Enter or a click that picked a row,
  answered yes or asked a question, `Back` Escape or a no. It is written by the
  screen's rows and tabs (keys and clicks; a changed value of the selected row
  writes nothing) and by the dialogs, only when the lit row, the lit answer or
  the tab really changed (a wrapping list moves, the end of a row of buttons
  does not). The top dialog handles dialog navigation and activation. Nothing
  here plays.
- **Opt-in widget cues via `WidgetMoved { widget, kind }`.** Run your reader in
  `Update` with `.after(WidgetSystems::Moved)` to receive the frame's cues.
  `Hover` fires once per pointer entry and carries the entered node, including
  an already lit row or answer. Inactive and covered widgets stay silent.
  Pause and the Settings screen it opens send cues for accepted input on
  their opening frame. Other menus begin on the following frame.
  Navigation and accepted activations carry the menu root. The Settings screen
  also sends `Confirm` for accepted Enter or clicks and `Back` for
  accepted Escape. Use this separate stream for your own sounds. The stock
  `MenuSoundPlugin` still reads the unchanged `MenuMoved` stream.
- **Hover: the pointer lights and ticks every clickable item.** Rows and
  answers that a cursor lights (a dialog's rows and its two answers, the
  settings screen's rows) move that cursor when the pointer *moves* onto them
  (`PointerMove`, not `PointerOver`: a menu drawn again under a resting pointer
  must not take the light from the keys), so one item per list stays lit. The
  items with no cursor (the screen's tabs, arrows and Resets, a dialog's
  back and delete buttons, and a game's own: add `Hoverable { owner, slot, live }` to the
  node; `owner` is the menu, `slot` which item, stable across redraws) are lit
  while `HoverItem::is_over(item)` says so: it is read each frame from picking's
  `HoverMap` (the topmost node only, so a layer above hides what is under it),
  and painted by the menu (`.after(HoverSystems::Track)`; a game paints its
  own). A move onto a new item writes one `Hover`; the pointer going on over it,
  or an item drawn again or appearing under a resting pointer, writes nothing.
  Hovering a tab moves no selection and shows no tab; an item that is lit
  already (the shown tab) is `live: false`: it neither lights nor ticks. The
  module is part of the `screen` feature (it needs picking). While the screen awaits a
  key, and while a dialog asks, nothing under it is lit or ticks.
- **A sound for every move: `MenuSoundPlugin`** (opt-in, added by the game; it
  needs `SettingsPlugin`). The crate cannot depend on the crate that makes the
  sounds, so the game inserts `MenuSounds { tick, confirm }` (handles to its own
  clips, made once its `Assets<AudioSource>` exist, in `Startup` say; `confirm`
  may be `None`, then Enter makes the tick too) and the plugin plays the tick for
  `Step`, `Hover`, `Tab` and `Back`, the confirm for `Confirm`. It plays on the
  volume channel `MenuSoundPlugin::on_channel(name)` names (default `effects`;
  one the game never declared follows master only), so the settings volumes
  apply. **There is no mute in the crate**: a master or channel volume of 0 plays
  nothing; a mute of the game's own gates `MenuSoundSystems` (`Update`). One cue
  at a time (a new one cuts the old), the last move of a frame wins, and nothing
  plays from before the plugin's first frame or without `MenuSounds`.
- The Controls tab appears when the game declares an action. The Controls and
  Game tabs, and a Graphics tab with rows of the game, cap the panel to the
  window's height. The tabs, Apply, Back and the
  note keep their room while the action groups and Reset all, or the game
  choices, scroll. Wheel or trackpad turns over the list move it, and keyboard
  navigation reveals the selected row. A list that fits keeps its natural
  height and spacing with no scroll gutter.
- **Whole rows.** With `ScreenStyle::whole_rows` (off by default), wheel and
  trackpad movement accumulates between stops. The list snaps to the nearest
  row top or the end. Navigation reveals the selected row with the smallest
  move. When a note or resize changes the layout, a fully visible selection
  stays visible unless the player scrolled away. The game sizes the rows,
  gaps and viewport so whole rows fit between the list column's actual top
  and bottom padding. Allow room there for the focus outline. Shadows do
  not affect the visibility check. Bevy shows the correction at the next layout.
- A click is the primary button (or a touch) pressed and released on the same
  part of a button (its text, or its bare area), and acts on the release. The
  screen blocks the pointer from what is behind it.
- **It covers the window, so it holds the keys.** Opening puts `InputFocus` on
  its root; closing (whatever despawns the root) gives it back to the earlier
  entity if that still exists, and clears it otherwise. It moves the focus only
  when that focus is its own to move: held by the root or a node under it, or by
  nobody (none, the window, a despawned entity). A focus another live entity took
  meanwhile, a dialog opened above the screen, stays with it. A press inside
  keeps it (the root has `TabIndex(-1)`), and a focus left to nobody while it is
  open is taken back.
- A layer of yours over the screen takes the keys by taking `InputFocus`; the
  screen ignores them until the focus is given back or that entity is gone.
  Whatever takes the focus while the screen is open owns the keys, a node under
  the screen's root as much as a layer over it.
- Keys stop at the screen: `FocusedInput<KeyboardInput>` observers on the window
  (Bevy's Tab navigation among them) hear none while it is open. An observer
  added to the whole app (`add_observer`) still hears them: have it check
  `SettingsOpen`.
- Pointer presses, releases, clicks, drags and wheel turns stop at the root as
  they bubble up, so a game watching the window for them never acts on one made
  inside the screen.
- **Dialogs** (`DialogPlugin`, feature `screen`; none exists until a game spawns
  one). Spawn a `Dialog` (title, hint, `rows` of `DialogRow`, `direction`,
  `delete_button`) to open it and despawn it to close it. Its `DialogCursor`
  comes with it (insert a `DialogCursor::at(row)` to start on another row), and
  your own markers go on the same entity. A row with `confirm`
  asks its `Question` before it is picked, one with `delete` on Delete; while a
  question is asked the list holds still and Left and Right choose the answer.
  The left answer is lit first: yes by default, so a second Enter says yes, or no
  with `DialogStyle::answers` set to `AnswerOrder::NoFirst`.
  The keys are `menu_keys`: Up and Down step round a column, Left and Right (and
  Up and Down) go along a row of buttons and never wrap, Enter picks, Escape says
  `Back`. The pointer: moving over a row lights it, a primary click picks it and
  the answer and delete buttons answer and ask. With a word in
  `DialogStyle::back_button` a button stands left of Delete, also when nothing can
  be deleted, and a click on it says `Back` as Escape does. **Delete on the lit
  row.** The stock Delete stands below the list (`DialogStyle::delete_place`,
  `DeletePlace::BelowRows`), and a mouse on its way there crosses the rows in
  between and lights them, so it often deletes the wrong row: a long list wants
  `DeletePlace::OnLitRow`. Then every row with a `delete` question, a disabled one
  too, has a small Delete with the dialog's `delete_button` word at its right end,
  seen only while its row is lit and no question is asked; its room is kept while
  it is hidden, so no text moves with the light. Moving onto it keeps its row lit,
  and a click on it asks that row's question (`DialogInput::DeleteRow`) and picks
  nothing. It has the buttons' look, hover, press and cues, in `row_button` (8 by
  2 px padding, a 1 px border, centred in the row's height) with its word in
  `row_button_size` (14 px): 23 px high at UI scale 1, so it fits the stock
  32 px row and a 38 px one with a focus ring around the row. The row's
  `column_gap` parts it from the text. The detail stands in a node that gives way
  to it and cuts off a detail wider than the room the row has left, in a flat row
  and in one lifted by a `selection` or a moving `motion` alike (the lifted face
  of a row with a Delete may shrink below its words); a panel without a set width
  first widens for the detail, as far as its `max_width` allows. `detail_linebreak` (`NoWrap` by
  default) lets a detail wrap instead, and a `name` node with `flex_shrink: 0.0`
  keeps the names lined up. No Delete stands below the list then, and with no
  `back_button` the row of buttons below is drawn only while a question is asked.
  In a dialog of direction `Row` each entry carries its button after its words.
  `DialogDelete::row` tells the buttons apart (`None`: below the list). A double click acts
  once: when its first half changed what stands under the pointer (a question's
  answers, a dialog that opened over this one), the second half does nothing, and
  neither does a third click. That holds for clicks at most picking's
  `PickingSettings::multi_click_interval` and 10 logical pixels apart, from the
  release of one to the press of the next: the press decides, however long it is held
  and wherever it is let go. A `PointerClick` that code triggers without a
  `PointerPress` always acts. A primary press is judged on the row or button it
  lands on and goes no further: one on a row's Delete never reaches the row, nor
  an observer of presses above it. Keys, clicks
  elsewhere and fast clicks on a row that still stands act at once; a row that was
  drawn again, as after a change of the `Dialog`, counts as a new one. Two
  neighbouring rows can be nearer than those 10 pixels (the stock gap is 4): of quick
  clicks on the edge of one and then of the other, the second does nothing. The
  distance is meant for a mouse: two taps of a finger often land further apart, and
  then both act. **Only the
  dialog with the highest `DialogStyle::z` takes input.** The crate reads the keys
  and clears none; **gate `DialogSystems::Keys`** with a condition taken before `Update`
  (`configure_sets(Update, DialogSystems::Keys.run_if(gt_hud::keys_on_world()))`),
  never with `SettingsOpen`, so the Escape that closes the settings screen does
  not reach the dialog under it. What was chosen comes as `DialogChosen { dialog,
  choice }`, in input order (a pointer input of a frame before its keys): act on
  it `.after(DialogSystems::Input).before(DialogSystems::Draw)`, so the rows you
  change are drawn and the cursor fitted in the same frame.
  **The style.** Insert `DialogDefaults(style)` before spawning dialogs.
  A `DialogStyle` supplied on the entity takes precedence over that resource.
  The private `ImplicitDialogStyle` marker resolves the required style when the
  dialog has none of its own. Its add hook copies `DialogDefaults` into the
  component before `Add` and `Insert` observers run for `Dialog` or `DialogStyle`,
  unless an earlier `Dialog` add hook of the game's own changes `mono_font` first
  (a known limit, see `todo-issues.md`; set fonts in `DialogDefaults` instead).
  `DialogDefaults` starts with `DialogStyle::default()`. The stock look has a
  transparent backdrop, a dark panel at least 320 px wide with a 1 px border,
  and transparent idle rows and buttons. The title, hint, rows and buttons use
  Bevy's default font at 26, 16, 20 and 20 px. The lit fill is gold at 6%
  opacity. `lit_text` is `None`, so the usual text colors stay.
  For a raised dialog panel, set `DialogDefaults` with `DialogStyle::raised`.
  Set `selection` for enabled selected rows and answers, and use the `row` and
  `button` nodes' padding for their hit areas.
  **The drawing**, all from the `DialogStyle` on the dialog's entity: the root
  covers the window at `z` in the `backdrop`; in it the `DialogPanel` (`panel`,
  `panel_border`, `panel_background`) holds the `DialogTitle` (`title`; the
  question's text while one is asked), the hint as a `DialogHint` (`hint`; the
  question's while asking; under the title if `hint_under_title`, else under the
  list; none when empty), the list (`list`, running the way `direction` says) of
  one `DialogRowNode` per row (`row`, `row_border`, `row_background`; the name in
  `row_text`, with `name` the name in that node and the detail after it, wrapped
  as `detail_linebreak` says; `dim` for a disabled row; with `OnLitRow` the
  row's `DialogDelete`), and the buttons (`buttons`, `button`,
  `button_border`, `button_background`, `button_text`): the question's two
  `DialogAnswer`s while one is asked, else a `DialogBack` with the style's
  `back_button` word, and with `BelowRows` a `DialogDelete` with the dialog's
  `delete_button` word while a row has a `delete` question; no button row for a
  dialog with none of them. `heading_font` sets the title and `button_font` sets the answers, Back and
  Delete. Both fall back to `font`. `name` defaults to `None`, so
  only the row name shows. When a row shows detail, `mono_font` sets its ASCII
  digits and falls back to `font`. The labels let the pointer through. The tree
  is rebuilt when the `Dialog`, the question asked or a layout-affecting style
  field changes. Material swaps repaint the live nodes and restore caller
  chrome as overrides are removed. Use `button_raised` for idle buttons,
  `button_lit` for lit ones and `button_pressed` for held answers, Back or Delete.
  While a question is open only the focused answer gets the outline.
  The lit row and buttons use `lit_background`. If set, `lit_text` colors lit
  enabled rows and lit buttons, including the row detail.
  While `SettingsOpen` exists the panel is `Hidden` (in `PostUpdate`, so in the
  frame the screen opens and also for a dialog built under it) and the backdrop
  stays. The markers are for your trace and tests.
  **A list longer than its window.** With a node in `DialogStyle::viewport` (`None`
  by default) the list of a `Column` dialog scrolls in that node by whole rows, on
  the code and the sizing rules of the settings screen's `whole_rows`; title, hint
  and buttons stay. Give the node a height, or bound the panel. It takes the place
  of the list's `margin`; room for a focus outline is the list's `padding`. The lit
  row is brought into view after a key or a click, when the `Dialog`, the question
  or the viewport's size changes, also if the player had scrolled away from it, and
  never by hovering. As in Settings, Bevy shows the new offset at the next layout.
  The scrolling node wears `DialogViewport { dialog }`: for a "more below" sign of
  your own, read its `ComputedNode` after `UiSystems::Layout`. Rows lie below while
  `content_size().y - size().y - scroll_position.y` is more than one physical pixel
  (Bevy floors the position). The node is a new entity after each rebuild, so put
  the sign back on `Added<DialogViewport>`, outside the node, or it scrolls along.
- **The crate owns every sound's volume**: `BaseVolume` x master x the sound's
  `VolumeChannel` replaces `PlaybackSettings::volume` and `GlobalVolume`. Fade
  by writing `BaseVolume`, not the sink.
- The exception is a sound marked `ManualVolume`, which the game drives itself
  with `Settings::gain(channel)`. It starts at `PlaybackSettings::volume` x
  `GlobalVolume`, so set its start volume at spawn.
- Removing `ManualVolume`, `VolumeChannel` or `BaseVolume` from a playing sound
  takes effect at the next settings change.

### `gt_collision`: solids, separation, what is near, pillars and a walker

| | |
|---|---|
| Plugin | `CollisionPlugin { solid_cell, unit_cell, separation, show }`: `new()`, `from_args(args)` |
| Components | `Solid(Shape)`, `Unit { radius, weight }` (`Unit::new(radius)`), `Separation` |
| Read | `SolidIndex` (`push_out`, `in_rect`, `near`), `UnitIndex` (`near`, `in_rect`), `CollisionStats { solids, units, pair_tests, max_overlap }` |
| Receive | `SolidsChanged { min, max }` |
| Hooks | The `CollisionSystems` set (`PreUpdate`) |
| Also | `Shape`, `Footprint` (`distance`, `push_out`, `bounds`), `SeparationRules { strength, max_speed }` |
| Feature | `gizmos` (off by default): the overlay |
| Flags | `--show-collision` |
| Pillars | `Pillars(&'static [Pillar])` component (`posed(transform)`), `posed_pillars(colliders)`, `Pillar { x, z, radius, bottom, top }` (`centered(radius, height)`, `xz()`), `Upright { radius, height }` |
| Pillar queries | `PillarRules { step }`: `push_out`, `fence_out`, `support`, `support_height`, `climb_top`, `fits`, `obstruction`, `ceiling` |
| Walker (no plugin) | Component `Walker`, `WalkerRules`, `WalkIntent`, `WalkLimits`, `Surroundings`; the game calls `Walker::step` once a frame. Also `Walked`, `Roll`, `RollRules`, `RollDirection`, `KeyState`, `Posture`, `Gait`, `WalkAction`, `JumpPose`, `Walker::hold`; `WalkerRules::scaled`, `RollClock`, `RollStep` |
| Triangles (feature `sweep`, off by default) | `SolidMesh` (`new`, `floor`, `is_clear`, `step`, `step_in_air`, `over`, `ball_way`), `SolidMeshError`, `BodySize`, `StepLimits` and `OverLimits` (`scaled`), `Stepped`, `Flown`, `Support`, `Over` |
| Crawling on triangles (feature `sweep`) | `Prone<N>` (`fit`, `crawl`, `middle`, `posts`, `ends`, `pitch_and_lift`), `CrawlRules::scaled`, `CrawlSurface` |
| Streamed triangles (feature `sweep`) | `TiledMesh::new(side, border, lookup)` (`floor`, `is_clear`, `step`, `step_in_air`, also a `CrawlSurface`), `TileStatus`, `SolidMesh::ball_way_among` |

The optional `sweep` feature adds `parry3d` and needs no plugin. Build a
`SolidMesh` once from two-sided triangles in the game's units, metres unless it
scales them (below). Its tree serves
every query. Find a floor with `floor` and check headroom and walls with
`is_clear`. Pass the feet and the (x, z) displacement to `step`.
It sweeps an upright capsule in pieces of at most half its radius, slides
along walls and stops before a drop or a slope beyond `StepLimits`. For a
camera, `ball_way` gives the clear fraction of the way from one point to
another, up to 1.

**Streaming collision tiles.** For a square grid on (x, z), build one
`SolidMesh` per loaded tile in the same world coordinates. Include all
triangles within `border` units of the tile, including the corners. Quantize
shared vertices on a common grid. The grid lines fall at multiples of
`side` from zero. For example, with 32-unit tiles and a 2-unit border,
a capsule of radius 0.9 can travel 1 unit in a piece. The extra 0.1 is
for casts and tread probes. Leave at least 0.1 units of travel.

Borrow the meshes for a frame with `TiledMesh::new(side, border, lookup)`.
For each world position return `TileStatus::Ready(&mesh)`, `Loading` or
`Failed`. Reserve `Outside` for space known to be empty **including its
border**. Create a tile even when its only triangles come from a neighbor.
Otherwise a capsule just outside the map can reach through the last wall.
A failed replacement can keep returning the old mesh until the game retires
it. Swap tiles between queries. The caller owns the loader, retry order
and retention.

Use a capsule whose height covers both round ends. Keep the accepted feet
even on a blocked walk. A step down beside a leaning wall can push the
body farther than the border covers. That stops the step even when all
tiles are resident. Allow a wider border or take shorter steps there.
Turns along walls and diagonal crossings check the tiles on the route.
An airborne body reaching unavailable terrain loses its horizontal speed
but continues vertically if safe. A fall continues in empty space. When
slopes push it across several narrow tiles, the query checks the intervening
cells along the deflection. Only a push beyond the available overlap needs
a shorter flight interval. Use the landing's `seconds_left`
as below. Break very long trips into frames. Queries allow up to 4096
pieces and flights last at most one second per call.

On `None` keep the last safe state. Wait for a loading tile, recover from
a failed one, and check dimensions and step size before repeating the
same failed call. A room that replaces part of a tile must share enough
geometry at its boundary to cover each step. The grid traversal cannot
discover an arbitrary thin region inside a single tile.

For the camera, pass the resident meshes that can obstruct the view to
`SolidMesh::ball_way_among(meshes, from, to, radius)`. It returns the first
hit even if two tiles contain the same wall. Split the sight line where
a room replaces the exterior and supply only the applicable meshes for
each part. Only the supplied meshes obstruct a camera.

**Crawling on triangles.** Fit a row of short upright capsules along the body
with `Prone::<13>::fit(&mesh, feet, forward, rules)`. The middle stays at the
feet of the movement controller. Supply a unit direction on (x, z). The
front and rear distances in `CrawlRules` go to the last capsule centers.
Each end extends one more radius. Choose an odd number of supports so that
the gap between centers on each half is at most half the radius. Check
`rules.is_valid_for(13)` at setup to catch invalid dimensions or spacing
separately from a refusal by the ground.

Keep the fitted body across frames. Pass the horizontal displacement to
`body.crawl(&mesh, displacement)` and use the returned `Stepped::feet` even
on a blocked slide. Use `body.pitch_and_lift()` for the pose. Try a turn in
small increments by fitting again at `body.middle()`. Keep the old body
when the new heading has no room. A game with tiles, doors or people can
implement `CrawlSurface` with its existing `step` and `is_clear` queries.
The game supplies its turn rate, controls, animation and clearance to stand.

**Jumping and falling.** While `Support` is `Floor`, walk with `step`. A jump is
a `velocity` with an upward part: call `step_in_air` with it, gravity and the
frame's seconds, keep the `Flown`'s `feet` and `velocity` for the next call, and
walk again at `Floor`: in the landing frame, walk the `seconds_left` too (`step`
with the level velocity times them). A body that gets stuck between faces no
more than 0.012 units over floor it can stand on is down on it too, and the first
`step` that leads off the faces draws its feet down. The body keeps the level speed unless a face
takes it, so set it each frame to steer in the air; a face beyond the limit
pushes it aside and bears no weight, so it falls as fast along a steep slope as
beside it, steered into or not, and that push is level speed it did not have. No
face adds to the upward speed. It refuses `StepLimits` below 45 degrees. Two
faces that close in are followed along the line where they meet. `Wedged` is
rest, the level speed gone too, between faces that lean against each other and
cannot be stood on: let the body jump from it. Leave the call out while the game
is paused: 0 seconds answer `Air`, also on floor. `step` never leaves a drop
beyond its limits; a jump does.

**Climbing over a rail or onto a ledge.** Ask `over` once, when the player wants
it, with the reach as a vector on (x, z). `Over { start, top, landing }` says
where the climb begins, how high the feet must come and where the body stands
after it: behind a thing no thicker than `OverLimits::thickest_m`, else up on it.
It only looks: walk the body to `start` with `step`, bend it there to
`OverLimits::bent_m`, raise it to the height of `top`, take it level over
`landing` and down, or drop it behind with `step_in_air`. Only that way is known
to be free: a body that rises unbent may meet a roof, and a straight line from
the feet to the landing was not asked about. `start` is close before the thing,
but farther off where a leaning face, a kerb or a ditch keeps the feet from it.
The way leads straight at the face it met, at most 45 degrees off the asked one.
Ground behind that is higher than `lowest_m` counts as the thing itself. Heights
count from the feet that asked, also where `start` lies lower. A gap before the
thing is crossed too, however deep: look for it first if your game forbids that.
Give up when a walk of short steps does not reach `start`. It asks the mesh about
100 times for a way it finds. A refusal takes from a few hundred to about 3,000
(reckoned, not timed), so not every frame.

**Another unit than metres.** State the rules in metres and scale them once,
where the game builds them: `WalkerRules::default().scaled(3.0)` (lengths,
speeds, accelerations and gravity; times stay) and `StepLimits::scaled(3.0)`.
A `BodySize` takes its radius and height from a scaled posture body, or is
scaled by `BodySize::scaled`.

**Crouching and rolling.** Stand up only where `is_clear` is true of the
standing body. For a roll, start a `RollClock::default()`; each frame call
`read_key` then `advance`, pass the `RollStep`'s `metres` along the roll's way
to `step` with the rolling body, and end it when the step is `blocked` or the
clock is `finished`. `clip_share` poses the clip. A `BodySize` is a capsule,
so its radius is at most half its height: `WalkerRules::rolling`, wider than it
is high, is a body for pillars only.

The other models are `Solid` and `Unit`, flat and indexed, for many units,
and [pillars](#pillars), with heights, for a walking hero, which the
[walker](#walker) moves. Down to **Pillars**, this section is about the first.

**The ground**

- Everything is flat on (x, z): the crate's `Vec2` is (x, z), in metres. `Solid`
  and `Unit` ignore heights, so a solid blocks at any height.
- A solid's yaw is its entity's rotation about Y. Positive turns
  counter-clockwise seen from +Y, as `Quat::from_rotation_y` does: local +x
  goes to `(cos θ, -sin θ)` on (x, z). Scale is ignored.
- The index has no bounds; keeping units on the map is the game's. A unit with a
  position that is not finite, or a radius that is not above 0 or is above
  100 m, is skipped with one warning. So is a solid with a pose that is not
  finite, or a size that is negative, not finite or above 1,000 m.

**Timing**

- The systems read each `GlobalTransform` as the last frame left it, so `Update`
  sees indices and separations that match the positions it moves from. A solid
  spawned in `Update` is indexed the next frame; one despawned there may still
  be returned, with its stale `Entity`, until the set runs again.
- The set runs in every state, loading included, so solids are indexed before
  the game is ready. To pause:
  `app.configure_sets(PreUpdate, CollisionSystems.run_if(...))`.
  Indices, separations and stats then keep their last values, so hold your
  movement too.
- Removals and despawns are seen through an `On<Remove<Solid>>` observer (not
  `RemovedComponents`, which forgets after two frames), so a held set loses
  none: they queue up until it runs again.

**What the game does**

- **Moves the units**, after the set (`Update` is). `Separation` is this frame's
  push in metres. Cut the step into pieces of at most half the radius, so that a
  fast unit cannot cross a thin wall (the 1 cm floor keeps a radius of 0, which
  the crate skips, from looping almost for ever):

  ```rust
  let step = dir * speed * dt + separation.0;
  let pieces = (step.length() / (unit.radius / 2.0).max(0.01)).ceil().max(1.0);
  for _ in 0..pieces as u32 {
      let mut next = position + step / pieces;
      if walk_grid_blocks(next) && !walk_grid_blocks(position) {
          next = position; // or slide along it
      }
      position = solids.push_out(next, unit.radius);
  }
  ```

  Refuse only a piece that *enters* a blocked cell, and always push out. A unit
  can already be in one (a building placed on it, or the blocked cells along a
  wall) and must still be able to leave.

- **Fills its walk grid.** A cell is blocked when a footprint's
  `distance(cell_center.to_array()) < cell_size * SQRT_2 / 2` (`Footprint` takes
  `[f32; 2]`, not `Vec2`). The first fill is the
  game's, while loading: walk the map in tiles, one `in_rect` list per tile.
  Ask for the tile grown by a cell, as a solid just outside it can still block
  an edge cell.
- **Keeps the grid current.** On `SolidsChanged`, grow each rectangle by one
  grid cell first, then merge the ones that meet, never one box over far-apart
  ones, and re-fill there. Read the message in every frame the set runs: Bevy
  drops it after two.

**Behaviour**

- Separation is soft: units may overlap for a few frames. It keeps units apart,
  not out of solids (that is `push_out`'s), and is zero while time is paused.
- Of two units the heavier moves less; `Unit::new` weighs the radius squared.
- Separation uses `par_iter`: it takes Bevy's `multi_threaded` feature in the
  game to use more than one core.
- **The overlay** (`--show-collision`, or `show`) draws the indexed footprints
  in orange and the unit discs in cyan, flat, 5 cm above each entity's origin,
  so sloped ground can hide parts of it. It needs the `gizmos` feature, and
  Bevy's gizmo plugins with their rendering (`bevy_gizmos_render`, part of the
  `3d` profile). Without the feature, `show` only logs a warning. Its tests run
  with `cargo test -p gt_collision --features gizmos`.

#### Pillars

**The model**

- A solid is a slice of upright discs, `Pillars`, each with a `bottom` and a
  `top`, posed by the entity's `GlobalTransform`: the axis goes through the
  whole transform, the radius is scaled by x, the band by y. Tilt moves the axes
  but is not folded into the band, so keep tilted solids upright or small.
- A body is an `Upright` cylinder standing on its feet. A top within `step` of
  the feet is walked over and stood on; a bottom at or above the head is passed
  under. `fence_out` holds at any height, except for a body that fits under.
- `Vec2` is (x, z), `feet` a height; `fits`, `obstruction` and `ceiling` take
  the feet as a `Vec3`. `ceiling` returns how high the feet may rise, not the
  pillar's bottom. `climb_top` takes `toward` as a unit vector and counts what
  lies within about 45° of it.

**No plugin and no system**

Pillars are not indexed, and `CollisionPlugin` is not needed. A query visits the
pillars it is given, in that order (the push is a fold, so another order can end
elsewhere). So the game chooses them with its own markers (a fence marker for
`fence_out`, a weight for things that give way), and streamed solids need
nothing from the crate: no index has to catch up with one that comes or goes.
Posing reads the `GlobalTransform`, so a solid just spawned is at the identity
until propagation unless it is spawned with one. The cost is proportional to
what is passed.

**What the game does**: it hands each query the pillars it wants checked, as
above. For a walking hero it steps a [`Walker`](#walker). For any other mover (a
creature, a vehicle) it moves the body itself; cut the step into pieces of at
most half the radius, so that a long frame cannot cross a thin pillar. Here
`open` and `fences` are queries of `(&Pillars, &GlobalTransform)`, without and
with the game's fence marker:

```rust
let step = velocity * dt; // on (x, z)
let pieces = (step.length() / (body.radius * 0.5)).ceil().max(1.0) as u32;
let mut clear = from;
let mut probe = from;
for _ in 0..pieces {
    probe = clear + step / pieces as f32;
    let pushed = rules.push_out(probe, feet, body, posed_pillars(&open));
    let pushed = rules.fence_out(pushed, feet, body, posed_pillars(&fences));
    if !ground_allows(clear, pushed) {
        break; // the game's own ground checks: slope, water, the map's edge
    }
    clear = pushed;
}
// What the feet are on now: the ground, or a top within a step of it.
let floor = ground_height(clear);
let floor = rules
    .support_height(clear, feet, body.radius, posed_pillars(&open))
    .map_or(floor, |top| top.max(floor));
// Pressing on against something: climb toward its top.
let climb = rules.climb_top(probe, feet, body, step.normalize_or_zero(), posed_pillars(&open));
// Before rising (a step up, a jump, a climb): the highest the feet may go.
let ceiling = rules.ceiling(
    vec3(clear.x, feet, clear.y),
    body,
    posed_pillars(&open).chain(posed_pillars(&fences)),
);
```

#### Walker

One upright body that walks, runs, crouches, crawls, jumps, rolls and climbs
over the pillars: `Walker` is its component, `WalkerRules` its numbers,
`WalkIntent` what it is asked this frame, `Walker::step` the call.

**The model**

- Three postures, each with its own `Upright` in `WalkerRules` (all of one
  radius): standing, crouching and prone. A posture that does not fit where the
  body stands falls back to the highest lower one that does; with none that fits,
  a lower request is taken and a taller one refused, and the solver separates the
  body. The fit is asked every frame, so a solid that streams in over a body that
  holds still lowers it.
- A pace per posture (`walk`, `run`, `crouch`, `crawl`), scaled by
  `WalkLimits::speed_scale`; a limp leaves `limp_pace` of the walk and the crouch
  and allows no run, jump or roll. The velocity is steered to the asked one with
  `acceleration`, or `braking` while slowing or reversing, and the body turns to
  face it at `turn_rate`.
- The step is cut into pieces of at most half the radius; each is pushed out of
  the blocking pillars, held by the fences and checked against deep water
  (`wade_depth`, or `crawl_wade_depth` lying down; deeper water may be left).
  The feet then stand on the ground or on a pillar top within a step, climb a
  pillar the body presses against (`climb`), and rise no higher than the
  lowest ceiling. A drop of up to `snap_down` is followed while walking, a
  deeper one fallen. A jump leaves at `jump` and may not rise into a roof.
- A roll sweeps the `rolling` body, wider than a standing one. A tap tumbles a
  third of `RollRules::speed * clip_seconds`; holding the key past `tap_window`
  stretches it up to the whole of it over `full_hold_seconds`. It steers at
  `steer_rate` toward the asked direction and ends at its first blocked
  piece. A game that moves its body itself runs the same roll with a
  `RollClock`: each step `read_key`, then `advance`, then move by the `RollStep`'s
  metres, sweeping them, until it is `finished` or something stands in the way.
  `WalkerRules::scaled` gives the rules in other units than metres.

**No plugin and no system**

Spawn a body that starts on the ground as `Walker { grounded: true, ..default() }`:
`Walker::default()` is airborne, so its first step would land it with
`JumpPose::Landing { age: 0.0 }` and a landing thud.

The game builds a `WalkIntent`, the `Surroundings` from its ground and its pillar
query with a fence marker, and calls `step` from its own system. `Walked` says
what the step did. Keep what is asked and what stops the body in the game:
input, the camera's heading, the order, effort, and which solids block.

```rust
fn move_hero(
    time: Res<Time>, keys: Res<ButtonInput<KeyCode>>, ground: Res<MyGround>,
    solids: Query<(&Pillars, &GlobalTransform, Has<Fence>)>,
    mut hero: Single<(&mut Walker, &mut Transform), With<Hero>>,
) {
    let pillars: Vec<(Pillar, bool)> = solids.iter()
        .flat_map(|(p, pose, fence)| p.posed(pose).map(move |pillar| (pillar, fence)))
        .collect();
    let height = |at: Vec2| ground.point(at); // clamped to the map, at its height
    let depth = |at: Vec2| ground.water(at);
    let around = Surroundings { ground: &height, water_depth: &depth, pillars: &pillars };
    let intent = WalkIntent { direction: wasd_on_camera(&keys), run: .., jump: .., ..default() };
    let (walker, transform) = &mut *hero;
    walker.step(&WalkerRules::default(), transform, &intent, WalkLimits::default(), &around, time.delta_secs());
}
```

- `pillars` is one slice in the game's order, each marked `true` for a fence;
  leave out what the body walks through (a solid light enough to give way). The
  order matters: a push is a fold over it.
- `ground` is where the body stands at (x, z), inside the world's edges, at the
  ground's height; `water_depth` is 0 on dry land.
- While the game holds the body (a cut scene, a death) it calls
  `walker.hold(keep_gait)` instead of `step`.

**Hooks for animation and sound**

The game reads the component after its system that calls `step`; nothing is
sent.

| Field | What it says |
|---|---|
| `gait` | The clip: idle, walk, run, crouch idle and walk, crawl, prone, climb, jump. `gait as u32` is stable |
| `posture` | Standing, crouching or prone, also while still or airborne |
| `action` | Who owns the step: free, a takeoff, airborne, a roll, the game's own `Busy`, `Overridden` (held) |
| `jump_pose` | Rising, falling, `Landing { age }` for `landing_seconds` |
| `roll` | `pose` (which roll clip), `clip_time()` (where in it), `direction` |
| `planar_velocity`, `vertical_speed`, `grounded` | The accepted motion |
| `Transform` | The root, moved |

A model faces +Z at rest and has its origin at the soles. Footsteps come from
`gait` and distance, a landing thud from `jump_pose` turning
`Landing { age: 0.0 }`, a roll's sound from `Walked::Rolled { started: true }`.

**Orders.** Put the next waypoint of a click order in `intent.waypoint`, so that
a long frame does not carry the body past it. After `Walked::Stepped { at, moved,
planned }` call `gt_path`'s `WaypointOrder::track_progress(at, moved, planned,
dt, Turning::InPlace)`; cancel the order on `Walked::Rolled { started: true }`.

**The game's own action.** `WalkAction::Busy` is the game's: set it after a step
that left the body grounded (reaching for an item). The next `step` replaces it,
but the game ends it before then when any of these holds, so that a refused press
does not keep a pickup:

- the body was not grounded before the step;
- its posture is not standing;
- `intent.direction` is not zero, even if a wall stops the body;
- `intent.jump` is pressed, even if the jump is refused (crouching, limping);
- `intent.roll` is pressed, even if the roll is refused.

**Defaults.** `WalkerRules::default()` is a 1.8 m person: 0.35 m radius, walk
1.8, run 4.5, crouch 1.0 and crawl 0.7 m/s, a step of 0.4 m. Every number is a
field.

### `gt_path`: the walk grid and group orders, and one mover's trip

| | |
|---|---|
| Plugin | `PathPlugin::new(low, size)`: grid origin (x, z) and side in metres; fields `cell` (1 m), `max_radius` (3 m), `max_tasks` (automatic), `limits` (`Limits`: `snap_radius` 64 m, `max_expansions` 2,000,000, `heuristic_weight` 1.5, `gap` 0.2 m), `held_back_s` (10 s; `f32::INFINITY` is off) |
| Resources | `NavGrid` (derefs to `Grid`, initially `OPEN`); `NavStats` (`queued`, `running`, `planned`, `fields`, `field_bytes`, `last_plan_ms`, `steer_ms`) |
| Components | Game adds `NavAgent { radius }` and a transform (position read from `GlobalTransform`); plugin owns `NavOrder` (`target()`, `goal()`, `slot()`, `path()`, `field()`; remove it to stop the unit) and `NavDirection` |
| Send | `MoveOrder { units: Vec<Entity>, to: Vec2 }` |
| Receive | `Arrived { unit, held_back }`, `PathFailed { unit }` |
| Set | `PathSystems` in `Update` |
| Trip (no plugin) | `TripRules { cell, margin, wide_margin, max_cells }` with `find(from, to, reach, fill)`; `Reach` (`Goal`, `Nearest`); `TripGrid` (`low`, `high`, `cell_size`, `size`, `center`, `mark_each`, `block_near`, `block_disc`); world (x, z) as `[f32; 2]` |
| Waypoint order (no plugin) | component `WaypointOrder` (the game adds and drives it): `new`, `rules`, `give`, `append`, `hold`, `release`, `is_held`, `wants_replan`, `replace_leg`, `steer`, `track_progress`, `cancel`, `target`, `remaining`, `has_waypoints`, `waypoints`, `waypoint_slice`, `stops`, `runs`, `backing_off`; `WaypointRules`, `Turning` (`InPlace`, `Reversing`) |
| Route line (no plugin) | `RouteLine` (`refresh`, `line`, `from`), `RouteRules { step, max_steps, lift }` (2 m, 64, 0.08 m), `leg_points`, `drape`; world (x, z) as `[f32; 2]`, points as `[x, y, z]` |
| Flags | none |

- **Fill the grid** with one cost closure combining slope and solids, even on
  the initial fill. Use `BLOCKED` (0) when a solid footprint touches the cell:
  `distance(center) < cell * SQRT_2 / 2`. Otherwise use `OPEN` (1) or 2–255
  for slower ground. Do not inflate footprints by the unit radius: the grid
  already accounts for clearance. Grow each changed rectangle by one cell
  before calling `NavGrid::fill`. Run the fill and `MoveOrder` senders
  `.before(PathSystems)`, and the movement system `.after(PathSystems)`.
- **Move the units** using `NavDirection(pub Vec2)` as (world x, world z).
  Its length is at most 1 and decreases for braking, so multiply by speed and
  frame time without normalizing it. Add separation if available and cut the
  resulting step into pieces of at most half the unit's radius. Refuse only a
  step that enters a `BLOCKED` cell from a passable one (use `cost_at`, not
  the radius-based clearance check); a unit already in a blocked cell may
  move. Always apply the push out of solids, even after a refused step.
  The motor must tolerate accumulated f32 rounding on a line grazing a
  blocked corner.
- **Planning** runs on Bevy's `AsyncComputeTaskPool` (enable
  `bevy/multi_threaded` in the game). The automatic `max_tasks` leaves one
  thread free for other work, with at least one task allowed; more orders
  wait. Units steer towards the click while the initial plan is pending.
  A newer order supersedes an older one. The weighted A* path (weight 1.5
  by default; use 1.0 for the cheapest path) defines the corridor for a
  shared flow field. Straight-line steering shortcuts can cross slow cells
  even when the field prefers a cheaper detour.
- **Steering** heads straight for the slot once the unit sees it from within
  the spread (and a cell). Slots are spread in sight of the goal's centre, so
  such a unit that sees the centre but not its slot heads for the
  farthest point it sees on the line from the centre to the slot, not for the
  centre, where a crowd would keep it. `Field::target` gives the point a unit
  heads for, for a diagnosis.
- **Changed ground** refreshes live orders whose fields touch the changed
  rectangles, including when a building is removed or covers a slot.
  Units keep their old fields and slots until a replacement lands. A plan
  made from an older snapshot is applied, then refreshed if it touches a
  change since it started. A lost unit, or one whose cell has no field
  distance, requests a one-unit replan at most once per second of virtual
  time while `PathSystems` runs. A unit off the map waits until it is back on.
- **Slots survive replans:** a unit keeps its slot while it still fits there
  and the goal's centre sees it within `snap_radius`. The others get new
  spots, clear of every slot a unit of the order still holds, as far as there
  is room. An arrived unit holds none, so a new slot may be where it stands.
  The order keeps the group's `target()`.
- **Radius** above `max_radius` counts as `max_radius` for planning, braking
  and arrival. Changing a unit's size class mid-order is not replanned: send
  a new order.
- **Goals** inside a solid snap to the nearest passable cell within
  `snap_radius`; if none exists, affected units report `PathFailed`.
  An unreachable goal (or a search that hits its expansion cap) sends units
  as close as the search got, spreading slots there.
- **Arrival:** units arrive within half their radius of the slot, or within
  four radii after one second without getting a tenth of their radius
  closer. One that does neither but stays within its radius of one place
  for `held_back_s` gives up there,
  and its `Arrived` has `held_back` set: **check it before acting as if the
  unit were at its destination**. That covers a crowd, a lost unit walled in,
  a unit slower than its radius in `held_back_s`, and a motor the game stops
  while `PathSystems` keeps running and time passes (gate it with the motor, or
  pause `Time<Virtual>`). All three rules wait while the slot does not fit the unit
  on the current grid. A refresh of the same slot keeps their progress. On
  arrival the plugin removes the order and zeros direction.
- **An order does not always end:** not while its unit keeps moving farther
  than its radius within every `held_back_s` without getting there (drifting,
  circling, shoved to and fro), nor, with the rule off, while its unit cannot
  get near its slot.
- **Where C can fail:** see the section of that name in the
  `2026-12-07-gt-path-design.md` spec for the measured triggers for HPA*,
  component labels, and other extensions. The corridor approach trades
  exhaustive coverage for planning time and memory; measure before adding
  complexity.

#### One mover's trip

For one mover sent across a world whose solids the game cannot keep for the
whole map. It shares nothing with the grid and the orders above, and needs no
`PathPlugin`.

- **Model:** `TripRules::find` makes a grid over the box of the trip's two ends
  grown by `margin`, its cells `cell` wide or coarser so that the box holds at
  most `max_cells` (plus the row and column rounding up can add), and calls `fill` to block cells: `mark_each` for ground read
  per cell (it sets every cell, so call it first), `block_disc` for solids grown
  by the mover's radius, `block_near` for anything else. Start and goal move to a
  free cell up to 47 cells away. The search is 8-connected A* with costs 1 and √2
  that cuts no blocked corner. With no way, it searches once more in
  `wide_margin`; `Reach::Nearest` then returns the path to the reached cell
  nearest the goal, `Reach::Goal` returns `None`. Waypoints (the start left out)
  are thinned by line of sight, sampled every half cell.
- **No system and no resource:** it runs on the caller's thread when asked (a
  click), so the solids it sees are those the game has then. The cost is the
  box: with 0.5 m cells and a 28 m margin, a goal 100 m away is up to about
  64,000 cells, and finding no way there adds about 230,000 at an 84 m margin.
  A game that keeps its solids for the whole map and moves many units wants the
  group orders above instead.

```rust
const TRIPS: TripRules = TripRules { cell: 0.5, margin: 28.0, wide_margin: 84.0, max_cells: 260_000 };

// Collect the solids first, then ask.
let path = TRIPS.find(from.to_array(), to.to_array(), Reach::Nearest, |grid| {
    grid.mark_each(|[x, z]| too_steep_or_deep(x, z));
    for solid in &solids {
        grid.block_disc(solid.center, solid.radius + mover_radius);
    }
});
```

#### Waypoint orders

`WaypointOrder` follows one mover's path, from a trip above or from anywhere
else. Nothing runs by itself: no system reads or writes it, so the game's motor
owns the timing (a motor that is paused stalls nothing). It shares nothing with
`NavOrder`.

- **Orders:** `give(path, from, run, arrival)` replaces the order,
  `append(leg, from)` adds to it; each makes its last point a stop. `hold`
  keeps the mover in place until `release` (queued clicks).
- **Each frame:** `steer(at)` gives the direction to the next waypoint. The
  target counts as reached within `arrival`, a waypoint before it within
  `waypoint_slack` times that. It returns `None` when idle or held, and on
  arrival, which also clears the order. `runs()` is true for a trip asked to
  run or longer than `run_distance`. Then report the frame with
  `track_progress(at, moved, intended, dt, turning)`.
- **Replanning:** after a stop is reached, and after a stall, `wants_replan()`
  names the next stop. Plan the leg from where the mover stands and hand it to
  `replace_leg`.
- **Reading the path:** `waypoints()` and `stops()` yield `Vec2`s;
  `waypoint_slice()` borrows the path as `[f32; 2]`s, so drawing it or looking
  ahead each frame allocates nothing.
- **Stalls:** moving less than `stall_ratio` of the intended distance for
  `stall_seconds` starts a back-off, which ends `backoff_distance` from where it
  stalled, on stalling again, or after `backoff_seconds`. A motor that reverses
  does so while `backing_off()`. Each back-off is charged in full with
  `Turning::InPlace`, or the room it found with `Reversing` (at least
  `min_backoff_charge`); a stall with `backoff_budget` spent drops the order.
- **Rules:** `WaypointRules::default()` is 9 m to run, 1.7 radii of slack,
  a stall below 15 % for 0.8 s, back-offs of 6 m or 4 s, an 18 m budget and a
  0.3 m least charge.
- **Drawing it:** `RouteLine::refresh(order.waypoint_slice(), rules, surface)`
  each frame rebuilds only when the waypoints change; draw `from(mover, rules,
  surface)` (the mover's leg, then the line) as a gizmo line strip or a mesh of
  your own. `surface(at)` is the height the line lies on (the ground, or the
  water over it), at an (x, z) point; the line floats `lift` above it. Call
  `refresh` first, in the same system, with the same waypoints.

### `gt_npc`: routes, trails and reactions

| | |
|---|---|
| Plugin | `NpcPlugin { cell, sense_every }`: `new()` (16 m cells, a look around every 0.25 s), `validate()`; `build` panics naming the field the config is refused for |
| Components | Game adds `Npc` (`Npc::new(walk, run)`; `stop_gap` 1.2 m, `wait_s` 10 s, `stuck_s` 15 s, `arrival` `None`, `ignores` 0, `way_height` `None`), `Body { radius, tags }`, `WalkRoute` (`new`, `part_way`, `when_blocked`, `blocked`, `pause`, `hold`, `is_held`, `turn_back`, `last_left`, `route`, `next_point`), `Follow` (`new`, `with_max_trail`, `keep_to_trail`, `hold`, `is_held`, `mark_ahead`, `leader`, `trail`), `StandOff` (`new(leader, gap)`, `hold`, `is_held`, `leader`), `TrailMark(u32)` on a leader, `Reacts` (`new`, `rule`); the crate writes the NPC's `NpcMove` and `NpcState` |
| Send | `Notice { npc, what }` |
| Receive | `PointReached { npc, index }`; `RouteEnded { npc, end }` (`Finished`, `Blocked`, `Stuck`); `RouteBlocked { npc, index, then }` (`WaitOn`, `TurnBack`); `FollowEnded { npc, end }` (`LeaderGone`, `FellBehind`, `Stuck`; a `StandOff` ends only `LeaderGone`); `Noticed { npc, what }`; `ReactionEnded { npc, what, end }` (`Safe`, `Caught`, `Lost`, `Gone`, `Leashed`, `Expired`) |
| Resources | `BodyIndex` (`near(at, reach)`: entity, position, radius, tags), `NpcStats { npcs, reacting, ms }` |
| Set | `NpcSystems` in `Update` |
| Flags | none |

- **What the game adds, and what the crate writes.** The game adds an `Npc`,
  a `Body` and a transform, plus whichever of `WalkRoute`, `Follow`, `StandOff`
  and `Reacts` the character does. The crate steers it, one behaviour a frame: a reaction
  under way, else the route, else the follow, else the stand-off, else nothing
  (`Idle`, zero velocity). An NPC with a route and a follow, or either and a
  stand-off, does the first of them, with one warning. It writes each frame's `NpcMove { velocity, toward }` and `NpcState`,
  and keeps the `WalkRoute`, `Follow` and `StandOff` it holds (removing them when they end);
  the game's motor moves the entity, so no `Transform` is written and no height
  is read.
- **`NpcMove` is metres a second**, not a fraction of the unit's speed as
  `gt_path`'s `NavDirection` is. `toward` is the point it is working towards (a
  route point, also while it waits; a trail point; the chased or gathered
  body), `None` when it has none: idle, caught up, resting or fleeing. Order the
  motor `.after(NpcSystems)`; the systems read each `GlobalTransform` as the
  last frame left it, so one spawned without it is read at the origin.
- **Hold `NpcSystems` with the motor:**
  `app.configure_sets(Update, NpcSystems.run_if(...))`. All timers are virtual
  time, so a paused `Time<Virtual>` freezes them; a motor stopped while time runs
  and the set let run on, though, ends routes the NPC never walked. Hold the two
  together: nothing is written while the set is held.
- **Collision is `gt_collision`'s.** Give each NPC a `Unit::new(r)` with the
  same radius as its `Body`, and move the two together; `gt_npc` waits for what
  stands in the way and passes on the right, and separation does the rest.
- **`Body` is what NPCs see and wait for**: every NPC, and whatever the game
  wants noticed or kept clear of. `radius` is in metres, above 0 and at most
  100; `tags` is the game's own bit set, 0 meaning noticed by nobody and still
  in the way. A building is a disc there: give it the half-diagonal as its
  radius, and only to buildings off the routes, or walkers in its corridor wait
  for it.
- **Each end removes what it is about.** `RouteEnded` removes the `WalkRoute`,
  `FollowEnded` the `Follow` or `StandOff`; `ReactionEnded` keeps the `Reacts` for the next
  notice and the routine (route or follow) carries on. `PointReached` and
  `Noticed` remove nothing.
- **An `Npc` removed stops the NPC.** The crate zeroes its `NpcMove`, stands it
  (`Idle`) and ends a reaction it had under way (`Gone`); its `WalkRoute`,
  `Follow` and `StandOff` stay, and a new `Npc` steers them again. `NpcMove` and `NpcState` are
  the crate's to write: removing either of them alone is unsupported.

**Walking a route**

- The cursor heads for one point at a time, arriving within `max(radius, 0.5
  m)`, or within `Npc::arrival` when that is set, and at most one point is
  reached a frame; a frame that passes no time reaches none, and wants no
  velocity. `Loop` wraps to the first point, `BackAndForth` turns at each end,
  `Stop` ends `Finished` at the last point. Pace is `walk`, never a step past
  the point.
- A route may rest at any point (`with_rest_at(index, seconds)`, read back by
  `rest_at`): the walker stands there each time it reaches the point and goes
  on, so a `Stop` route's last rest is never stood. `resting(seconds)` is the
  rest at both ends of a `BackAndForth`.
- It waits (`Waiting`) while another body stands in the corridor ahead: within
  both radii plus `stop_gap` ahead and both radii beside. Of two NPCs meeting
  head-on, the lower `Entity` passes 45 degrees to its right and the other
  waits. `stop_gap` 0 means it never waits (`Stuck` still applies), which is
  what a bridged `gt_path` leg sets. It does not wait for a body whose tags it
  `ignores`, nor for one at least `way_height` above or below it (a flyer);
  neither is a head-on pass either.
- Each leg has its own clocks: `Blocked` after `wait_s` of waiting without a
  break, checked first; `Stuck` after `stuck_s` without getting nearer its point
  than ever by `max(0.1 radius, 0.05 m)`. Both remove the `WalkRoute`; a `Loop`
  or `BackAndForth` ends only by giving up or by the game's removal.
- `when_blocked` says what the wait that runs out does: `End` (the default)
  ends the walk `Blocked`; `WaitOn` starts the clocks afresh and waits on;
  `TurnBack` heads for the point it last left and walks the other way round from
  there (a `Stop` route then finishes at its first point), or waits on when it
  has left none. The walk goes on with a `RouteBlocked { npc, index, then }`,
  `index` being the point it was heading for. `Stuck` ends any walk.
- `hold(true)` is how the game says "not now" (a crossing it is not safe to
  cross): the walker stands (`Resting`) and takes no point, no clock runs, and
  the leg's clocks start afresh on release (`hold(false)`; `is_held()` reads
  it). A rest already under way runs out first, and a held walker is no
  oncoming traffic, as a resting one is none.
- `turn_back()` turns the walk round now, as a `TurnBack` wait that ran out
  does: it heads for the point it last left and goes on the other way round
  from there, and does nothing when it has left none. `last_left()` is that
  point: `None` for a walk made by `new`; one made by `part_way` on a route of
  two or more points has left the point before the one it heads for; an arrival
  sets it, and a turn back sets it to the point it was heading for.
- `Resting` covers a `pause`, a point's rest and a hold, and no clock runs.
  The frame that outlasts a rest stands out the rest, charged nothing for the
  time rested, and walks from the next. A pause sent in answer to `PointReached`
  starts one step late: the frame that reaches the point has walked on past it
  already.

**Following a leader**

- The leader's position is recorded every 0.5 m of its path. The follower heads
  for the first point left and stands (`CaughtUp`) while at most its `gap` plus
  `max(radius, 0.5 m)` of trail is ahead. Its pace is `1.2 x` the lag, clamped
  to `walk..=run` and to no more than the lag in one step.
- It does not wait for bodies: the trail is where the leader's body went, so it
  needs no pathfinding. Following ends `LeaderGone` when the leader or its
  `GlobalTransform` is gone (at once), `FellBehind` past `max_trail` (500 m by
  default, also while a route or a reaction keeps the follower from walking the
  trail), and `Stuck` after `stuck_s` without reaching a point. A chain is N
  followers.
- `keep_to_trail()` walks the recorded line itself instead of heading straight
  for its next point (which cuts corners by up to the reach): each frame's
  velocity lands on the line, and it stands with just the `gap` of trail ahead
  (to 1 mm). Off by default.
- `hold(true)` is how the game says "wait here": the follower stands
  (`Resting`), the trail goes on growing and the `Stuck` clock stops, to start
  afresh on release, while `LeaderGone` and `FellBehind` still end it. Removing
  `Follow` drops the trail, and a new one starts a fresh one.
- A `TrailMark(u32)` on the leader (a gait, say; 0 without one) is recorded with
  each point, and `mark_ahead()` reads the one of the point the follower heads
  for. The crate reads it with the leader's `GlobalTransform`, which is as the
  last frame left it: write the mark where the game moves the leader, and run
  `NpcSystems` before that move, so a point and its mark come from the same
  frame.

**Standing off a leader**

- `StandOff::new(leader, gap)` keeps `gap` metres from the leader in a straight
  line: no trail, and it does not wait for bodies. It heads for the spot `gap`
  out from the leader on the follower's own side (east of the leader when the
  two coincide), so it closes in when the leader walks off and backs away when
  the leader walks into it. It stands (`CaughtUp`) within `Npc::arrival` of the
  spot (`max(radius, 0.5 m)` when that is `None`), and otherwise walks
  (`Following`) at `1.2 x` the lag, clamped to `walk..=run` and to no more than
  the lag in one step. A frame that passes no time stands.
- `hold(true)` stands it (`Resting`; `is_held()` reads it). When the leader or
  its `GlobalTransform` is gone, held or not, it ends at once: `FollowEnded {
  LeaderGone }`, the `StandOff` removed and the NPC `Idle`. It reads the
  leader's pose as the last frame left it, as a follow does.
- A route or a follow outranks it, a reaction outranks all (the stand-off waits
  where it is), and a bad `gap` (not finite or below 0) leaves it out.

**Noticing and reacting**

- A `Reacts` NPC looks every `sense_every` seconds, its first look staggered by
  its entity, and notices the nearest body whose `tags` share a bit with the
  rule's `notices`, edge to edge within `notice`; ties go to the lower entity.
  It keeps that one until the reaction ends; its routine waits meanwhile, its
  clocks stopped. `sense_every` 0 looks every frame.
- `Flee` runs straight away from it, along +x when they coincide; `Chase` runs
  straight at it, only as far as touching (not as far as `contact`), and is
  caught within `contact` plus 1 cm; `Gather` walks at `walk` to `stand` metres
  and stands within 1 cm of it, moving on if the thing moves. The defaults are
  Roadside's: flee notices 23 m, forgets at 31 m, lasts 4 s; chase 22, 30, 8 s,
  contact 0.5 m, leash 37 m; gather 18, 22, 7.5 s, stand 4.2 m; each calms for
  6 s.
- It ends on the first that holds: `Gone` (despawned, or without a `Body` or a
  `GlobalTransform`; and for a flee or chase only, every watched tag cleared,
  while a gather runs on to `max_s`), `Caught`, `Safe` or `Lost` past the
  reaction's reach, `Leashed` past `leash` from where it noticed, `Expired` at
  `max_s`. The reach is fixed at the start as `max(forget, edge at start +
  forget - notice)`, so a `Notice` from far off is not over at once. Then
  `ReactionEnded`, `calm_s` of not noticing, and the routine carries on.
- `Notice` starts a reaction at any distance, whatever the calm-down: a shot
  heard, a hit taken.

**Straight steering only, and the `gt_path` bridge**

- The crate pathfinds nothing: a route is a polyline walked straight, a trail is
  where the leader's body went, and a reaction heads straight at or away from
  its thing. A route leg a straight line cannot walk is the game's to bridge:
  mark the NPC with `NavAgent`; while its state is `Walking`, when
  `NpcMove::toward` differs from the last target sent, send a one-unit
  `MoveOrder`, remember the target and set `stop_gap` to 0 for that leg (keep
  the old value). In any other state remove its `NavOrder`, forget the target
  and restore `stop_gap`. The motor then uses `NavDirection *
  velocity.length()` while a `NavOrder` exists, else `velocity`. Followers,
  reactions and short legs stay straight. `PathFailed` and `Arrived {
  held_back: true }` need no wiring: the route ends `Stuck` within `stuck_s`.
  Order: `NpcSystems`, the bridge, `PathSystems`, the motor.

**Bad data and the cost**

- Bad data is skipped, with one warning naming the entity and the field, and
  only the behaviour it belongs to is left out: an `Npc` with a speed, `wait_s`
  or `stuck_s` not finite or not above 0 (`run` below `walk` included), a
  `stop_gap` not finite or below 0, an `arrival` or `way_height` not finite or not above 0, no
  `Body` or `GlobalTransform`, a `Body` radius outside (0, 100] or a position
  that is not finite stands the NPC, and ends a reaction it had under way
  (`Gone`); a `Follow` with a bad `gap` or `max_trail`, or a `StandOff` with a bad `gap`, stands a follower that
  has nothing else, and leaves its route walking; a `Reacts` whose rule fails
  `validate` leaves its route and its follow. `Route::new`, `with_rest_at` and
  `resting` return the problem instead.
- The body index is rebuilt each frame into reused, cell-sorted buffers; looks
  around scan the cells of a `notice` disc; steering is `par_iter_mut`. Targets,
  measured and reported rather than gated: mean `NpcStats::ms` at most 0.5 ms a
  frame with 1,000 NPCs among 5,000 bodies, and 2 ms at 5,000. `cargo test -p
  gt_npc --release -- --ignored timing --nocapture` prints the index's rebuild
  and query timings.

### `gt_select`: click and box selection, and the first box along a ray

| | |
|---|---|
| Screen (no plugin) | `pick`, `hits_outline`, `in_box`, `is_drag`, `DRAG_PIXELS` (4 logical px) |
| World (no plugin) | `ray_enters_box`, `first_hit` |
| Bevy adapter | `plugin::hit_mesh_outline` (feature `bevy`, on by default) |
| Plugin | none |
| Flags | none |

- **Ranking.** `pick` takes `(key, rank)` pairs and returns the key of the
  smallest finite rank of 0 or more; equal ranks go to the smaller key, so the
  answer does not depend on the order of the candidates.
- **On screen.** `is_drag` says whether a press moved more than `DRAG_PIXELS`
  on either axis; `in_box` tests a point against the inclusive rectangle of a
  drag, whichever way it went; `hits_outline` tests a cursor against the convex
  hull of projected vertices, with an allowance in logical pixels.
  `hit_mesh_outline` projects a mesh through a camera and calls it; a vertex
  that does not project rejects the whole outline.
- **In the world.** `ray_enters_box` is the distance along a ray (in units of
  the direction's length) at which it enters a box, 0 from inside or on it, and
  `None` for a miss, a box wholly behind, a zero direction, an inverted box or a
  non-finite value. A direction component of exactly 0 is parallel to its slab,
  so a ray starting on a face plane gets no false hit (Bevy's
  `RayCast3d::aabb_intersection_at` reports one there). `first_hit` returns the
  key of the box a ray enters first, through `pick`.
- **What the game supplies:** the cursor in logical pixels, the camera ray, the
  boxes and their keys (an `Entity` is a fine key), and what a hit selects.

### `gt_hud`: input, notices, frame rate and floating panels

| | |
|---|---|
| Plugin | `HudPlugin` |
| Read | `WorldInput { pointer, keys }` |
| Hooks | `pointer_on_world()`, `keys_on_world()`, `HudSystems::{Input, Notices}`, the `NoticeStyle` resource |
| Components | `Notice { hold, fade }` (3 s and 0.5 s), `KeepClear`, `Floating` |
| Opt-in | `FrameRatePlugin`, `FrameRateCorner`, `FrameRateReadout` |
| Opt-in | `KeepClearPlugin { gap }` (8 logical px), `KeepClearSystems`, `clear_of`, `text_bounds` |
| Flags | none |

- **Crowded labels.** Project the anchors and measure label sizes in logical
  pixels. Call `fan(&labels, &area, FanRules::default())?`, with the viewport
  and already padded panel rectangles in `FanArea`. In input order, hide
  `None`, draw each `Placed` at `min` and join the anchor to
  `leader_end(anchor, placed.rect(size))`. Keep each result with its label
  as `FanLabel::last` for the next frame. The fallback scans a grid, so use
  this for small groups of labels.
- **The rule** ([UI layers and input](#ui-layers-and-input)): the top-most area
  under the pointer gets it, and the world is below every area; a press stays
  where it began until the button is released; keys have no area, so a layer
  that covers the window holds them.
- Bevy runs that stack: picking for the pointer, where the world is the primary
  window and everything that is not UI (the sprites and meshes picking hits);
  its `PointerState` for the press; `InputFocus` for the keys. Observers
  and `bevy_ui_widgets` are on it already. `gt_hud` answers only the systems
  that **poll** `ButtonInput` or the mouse: put `.run_if(pointer_on_world())` or
  `.run_if(keys_on_world())` on them.
- It needs the `picking` feature (part of `3d`) with window picking on, and
  `InputFocusPlugin` (in `DefaultPlugins`, as the crate turns on
  `bevy_input_focus`). The crate turns on `ui_picking` itself: without that
  backend no panel would cover the world, and nothing would warn.
- Every layout-only node needs `Pickable::IGNORE`, or it covers the world.
- `keys` is read in `PreUpdate`, before Bevy dispatches the key events: a layer
  that closes on this frame's Escape does not hand that Escape to the world, and
  a focus set later counts from the next frame.
- A `Notice` is a text node of the game's. It shows when its text is written
  (`text.0 = ..`; `set_if_neq` does not show the same text again), fades and
  hides. It lets the pointer through. Empty text hides it at once.
- Set `NoticeStyle` before adding notices. Its optional `font`, `font_size`
  (in px) and `text` (color) override the new notice's text node before it
  starts to fade. All three default to `None`, which keeps the font, size and
  color the game spawned. Each fade and restart uses the resulting color's
  alpha as its starting value. Notice chrome also follows `NoticeStyle` on
  existing nodes. Clearing an override restores the caller's property.
  Set `shadows`, `fill`, `border` and `radius` directly. `border_px` defaults to
  zero (keep the original width). A border gradient needs at least 1 px.
- `NoticeStyle.motion` takes `NoticeMotion`. Set `slide_px`, `duration` (both
  zero by default) and `ease` to slide in from the right on `Time<Real>`.
  Only the text fades, on game time. In `Update` before `NoticeSystems::Motion`,
  compare `ReduceMotion::on()` with `motion.reduce` (default false) and assign
  only when different. True finishes the slide immediately. Redundant writes
  mark the style changed and clone gradients and shadows for every live notice.
- **Keep-clear** (`KeepClearPlugin { gap }`, not part of `HudPlugin`, so an app
  that does not float a panel gains no system): put `KeepClear` on the text
  nodes a panel must stay off (the text node itself: its rendered glyph bounds,
  shadow included, count, not its flex slot) and `Floating` on the one panel.
  Each frame, in `PostUpdate`, `UiSystems::PostLayout`, after
  `VisibilitySystems::VisibilityPropagate`, `UiSystems::Layout` and `text_system`
  and before `update_clipping_system` (`KeepClearSystems`), the panel and its
  `Children` move to the nearest place clear of every visible `KeepClear` node,
  `gap` (logical, times the window's scale factor) away when there is room. Only
  the global transforms move, never a `Node`: the correction is not fed back into
  the next layout. A panel with no clear place, or larger than the screen, has
  its `InheritedVisibility` hidden for the frame and its `Visibility` marked
  changed, so the next frame's propagation restores it and it tries again. Gate
  it with `configure_sets(PostUpdate, KeepClearSystems.run_if(..))` (a game's
  full map, say). Without exactly one `Floating` panel and a primary window it
  does nothing. `clear_of(panel, occupied, screen, gap)` and
  `text_bounds(node, at, layout, shadow)` are the pure parts, public for a game's
  own tests.

#### Frame-rate readout

Add `FrameRatePlugin` independently of `HudPlugin`. For example, with a
`Handle<Font>` loaded by the game and a camera rendering UI,

```rust
use gt_hud::{FrameRateCorner, FrameRatePlugin};
app.add_plugins(FrameRatePlugin {
    corner: FrameRateCorner::TopRight, margin: 12.0, font,
    font_size: 18.0, color: Color::WHITE, z: 20, ..default()
});
```

The defaults are `TopRight` (also `TopLeft`, `BottomLeft`, `BottomRight`),
8 logical px from both edges, Bevy's default font handle (supply a font if
the game has no default font), 16 px, white, `z: 0` for `GlobalZIndex`,
`visible: true` and `window: Duration::from_millis(500)`. The single line
starts empty. Each window of nonzero `Time<Real>` deltas ends at the first
frame reaching or passing its duration. The mean frame time and its
reciprocal give `60 fps  16.7 ms`. A zero window updates every nonzero frame.

Use `Query<&mut Visibility, With<gt_hud::FrameRateReadout>>` to switch between
`Visibility::Hidden` and `Visibility::Inherited`. Sampling continues while
hidden. The node ignores picking and carries `KeepClear` for `KeepClearPlugin`.

### `gt_sound`: one distance law and a voice budget

| | |
|---|---|
| Plugin | `SoundPlugin { voices, reserve, merge_radius, merge_window, voice_life }` (`new()`: 24, 8, 16 m, 100 ms, 3 s) |
| Send | `PlaySound` (`flat`, `at`) |
| Components | `Voice` (on every voice the crate spawns), `Loudness` |
| Read | `SoundStats` |
| Hooks | the `SoundSystems` set (`Update`), `ears(gap)` |
| Also | `gain(distance, reach)`, `gain_with_floor(distance, reach, min_floor)` |
| Flags | none |

- **The law** of every positional sound: full volume inside reach / 8, inverse
  distance after it, a smooth cut over the last 30 % of the reach, silent at
  and past it (`gain(r / 2, r)` = 0.25, `gain(0.7 r, r)` = 1 / 5.6,
  `gain(0.99 r, r)` < 0.01). Each positional voice gets a `SpatialScale` of
  1 / reach, which keeps rodio's own falloff at 1 inside the reach: rodio only
  pans. The loudness is fixed when the voice starts.
  `gain_with_floor` keeps a floor in metres for short reaches (`reach / 8` is
  under 1 m for a reach under 8 m): the full-volume zone is at least `min_floor`;
  with 0 it is `gain` bit for bit, so `gain` and every starter are unchanged.
- **The budget**, each frame: cull what is out of reach or malformed; merge
  the same clip in the same 16 m cell (flat sounds: the same clip) into the
  loudest, or into a voice of theirs started within the 100 ms window; sort by
  priority, then distance; start while voices are free. Priority 0 gets at
  most `voices - reserve`, so a crowd cannot starve a cue. The merge ignores
  priority: a cue that keeps its reserve uses its own clip.
- **Order and pause:** send `.before(SoundSystems)`; a later `PlaySound` plays
  next frame. Hold the set to pause
  (`configure_sets(Update, SoundSystems.run_if(..))`): held, nothing is read,
  spawned or expired, and playing voices finish. Voices expire at `voice_life`
  on real time, also with no audio device.
- **The listener** is one `SpatialListener`, put where the game hears from and
  built with `ears(gap)`, because rodio 0.22 swaps the channels. With none, or
  several, positional sounds are culled.
- **The game supplies** the clips (`gt_synth` makes them in code; `AudioSource`
  plays only with a codec feature such as `wav`; the `3d` profile has none),
  reaches, priorities and volumes.
- **With `gt_settings`**, which overwrites `PlaybackSettings::volume` of a
  pending sound, the game copies each voice's `Loudness` to `BaseVolume`:

  ```rust
  app.add_observer(|add: On<Add<Loudness>>, loud: Query<&Loudness>, mut commands: Commands| {
      let Ok(l) = loud.get(add.entity) else { return };
      commands.entity(add.entity).insert((BaseVolume(l.0), VolumeChannel("effects".into())));
  });
  ```

### `gt_map`: minimap and full map

| | |
|---|---|
| Plugin | `MapPlugin { area, repaint_every, background_pixels, minimap, full_map, zoom_max, style, full, open_schedule, hit, fog, marks }`, built with `MapPlugin::new(area)`; `marks: Option<MarkSettings>` is `None` unless you ask |
| Components | `Minimap` (on a UI node of yours), `MapDot { colour }`, `MapCamera { ground }`, `MapAnchor(world)`; with `marks`: `MapInkLayer`, `MapPinLayer`, `MapSwatch(colour)`, `MapInkSegment`, `MapPin`, `MapPinNote`, `LabelOffset(offset)` |
| Send | `OpenFullMap`, `CloseFullMap`, `SetMapBackground` |
| Receive | `MapClicked { at, button, panel, drag }` |
| Resources | `FullMapOpen`, `FullMapView`, `MapConfig` (the plugin's own copy, read by `end_pen_stroke`), `MarkHand` (the pin drag `end_pen_stroke` ends), `MapSurvey` (yours to insert), `MapPointer`, `MapStats { dots, paint_ms }`; with `marks`: `MapPins`, `MapStrokes`, `MapPen` (each derefs to the crate's type of the same name without `Map`: `Pins`, `Strokes`, `Pen`) and `MapDraft` |
| Hooks | `map_closed()` and `pointer_off_map()` for your input systems; `end_pen_stroke`, a system you add by name (`add_systems(OnEnter(Paused), gt_map::end_pen_stroke)`) where your game takes the screen; the `MapSystems::{Input, Open, Slide, Marks, Paint}` sets, `spawn_keyline_label` (a note's nine-copy label); `FullMapFrame`, `FullMapChrome::{Top, Bottom}` and `SheetLayer::{UnderFog, OverFog}` for your nodes |
| Also | `MapArea`, `MapPanel`, `MapView`, `FullMap`, `FullMapKeys`, `KeySlide`, `MapHit`, `Survey`, `FogStyle`, `Layers`, `MapStyle`, `MapBackground`, `Pins`, `Pin`, `Draft`, `NoteKey`, `Strokes`, `Stroke`, `BadStrokeLine`, `Pen`, `PenStep` |
| Flags | none |

- **One conversion.** The map shows a square of the world, +X to the right and
  -Z up; `MapArea::turned` turns it half round. `MapClicked::at` and
  `MapPointer::at` are (world x, world z). An image background of your own is
  shown as it is, so draw it the way round the map is.
- **The full map's view.** In `FullMap`, `span` is the share of the map the
  frame shows at zoom 1 (a painted map wider than tall), and the frame's shape
  and the least zoom (the whole map) follow from it; `home` is the world point
  it opens on; `drag_pan` is the button that pans, or `None`. `FullMapView`
  holds the `MapView` (zoom, centre; `to_frame`, `to_map`, `slid`): read it, or
  write it to move the view (`MapPlugin::home_view` is the one it opens on).
  Dots and the camera's outline are painted for a square span; on another they
  stretch.
- **The game places it.** Spawn a square UI node with `Minimap`; the crate
  fills it and adds no layout (a node that is not square stretches the map).
  The keys are yours: send `OpenFullMap` and `CloseFullMap`; of both in one
  frame, closing wins.
- **Clicks.** The minimap answers on the press, and again with `drag: true` as
  the held pointer moves. The full map answers on the release; there a drag
  pans (the left one by default) and the wheel zooms. Both maps follow one
  button at a time, ignoring additional presses during a gesture and preferring
  Left for simultaneous presses. The view is kept between openings.
- **Hold your input.** Put `map_closed()` on what the full map covers and
  `pointer_off_map()` on your mouse readers (selection, the camera's drag and
  wheel). A press keeps the pointer where it began until released, so a
  selection box dragged over the minimap stays yours. In a game with `gt_hud`,
  gate world input on its world conditions; `pointer_off_map()` is for a game
  using `gt_map` alone.
- **The pointer is read through picking** by default: a layer of yours that
  covers the minimap takes the pointer from it, and a hidden minimap has none.
  With `MapHit::Bounds` it is read from the rectangle of the full map's frame or
  of your `Minimap` node (`RelativeCursorPosition`, border included), so nothing
  over them takes it; the full map counts only while open, a minimap only while
  visible. Hold `MapSystems::Input` only to silence the map for another reason;
  held, `MapPointer` keeps its value and nothing is sent.
- **The full map waits hidden** from start-up and opens in place, so its nodes
  and yours keep their layout between openings. Around its `FullMapFrame`
  (`height` tall, `span`'s shape, clipped) are two empty slots,
  `FullMapChrome::Top` and `Bottom`, `gap` pixels off, for your title and hints;
  `z` is its `GlobalZIndex`. Add your nodes to them after `Startup`. The root
  node's `Visibility` is the crate's: leave it when hiding your UI (use
  `Display`, or send `CloseFullMap`).
- **On the sheet.** Under the full map's background are two `SheetLayer`s that
  grow and move with the view, under the dots and the outline: put your nodes in
  one (later children draw on top), after `Startup`. `MapAnchor` holds an
  absolute node of a layer at a world point (x, z) while its size stays yours.
- **Fog of war.** Set `fog: Some(FogStyle { dark, light, seed })`, then insert
  `MapSurvey(Survey::new(min, cell, cells)?)`, a square grid over the world.
  Reveal with `reveal_around(at, range)`, `reveal_cell` or `reveal_all`: the
  crate never reveals by itself. Save it with `cells`, load it with
  `with_cells`; `contains` and `hides` answer your own rules. The fog
  (`MapFogLayer`, between your two layers) is smoke over every unseen cell of
  the full map, repainted when it opens or the survey changes; dots, the outline
  and the minimap are not under it. The fog's image has one texel per `cell`
  across the *area*: a survey that does not start at the area's `min` (or an
  area that is not a whole number of cells) gets texels that straddle cells.
  Removing `MapSurvey` leaves the fog's last picture.
- **Open and slide.** `KeySlide` (`KeySlide::arrows()`) slides the open map
  while its keys are held. `MapSystems::Open` then `Slide` run in
  `open_schedule` (`PostUpdate`); to have the frame your key opens the map count
  as open for your own systems, set `Update` and order them around your toggle.
  Hold `Slide` while the keys are for something else, but never `Open`: a close
  must go through.
- **Keys.** By default (`FullMapKeys::Hold`) the open full map takes
  `InputFocus` and gives it back on closing only if it still has focus
  (including its descendants). A closed map never keeps focus: one that a higher
  layer hands back to it goes on to what had the keys before the map opened. The
  caller must not open a lower layer while a higher layer has focus. All focused
  keyboard events stop at the map; only Escape closes it. `ButtonInput<KeyCode>`
  still reports raw keys, so an Escape action of your own needs `map_closed()`
  and must not run on the same press that closed the map. With
  `FullMapKeys::Pass`, for a map your game's keys go on under, it takes no
  focus, never writes `InputFocus`, and closes only on `CloseFullMap`.
- **Painting.** Dots repaint every 100 ms (`repaint_every`), the camera's
  outline when it moves; `MapStats` is for your trace. The background arrives
  by message, as an image or as a colour function painted off-thread.
- The full map sits at `GlobalZIndex(900)` by default, under `gt_settings`'
  screen.
- **What it needs:** `DefaultPlugins` with Bevy's `ui_picking` feature (the
  `3d` profile has it), and `multi_threaded` for off-thread colour background
  painting. To be seen, `bevy_ui_render` and a UI camera.

### `gt_splash`: a picture while the game loads

| | |
|---|---|
| Plugin | `SplashPlugin` |
| Components | `Splash { picture, background, hold, fade }`, `SplashReady` |
| Receive | `SplashClosed { visible }` |
| Hooks | `SplashSystems::{Skip, Advance}` |
| Also | `cover_size(picture, window)`, both sizes in (width, height) pairs |
| Flags | none |

- Spawn a UI root with `Splash`. The game supplies its camera, z order, picking
  and any children. The plugin centres the picture over the primary window,
  clips the excess and gives the picture the lowest local `ZIndex`.
  The background shows through until the picture loads.
- Insert `SplashReady` on that entity when the scene can be shown. The hold
  starts when the picture loads. A failed load waives the hold. A picture
  still missing one second after readiness times out. Both cases log a warning.
- Any fresh key or mouse press skips the hold, even before readiness.
  The plugin leaves input messages for the game. A game that filters keys
  itself orders its filter in `First` with `.after(SplashSystems::Skip)`.
- `Advance` runs in `PostUpdate` before visibility propagation and UI layout.
  The fade scales each
  `ImageNode` tint, `TextColor`, `BackgroundColor` and `BackgroundGradient`
  stop on the root and its descendants by the ratio
  of current to previous fade alpha (1 before fading). The factors multiply
  to the fade curve. No colours are copied or restored. Game edits persist,
  and additions fade from their own alpha to zero in the remaining time.
  All times use `Time<Real>`. On despawn `visible` includes loading and fading
  from the first update. Despawning the root yourself sends no message.

### `gt_cutscene`: cut scenes over the running world

| | |
|---|---|
| Plugin | `CutscenePlugin { style }` (`new()`) |
| Component | `CutsceneCamera`, on each camera a scene moves |
| Send | `PlayCutscene(Cutscene)`, `SkipCutscene`, `StopCutscene` |
| Receive | `ShotStarted`, `CutsceneEnded { outcome }` |
| Resources | `CutscenePlaying`, `CutsceneStyle` |
| Hooks | `cutscene_idle()`, `cutscene_playing()`, `CutsceneSystems::{Control, Roll}`, `CutsceneOverlay` |
| Also | `Cutscene`, `Shot`, `Mark`, `Outcome`, `Words` |
| Flags | none |

- The [RTS starter](#startersrts-the-starter-game) plays one as its intro.
- Ported from Roadside's engine: a shot eases the eye and look between two
  marks with smoothstep. A mark is a point or an entity plus an offset, read
  from the last propagation.
- Hold `gt_camera`'s rig while a scene plays, and order it before `Control`:

  ```rust
  app.configure_sets(
      PostUpdate,
      OrbitCameraSystems
          .run_if(cutscene_idle())
          .before(CutsceneSystems::Control),
  );
  ```

  No end moves the camera; the rig takes it back the next frame, so end the last
  shot on `orbit.eye()` and `orbit.focus` for a seamless finish. Without the
  order it may take it back in the end frame.
- A `CutsceneCamera` has no transformed parent: the pose goes to its
  `Transform`.
- The crate reads no keys: gate your input on `cutscene_idle()` and send
  `SkipCutscene` from your one Escape owner.
- One frame's control messages apply as stop, then play, then skip: a stop and
  a play in one frame end the old scene `Stopped` and play the new one, and a
  skip in that frame ends the new one at once.
- Pause by holding `CutsceneSystems::Roll` or by pausing `Time<Virtual>`: the
  clock, the camera and the overlay stay, and a scene can still be played,
  skipped and stopped. Never hold `Control`.
- Exactly one `CutsceneEnded` per `PlayCutscene`: do the state that must follow
  a scene there.
- Per-shot looks of your own (grading, interiors, ground clearance) go in a
  system after `Roll`, before propagation, reading `CutscenePlaying`.
- Sounds go on `ShotStarted` and `CutsceneEnded`, with `VolumeChannel` and
  `BaseVolume`.
- Saves: do not hold autosaves while a scene plays: a game closed mid-scene
  would then fall back to an older save. If a scene must not be lost to a save,
  keep an "owed" fact in the game state that the save writes. Clear it on the
  scene's `CutsceneEnded`, any outcome, and replay the scene on load (Roadside's
  `chapter1 epilogue`).
- Spawn a mark's entity at least a frame before its scene starts.
- `CutscenePlugin { style }` installs the `CutsceneStyle` resource. A game can
  replace it after adding the plugin and before sending `PlayCutscene`. Each
  scene copies the style when it starts. `top_bar` and `bottom_bar` are shares
  of the window height (0.11 and 0.15 by default). `bars` and `card_background`
  are black by default. `caption`, `card_text` and `hint` each take `Words`
  with a `font` (`TextFont`) and `colour`. The stock words use Bevy's default
  font, pale captions and card text, and a dim gray hint. `hint_text` is empty
  by default, so the overlay draws no hint. `caption_fade` defaults to 0.5
  seconds and `card_rate` to 4 per second. The fades scale the configured alpha
  of the card background and both captions.
- The overlay is full-window at `style.z` (950 by default: over `gt_map`'s full
  map, under `gt_settings`' screen). It needs `bevy_ui_render` and a font to be
  seen.
- Picking stops at the overlay. For it to see through, put `Pickable::IGNORE` on
  the whole subtree; the root alone is not enough, and its children do not exist
  yet when it is added:

  ```rust
  fn see_through_the_overlay(
      mut commands: Commands,
      overlays: Query<Entity, Added<CutsceneOverlay>>,
      children: Query<&Children>,
  ) {
      for overlay in &overlays {
          for entity in std::iter::once(overlay).chain(children.iter_descendants(overlay)) {
              commands.entity(entity).insert(Pickable::IGNORE);
          }
      }
  }

  app.add_systems(PostUpdate, see_through_the_overlay.after(CutsceneSystems::Roll));
  ```

### `gt_ragdoll`: a physical body for a skinned character

| | |
|---|---|
| Data | `RagdollBody { bones, parts, contacts, brace, face_up, face_down }` with `RagdollPart`, `PartShape`, `JointLimit`, `PartKind`, `ContactSample`, `GetUpKey`; `humanoid()`, `is_valid()`, `layers(part)` |
| Rules | `RagdollRules` (density, inertia, damping, sleep, contact, the hit's bounds), `RestRules`; the defaults suit a human |
| Body (no plugin) | `Ragdoll`: `resolve`, `body`, `rules`, `bodies`, `metrics`, `set_metrics`; pose: `bind_pose`, `current_pose`, `brace_pose`, `write_pose`; fall: `activate`, `sample`, `measure_floor`, `hips`, `body_basis`, `speed`, `supported`, `rest_pose`, `rest_pose_change`, `rest_diagnostics`, `teardown`; rise: `recovery_pose`, `align_recovery_support`, `align_rise_to_ground`, `recovery_points`, `recovery_clearance`, `recovery_envelope`. `RagdollMetrics` |
| Response | `RagdollBody::compact_humanoid`, `Ragdoll::{resolve_scaled, push, advance_catch, limit_handover, begin_rise}`, `Push`, `CatchStep`, `ResponseRules`, `ResponseError`, `Rise::sample`, `RiseStep`, `Envelope` |
| Animation into physics | `Ragdoll::inherit_motion` with `MotionRules` for the time window, swing and spin limits |
| Joint drive | `Ragdoll::drive_joints`, `JointDriveRules`, `BallArc`, `JointTarget` for bounded hinges and paired ball torques |
| Rest | `RestRules::scaled`, `RestWindow` with `new(rules)`, `observe`, `write_pose`, `elapsed`, `anchor` |
| Get-up | `getup_facing(basis)`: face up or down, and the yaw to stand at |
| Flags | none |

`humanoid()` takes Rigify-style bone names (`hips`, `thigh.L`) on a body about
one model unit tall; another skeleton is another `RagdollBody`. Part 0 must be
on bone 0, the pelvis, and every later part must hang from an earlier one
(`resolve` panics on a body that is not valid). Collision layers are per part
index, so two ragdolls physical at once partly pass through each other.

**What the game supplies:**

- A model whose descendants carry the body's bone names, resolved while it is
  still in bind pose: the joint axes are measured from it.
- Avian's `PhysicsPlugins` in the schedule it wants, at a fixed rate
  such as `FixedPostUpdate` at 120 Hz with 6 substeps.
- Its world's colliders on membership bit 0, with filters that include the parts'
  bits (1 to the number of parts): Avian needs each side to accept the other, or
  the parts fall through. Avian's default layers do both.
- Its ground as height functions, for `measure_floor` and `align_rise_to_ground`.

**The lifecycle.** The crate has no system: the game decides
who falls and stands.

1. Bind (`Ragdoll::resolve`) when the character's scene is ready.
2. Capture an evaluated idle with `current_pose`, as the target of the rise.
3. Knock down after animation and every pose overlay, before transform
   propagation: `activate` with the velocity the character's controller
   accepted, zero after a teleport.
4. Stop the clips, and hold off every other writer of those bones.
5. `sample` after the solver's last set (`PhysicsSystems::Last`), once a tick.
6. Each frame, `write_pose` with the fixed clock's overstep fraction, and move
   the gameplay root under `hips`.
7. `RestWindow::observe` each tick; after 0.15 s at rest the character is
   settling, after 0.6 s it may rise.
8. Find a clear place to stand and turn the root there with `getup_facing`
   of `body_basis`; then `write_pose(1.0)` onto the moved root, keep
   `current_pose` as the start of the rise, and `teardown`.
9. Each frame step the rise in samples of 1/120 s (at most 0.25 s):
   `recovery_pose`, `align_rise_to_ground`, then check the bars of
   `recovery_envelope` against solids, the ground left out.
10. A blocked sample restores the last clear pose and calls `activate` with no
    velocity.
11. At the end restore the idle and resume the clips.

**Carrying motion into a fall**

To keep a swinging arm or a turning foot moving, save the previous frame's
`current_pose` after animation and overlays. In step 3 call `activate` as
usual. After setting up the part masses and before the first solver tick,
call `rig.inherit_motion(world, &previous, seconds, MotionRules::default(), None)`.
It adds to the accepted velocity and the existing hit. It returns false and
leaves the velocities alone on a missing or invalid part, stale or mismatched
pose, repeated transfer or a call after `sample`. Skip it when there is no
previous pose, after teleporting and on a blocked rise.

- Use the same character root and skeleton. Include every animated ancestor in
  the named bones. Other intermediate transforms are treated as fixed. Use
  positive uniform scale. The calculation excludes the character root's own
  movement and uses its current orientation and scale.
- The defaults accept 1 to 100 ms between poses, inclusive. Each centre's swing
  is capped at 5.5 m/s before subtracting the mass-weighted mean. This keeps
  the net linear momentum of the fall. Each additional spin follows the short
  turn and is capped at 12 rad/s. Keep both limits in SI units for `resolve_scaled`.
- By default a part uses its explicit Avian `Mass`, or its collider and
  `ColliderDensity`. Pass `Some(&masses_kg)` for custom weights, one positive
  mass per physical part in `bodies()` order. These weights only affect the
  swing correction. The game still owns any changes to the colliders, mass
  properties and hit calculation.

**Bracing a physical character**

Leave a fallen body passive by omitting the drive. For an active fall,
choose a target for each physical joint before each solver tick. One
possible posture bends the elbows and keeps the upper arms near their
bind rotation. The game supplies the part indices, gains and effort.

```rust
rig.drive_joints(world, gains, effort, |part, limit| match limit {
    JointLimit::Hinge { .. } if elbows.contains(&part) => JointTarget::Hinge {
        angle: -0.8,
        max_torque: 12.0,
    },
    JointLimit::Ball { .. } if arms.contains(&part) => JointTarget::Ball {
        bend: Quat::from_rotation_x(-0.2),
        max_torque: 18.0,
    },
    _ => JointTarget::Free,
});
```

- The callback gets the physical child index, starting at 1. Its parent
  can be several bones away. Hinge angles are radians from bind. A ball
  bend follows the child's bind rotation relative to its physical parent.
- Choose `BallArc::Shortest` for a new character. `BallArc::Signed`
  preserves a controller that uses the sign of the error quaternion.
  With the signed convention the same orientation expressed with the
  opposite sign can drive a longer turn in the other direction.
- Supply `JointDriveRules` with stiffness, damping and a positive reference torque.
  A ball joint scales both gains by its cap divided by that reference, limits
  the resulting torque, then multiplies by effort. The two bodies receive
  opposite world-space torques. Several joints can act on one body.
  A hinge uses Avian's position motor with its cap multiplied by effort.
  Keep caps in N·m with `resolve_scaled`. Tune the ball gains at the
  game's actual update rate. A torque stays fixed through the substeps
  between calls, so high gains on a light part can cause oscillation.
- This call owns the rig's hinge motors and `ConstantTorque` components.
  Both persist in Avian. To relax a joint return `Free`. To stop driving
  the rig, call once with zero effort before you stop calling it. A changed
  hinge command wakes a sleeping character. A changing ball torque can
  keep it awake. Continue to apply external hits separately. The game
  controls posture and timing.

**Optional hit and recovery helpers**

- `compact_humanoid()` needs 16 named joints under the character's own entity, the
  animated `Root` included. It assumes metre-sized model coordinates, +Y up, +Z forward and hanging limbs with
  identity bind rotations. `resolve_scaled` fits limb
  lengths and foot samples to the bind pose, which must stand on the plane
  through that entity: a foot below it is `FootBelowRoot`, and a foot that hangs
  from no leg, however deep, is `UnfittedFoot`. Check the limb radii and the torso
  and head sizes against the skin. Use
  `Ragdoll::resolve_scaled(world, root, body, rules, units_per_metre)` and
  `RestRules::scaled(units_per_metre)` to convert SI tuning. Scale the model,
  gravity, world colliders, hit velocity and movement in the game. Keep model
  scale distinct from units per metre when a mesh also needs resizing.
- After animation call `push(world, contact, delta_velocity, response_rules)`.
  On `Push::Catch`, keep the clip and call `advance_catch(world, dt)` over a
  fresh pose each frame until `CatchStep::finished`. Pass its displacement
  through the movement controller. One isolated joint simulates the nearest
  non-pelvis segment. It contributes rotation alongside a protective brace,
  with no scenery contacts or competing root motion. A second light push
  during a catch returns `AlreadyActive`. On a body that is already physical,
  `push` applies one more bounded hit, wakes it and returns `Push::Struck`. On `Push::Fall`, use step 3 above.
  Both `activate` and `teardown` clean up a catch. Represent stairs with
  individual solid treads so the physical body can hit each one.
- Keep a fresh `RestWindow` for each fall. Its `write_pose` can replace step 6
  and holds a single world pose once the body settles. Continue observing
  support and motion. For a transfer on an unchanged root, save `current_pose`
  before the write and call `limit_handover(world, &previous, &rules)` after it.
  It shortens the blend until every joint origin moves within the configured
  distance. It never limits solver velocities.
- For a bounded rise, use the same held pose writer after moving the root
  in step 8. Capture `begin_rise(world, basis, idle, rules)` before teardown.
  Call `Rise::sample(&rig, world, fraction, height_at, clear)` once per display
  frame. It asks `clear(world, &Envelope)` about each bar of every pose shown;
  leave the ground out of it. Repeat the fraction on `RiseStep::Approaching` and
  go on after `Reached`. On `Blocked` the pose from before the call is back: call
  `activate` with no velocity. That pose was clear when an earlier sample showed
  it; the one before the first sample was never asked about.
  `recovery_clearance` has gaps on long limbs, `recovery_envelope` has none: it
  covers a box with four bars along its bone, which reach past the box's faces
  (on the compact body by up to 5 cm in front and behind, 2 cm at the sides and
  10 cm at the ends). A side start rolls onto the belly first. Resume
  clips only after `Reached` at fraction 1.
- A hard landing can press a part about 4 cm into a solid for under 0.1 s, at
  120 Hz with 6 substeps; `measure_floor` reports it for the ground it is given.
  Slower ticks or thin solids are riskier, since the parts have no swept
  collision detection (reasoned, not measured).

**Avian.** One Avian in the workspace, default features off; the crate takes
`3d`, `parry-f32` and `xpbd_joints`. A game pins the same Avian, or it builds two
whose types do not mix. `sleep_linear` holds under any `PhysicsLengthUnit`:
`activate` divides by it what Avian multiplies.

### `gt_stream`: big models on the GPU within the VRAM budget

| | |
|---|---|
| Plugins | `StreamPlugin<S> { run_in, rules, assumed_card_gb, fallback_rest_gb, vram_cap_gb, entering, asset_path, log_noun, log_nouns }` (`new(run_in)`); `RamFillPlugin<S> { loading, root, headroom_bytes, reads_in_flight, log_noun, log_nouns }` (native; `new(loading)`; **before** `DefaultPlugins`) |
| Resource | `StreamedModels`. Ask: `want`, `pin`, `prefill`, `near`, `estimate`, `next_prefill`; show: `scene`, `settled`; loading screen and relocation: `entered`, `relocating`, `still_relocating`, `relocated`, `is_relocating`, `relocation_room`; set up and feed (the plugin does): `new`, `entering`, `with_rules`, `set_budget`, `apply_reading`, `note_usage`; other allocations: `allocation_room`, `extra_room`, `reserve_extra`, `extra_reserved`, `release_extra`; read: `budget`, `used`, `resident_bytes`, `driver_usage`, `first_reading`, `rules`; tests: `plan`, `measured`, `insert_resident`, `last_shown`; `RamFill { is_full, failed, file_lens, skipped }` (native; tests of a loading screen: `test_pending`, `test_done`) |
| Hooks | `StreamRules` (`rules`), `run_in`, `asset_path`, `log_noun`, `log_nouns`, `RamFiles` (the files to fill), `loading`, `headroom_bytes`, `reads_in_flight`; the `StreamSystems` set; the `StreamTraffic` message (`Loading`, `Left`, `Landed`) |
| Also | `VramReading`, `read_vram`, `live_budget`, `fallback_budget`, `recover_from_out_of_memory`, `Admission`, `RAM_SOURCE`, `from_ram`, `RamDir` (native) |
| Flags | None |

- **Asking.** Each frame, for each model a caller would show, `want(path,
  distance)`: `distance` is how far the asker is from where the model shows;
  `<= 0` is showing now (and stamps it shown), more is wanted ahead of showing
  (Roadside asks from 40 m out). Every caller must measure alike: models queue
  and make way by it. The smallest ask of a frame stands. Show `scene(path)` once
  it is `Some` (spawn a `WorldAssetRoot`), keep your stand-in until then, and
  despawn the instance when the model is evicted (`scene` turns `None`): the GPU
  copy is freed only when the last handle goes. `near` orders the prefill within
  `prefill_lead`; `prefill` proposes a file to the next plan, one at a time
  (`next_prefill(order)` picks it); `pin` loads first, within the budget, and
  never makes way (only a budget shrunk below the resident models drops it).
- **The plan, once a frame in `Last`:** pinned first, then the nearest ask, then
  the prefill. A wanted model may drop models that nobody wants, or that are
  wanted further out, and that have not shown for `keep_seconds` (one never
  shown, at once). Resident models over a shrunk budget leave one a plan, least
  recently shown first, unpinned before pinned. A prefill only fills room
  `headroom_gb` short of the budget and never evicts.
- **The budget.** Once a second (four times while an extra reserve is held) the
  driver's `VK_EXT_memory_budget` reading, capped by `vram_cap_gb`, less the
  most the rest of the game has used and `margin_gb`. Dropped bytes count until
  a reading shows them gone, and after `free_wait_seconds` stop holding room
  (one wanted model at a time may try that room). The reading is Vulkan only
  (Linux, Windows, Android, FreeBSD); elsewhere, or without the extension
  (wgpu-hal drops it on Mesa's AMD driver, RADV, so AMD cards on that driver get
  no reading), the fallback `assumed_card_gb - fallback_rest_gb - margin_gb`
  stays. A reading taken while a model uploads does not move the budget.
  The backend queries in `gt_stream` borrow wgpu's native handles.
- **Metal on macOS.** `read_metal_working_set(&RenderDevice)` returns
  `Option<MetalWorkingSet>` for the device selected by Bevy. Its
  `recommended` and `allocated` fields are in bytes. `remaining()` saturates
  at zero. With `unified`, also leave room for the CPU and other applications.
  This estimate is for choosing a working set. The streaming ledger continues
  to use its existing fallback without a live VRAM reading. Unsupported queries
  return `None`. With both Rust targets installed, `pwq test -- --check-metal`
  type-checks the Metal path for Apple Silicon and Intel Macs. On a cross host,
  pass `--config PATH` after `--check-metal` for Cargo's target C compiler,
  archiver and Darwin headers. This check doesn't link or run a Mac executable.
- **Loading.** Admitted models load through `asset_path(path)` with meshes and
  materials in the main world only, are measured when the load finishes
  (vertices, indices and the five core PBR maps; with a `pbr_*_textures` feature
  on, those images go unmeasured; an image that several models share counts for
  the first one measured, `ImageOwners`), and are handed to the render world
  `upload_bytes_per_frame` at a time (a larger part goes alone): Bevy's mesh
  allocator uploads every mesh extracted in a frame at once, whatever
  `RenderAssetBytesPerFrame` says. A model is resident, and `scene` returns it,
  once the render world has prepared every mesh and image.
- **Loading screen and relocation.** `entering: true` keeps `headroom_gb` free
  until `entered()`. `relocating(now)` (a respawn, a load, a teleport) stops
  admissions and drops unwanted resident models until `relocation_room()` (the
  driver shows `relocation_free_gb` free); `still_relocating(now)` each frame the
  relocation is still pending restarts its watchdog; `relocated(now)` holds
  admissions `settle_seconds` more. A relocation never applied is released after
  `orphaned_relocation_seconds`, with a warning (a bug). `now` is
  `Time<Real>::elapsed_secs()`, the plan's clock.
- **Other large allocations** (shadow maps): `extra_room(bytes, cap_gb)` says
  whether they fit beside the admitted models, `reserve_extra` holds that room
  (call it before `StreamSystems` in `Last`), and `release_extra()` lets it go
  after the next reading.
- **Out of memory.**
  `app.insert_resource(RenderErrorHandler(gt_stream::recover_from_out_of_memory))`:
  an out-of-memory render error (or a validation error within 2 s of one) drops
  every model and the render world's texture cache, lowers the budget by
  `oom_squeeze_gb` for the run and renders on; a fourth within 60 s quits, as
  Bevy does with any render error. An app has one handler, so the plugin does not
  install it.
- **The `ram://` fill (native).** `RamFillPlugin` before `DefaultPlugins` reads
  each file of `RamFiles` into RAM, `reads_in_flight` at a time in list order,
  while `headroom_bytes` of the machine's free RAM would stay free (Linux
  `MemAvailable`; other systems page memory out, so every file is read); the
  first file that does not fit leaves the rest on disk. Load your big files
  through `from_ram(path)` (also `StreamPlugin::asset_path`): from RAM when
  filled, from disk otherwise, so no file is opened during play. Hold your
  loading screen until `RamFill::is_full()`; `failed()` names a file that could
  not be read; `file_lens()` sizes each file for `StreamedModels::estimate`.
  Collection runs only in `loading`. Insert `RamFiles` before `Startup`
  (the plugin starts with an empty list); `reads_in_flight` is at least 1.
- **What the game supplies:** model files split so that no primitive is over 8 MB
  (each part is sent whole); `MeshAllocatorSettings` that give large meshes
  their own buffers (Roadside: 128 MiB slabs, a 4 MiB own-buffer threshold) and
  `WgpuSettings::memory_hints` `Manual` with 32-128 MiB blocks, so freed models
  reach the driver; and each file's size by `estimate(path, file_len)` before the
  first plan (a model never estimated counts 0 bytes until measured).
- The log lines call a model `log_noun` and several `log_nouns`.
- No starter uses it: neither has a glTF model.

### `gt_synth`: sound clips with no audio files

| | |
|---|---|
| Build | `encode_wav(rate, count, samples)`, `primed(wav)`, `PRIME_SAMPLES` (512), `XorShift64`, `render`, `once`, `seamless`, `RATE` (22,050) |
| Voices | `footstep(Surface, Tread)`, `step`, `door`, `engine`, `ready_signal`, `menu_tick`, `menu_confirm`, `voice(seed, &[Note], rough, tremolo)`, `boom`, `burst(Burst)`, `rotor_loop` |
| Data | `Surface` (`ALL`, eight grounds), `Heel`, `Texture`, `Tread` (`WALK`, `RUN`, `CRAWL`), `Burst` (`LIGHT`, `HEAVY`); the wind's `Puff`, `Flap`, `Whistle`, `Tone`, `Rustle`, `Creak`, `Odds` and their banks |
| Wind | `GustScheduler` (`advance(gust, dt, exposed)`), `GustBank` (`STOCK`, `rate`, `variants`, `voices`), `Gusted`, `Family`, `Cadence` |
| Plugin, flags | none: std only |

- **Clips are bytes.** Each voice returns mono 16-bit PCM WAV as `Arc<[u8]>`. Make
  them once at startup and add them as `AudioSource { bytes }`; the game needs
  Bevy's `wav` feature (the `3d` profile has none). A clip is a pure function of
  its numbers and seed, so a test can hash it.
- **One-shots are primed.** Bevy 0.20.1 (`bevy_audio` `audio_output.rs`) makes a
  `Player` on the mixer and only then appends the decoder; rodio 0.22.2 sets up the
  mixer's rate converter at that moment (`Mixer::add`, `uniform.rs` `bootstrap`) on the
  empty keep-alive queue, whose `Empty` source always says 512 samples at 48,000 Hz
  (rodio `source/empty.rs`), whatever the output's rate. So the first 512 samples of any clip
  that is not 48,000 Hz are converted as if it were: a 22,050 Hz clip on a 48 kHz output
  plays them unconverted, about 2.2 times too fast, and the rest is resampled right; a one-shot under a thousand samples (the 771-sample
  `menu_tick`) is nearly all in the fast part. A one-shot therefore starts with
  `PRIME_SAMPLES` (512) zeros, which the unconverted span eats: 10.7 ms of latency and
  1,024 bytes a clip, tested at 48 and 44.1 kHz by the investigator
  (`~/Projects/Hobby/rp-wt/reports/audio-rate-investigation.md`). `once`, `footstep`,
  `step`, `door`, `voice`, `ready_signal`, `menu_tick`, `menu_confirm`, `boom` and
  `burst` are primed. `seamless`, `engine` and `rotor_loop` are loops and are not (a lead
  would be a gap at the seam; only their first 512 samples are fast, for about 10 ms); `render` is not, for it makes both. A game's own one-shot
  made with `render` or `encode_wav` (a call, a nut hit, a gust's `GustBank::voices`) is
  `primed(&clip)`, once: a clip from `once` or a stock voice is primed already. The
  constant goes once Bevy appends before the mixer add (upstream or a `[patch]`); a
  walk that times a cue allows for the 10.7 ms and no longer needs a matched filter for
  the fast start.
- **Footsteps.** A `Surface` is a heel thud under one `Texture` (brush, soil,
  squelch, crunch, click, knock, clacks, clang) with its numbers; `drag` adds a
  crawl's scrape, `min_seconds` lets metal ring on, `salt` gives each surface its
  own grain. Map your ground kinds to the stock `Surface::ALL` or to your own.
  Pitch each step a few percent apart (a playback speed of 0.93-1.11) so a walk
  does not repeat.
- **UI cues.** `menu_tick` (35 ms) is a soft noise click with no tone, for a
  cursor that moves and repeats; `menu_confirm` (0.22 s) is two rising pings in
  `ready_signal`'s family, shorter and quieter, for a choice taken.
- **Loops.** `engine` (1 s) is an idle: raise its speed and volume with the
  load. `rotor_loop` (2 s) is at full speed: slow it as the rotor spins down.
  Both are whole cycles, so they loop. `seamless` makes such a loop from any
  `f(t, noise)`: it runs the loop once before recording, so its filters start
  where they end.
- **Wind.** Each frame, feed `GustScheduler::advance` the gust you want heard (0
  in a calm) and play each `Gusted` one-shot at its `volume`; a calm drops the
  gust's generator, so the next gust is new. Leave headroom: overlapping
  one-shots each peak at their volume (the stock gains were tuned for a mix that
  scales overlapping peaks to sum to at most 0.3; gt_synth does not mix).
- **What the game supplies:** when each clip plays, where, and how loud
  (`gt_sound`'s law and budget, or its own sinks).

### `gt_anim`: helpers for skinned characters

| | |
|---|---|
| Roles | `BoneRole` (14 roles; `ALL`, `COUNT`, `mirror`), `RoleNames` (`new`, `name`, `role`) |
| Stride | `FootCycle` (`Planted`, `Stride(Stance)`, `Lifted`), `Stance`, `StrideRules`, `contact_weight`, `swing_lift`, `advance_phase` |
| Walking | `WalkState::advance`, `WalkRules`, `WalkFrame`, `WalkRig::{bind, pose, planted, reset}`, `Ground`, `WalkError` |
| Legs | `solve_two_link`, `solve_leg(.., reach)`, `turn_joints`, `aim_end`, `LegBones`, `bind_legs` |
| Visible rig budget | `RigRange::candidate`, `RigCandidate<Id>`, `select_rigs` |
| Unseen rigs | `UnseenRigPlugin`, `UnseenRigSystems::{Note, Freeze}`, `SeenRigs` (`is_seen`, `mark_seen`, `is_known`), `UnseenRig` (`graph`), the systems `note_seen_rigs` and `freeze_unseen_rigs` |
| Overlay | `RolePose` (`STILL`, `role`), `OverlayRig` (`new`), `RoleBone` (`role`, `body`, `is_held`), `tag_role_bones` with `OverlayTree`, `OverlayPlugin`, `OverlaySystems::{Capture, Lay}`, the systems `capture_held`, `lay_roots`, `lay_bones`, and the maths `posed_root`, `posed_bone` |
| Plugin | `UnseenRigPlugin`, `OverlayPlugin` |
| Flags | none |

- **Roles.** `BoneRole` is the 14 bones every human rig has, in an order a table
  indexed by `role as usize` can rely on. `RoleNames` is one rig's name for each; the
  crate has no preset. A game that also uses `gt_ragdoll` passes the same names to both.
- **Stride.** A stride phase (0 to 1) advances with the distance walked
  (`advance_phase`, given the ground one whole clip covers), so the feet follow the
  ground, not the clock, and run back when the body steps against its facing. Per
  frame, `contact_weight` says how much a foot is down and `swing_lift` how far the
  foot lifts on sticky ground, from the clip's `FootCycle`. The right foot is half a
  phase behind the left.
- **Two-bone IK over clips.** `solve_two_link` returns the world turns that
  bring a chain's end to a point, keeping both bone lengths (`solve_leg` is the same
  with the end moved at most `reach`); `turn_joints` and `aim_end` turn them into the
  joints' local rotations. Write after the clips (`AnimationSystems`) and before
  `TransformSystems::Propagate`; read the bones' world poses with
  `TransformHelper`. The turns are world turns, so call `turn_joints` with the
  local rotations before you write any of them. IK written over a clip that a
  paused or frozen frame does not rewrite accumulates, so keep the shown pose and
  restore it on such frames (a frozen rig's `AnimationTransitions` also keep
  advancing in Bevy: hold them aside while it is frozen). `bind_legs` finds the
  hips and both legs by `RoleNames` at scene readiness, before any clip has posed
  the rig, and measures each ankle's height over the sole (it refuses a leg whose
  sole is not within `max_sole`).
- **Walking over a clip.** Bind a Y-up, +Z-facing model at rest with
  `WalkRig::bind`, the same arguments as `bind_legs`. Supply hips, both legs,
  both upper arms and a chest or spine. Set `WalkRules::units_per_metre` to the
  world's scale and `cycle_metres` to the distance covered by two steps.
  Call `WalkState::advance(&rules, cycle, delta_xz, forward_xz, seconds)` once
  before animation, using accepted world movement. Keep the stride cycle through
  the stop with zero movement so the weight eases out. A stop counts only after
  0.1 s without movement, so a body moved less often than it is drawn walks on.
  Seek the walk clip by
  `phase` and give idle the complement of `weight`.
  After animation, call `rig.pose(&rules, &frame, &helper, &locals, ground)`
  with a fresh clip pose. The callback takes world XZ and returns
  `Option<Ground>` with world height and an upward normal. Select a walkable
  tread or platform in the game. Apply all ten returned local transforms with a
  separate mutable query (use a `ParamSet`) before propagation. Freeze the result
  on pause. Skip the layer in flight and reset contacts on ownership changes or
  teleports. On `WalkError` the caller can keep the clip and reset stale locks.
  A foot stands where it landed or takes a step: up, over to its landing, down.
  It clears steps up to `max_step`, looking `step_reach` along the travel, so the
  ground callback is also sampled around a stepping foot: 24 more calls each, and
  48 on a frame where its step starts or its landing is chosen. `None` among these
  samples is skipped; no ground under the foot itself is `InvalidGround`. A planted
  foot more than `max_stray` from the clip's, or turned more than `max_turn` from
  it, steps over to it in `step_seconds`, one foot at a time unless a body under
  way is leaving it behind, so a body that turns on the spot steps round. `planted()`
  tells which feet stand. A walk starts at the phase where one foot passes the
  other. Knees bend toward the model's +Z. The standing feet set the heights the
  pelvis can have; a stepping foot narrows them as far as it can and then falls
  short of its target by a few centimetres. `Unreachable` means that no height
  serves the standing feet. Tune `ankle_width`, `narrowing` and `flexion` per clip.
- **Visible rig budget.** For each eligible character, give `RigRange::candidate`
  its stable ID, squared distance from the eye and whether it already has a rig.
  Supply `enter` and `keep` as ordinary distances in the same world units.
  A wider `keep` range prevents swapping at the distance cutoff. A
  `keep_weight` below 1 reduces the squared distance used for ranking an
  existing rig, so a small camera movement need not change who gets a slot.
  Give `select_rigs` a reusable vector of candidates and a slot count. It
  drains the vector and returns the selected IDs in unspecified order.
  For views sharing a budget, submit each character once using the nearest
  eye that sees it. Keep visibility, model loading and clocks in the game.
  Keep the simple mesh until every part of the replacement can draw, and
  use the current stride when a rig returns.
- **Unseen rigs.** Bevy evaluates every bone of every rig each frame, seen or
  not. In `PostUpdate`, after the camera and light visibility checks (a rig whose
  shadow is seen counts as seen), `Note` records which players have a skinned mesh
  in a view and `Freeze` takes the `AnimationGraphHandle` off the players with
  none, keeping it in `UnseenRig`, and puts it back on the next frame a mesh is
  seen (or once no mesh is known for the player). It acts at the next frame's
  animation, so a rig coming into view shows its last pose for one frame. A
  player no skinned mesh is known to belong to always runs. A game whose rig
  copies another's `AnimationPlayer` (a far copy of a near rig) marks the source
  seen while the copy is, in a system `.after(Note).before(Freeze)`. Clips hold
  still while a rig is frozen, so no gameplay may wait on a frozen clip's
  progress.
- **How the pose overlay runs.** Put an `OverlayRig::new(names)` on a body's model (its
  child) and call `tag_role_bones(commands, model, &tree)` from your scene-ready observer:
  each descendant named like a role gets a `RoleBone`. While the body has a `RolePose`,
  `Capture` holds the model's transform and each role bone's turn as they were when the
  pose first appeared, and `Lay` poses the model (`posed_root`) and each bone
  (`posed_bone`) over that held pose every frame, after the clips have written theirs.
  When the `RolePose` goes (removed, or the body is no longer there), `Lay` gives the held
  transforms back that frame and the clip takes over. A pose replaced within one frame is
  not held twice; a model with no `OverlayRig`, and a bone tagged after the pose began (it
  is held from the next `Capture`), are handled; a bone whose body is gone gets its held
  turn back.
- **Order.** The game's writer of `RolePose`, then `Capture`, then `Lay`, in `PostUpdate`
  before transform propagation; `OverlayPlugin` only puts `Capture` before `Lay`, the game
  orders them against its own systems, with a sync point between its writer and `Capture`
  (a `RolePose` inserted in a frame is held in that frame). The three systems are public,
  so a headless game test can chain them without the plugin.
- **Overlay, part 1: the maths.** `RolePose` is a body's pose by role: the turn of each
  `BoneRole` (in the model's axes), and the model root's `offset`, `turn` and `scale` in
  the axes of `frame` (the pose's own heading, in the body's space). `posed_root` lays it
  over the model's transform as the pose found it, and `posed_bone` over a bone's turn;
  `keeps_lie` makes a model already lying only scale, not topple twice. The component's
  presence is the trigger: the game writes it each frame and the crate says nothing of
  what the pose is for.
- **What the game supplies:** each rig's `RoleNames`; its gaits mapped to
  `FootCycle`s, with the stances and cycle lengths of its own clips.

### `gt_atmos`: the clock, the sky, the weather, the wind and the ground fog

| | |
|---|---|
| Logic | `Clock`, `SunPath`, `Climate`, `Sky`, `Conditions`, `GroundWater`, `Ramp`, `level`, `SkyLight`, `SkyLook`, `gust`, `wind_velocity`, `wind_strength`, `GUST_SLOT`, `FULL_BEND`, `WEEK`, `FogLaw` (`DEFAULT`, `night_fog`, `tendency`, `cloud_cover`, `overview_fade`, `sky_light`, `drift`, `extinction`, `validate`), `FogLook` (`shape`, `settled`, `validate`), `FOG_SOURCES`, `FOG_EXTRA`, `wind_bend` |
| Plugin | `AtmosPlugin::new(Atmos)`; `plant_wind: Option<WindBend>` (`None`), `fog: Option<FogPass>` (`None`: `FogPass { fragment: FogFragment, look: FogLook }`; adds the `FogRenderPlugin` pass); no flags |
| Resources | `Atmos` (the numbers), `WorldClock`, `Weather`, `Wind`, `ClockRate`; with `plant_wind`: `WindBend`, `WindBuffer`; with `fog`: `DenseFog`, `ViewGround` (the game's inputs); the game inserts `FogField`, `FogOverlay` (images the pass will read) |
| Components | `SkySun`, `SkyMoon`, `SkyCamera`, `GroundFog` (`new(&FogLook)`, `clear_ground_fog`) |
| Hooks | `AtmosSystems::Sky` (`advance_clock`, `blow_wind`, `light_the_sky`, chained), `AtmosSystems::Prepare` (`prepare_wind_buffer`, `Startup`) and `AtmosSystems::Bend` (`bend_wind`, after `Sky`), `AtmosSystems::Fog` (`feed_ground_fog`, after `Sky`), `start_clock`, the bundles `sun_light`, `moon_light`, `sky_atmosphere`; `SHADER_MODULES`, `ShaderModule`, `DEFAULT_FRAGMENT` (the WESL library `gt_atmos::plugin::fog::{types, noise, sample, light, layer, clouds, bend}` and the default fragment), `fog_layout_entries(multisampled)` (the pass's bind group), `FogRenderPlugin` |

- **Starting.** Add `start_clock` to `OnEnter` of your playing state and spawn the
  sky there (`sky_atmosphere`, `sun_light`, `moon_light`, your components beside
  them). Gate `AtmosSystems::Sky` with your pause. Nothing but `Atmos` and
  `ClockRate` exists before `start_clock`: on a splash read
  `Option<Res<WorldClock>>`.
- **Time.** Save `WorldClock::hours()` and restore it with `WorldClock::at`. A story
  holds the clock (`hold`), releases it with the hours it skipped (`release`), or
  skips to the next hour of the day (`skip_to`, never back, so the days keep their
  order). A time-lapse key sets `ClockRate` before the set.
- **Weather is a pure function of the clock**, so it needs no save and freezes with
  the pause: `atmos.weather(&clock)`, `daylight`, `ground_wetness` and
  `ground_water` read the clock at the moment of asking, right after a load too.
  `Atmos::climate` holds the seed, the share of rainy days in a spell and the
  first day's sky (`None` rolls it like any other).
- **Wetness for surfaces.** `ground_water(..).lanes()` is `[wet, puddles, raining,
  0]` for a surface's uniform: your system writes it where your materials want it,
  only when a lane moves by a step (a material write re-prepares it). `Ramp` and
  `level` model any quantity that rises in the rain and drains after.
- **Wind.** `Wind::strength` is the speed over `FULL_BEND`, at most 1.5; scale your
  bending by your own numbers. `Wind::seconds` is real time, so it starts again with
  each run.
- **The plants' wind bend.** `AtmosPlugin { plant_wind: Some(WindBend::default()), .. }` keeps
  a `WindBuffer`: a storage buffer of two `vec4`s, the wind now and a frame ago (`xy` the
  downwind bend in metres at a 1 m tip, `z` the wind's seconds, `w` the gust), written each
  frame by `bend_wind` in `AtmosSystems::Bend` and made at `Startup` in
  `AtmosSystems::Prepare` (order the plant material that takes the handle after it). The
  crate gates neither: `Bend` runs paused too, where the wind holds still, so the motion
  vectors settle; put the set behind your own state to change that. `wind_bend` is the
  number (`direction * (calm + per_strength * strength)`), and the vertex function `bent`
  is the WESL module `gt_atmos::plugin::fog::bend` (`import
  gt_atmos::plugin::fog::bend::bent;`, a `mat4x4` world matrix, the local position, the
  wind `vec4` and the game's `fold`; the library is embedded, so an edit needs a rebuild).
  A game's offline shader test serves the module from `SHADER_MODULES`.
- **The ground fog's component and feed.** `GroundFog` is the per-camera uniform, seventeen
  `vec4`s (272 bytes): `field`, `weather`, `shape`, `wind`, `ambient`, `clear_box`, `clouds`,
  `settled`, `source_look`, `sources` (`FOG_SOURCES`) and `extra` (`FOG_EXTRA`, the game's
  lanes, never read). Spawn it on a `SkyCamera` as `GroundFog::new(&look)` (the lanes the look
  fixes). With `AtmosPlugin::fog` set, `feed_ground_fog` in `AtmosSystems::Fog` (after `Sky`,
  once `WorldClock` exists) writes `weather` (the tendency and the overview fade), `clouds`,
  the drift into `wind`, `ambient` (the sky light times the camera's exposure over pi),
  `sources` and `source_look` from `DenseFog` (the game writes the nearest sources). The game
  writes `ViewGround(Some(height))` each frame, the ground under the view: with `None`
  nothing is written. A camera without `SkyCamera` is left alone. `clear_ground_fog(&mut
  fog)` zeroes the extinction of both layers, the clouds and the sources for an interior (the
  game clears its own `extra` lanes); take the `SkyCamera` marker off the camera too. Order
  your own feed of the `extra` lanes `.before(AtmosSystems::Fog)`. `FogPass::look` is
  validated at build (`AtmosPlugin.fog.look.<field>`).
- **Ground fog and clouds: the pass.** With `AtmosPlugin::fog` set the crate also draws the fog:
  `FogRenderPlugin` (added by `AtmosPlugin`; nothing happens in a headless app with no
  `RenderApp`, so add the plugin after `DefaultPlugins`) extracts `GroundFog`, `FogField` and
  `FogOverlay` and draws a fullscreen march in `Core3d` after `MainPass` and before
  `EarlyPostProcess`, over the opaque scene and the sky, with the main pass's viewport and its
  `MainPassResolutionOverride`, `LoadOp::Load` and a premultiplied blend; its GPU span is
  `ground_fog`. The game inserts `FogField(Handle<Image>)` (r + g: the surface height in two
  halves, b: the fog's affinity, a: the settled share) and, for a fragment of its own,
  `FogOverlay(Handle<Image>)`; with no overlay the pass binds Bevy's one-texel white image, and
  while an overlay's image is not on the GPU yet nothing is drawn. `FogPass::fragment` is
  `FogFragment::Default` (the crate's, embedded at `embedded://gt_atmos/plugin/fog/fog.wesl`: the
  ground fog and the clouds composited by the ray's direction, no overlay read) or
  `FogFragment::Path(asset path)`.
- **The WESL library** (`src/plugin/fog/*.wesl`, registered with `load_shader_library!`, so a
  library edit needs a rebuild; it is `SHADER_MODULES`' strings for a game's offline test).
  `types`: `GroundFog` and the pass's bindings (group 1: 0 the uniform, 1 `depth_texture`,
  `@if(MULTISAMPLED)` multisampled, 2 `field_texture`, 3 `field_sampler`, 4 `overlay`, 5
  `overlay_sampler`); `noise`: `hash2`, `hash3`, `noise2`, `noise3`, `henyey_greenstein`, `PI`;
  `sample`: `FogSample`, `thicken`, `dense_over_sources`, `outside_clear_box`, `sample_fog`;
  `light`: `light_radiance` (through the atmosphere under `@if(ATMOSPHERE)`),
  `sample_transmittance_lut`, `Direct`, `direct_light`, `light_fog`, `ALBEDO`; `layer`:
  `march_ground_fog`, `MAX_STEPS`, `FAR`, `SLOPE`, `LIGHT_REUSE`; `clouds`: `CloudLayer`,
  `cloud_layer`, `cloud_density`, `light_cloud`, `march_clouds`, `CLOUD_*`; `bend` as above. The
  march steps, the three cloud layers and the albedos are WESL constants: a look change is an edit
  there.
- **How to add a fog term to a game's fragment.** Write a fragment that imports the library, as
  `plugin/fog/fog.wesl` does (copy it: about 30 lines), compute your term from `ground.extra[0..3]`
  (the four lanes only the game writes, through its own feed `.before(AtmosSystems::Fog)`) and
  `overlay` (one texture, the game's), and composite it with `march_ground_fog` and
  `march_clouds` as you like. Point `FogPass::fragment` at it with `FogFragment::Path`. Bind
  nothing else: the pass's bind group is the six entries of `fog_layout_entries`. Keep the
  library's rule: derivatives only at the top of a fragment (the march takes none).
- **The offline harness** (`crates/gt_atmos/tests/fog_shader.rs`, `#[ignore]`: it reads Bevy's
  shaders from the cargo registry; run `cargo test -p gt_atmos --test fog_shader -- --ignored`).
  It compiles the default fragment and `tests/fog_library.wesl` (which calls every library
  function and reads every binding, as WESL strips what nothing calls) in the four sets of
  `MULTISAMPLED` x `ATMOSPHERE`, the bend in forward and prepass, validates each with naga,
  and holds the WGSL `GroundFog` to the Rust one (names, offsets, the arrays, 272 bytes) and the
  pass's bind group to the shader's group 1 in kind. Its `BEVY` constant must follow the locked
  Bevy (`the_imported_bevy_is_the_locked_one`). A game's own offline test serves
  `gt_atmos::plugin::fog::*` from `SHADER_MODULES`; wesl's mangler writes a declaration
  `march_ground_fog` of `layer` as `_1gt_atmos_plugin_fog_layer__2march_ground_fog` (`_<n>`
  before a name of `n` underscores), pinned by `the_modules_prefix_is_the_manglers`.
- **Schedule.** `AtmosSystems::Sky` (clock, wind, lights) -> `AtmosSystems::Fog` (`feed_ground_fog`,
  after `Sky`, once `WorldClock` exists; the game's own lanes before it) and `AtmosSystems::Bend`
  (after `Sky`, run paused too). Gate the sets with your own states; the crate gates none.
- **The uniform's lanes**, in order (`vec4` each): `field` (field origin x, z, one over its
  extent, spare), `weather` (tendency, overview fade), `shape` (layer top range, extinction
  range), `wind` (accumulated drift x, z, churn phase), `ambient` (exposed sky light),
  `clear_box` (centre x, z, half extents; no fog inside), `clouds` (cover, rain darkening),
  `settled` (the settled fog's top range and extinction range), `source_look` (the dense
  sources' top, 0 while none gives off, and their extinction), `sources` x 4 (x, z, radius,
  strength) and `extra` x 4 (the game's).
- **The sky's light.** `light_the_sky` places the two lights, hands shadows to
  whichever is up and sets the exposure and the distance fog's colours of every
  camera marked `SkyCamera`. Take the marker off a camera to fix its exposure and
  fog (an interior); give it back when it leaves.
- **The ground fog's law.** `Atmos::fog` is a `FogLaw`: when the fog gathers at night and
  lifts after dawn (`night_fog`, `tendency`), the cloud cover of the weather's cloudiness
  (`cloud_cover`), the fade of the fog as a camera climbs (`overview_fade`), the sky light
  the fog is lit by (`sky_light`) and how the banks drift and churn (`drift`); `FogLaw::DEFAULT`
  holds the numbers it was tuned with. A `FogLook` is the shape of the layers a camera sees (the
  tops and visibilities, in metres, and the three numbers a world owns: the clear box and the
  fog field's corner and side); its `shape` and `settled` make the uniform's lanes.
  `validate` names the field it refuses; `Atmos::validate` reaches the law.
- **Exact numbers.** The blends and the veer follow glam's order of operations, the
  gust's length and peak the monotonic one; a test compares the glam-order helpers
  and the sky's light law with glam's own, bit for bit.
- **What the game supplies:** the numbers (`Atmos`), the spawn, the pause, the
  time-lapse key, the interiors and every consumer (HUD, lamps, surfaces, sounds).

### `gt_vfx`: a seeded blast and mesh wrecking

| | |
|---|---|
| Bends (no plugin) | `squash`, `twist`, `sag`, `scorch`, `Footprint`, `Bounds`, `Deformation::{apply, wring}` |
| Mesh (no plugin) | `VertexData::{from_mesh, write_to, deformed}`, `deformed_mesh` |
| Look | `BlastLook` (`Glow`, `Haze`, `Shard`, `FlashLook`, `STAGES`), `at_exposure`, `REFERENCE_EV100`, `validate` |
| Plugin | `VfxPlugin { look, ground }`, `VfxPlugin::new(ground)` |
| Messages | `Blast { at, size }` |
| Components | `Smoulder`, `BlastRoot`, `Particle` (`Mote`) |
| Hooks | `ground` (a closure); `VfxSystems`; `clear_blasts` |
| Flags | none |
| Also | `mix`, `unit` |

- **Bends.** Each moves or tints one point in the owner's local space; `Deformation` runs one
  at a progress from 0 (intact) to 1, so an animation is the same call with a growing progress;
  points a bend leaves alone come back bit for bit.
- **Bending a mesh.** Normals and tangents follow the surface through a finite-difference
  Jacobian in cofactor form (a box pressed flat keeps finite normals; handedness is kept).
  Vertices a bend leaves alone keep every bit. Pass the mesh's placement under its owner as
  `to_bounds`. `deformed_mesh` clones, so it never writes a shared asset. A bend costs about
  seven evaluations per vertex: bend a big mesh a slice a frame (`VertexData` slices) and keep
  the bent copy.
- **The look.** Glows are in physical units, tuned for EV100 13 (a bright day): a game at another
  exposure passes `BlastLook::default().at_exposure(its_ev100)`. Fire and sparks are lit, black,
  matte and additive, so only the glow adds to what is behind; smoke is alpha-blended.
  `validate` names the field it refuses.
- **The blast.** A flash that fades as a square over `fade`; 16 fireball puffs that swell and cool
  through five materials; 28 sparks that streak along their arcs and end on the ground; 9 shards
  that tumble, bounce back up at 0.3 of their fall, losing half their slide and spin, and settle; 14 smoke puffs that rise,
  spread and thin for up to 9.5 s. One kit of two meshes and a dozen materials is shared by every
  blast. Each blast is numbered from 1 per run, and the number seeds every part. A `Smoulder` on
  a wreck (with a `GlobalTransform` and a `Visibility`; it smoulders only while its inherited visibility is on) gives off a
  wisp, three sparks and a puff, every 7 to 19 s. Without `Assets<Mesh>` and `Assets<StandardMaterial>` (a headless test) there
  is no kit, and blasts are drained.
- **What the game supplies.** The ground (`ground` is called once per part per frame, so it must
  be pure); who writes `Blast` and when; the set's gate and order (`VfxSystems` runs in
  `PostUpdate` before transform propagation: put it after the systems that write `Blast`, and
  gate it on the running state); `clear_blasts` where its world goes; the sound, for example
  `gt_synth::boom` on its own `Blast` reader.

### `gt_drive`: a wheeled body

| | |
|---|---|
| Rules (data) | `DriveRules` (`STOCK`), `Chassis`, `Build`, each with `validate` |
| Tyre fit (no plugin) | `sample`, `Contact`, `heading` |
| Body | `Wheeled`, `DriveInput`, `Ground`, `Wheeled::{step, advance, controls}` |
| Autopilot | `Leg`, `autopilot`, `bend_limit`, `AutopilotRules` |
| Hull test | `PosedPillar`, `hull_blocked` |
| Seat | `Seat`, `exit_position` |
| Wheels | `pose_wheel` |

- **No plugin.** There is no system: the game calls the step each frame and keeps the keys, the
  driver, the camera and the solids.
- **Numbers.** `DriveRules::STOCK` is a 16 m/s all-terrain car (24 on a road); `Chassis` is the
  model's measurement (scale, wheelbase, hull, tyre points, wheel travel) and has no default.
  `validate` names the field it refuses.
- **The tyre fit.** `sample` stands a hull on a height function: it pitches and banks to the four
  tyres, rides high enough to clear the crests between the axles, and leaves each wheel the
  suspension travel the hull's height does not use (`Contact::suspension`).
- **The step.** One sub-step is a pure function of the state (`Wheeled`), the pose, the ground,
  the input and `collides`: it reads no clock and no random number. It applies traction (the
  throttle, the ford's slower top speed, the road's faster one, the steering by wheelbase), no
  climbing a bank steeper than `max_grip_grade` and a slide down it, then the move, the free fall
  and the landing. `advance` is the loop a frame needs: it sizes the sub-steps so the hull never
  carries further than `max_step_travel` in one, and returns the turn they added up to.
- **The ground.** A `Ground` is closures the game owns: the height, the water's depth, the road
  mask (0 to 1) and the world's half width. The car's centre stays `half_size - |half_extents|`
  inside the map. `collides` gets the posed hull and says whether it would stand in a solid; a
  turn that alone hits is dropped, and the step is retried straight.
- **Autopilot.** It reads a leg as numbers (the direction to the next waypoint, whether the car
  is backing off, the distance left, the waypoints ahead), so it works with any order follower
  (`gt_path`'s `WaypointOrder` is one: call its `steer` first, since it may end the order, then
  fill the `Leg`). The car eases off in a sharp corner, slows to the bend speed by each bend
  within the lookahead at the braking rate, and brakes in time to stop at the target.
- **The hull test.** A box on the ground plane against posed pillars: it rides over what is
  lower than `step` above its underside, passes under what is higher than `height`, measured
  along the hull's own up. The game builds the posts, so it decides which solids count (a lighter
  one is walked through).
- **The seat.** `Seat` is a component (its footprint, its height and `open`, which is the game's);
  a rider reaches it from beside, or standing on its roof. `exit_position` tries the left, right,
  back and front door spots in that order, then the roof the game passes, then the spot nearest the
  hull's height, so a stuck car never traps its driver.

### `gt_surface`: procedural surfaces

| | |
|---|---|
| Bake | `bake::torus` (periodic `value`, `gradient`, `fbm`, `worley`, `Field`), `bake::patterns` (`Sample`, stones, soil, grass, tread plates, trowel arcs, cracks), `Recipe` (every field public), `Texel`, `Maps`, `RECIPES` and the seven stock sets, `write_set`, `npy::{encode, write}` |
| Library | `gt_surface::plugin::noise` (`patch_hash`, `pcg2d`, `hash2`, `gnoise`, `fbm`, `worley`), `filter` (`band`, `stripes`, `grating`, `shows`, `inside`, `line_cover`, `groove`, `dome`, `roughen`, `specular_aa`), `layers` (`stochastic`, `stochastic_turned`, `map_mean`), `wet` (`wet_surface`, `hollow_at`, `puddle_edge`, `puddle_cover`, `puddle_rim`, `ripples`); `SHADER_LIBRARY`, `ShaderModule`, `PROCEDURAL`, `UNFILTERED` |
| Plugin | `SurfacePlugin`: registers the library under `gt_surface::plugin::<module>`; no config, no flags. Add it after `DefaultPlugins` |
| Resources | `SurfaceDetail` (`Classic`, `Procedural`, `Unfiltered`; `parse`, `name`), inserted by the game |
| Key | `SurfaceKey` (from a `SurfaceDetail`; `define` sets the shader defs on both stages) |
| Wetness | `SurfaceWater` (`wet`, `puddles`, `raining`; `lanes()`), `water_stale`, `WATER_STEP` |

- **Baked, not photographed.** Periodic noise runs on a lattice whose period
  divides the tile, so every map tiles; patterns are functions of a point of the
  tile in metres.
- **The files and the encoder.** A set is written as `<set>_albedo.npy` (size,
  size, 3: linear colour), `<set>_{height,roughness,occlusion,extra}.npy` (size,
  size: 0 to 1) and `<set>.json` (`{"tile_m": .., "height_m": ..}`), and is
  deterministic from one seed (the same on one thread or many). The game encodes
  the `.npy` into its own textures: albedo sRGB, a normal from the height at
  `height_m` over `tile_m / size`, and a surface map R occlusion, G roughness, B
  height, A the set's own channel, with a full mip chain, which `map_mean` reads.
  A game's own set is a `Recipe` with its own numbers and a stock `texel`:
  `Recipe { name: "pale_concrete", albedo: [0.3; 3], ..CONCRETE }`.

  ```rust
  for recipe in gt_surface::bake::RECIPES {
      let maps = recipe.bake(recipe.size, seed);
      gt_surface::bake::write_set(dir, &recipe, &maps)?;
  }
  ```

  | Set | Tile | Texel | What A holds |
  |---|---|---|---|
  | `steel_plate` | 3 m | 1.46 mm | the raised tread |
  | `painted_steel` | 2 m | 0.98 mm | the chip field |
  | `concrete` | 4 m | 1.95 mm | the crack depth |
  | `soil` | 3 m | 1.46 mm | the stone share |
  | `grass` | 3 m | 1.46 mm | the moss |
  | `mud` | 3 m at 1024 px | 2.9 mm | the troughs' water |
  | `asphalt` | 2 m | 0.98 mm | the polished tops |

- **The library.** Import it as `import gt_surface::plugin::filter::{band};`
  (always the full path, never `package::` or `super::`). `w` is the pixel's
  footprint in metres. `band`, `stripes` and `grating` take derivatives, so call
  them in uniform control flow. Put procedural code in whole functions chosen by
  `@if(SURFACE_PROCEDURAL) fn ... @else fn ...`, never a statement-level `@if`
  block (its `let`s collide); `from` is reserved; a branch weighted off must not
  compute NaN. `SHADER_LIBRARY` serves the package to a game's own offline shader
  test, as the crate's `tests/library_shader.rs` does for `tests/library.wesl`,
  which calls every function in each of the three variants.
- **A material on the library.** The game's material extension holds a
  `SurfaceDetail` field, carries `#[bind_group_data(SurfaceKey)]`, implements
  `From<&YourExtension> for SurfaceKey`, and calls
  `key.bind_group_data.define(descriptor)` in `specialize`, so a change of
  detail specializes the material again. The game's own `set_detail` swaps the
  maps. `Classic` must not need the library's maps: bind a 1 x 1 fallback.
- **Wet from the weather.** The game converts its weather's numbers into
  `SurfaceWater` and writes `lanes()` into its material's uniform only when
  `water_stale(current, target)` says so, reading through `Assets::get` before
  `get_mut`: `get_mut` alone marks the material changed and prepares it again.
  The crate knows no ramp, clock or rain.
- **What the game supplies.** The materials and their shaders, the maps as its
  own assets (a sampler that repeats, with anisotropy), the choice of detail
  (by GPU, preset or flag) and the weather.

## `starters/rts`: the starter game

Selection, orders, buildings, walkers of its own and the load test, built on
`gt_terrain`, `gt_collision`, `gt_path`, `gt_npc`, `gt_camera`, `gt_map`,
`gt_hud`, `gt_sound`, `gt_cutscene`, `gt_synth` and `gt_vfx`. The map is a 4 km square of rolling hills, a mesa with a 60 m
cliff, a 230 m ridge with a walkable pass through it at z = -400 (so the land
west of the ridge can be crossed to), and a level pad at
the origin for the load test and `--units`. The start view is the mesa's rim,
with the default units beside it and the town to the side.

**How it wires the crates**

- **One fill closure everywhere** ([walk.rs](starters/rts/src/walk.rs)): the
  slope from `gt_terrain` and the footprints `gt_collision` reports in a
  rectangle. `BLOCKED` when a footprint's `distance(cell centre)` is under
  `cell * SQRT_2 / 2`, or the slope is 0.7 rad or steeper; cost 3 from 0.45 rad;
  else `OPEN`.
- **The first fill** ([nav.rs](starters/rts/src/nav.rs)) starts once the demo
  sites are in the solid index: the map in 128 m tiles, 10 ms a frame, each tile
  asked for grown by one cell. It logs `Walk grid: N tiles filled in M ms` and
  inserts `GridReady`, which ends `Loading`.
- **Later fills** read `SolidsChanged`, grow each rectangle by one cell and
  merge only the rectangles that meet, so a raze and a build far apart fill two
  small rectangles rather than one box over the gap between them.
- **Movement** ([units.rs](starters/rts/src/units.rs),
  [motion.rs](starters/rts/src/motion.rs)): after `PathSystems`,
  `direction * speed * dt + separation`, the direction never normalised (a
  shorter one is how a unit brakes), cut into pieces of at most `radius / 2`. A
  piece that would enter a `BLOCKED` cell from a passable one slides along the
  one axis that stays out, or is not taken, and every piece is then pushed out
  of the solids. A unit that is in blocked ground anyway, as under a new
  building, ignores its order and walks to the nearest open cell within 16
  cells. At the end it is clamped to the map and set on the terrain's height.
- **One radius per kind** feeds both `Unit::new(radius)` and
  `NavAgent { radius }`: 0.5 m and 6 m/s for a small unit, 2 m and 8 m/s for a
  large one, every fifth of a spawn or a `--units` group.

**Flags**

- `--units N`: N units at the level pad, every fifth of them large; 0 for none.
  Without the flag, 200 stand by the start view.
- `--script <EVENTS>`: what to do and when, so a walk or a load test repeats
  exactly. Events are separated by `;`, each `<seconds> <verb> <arguments>`, in
  seconds of real time starting at zero on the first playing update. Paused
  updates do not advance the script. Nine verbs:
  `spawn N X Z [EVERY=5]` (a lattice of 5 m spots), `stack N X Z [EVERY=5]` (all
  on one point), `order X Z [all|small|large]`, `wander` (all units, in groups
  of 100, to seeded points of the area around the pad), `build X Z W D [YAW]`,
  `raze X Z`, `look X Z DIST` (the camera's focus and distance),
  `map open|close` (the full map) and `herd N X Z` (N deer, each on its own 6 m
  loop, the loops 10 m apart round the point; a spot with no room is skipped).
- `--show-paths`: draws each order's plan on the ground as a line 0.6 m above it,
  once per shared field. In `Update`, after the path span's end stamp, so the
  drawing is not charged to `path_ms`.
- `--show-collision`: `gt_collision`'s overlay of solids and unit discs.
- `--no-npcs`: leaves the demo's walkers out, for comparison; `NpcPlugin` stays,
  so `herd` still works, and `NpcSystems` does not run until there is an NPC.
- `--no-map`: omits the map plugin, panels and marker tagging for comparison.
- `--no-sound`: omits `gt_sound`, the clips, the ears and the settings screen's
  ticks for comparison; the game still asks for its cues, and nothing reads them.
- `--no-intro`: no flyover on entering `Playing`
  ([scene.rs](starters/rts/src/scene.rs)), for walks and load tests, whose script
  and keys it would otherwise hold off the view.

**Keys.** W, A, S, D or the window's edge pan, the middle button turns, the
wheel zooms, J jumps 1.5 km along x (back when that is off the map), Home frames
the whole map centred and nearly top-down and again restores the view before it
(only a left click or drag on a map made in the overview keeps its new focus), M
toggles the full map, and Esc closes the full map first or opens Pause.
Left-click picks a unit, left-drag boxes any on screen, Shift adds to the
selection, right-click orders the selected units to the ground under the pointer,
H stops the selected units, B places a 20 m x 12 m building at the pointer and X
removes the building under it. Pause offers Resume, Settings and Quit; Quit
opens a confirmation with Cancel selected. A building is never moved: it is
razed and built, or the solid index would report the move as one rectangle over
both places.

Pause checks Escape in `PreUpdate` after action bindings and before picking.
It holds gameplay, HUD commands and map input from the opening update through
the update that handles Resume. Closing Settings opened from Pause returns
to the same menu. Changed building footprints accumulate while paused so the walk grid
catches up before path planning resumes.

**HUD** ([hud.rs](starters/rts/src/hud.rs)): `Units <n>   Selected <m>` at the
top left; a panel at the bottom centre with the selection by kind and the
buttons Stop, Deselect and Settings (`bevy_ui_widgets`, no `TabIndex`); above
it a `Notice` saying what was just done (a `HudNote` message from the player's
actions; the script's events send none). World input is gated on `gt_hud`'s
conditions. Click picking tests the rendered unit mesh outline with a 10 logical
pixel allowance through `gt_select`; ground distance and entity order rank hits.
Box selection still tests projected unit centers. The selection drag is the
exception: `select` asks `WorldInput` at the press only, so a box begun on the
world ends over a panel or the minimap too.

**Intro** ([scene.rs](starters/rts/src/scene.rs),
[intro.rs](starters/rts/src/intro.rs)): on first entering `Playing`, a title card
and then a flight over the town and the compound back to the start view. The
settings key skips it; the next eligible press opens Pause. While it plays the HUD,
the notice line and the minimap are hidden (they are marked `GameUi`), no key,
click, map or HUD command acts (`cutscene_idle()`; a new input or notice system
needs it too), and the fine tiles follow the scene's view.

**NPCs** ([npcs.rs](starters/rts/src/npcs.rs): kinds, tags and layout, with no
Bevy; [npc.rs](starters/rts/src/npc.rs): the rest): put out on entering
`Playing`, round the town and a meadow beside the start view.

| Who | Does |
|---|---|
| 10 townsfolk, green | Eight walk a loop outside the town's houses, four each way; two walk the street there and back, resting 3 s at its ends. All gather at a building placed within 30 m of them, for at most 25 s |
| A caravan, purple | A large leader on a loop of three points round the town, and four followers in a chain on its trail, 4 m apart |
| 12 deer, tan | Each on its own 10 m loop round the meadow; they flee player units and wolves within 20 m |
| 2 wolves, dark red | On an 80 m loop round the meadow; they chase a deer within 23 m, for at most 8.5 s |

- **Bodies and tags.** Every player unit has a `Body` tagged `PLAYER`. A building
  placed during play (B or `build`) is a `Body` too, a disc of its
  half-diagonal, tagged `BUILDING` for 20 s; then the tag goes, so nobody
  gathers at it again. The load's own sites have none, or walkers would wait
  for them.
- **Order.** `NpcSystems` (before the starter's pre-path work, so none of it is
  in `path_ms`), the bridge, `PathSystems`, the motor. The motor is the units'
  own (`move_body`), by `NpcMove`, or along `NavDirection` while an order steers.
- **When they run.** `NpcSystems` runs only during unpaused play with an
  `Npc` present, so a game without NPCs does not index its units' bodies. A game that
  takes the last `Npc` off a living entity must drop that condition, or the crate
  never stands it (`gt_npc` zeroes its `NpcMove` in that set).
- **The bridge** sends the leader's every route point through `gt_path`, as
  [`gt_npc`](#gt_npc-routes-trails-and-reactions) describes: its first leg would
  cut through the houses.
- **A blocked walker turns back** to the point it came from
  (`WhenBlocked::TurnBack`, set on every walker): the street's other way, or the
  loop the other way round.
- **NPCs are not units**: they are not selected, take no orders and are left out
  of the `Every unit has arrived` line, the arrival cue and the `moving` column.
  They show on the maps in their colours.
- **Log lines**, `<npc>` being `NPC <entity> (<kind>)`: `<npc> flees from |
  chases | gathers at <entity> (<kind>)`, `<npc> reaction | route | follow
  ended: <end>`, `<npc> route ended: Blocked; turns back` (a `RouteBlocked`; the
  route goes on), `<npc> route blocked; waits on` and `Caravan reached point
  <i>`.

**Maps** ([minimap.rs](starters/rts/src/minimap.rs)): a framed 256 px minimap
12 px from the bottom-right edges, coloured from the ground height and slope,
with blue small units, orange large units, grey buildings, the NPCs in their
colours and the camera outline at the orbit focus height. The minimap jumps on
left press or drag; the full map jumps and closes on left click, pans on drag
and zooms on wheel. Right click on either orders the selection. Over the minimap, as over a HUD
panel, selection, orders, building and camera mouse input are held. The full map
and settings hold the entire orbit rig; settings also hold map input.

**Blast** ([buildings.rs](starters/rts/src/buildings.rs)): razing a building (X, or
the script's `raze`) writes `blast_from(pose)`, a `gt_vfx::Blast` at the building's
centre lowered to its ground and raised 0.45 of `BLAST_SIZE` (half the building's
height), before it despawns; the `VfxPlugin` on `land::height` sets it off in
`PostUpdate`, gated on `AppState::Playing`. The camera takes Bevy's default exposure,
so the look is `BlastLook::default().at_exposure(Exposure::default().ev100)`. The blast
makes no sound: the raze's cue is the starter's own.

**Sound** ([sound.rs](starters/rts/src/sound.rs),
[cues.rs](starters/rts/src/cues.rs)): the ears (`ears(4.0)`) are at the orbit's
focus, turned as the camera is, so left and right are the screen's. Six clips are
synthesized and WAV-encoded in memory by `gt_synth`'s encoder (no audio files), each
`primed` as a one-shot; Bevy's `wav` feature is
what makes them playable. The game asks with a `Cue` message: select, order,
refused, build and raze answer the player (mouse, keys, maps and `--script`
alike), flat and at priority 2; each unit's `Arrived` sounds where the unit
stands, at priority 0, silent 400 m from the ears. So a wander's many orders are
one order cue, and thousands of arrivals are at most 16 voices. An observer on
`Add<Loudness>` puts every voice on the `effects` volume channel. The settings
screen ticks too (the template's second user of `MenuSoundPlugin`): `make_clips`
hands `gt_settings` `MenuSounds` made of `gt_synth::menu_tick()` and
`menu_confirm()`, and `MenuSoundPlugin::on_channel("effects")` plays them on that
channel, so the Effects volume and a master of 0 apply to them.

**The `--trace-frames` columns** ([show.rs](starters/rts/src/show.rs), in this
order): `frame_ms`, `gpu_ms`, `quality`, `fine_tiles`, `fine_pending`, `units`,
`pair_tests`, `max_overlap`, `plans_queued`, `plan_ms`, `field_mb`, `steer_ms`,
`main_ms`, `sim_ms`, `collision_ms`, `path_ms`, `move_ms`, `refill_ms`, `moving`,
`in_blocked`, `stuck`, `map_ms`, `map_dots`, `sound_ms`, `sound_requested`,
`voices`, `npc_ms`, `npcs`, `npcs_reacting`.

- `main_ms` is the whole main-world update, `First` to `Last`, wall time: the
  render world and its wait for presentation are **not** in it, while any wait
  between its own systems is, so it is not a sum of CPU use.
- `sim_ms` runs from the start of `CollisionSystems` to the end of `move_units`,
  so it nests inside `main_ms` and holds the units' systems: separation, planning
  and steering, and the movement itself, with the NPCs' steering and motor. The walk grid's refill of a changed
  solid runs in that window too (it must happen before planning), so on a frame
  that refills, `sim_ms` is not the units alone.
- `path_ms` runs from the end of the starter's own pre-path work (the grid
  refill, the script and the input, one system set) to the end of `PathSystems`.
  Whatever else the executor schedules in between is charged to it as well, so
  it is an elapsed scheduling interval, not the isolated CPU time of planning:
  read a change in it, not an absolute share of a core.
- `plan_ms` appears only on a frame with a new plan (the same measurement is not
  repeated), `field_mb` is the planning fields' memory, and `in_blocked` and
  `stuck` are units that found themselves in blocked ground and those that found
  no way out of it.
- `map_ms` is the frame's map painting time; `map_dots` is the last minimap
  repaint's dot count. Both are zero with `--no-map`. Compare p99 `main_ms`
  at 5,000 units against that baseline: at most 1 ms for minimap, 2 ms with
  full map open; report mean and max `map_ms` too.
- `sound_ms` is `gt_sound`'s pick of the frame's voices, `sound_requested` the
  requests it read and `voices` those alive. All three are empty with
  `--no-sound`.
- `npcs` is the NPCs `gt_npc` steered, `npcs_reacting` those in a reaction and
  `npc_ms` the time of `NpcSystems`; all three are 0 while no `Npc` exists, when
  the set does not run. `units`,
  `pair_tests` and `max_overlap` are `gt_collision`'s, so they count the NPCs'
  discs too; `moving` counts units only.

## The shape of a game

A game is three things:

1. **Stock crates** (`gt_*`), used as they are, never forked.
2. **One customization crate** of its own: every hook the stock crates ask for,
   plus the game's plugins and content. It exposes one plugin, named after the
   game, that adds the stock plugins configured its way.
3. **A thin binary**: `main` builds the `App` and adds `DefaultPlugins` and
   that one plugin. Only settings `DefaultPlugins` itself takes (window,
   renderer) live there too; the window goes through
   `gt_settings::startup_window`. It ends with `gt_gpu::finish_pipeline_builds`
   and returns what `App::run` returned.

A small game keeps 2 and 3 in one package (`lib.rs` and `main.rs`), as
[starters/dataviz](starters/dataviz) does; a bigger one splits them.

## How to start a new game

1. Copy `starters/dataviz` to `starters/<name>` (for a game in its own
   repository, see "Consuming from another repo").
2. Rename the package in its `Cargo.toml`, and in the sources `DatavizPlugin`,
   the `use dataviz::...` in `main.rs` and the window title.
3. Set a new `GAME_ID`: it names the data folder, so a shared one mixes two
   games' saves and settings.
4. Make `AppState` your game's flow, and hand the in-game value to the plugins.
   `Loading` is where it waits for assets.
5. Replace the scene, `data.rs`, `data/`, the save data and the actions with
   yours. Drop the crates you do not need.
6. Point `cargo dev` (`.cargo/config.toml`) and the `build` and `verify` phases
   of `pwq.json` at the new package. `verify` also names the `GAME_ID` and
   checks dataviz's rebind and save: change its inputs and checks with your
   actions.

An `assets/` folder in the package changes the walk: the walker's `-c` is the
asset root, so use `-c "$PWQ_TREE/starters/<name>" -b ../../target/playtest/<name>`.
Its output then lands under that folder, so ignore that `target/` in git and
update the `keep` pattern.

## What goes in your customization crate

- Your states, and which value the plugins get.
- The save data, its codec, the `snapshot` function and the system applying
  `Loaded<T>`.
- Trace columns, and the systems filling them. This is where crates meet: in
  dataviz one system copies `gt_gpu`'s `GpuFrameTime` into `gt_playtest`'s
  `gpu_ms` column.
- Your quality ladder, ceiling rule, step side effects and GPU check messages.
- Your settings: the actions enum with its names, groups, labels and default
  keys, the volume channels (and the sounds' `VolumeChannel`s), the graphics
  presets and the system acting on `PresetChanged`, the first run's `Defaults`,
  your `game.*` values, the screen's `ScreenStyle`, what sends `OpenSettings`
  and what is held by `settings_closed()`.
- Your sounds: the clips, reaches, priorities and volumes, where the listener
  sits, and the `Loudness` observer with its volume channel.
- The camera you spawn, and when the rig is held.
- The minimap's node, the dots' colours, the background's colour function and
  what a `MapClicked` does.
- Your scenes, the skip key and the hint text, what is held while one plays,
  and what happens on `CutsceneEnded`.
- Your falling bodies: the `RagdollBody`, the systems running the ragdoll's
  lifecycle, the world's collision layers and the ground's height function.
- Your own plugins, content and menus.

## UI layers and input

UI is one stack, and the top gets the input, over its own area only:

1. **The world**, at the bottom.
2. **Partial layers**: HUD panels, a minimap. They take the pointer over their
   area and let the keys through.
3. **Covering layers**: a settings screen, a full map. Their area is the window,
   and they hold the keys. There is no modal flag: covering the window is being
   modal.

What a layer does, through Bevy's types only, so that crates need not know each
other:

- **Area.** Its root and panels carry no `Pickable`, so they block what is below.
  Layout-only nodes, a full-window HUD root and a selection box among them,
  carry `Pickable::IGNORE`.
- **A covering layer** remembers `InputFocus` on opening and sets it to its
  root; on closing it restores it, if that entity is still alive. It closes on
  Escape, through an `On<FocusedInput<KeyboardInput>>` observer on the root or by
  reading the keys while it is focused. Its root needs a `TabIndex`:
  `bevy_ui_widgets` (in `DefaultPlugins` where the feature is on) clears the
  focus on a click that finds none on the way up.
- **Pins, notes and the pen** (`marks: Some(MarkSettings::default())`; off
  otherwise, and then none of the below exists). The player drops pins with
  notes, draws strokes in five swatch colours and undoes them; the crate keeps
  them in the resources `MapPins`, `MapStrokes`, `MapPen` and `MapDraft`, on two
  layers of the full sheet (`MapInkLayer` over the fog, `MapPinLayer` over your
  `OverFog` layer) with five swatches in the frame. `MarkSettings` has the
  colours (`keyline`, `fill`, `pin`, `inks`), the `caret` shown after a note
  being typed and the `undo` key (`Backspace`; `None` undoes nothing); the caps
  (64 pins, 40 note characters, 64 strokes, 256 points a stroke, 4,096 in all)
  and the pixel sizes are constants. It validates `hit: MapHit::Bounds`
  (the pointer is the frame's rectangle), a `full.drag_pan` of neither `Left`
  nor `Right` and `zoom_max` above 1. Save the marks with
  `MapPins::to_lines(key)` and `MapStrokes::to_lines(key)`, restore them with
  `Pins::from_lines(key, lines)` and `Strokes::from_lines(key, lines)` (which
  returns the lines it dropped, as `BadStrokeLine`s you can log). A note is
  typed through `MapDraft::edit(keys, pins)` with the game's keys mapped to
  `NoteKey`; `MapPen::choose(colour)` is for keys of your own. The ink and the
  pins are drawn in `MapSystems::Marks` (hold it outside the running game).
  The gestures: a left press on a pin drags it, on a swatch picks the colour
  and on the paper starts a stroke; a right click rubs out the pin under it,
  else the stroke, else opens a note (not on the black bars beside a zoomed-out
  sheet, nor with 64 pins). A stroke ends on the release, the map closing, a
  note opening, the pointer leaving the sheet or the window, the window losing
  focus and the point caps; a held button never resumes it. The undo key takes
  back the last stroke while no note is open, and the frame the map closes
  takes nothing back.
  **The game's part:** the map reads the presses and clears none. Hide them
  from your own systems after `MapSystems::Input` while the pointer is over the
  open map (reset Left and Right just pressed, zero the wheel); while
  `MapDraft::typing()`, take the keyboard and call `MapDraft::edit` on frames
  with a key press; add the system `gt_map::end_pen_stroke` by name where your game
  takes the screen (a pause, a death, a cut scene); its parameters are all public
  (`MapConfig` is the plugin's own copy, `MarkHand` its drag state); it also ends a pin drag in flight, leaving the pin where it was moved to.
  The drawing: the strokes are rebuilt only when a stroke, the pen or the
  zoom (or the frame's size) changes, or the map opens, never on a slide or an
  idle frame; a pin keeps its 22 px at any zoom; a note wraps inside the frame,
  one layer above the map (`full.z + 1`, so above the swatches), and hides with
  a pin that has slid out of sight. `MapInkSegment`, `MapPin`, `MapPinNote`,
  `MapSwatch` and `LabelOffset` are for your trace and tests.
- **A partial layer** takes no focus and gives its buttons no `TabIndex`, or a
  clicked button would take the keys. A text input is the exception: it holds
  them while focused.
- A layer that polls checks `WorldInput` or its own picking hit. When RTS opens
  Pause, it clears the `ButtonInput` press edge of just the accepted key or mouse
  shortcut so the dialog cannot act on the same press.

| Layer | Pointer | Keys | Today |
|---|---|---|---|
| World (game systems, `gt_camera`) | `pointer_on_world()` on selection and orders | `keys_on_world()` on `OrbitCameraSystems` and the readers of `Actions` | Wired in RTS; its map key is read without `keys_on_world()` |
| Game HUD | Its nodes block; buttons are `bevy_ui_widgets` | Pass down | The RTS starter has one |
| `gt_map` minimap | Its panel blocks | Pass down | Wired in RTS |
| `gt_map` full map | Covers the window | Takes focus, Escape closes | Wired in RTS |
| `gt_map` pins and pen | Reads the press over the open full map | Passes the keys; a note's text comes from the game | A game's own (none in the starters) |
| `gt_settings` screen | Covers the window | Takes focus, reads its keys, Escape closes | Takes focus; RTS also keeps `settings_closed()` on world and map input |
| `gt_settings` dialogs | Cover the window; only the top dialog (highest `z`) takes the pointer, and its presses, clicks, drags and wheel turns stop at its root (the pointer's moves do not) | Pass the keys. RTS leaves `DialogSystems::Keys` ungated and relies on the Settings handoff to suppress Pause dialog keys while Settings opens, is open or closes | The RTS starter uses dialogs for Pause and Quit confirmation |

A dialog is a covering layer that passes the keys, as `gt_map`'s
`FullMapKeys::Pass`: do not open one over the settings screen (a press on it
would clear the focus the screen then takes back).

## How to add a stock crate

1. `crates/gt_<name>/`: the workspace picks it up. Take `version`, `edition`,
   `license` and `bevy` from the workspace, with only the features it needs.
2. Write the logic as plain-Rust modules with unit tests, then one `plugin.rs`
   as the only Bevy code. `lib.rs` declares the public surface.
3. Plugin config is plain fields. With flags, add `from_args` and the small
   `args.rs` helpers (each crate keeps its own copy).
4. No `gt_*` dependency. What the game must supply is a field, a `States`
   value, a message or a resource.
5. Give `plugin.rs` a headless test: `MinimalPlugins`, plus
   `bevy::state::app::StatesPlugin` where it uses states.
6. Check it alone (`cargo clippy -p gt_<name> --all-targets -- -D warnings`):
   a workspace build can hide a missing Bevy feature that another member
   enables.
7. Use it in a starter and add it to the crate map above and the README table.

## When to promote a customization

When a second game wants it. Until then it stays in the game's customization
crate. Promote it as a new `gt_*` crate or a hook in an existing one, and shrink
the customization to match.

## How to upgrade Bevy

Read the [Bevy migration guide](https://bevy.org/learn/migration-guides/) for
the new version. The workspace is shaped for this:

1. **One version, one line.** `bevy` is declared once in
   `[workspace.dependencies]`; every crate and starter uses
   `bevy = { workspace = true, features = [...] }`. Upgrading starts by
   changing that line.
2. **Bevy lives in one file per crate.** Each crate splits into plain-Rust
   modules with no `bevy` import (the logic: verdicts, budgets, the governor's
   state machine, slot I/O, CSV rows, orbit math on `f32`s) and one
   `plugin.rs` that is the only place touching Bevy's API (systems, messages,
   resources, states, input). An upgrade edits only the `plugin.rs` files;
   the logic and its tests do not change. Math types: the logic uses plain
   `f32` tuples or arrays, not `Vec3`, unless a crate is all about 3D math.
3. **No wrapper over Bevy.** The crates do not hide Bevy behind traits of
   their own: a wrapper is a second API to port every release,
   and games still need Bevy directly. Hooks the crates expose are Bevy's own
   currency (`States`, messages, resources, run conditions).
4. **Each `plugin.rs` has a headless test** (`MinimalPlugins` +
   `StatesPlugin`), so `cargo test` after the bump shows exactly which glue
   broke.
5. **Upgrade order.** The template upgrades first, on its own branch: bump,
   fix the `plugin.rs` files, gate, walk the starter. Then each game
   upgrades Bevy and the template `rev` together in one commit (a game and the
   template rev it pins must be on the same Bevy minor, since they share
   types). Games stay on the old rev until they choose to move.
6. **A recipe.** Each upgrade appends below what broke and how it was fixed,
   so the next one is faster.

Besides that: move `wgpu-types` and `wgpu` in the root `Cargo.toml` to the wgpu
version the new Bevy uses, and `ash` to the version that wgpu's Vulkan backend
uses (`gt_stream`'s `read_vram` reaches into it); the `rodio` dev-dependencies of
`gt_settings` and `gt_sound` to its rodio version (`gt_sound`'s test
`rodio_swaps_the_channels` tells whether `ears` must still swap them);
and `gt_terrain`'s offline shader check (`crates/gt_terrain/tests/ground_shader.rs`,
which compiles `ground.wesl` with Bevy's own modules from the cargo registry):
set its `BEVY` constant to the new version (the test
`the_imported_bevy_is_the_locked_one` fails on any other locked Bevy, so a stale
registry copy cannot pass for the new one) and the `wesl` and `naga`
dev-dependencies of `gt_terrain/Cargo.toml` to the versions the new Bevy uses.
Where Bevy renamed a shader import or a shader def, fix `ground.wesl` and the
`FLAGS` and `VALUES` lists in the test; run it with
`cargo test -p gt_terrain --test ground_shader`,
and expect the starters (which are Bevy code throughout) and the `src/plugin/`
files of `gt_gpu` and `gt_settings` to change too. One known spot in
`gt_settings`: the settings file holds `KeyCode` names. A renamed variant fails
the test `every_key_name_is_pinned`; keep reading the old name, or players lose
that binding.

`gt_atmos`' fog pass (`src/plugin/fog.rs`) is Bevy's render internals and breaks first: `Core3d`,
`Core3dSystems`, `FullscreenShader`, `MeshPipelineSystems`, `MeshPipelineViewLayoutKey`,
`MeshPipelineViewLayouts`, `MeshViewBindGroup`, `ViewKeyCache`, `RenderStartup`, `ViewQuery`,
`RenderContext`, `ExtractedCamera`, `MainPassResolutionOverride`, `Viewport`, `FallbackImage`. Its
WESL library imports `bevy_pbr` symbols from (`atmosphere::functions`, `atmosphere::bruneton_functions`,
`mesh_view_bindings`, `mesh_view_types`, `shadow_sampling`, `shadows`, `utils`,
`view_transformations`, and `mesh_functions` in `bend`) and the default fragment two more
(`bevy_core_pipeline::fullscreen_vertex_shader`). Set the `BEVY` constant of
`crates/gt_atmos/tests/fog_shader.rs` to the new version and run
`cargo test -p gt_atmos --test fog_shader -- --ignored`: the first failing variant names the
renamed import or shader def (fix the library and the `DEFS` and `VALUES` lists in the test).

`gt_hud` reads `HoverMap`, `PointerState` and `InputFocus`; a rename fails its
tests.

`gt_collision`'s overlay is behind its `gizmos` feature, which the gate does not
turn on. Check it too:

```bash
cargo clippy -p gt_collision --all-targets --features gizmos -- -D warnings
cargo test -p gt_collision --features gizmos
```

`gt_ragdoll` uses Avian, whose release for a new Bevy may come later than Bevy's.
Move `avian3d` in `[workspace.dependencies]` to that release. If there is none
yet, the upgrade commit adds `exclude = ["crates/gt_ragdoll"]` to `[workspace]`
and removes the `avian3d` line, and says so under What broke; a later commit
undoes both. Games that use the crate stay on the last rev with it meanwhile.
After a new Avian, `cargo test -p gt_ragdoll` tells whether its joint frames
moved (`avatar_impact_xpbd_axis_remap`, the swing-twist and hinge tests).

### What broke

Nothing yet: no upgrade since the template was built on 0.20.1.

## Build times

Measured 2026-12-07 on the phase 1a tree: Intel i7-9750H (6 cores, 12 threads), 30 GB RAM, rustc 1.100.0,
Bevy 0.20.1, the `dataviz` starter. "Edited" means the file was touched so Cargo rebuilds that crate; a real edit to
a crate this small costs the same.

| Build | Time |
|---|---|
| `cargo build --profile playtest -p dataviz`, empty build folder, no sccache | 266 s |
| the same with sccache on (it missed 2089 of 2180 crates: a new build folder gets few hits) | 295 s |
| first `cargo dev` build (Bevy linked dynamically) | 238 s |
| playtest rebuild, nothing changed | 0.2 s |
| playtest rebuild, starter edited (recompiles `dataviz` only) | 1.5 s |
| playtest rebuild, `gt_save` edited (recompiles `gt_save` and `dataviz`) | 1.6 s |
| `cargo dev` rebuild, starter or `gt_save` edited | 0.8 s |
| `cargo test -p gt_save --no-run`, warm | 1.8 s |
| `cargo test --workspace --no-run`, warm | 5.0 s |
| `pwq check`, the repo's first queue job (cold queue checkout) | 575 s |
| `pwq gate`, the next job (warm queue checkout) | 22 s (fmt, clippy and all 127 tests) |
| `pwq gate` test build the first time `gt_ragdoll` brought Avian in (2026-12-09, warm queue cache; a second gate with only that crate edited: 4 s) | 523 s |

What this means:

- A cold build is Bevy and wgpu, about four and a half minutes, whatever the game. The split into crates does not
  change it.
- After that, an edit rebuilds only the crate it touches and the crates that use it. The stock crates and Bevy stay
  built, so an edit costs seconds, in proportion to the size of the crate you touched.
- So keep a game's own code in small crates as it grows. One large crate recompiles all of itself on any edit;
  Roadside-Picnic is one ~192k-line crate and splits its playtest build into 16 codegen units to keep that near 36 s.
- Build with the same feature set across commands. Cargo builds Bevy once per feature combination, so mixing
  `cargo test -p <crate>` with whole-workspace builds can leave several Bevy builds in `target/`. `cargo test
  --workspace` and `pwq gate` build it once.
- The queue keeps one checkout per repository and its `target/` between jobs, so only a repository's first queue
  job is cold.

## Continuous integration

`rust-toolchain.toml` pins Rust 1.100.0, the toolchain the games pin (Aetherfall), so the queue, CI and a
game build with one compiler and one set of clippy lints; move it with the games.

`.github/workflows/ci.yml` runs on every push to `main`, every push to a `task/**` branch and every pull
request to `main`: `check` (fmt and the two clippy lines of the gate), `test` (its two test lines) and `build`
(the `build` phase). The local queue stays the real gate; CI is the public second check. Playtests do not run on
GitHub: the walks stay local, through `pwq verify`. Before pushing `main` with a change that touches something a
walk shows, run the local verify and read its shots.

## Consuming from another repo

Depend on each crate you need through git, pinned to a commit on GitHub:

```toml
gt_save = { git = "https://github.com/bemcho/rust-game-template", rev = "<commit>" }
```

It resolves on any machine, from any worktree or queue job, and the fixed `rev`
makes the build reproducible. To take a change: commit it here, push, then move
the `rev`. Do not use a `file://` URL or a `path` dependency: the first only
works on one machine; a relative path breaks in worktrees and queue jobs, and an
absolute one builds whatever the template checkout holds at the time.

To work on both at once, patch the dependency locally. Keep the patch in a file
outside git, such as `~/.config/rgt/patch.toml`, and pass it with
`cargo --config ~/.config/rgt/patch.toml <command>`; do not put it in the
committed `.cargo/config.toml`, which holds the `dev` alias. The `[patch]` key
is the dependency's own git URL:

```toml
[patch."https://github.com/bemcho/rust-game-template"]
gt_save = { path = "/path/to/rust-game-template/crates/gt_save" }
```

The patch also rewrites the consumer's `Cargo.lock` to the local path. Do not
commit that lock: restore it from git before you commit.

A game in its own repository also needs what the starter takes from this
workspace: the Bevy dependency (same minor as the pinned `rev`) and other
`.workspace = true` entries, the profiles, `.cargo/config.toml` and `pwq.json`.
