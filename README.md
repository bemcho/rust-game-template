# rust-game-template

Orthogonal Bevy 0.20 plugin crates to start the next game from, and a starter
app that shows how they fit together. A game takes only the crates it needs;
no `gt_*` crate depends on another.

| Crate | What it gives a game |
|---|---|
| [`gt_playtest`](crates/gt_playtest) | The agent playtest contract: a "ready" log line, F12 to quit, a per-frame CSV trace, golden-trace and dump helpers for tests |
| [`gt_gpu`](crates/gt_gpu) | Provides recommended render settings, refuses the wrong GPU, measures GPU frame time, steps a quality ladder to the frame budget; counts the pipelines still compiling, for a loading screen |
| [`gt_save`](crates/gt_save) | An autosave and numbered save slots, written atomically, in the game's own format |
| [`gt_camera`](crates/gt_camera) | An orbit camera rig for the game's own camera, with top-down controls: key and screen-edge panning, per-camera buttons |
| [`gt_terrain`](crates/gt_terrain) | The ground of a big map from one height function: a height grid built in the background, coarse and fine meshes around a focus, height and slope colours, queries and a ray cast; and open ground from a live height function: rings out to the horizon, the drawn surface, vertex patches and tile geometry |
| [`gt_settings`](crates/gt_settings) | A settings file and screen: display, volumes, graphics preset, rebindable keys (overlapping conflict scopes, reserved keys with per-action exceptions, consumable presses); long Controls lists scroll by wheel or keyboard while the tabs and Apply/Back stay visible |
| [`gt_collision`](crates/gt_collision) | Solid footprints and a spatial index, soft separation between many units, "what is near" queries; upright pillars with heights (step over, pass under, climb, stand on); a walker that moves one body over them (walk, run, crouch, crawl, jump, roll, climb) |
| [`gt_path`](crates/gt_path) | A walk grid for the whole map and group move orders planned off the main thread; and for one mover, a trip searched on a grid the size of the trip and a waypoint order that follows it, with the line it draws on the ground |
| [`gt_npc`](crates/gt_npc) | Non-player characters: route walks that wait and pass, following a leader's trail at a gap, and noticing and reacting (flee, chase, gather), each ending with a message that says why |
| [`gt_select`](crates/gt_select) | Click selection against projected mesh outlines with a logical-pixel allowance and a stable tie-break for equal ranks, and the box a pointer's ray enters first (`first_hit`, `ray_enters_box`) |
| [`gt_hud`](crates/gt_hud) | Whether the world is on top of the UI for the pointer and the keys, a timed notice line, an optional frame-rate readout, and a floating panel kept clear of the text nodes marked `KeepClear` |
| [`gt_sound`](crates/gt_sound) | One distance law for positional sounds (with an optional floor in metres for short reaches) and a voice budget for one-shots: thousands of events play as a few voices |
| [`gt_map`](crates/gt_map) | A minimap and a full map: background, unit dots, the camera's view, clicks as world positions, and the player's pins, notes and pen strokes |
| [`gt_splash`](crates/gt_splash) | A full-window picture that waits for readiness, with a skippable hold and a fade including the game’s children. Order input filters after `SplashSystems::Skip` in `First` |
| [`gt_cutscene`](crates/gt_cutscene) | Cut scenes: eased camera shots that can follow actors, a letterbox with captions and a card, skip, and one end message |
| [`gt_ragdoll`](crates/gt_ragdoll) | A physical body for a skinned character, on Avian: a fall from the animated pose with a bounded hit, the solved pose on the skin, measured rest, and an authored get-up fitted to the ground |
| [`gt_stream`](crates/gt_stream) | Big glTF models on the GPU within the live VRAM budget: asked for by distance, loaded nearest first, uploaded a few parts a frame, shown once resident, dropped least recently shown first; and, behind a loading screen, the files read into RAM |
| [`gt_synth`](crates/gt_synth) | Sound clips made in code, no audio files: footsteps by surface and gait, a step, a door, an engine, menu cues (a tick and a confirm), a blast, bursts of fire, a rotor, the wind's gusts and a call voice, plus a WAV encoder, seeded noise and render helpers, and a lead of silence that one-shots carry so Bevy plays all of them at their pitch; std only |
| [`gt_anim`](crates/gt_anim) | Helpers for skinned characters: rigs out of sight stop costing bone animation, a bounded two-bone IK, foot contact and swing over a stride phase kept by distance, bone roles by name, a role pose laid over the pose a body held, each frame, and given back |
| [`gt_atmos`](crates/gt_atmos) | The sky over a world: a clock a story can hold and skip, the sun and a full moon by latitude, a seeded week of clear, humid, overcast and rainy days, a breeze with gusts, the water rain leaves on the ground, the light those give the lights and the camera, the ground fog and cloud pass (with its WESL library and a default fragment), and the plants' wind bend |
| [`gt_vfx`](crates/gt_vfx) | Visual damage: a seeded blast (flash, fireball, sparks, bouncing shards, smoke) and bends that wreck a mesh (press, wring, sink, scorch) with normals and tangents carried along |
| [`gt_drive`](crates/gt_drive) | A wheeled body: drives over a height field and solids with a four-tyre ground fit, steering by wheelbase, ford and road speeds, an autopilot that slows for bends, and a seat to get in and out of |
| [`gt_surface`](crates/gt_surface) | Procedural surfaces: tiling maps baked offline from periodic noise and patterns (steel plate, painted steel, concrete, soil, grass, mud, asphalt), a WESL library that filters detail at its source and wets it with the weather, and the switch between plain and procedural materials |
| [`starters/dataviz`](starters/dataviz) | A 3D scatter plot of CSV data using five of them; copy it to start a game |
| [`starters/rts`](starters/rts) | A 4 km map of hills, a mesa and a ridge with a walkable pass, under a top-down camera: units of two sizes, box selection and group orders, buildings placed and removed, townsfolk, a caravan, deer and wolves on `gt_npc`, and a load test for thousands of units; copy it to start a strategy game |

## Quick start

On Linux, dataviz needs the ALSA development package to build
(`libasound2-dev` on Debian and Ubuntu).

```bash
cargo run -p dataviz                           # run the starter
cargo dev                                      # the same, with fast relinking and asset reload
cargo run -p dataviz -- --data my.csv          # your own x,y,z,value CSV
cargo run -p rts                               # the top-down map
```

In the viewer: left-drag turns, middle-drag or Shift+left-drag pans, the wheel
zooms, A and D turn. Esc opens the settings, F5 saves the view and F9 loads it;
those three keys are the defaults, rebindable in the settings. The view also
autosaves every minute and on quitting; `--continue` starts from the newest
save.

The map viewer (`rts`) opens with a flyover of its sites, which Esc skips
(`--no-intro` turns it off, `--no-sound` the sounds).

In the map viewer (`rts`): W, A, S, D or the screen's edge pan, the middle button
turns, the wheel zooms, J jumps 1.5 km, Home toggles the whole map and M the full
map. Esc closes the full map if open. Otherwise it opens Pause.
Left-click or left-drag selects units (Shift adds), right-click orders them, H stops
them, B places a building and X removes one. The panel at the bottom has buttons to stop or
deselect them and to open the settings. Clicking or dragging on the minimap
jumps the view there. On the full map a left click jumps and closes it, a left
drag pans and the wheel zooms. Right-clicking either map orders the selected
units.

## Read next

- [arch-readme.md](arch-readme.md): each crate's surface and hooks, how to
  start a game, add a crate and upgrade Bevy.
- [CLAUDE.md](CLAUDE.md): the workspace rules, the gate and the playtest
  contract.
