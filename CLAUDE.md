# CLAUDE.md

Guidance for agents working in this repository: a workspace of orthogonal Bevy
plugin crates (`crates/gt_*`) and the starter apps that compose them
(`starters/*`).

## Load the Bevy skill first

For any development, debugging or playtesting request in this checkout, load the
`bevy-game-dev` skill as the first action. If it is missing from discovery, read
`~/Projects/agentic/agentic-tooling/skills/bevy-game-dev/SKILL.md`.

[arch-readme.md](arch-readme.md) has each crate's surface and hooks, and the
recipes: start a game, add a stock crate, upgrade Bevy. Keep it in step with the
code in the same change.

## Rules

- **One Bevy.** Bevy 0.20.1 is declared once, in `[workspace.dependencies]`,
  with `default-features = false`. Members use
  `bevy = { workspace = true, features = [...] }`: a crate takes the fewest
  features that compile, a starter takes a Bevy profile (such as `3d`).
- **One Avian.** `avian3d` is declared once in `[workspace.dependencies]` with
  `default-features = false`; only `gt_ragdoll` takes it, with `3d`,
  `parry-f32` and `xpbd_joints`. Never its default features: `parallel` changes a
  game's solver order.
- **Orthogonal.** No `gt_*` crate depends on another. When two must cooperate,
  the game wires them with a system of its own, or they meet through Bevy's
  types.
- **Bevy lives in `plugin.rs`.** In a crate, only `src/plugin.rs` (and files
  under `src/plugin/` once it grows) may `use bevy` (or `avian3d`), which
  includes every `Resource`, `Component`, `Message` and `States` type. Logic
  modules use std types and `f32`s, and have the unit tests.
- **No framework, no wrapper.** A crate never owns `main`, the state machine,
  the window or the camera. No traits that hide Bevy: hooks are `States`,
  messages and resources.
- **Config is data** on the plugin struct. A crate with launch flags offers
  `from_args`, which reads only its own flags and ignores the rest.
- **States, not booleans.** Game flow is a `States` enum that the game hands to
  the plugins.
- **No game content in crates:** no names, paths or player-facing text of any
  particular game (neutral, overridable defaults are fine).
- **No deprecated APIs.** Never use what Bevy or another dependency marks
  deprecated, and never silence it with `allow(deprecated)` or
  `expect(deprecated)`: take the replacement, with the feature it needs. Replacing
  what an upgrade deprecates is part of the upgrade. With no replacement, ask.
- **Prime one-shots, not loops.** Bevy 0.20.1 and rodio 0.22.2 convert the first 512 samples of every
  clip that is not 48,000 Hz as if it were (a 22,050 Hz clip on a 48 kHz output: about 2.2 times too fast), so a one-shot of `gt_synth`
  starts with `PRIME_SAMPLES` (512) zeros: `once` and every stock one-shot do it, and a game's own one-shot
  made with `render` or `encode_wav` goes through `primed`. A loop (`seamless`, `engine`, `rotor_loop`) is
  not primed: a lead would be a gap at its seam. The cost is 10.7 ms of latency and 1,024 bytes a clip; a
  walk that times a cue allows for it. See `arch-readme.md`, `gt_synth`.
- **Web:** keep file I/O behind `#[cfg(not(target_arch = "wasm32"))]`; the
  wasm side returns `io::ErrorKind::Unsupported`. The web build is not tested.
- Readable, low-complexity code; no speculative generality.

## Build, run, gate

**No parallel builds.** In a task worktree run only `cargo fmt`, `cargo clippy` and
`cargo check`: no `cargo build`, `test` or `run`. Only the integration branch is
built and tested, through the queue, and playtests and walks run one at a time.
Tests are still written with the change; a failure at integration goes back to its
branch.

```bash
cargo run -p dataviz                      # dev profile: our code opt-level 1, dependencies 3
cargo run -p rts                          # the top-down map; same profiles
cargo dev                                 # plus the `dev` feature: dynamic linking, asset reload
cargo run -p dataviz --profile playtest   # release without LTO, 16 codegen units
cargo run -p dataviz --release            # shipping: thin LTO, 1 codegen unit

# The gate, which every change passes before it is merged
cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
# ... and gt_collision on its own, without its `gizmos` feature: the workspace
# build turns that feature on (the rts starter shows the overlay), so the lines
# above no longer check the crate as a game that wants no overlay gets it.
cargo clippy -p gt_collision --all-targets -- -D warnings && cargo test -p gt_collision
# ... and with its `sweep` feature, which nothing in the workspace turns on.
cargo clippy -p gt_collision --all-features --all-targets -- -D warnings && cargo test -p gt_collision --features sweep
```

Never use the `dev` feature in release, playtest or wasm32 builds: the walker
starts the binary without Cargo, and a dynamically linked one does not find
Bevy.

### Queue phases (`pwq.json`)

From a clean, committed worktree, with
`~/Projects/agentic/XPerimental/dark-factory/integrations/roadside/pwq`:

| Phase | Runs |
|---|---|
| `check` | fmt, clippy `-D warnings`, test targets built but not run |
| `test` | `cargo test --workspace`; filter with `pwq test -- NAME` |
| `gate` | fmt, clippy, all tests, then the four `gt_collision` commands above |
| `build` | `cargo build --profile playtest -p dataviz`, then `-p rts` |
| `verify` | `build`, then the walks below: dataviz (`start`, `turned`, `settings`, `rebound`, `audio_tab`; the stored rebind and one save from the new key), rts (`start`, `jumped`, `whole`, `restored`, `ridge`, `minimap`, `minimap_jump`, `minimap_wheel`, `fullmap`, `fullmap_zoomed`, `fullmap_panned`, `fullmap_closed`), rts-orders (`selected`, `hud`, `ordered`, `stopped`, `building`, `around`, `blast`, `removed`, `arrived`), rts-route (`ordered`, `building`, `around`, `removed`, `across`), rts-town (`ordered`, `arrived`), rts-compound (`ordered`, `at_wall`), rts-stack (`opened`, `cleared`, with `-f` for `frames.csv`), rts-sound and rts-sound-muted (`ordered`, `moved`, with `-f`), rts-intro (`intro-card`, `intro-town`, `intro-skipped`, `pause-after`, `settings-after`, `pause-return`, `quit-cancel`, `resumed-world`) and rts-npc (`start`, `scatter`, `gather`, `resumed`, `caravan`). Every rts walk runs with `-A`, which records the game's audio in `game.wav` on a private null sink, so none plays on the speakers; every rts walk but rts-intro passes `--no-intro`, and rts-stack alone passes `--no-npcs`, since its overlap check counts every disc on the map. The log checks differ per walk: rts for `Terrain: N samples built in M ms` and `Walk grid: 1024 tiles filled in`, unchanged camera distance over the minimap, a full-map click and no `Loading waits` warning; rts-orders for its selection (one `Selected` line only: the click on Stop did not reach the world), the stop, building, razing and an arrival of at least one unit with none held back or failed; rts-route for its building and razing; rts-town for `Every unit has arrived: 60 arrived, 0 held back, 0 failed`, or 59 with 1 held back (see todo-issues.md); rts-compound for `Every unit has arrived: 100 arrived, 0 held back, 0 failed`; the stack's `frames.csv` columns; for rts-sound a `game.wav` that is heard but not clipped and at least one sound request in `frames.csv`; for rts-sound-muted (`volume.master = 0`) a silent `game.wav`; for rts-intro `Intro: Skipped`; and for rts-npc a flight from a unit, a townsperson gathering at the building and that reaction `Expired`, a townsperson's `route ended: Blocked; turns back`, `Caravan reached point 1`, and no `route ended: Stuck`, `follow ended` or `No room for a` (a member of the cast left out). The phase needs 12 GiB free RAM |

## Agent playtest contract

Any game built from the template keeps these, so the walker can drive it:

- It logs `Game ready` on entering its in-game state.
- With `--agent-playtest` it logs `Agent playtest quit shortcut: F12` and F12
  quits while in that state.
- `--trace-frames <FILE>` writes one CSV row per in-game frame.
- Saves and settings go under `$XDG_DATA_HOME` (Linux), which the walker points
  at a scratch folder. Set it too in a hand-run playtest, so the player's files
  stay as they were.

The dataviz walk without the queue, from the repository root:

```bash
cargo build --profile playtest -p dataviz
data=target/playtest/walk-dataviz/data/rust-game-template-dataviz
rm -f "$data/settings.txt"   # the walker keeps it, with the last run's rebind
~/Projects/agentic/XPerimental/dark-factory/integrations/roadside/walk/walk.sh \
  -t dataviz -c "$PWD" -b target/playtest/dataviz -r 'Game ready' \
  -i 'shot:start down:a sleep:1 up:a shot:turned
      key:Escape:0.1 sleep:1 shot:settings
      down:a sleep:1 up:a
      key:Tab:0.1 key:Tab:0.1 key:Tab:0.1 sleep:0.3
      key:Return:0.1 sleep:0.3 key:F6:0.1 sleep:0.3
      key:Down:0.1 key:Down:0.1 key:Down:0.1 key:Down:0.1 key:Return:0.1 sleep:0.5
      key:Escape:0.1 sleep:0.5 key:F5:0.1 sleep:0.5 key:F6:0.1 sleep:1 shot:rebound
      key:Escape:0.1 sleep:1 at:514:272 drag:1:0:0:0.1 sleep:0.5 shot:audio_tab
      key:Escape:0.1 sleep:0.5' -- --new
# Save was rebound to F6, and only F6 saved.
grep -qx 'keys.save = F6' "$data/settings.txt"
test "$(grep -c 'Saved the view to Player(1)' target/playtest/walk-dataviz/game.log)" = 1
```

The shots and `game.log` land in `target/playtest/walk-dataviz/`: `start` is the
view at the start, `turned` the view after A turned it, `settings` the screen
over that view, and `rebound` the closed screen after the rebind. A is held again
while the screen is open, so `rebound` must show the same view as `settings`:
the camera is held under the screen.
`audio_tab` is the screen after a mouse click on its Audio tab: it shows the
Master and Effects rows. Add `-f` before `--` for `frames.csv`
(through the queue: `pwq verify -- -f`). Walker changes go into dark-factory,
never into a copy here.

The rts walk, the same way (clear the stored settings so the default keys and
size apply). A hand run passes `--no-intro`, since the intro flyover would hold
the keys and the camera, and `--no-sound`; to hear or check the sound, drop
`--no-sound` and give the walker `-A`, which keeps it off the speakers:

```bash
cargo build --profile playtest -p rts
rm -f target/playtest/walk-rts/data/rust-game-template-rts/settings.txt
~/Projects/agentic/XPerimental/dark-factory/integrations/roadside/walk/walk.sh \
  -t rts -c "$PWD" -b target/playtest/rts -r 'Game ready' \
  -i 'sleep:2 shot:start key:J:0.1 sleep:0.5 shot:jumped key:Home:0.1 sleep:2 shot:whole key:Home:0.1 sleep:2 shot:restored sleep:12 shot:ridge shot:minimap at:1138:580 click:1 sleep:2 shot:minimap_jump scroll:3 sleep:1 shot:minimap_wheel key:M:0.1 sleep:1 shot:fullmap at:640:360 scroll:3 sleep:1 shot:fullmap_zoomed at:640:360 drag:1:80:50:0.4 sleep:1 shot:fullmap_panned at:640:360 click:1 sleep:1 shot:fullmap_closed' \
  -- --no-intro --no-sound --script '16 look -960 0 160'
grep -q 'Terrain: .* samples built in' target/playtest/walk-rts/game.log
grep -q 'Walk grid: 1024 tiles filled in' target/playtest/walk-rts/game.log
grep -q 'Minimap wheel: camera distance unchanged' target/playtest/walk-rts/game.log
grep -Eq 'Map click at -?[0-9]+, -?[0-9]+ [(]Full[)]' target/playtest/walk-rts/game.log
```

`start` is the view at the mesa's rim: its cliff in the steep colour, fine tiles,
the town and the default units, small and large, with the demo's NPCs round the
town and in the meadow beside it. `jumped` is the view 1.5 km along x, and `whole` the whole map: centred, nearly top-down, fitting all four edges in
the viewport, with coarse tiles, nothing past the edge and no cracks. `restored`
returns to the jumped view with fine tiles streaming back in, and `ridge` the
ridge's flank close up, in the steep colour (the script's `look` puts the camera
there at 16 s). Add `-f` for `frames.csv` (its `fine_tiles` and `fine_pending`
columns say how the streaming kept up). The next shots show the minimap, its
click jumping the view and its wheel leaving the camera distance unchanged; M
opens the full map, whose wheel zooms and left drag pans. A left click closes
it and moves the world view. The coordinates assume 1280 x 720.

Five more rts walks drive the game with the mouse and the keys or with the
script flag, and are in `pwq.json` only: `rts-orders` (box selection, a
right-click order, the HUD's Stop button and the order again, B and X),
`rts-route` (mixed sizes ordered across the map, a building dropped across their
route and removed), `rts-town` (60 large units ordered into the town's streets),
`rts-compound` (an order into the walled compound) and `rts-stack` (200 units on
one point opening into a disc, then a building dropped on them). The two audio
walks, `rts-sound` and `rts-sound-muted`, are there too: a scripted order,
building and razing, judged by `game.wav` and `frames.csv`. All their shots and
log checks are the `verify` row above. `blast` is the raze's fireball and sparks
0.4 s after X; `removed` shows the building gone, with smoke and shards where it
stood. The raze's smoke may also show where a razed building stood in rts-route's
`removed` and in the `moved` shots of rts-sound and rts-sound-muted: judge those
against the last pass with that in mind.

The settings screen's ticks (`gt_settings`' `MenuSoundPlugin`, with `gt_synth`'s
`menu_tick`) are not in the `rts-sound` walk as it stands: it never opens the
screen, so its `game.wav` check is unchanged. The recipe to prove them, run by
hand in a `walk-rts-sound-menu` folder (unproven so far): the `rts-sound` command
with `--units 0` and no `--script`, and the inputs `sleep:6 key:Escape:0.1 sleep:1
key:Down:0.1 sleep:0.5 key:Down:0.1 sleep:0.5 key:Tab:0.1 sleep:1`. Then
`game.wav` holds three short ticks after the screen opened (Down, Down, Tab) and
none as it opened; with `volume.master = 0` in the settings file
(`rts-sound-muted`'s way) it is silent.

`rts-intro`, also in `pwq.json`, is the one walk with the intro. Its shots:
`intro-card` the black title card, `intro-town` the letterbox over the town and
its NPCs with its caption and neither HUD nor minimap, and `intro-skipped` (after
Escape) no bars and the rts walk's `start` view, NPCs too, with the HUD and
minimap back (fine tiles may still be streaming in). `pause-after` shows the
pause menu; Down and Return open Settings for `settings-after`; Escape returns
to Pause for `pause-return`. Down and Return open Quit confirmation with Cancel
selected for `quit-cancel`; Escape returns to Pause and then resumes the game
for `resumed-world`. The walker sees `Game ready` up to 2 s late, so its sleeps
allow for that.

`rts-npc`, also in `pwq.json`, is the walk of the demo's NPCs. Three large units
stand in the town's street, in a street walker's way; twelve small ones are
ordered into the meadow at 6 s and out at 30 s; and a building goes up west of
the town at 20 s. The script moves the view to each shot's subject. By hand:

```bash
cargo build --profile playtest -p rts
rm -f target/playtest/walk-rts-npc/data/rust-game-template-rts/settings.txt
script='0 look 322 -195 240; 0 stack 3 285 -270 1; 0 spawn 12 470 -50 0; 6 order 420 -110 small
  ; 9 look 428 -103 120; 20 build 215 -270 12 12; 22 look 228 -270 80; 30 order 470 -50 small
  ; 44 look 322 -195 240; 64 look 322 -280 120'
~/Projects/agentic/XPerimental/dark-factory/integrations/roadside/walk/walk.sh \
  -t rts-npc -c "$PWD" -b target/playtest/rts -r 'Game ready' \
  -i 'sleep:3 shot:start sleep:11 shot:scatter sleep:24 shot:gather sleep:22 shot:resumed sleep:10 shot:caravan' \
  -- --no-intro --no-sound --units 0 --show-paths --script "$script"
log=target/playtest/walk-rts-npc/game.log
grep -Eq 'flees from [0-9]+v[0-9]+ \(unit\)' "$log"
grep -Eq '\(townsperson\) gathers at [0-9]+v[0-9]+ \(building\)' "$log"
grep -q '(townsperson) reaction ended: Expired' "$log"
grep -q '(townsperson) route ended: Blocked; turns back' "$log"
grep -q 'Caravan reached point 1' "$log"
! grep -q 'route ended: Stuck' "$log"
! grep -q 'follow ended' "$log"
! grep -q 'No room for a' "$log"
```

| Shot | At | Shows |
|---|---|---|
| `start` | 3 s | walkers on their loops, the caravan in line, the herd grazing |
| `scatter` | 14 s | the herd running from the units walking into the meadow |
| `gather` | 38 s | townsfolk standing in a ring round the new building, 3 m outside its 8.5 m disc (about 5.5 m off the middle of each wall) |
| `resumed` | 60 s | the townsfolk back on their loops, the herd back on its loops |
| `caravan` | 70 s | the column strung behind the leader past the town's end, the path drawn |

Only the shots prove that NPCs walk on the ground and not through houses, that
two walkers pass rather than push, that the gather is a ring outside the
building, and that the column follows the leader's line rather than cutting
corners. A wolf's chase depends on where a deer is when a wolf passes, so the
walk does not ask for one: report a `chases` line when the log has one.

The load test by hand (the frame-trace job runs the same script through the
walker, at 1,000 and 5,000 units):

```bash
cargo build --profile playtest -p rts
script='0 spawn 5000 0 0; 0 look 0 0 320; 2 wander; 14 wander; 26 wander; 38 order 0 0'
XDG_DATA_HOME=$(mktemp -d) target/playtest/rts --no-intro --no-sound --units 0 --no-map --trace-frames /tmp/rts-no-map.csv --script "$script"
XDG_DATA_HOME=$(mktemp -d) target/playtest/rts --no-intro --no-sound --units 0 --trace-frames /tmp/rts-minimap.csv --script "$script"
XDG_DATA_HOME=$(mktemp -d) target/playtest/rts --no-intro --no-sound --units 0 --trace-frames /tmp/rts-fullmap.csv --script "$script; 2 map open"
```

5,000 units on the pad wander in groups of 100 and are then ordered onto one
point. The trace's `main_ms`, `sim_ms`, `path_ms`, `max_overlap` and the rest are
the verdict. The demo's NPCs are in these runs, and `units` and `max_overlap`
count their discs too: pass `--no-npcs` to judge the units alone. For the map
comparison, run each for the same duration and report the mean and max of
`map_ms` and the difference of each map run's p99 `main_ms` from the no-map run (budget: at most 1 ms with minimap, 2 ms with
full map open); a walk's `frame_ms` is capped by its Xvfb display and judges nothing.
For the cost of sound, run one of them again without `--no-sound` (it plays on
the speakers) and compare `sound_ms` and `main_ms`.

A passing test run does not prove rendering, shaders or the feel of a control:
walk the starter and look at the shots.

## Git

This repository is agent-maintained: agents commit and push `main`. Every change
is still made in a linked worktree on a task branch, then merged into `main`
with `git merge --no-ff` once the gate passes. Commit messages are
`<crate-or-area>: <summary>`.
