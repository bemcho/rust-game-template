# Open defects

Known limits and bugs in this repository. Delete an entry in the commit that fixes it.

## starters/rts: the motor lets a unit into a cell closed to its size class

- **What:** the motor refuses a step only into a `BLOCKED` cell (`cost_at`), as the movement rule says. A large unit
  pushed by the crowd can enter a cell that is open but closed to its class (a lane mouth, the ring round a house).
  There the field has no distance for its class, and the unit rejoins it from up to 2 cells away, or is lost and asks
  for a replan.
- **Shows:** `cargo test -p rts town_diagnostic -- --ignored --nocapture` before the 2026-12-08 steering fix: 1 of the
  3 stranded radius-2 units (54v0, at (268.3, -267.0)) stood in such a cell.
- **Where:** `starters/rts/src/units.rs` (the motor); the rule is in
  `.superpowers/sdd/2026-12-08-rts-starter/global-constraints.md` ("Movement rule").
- **Found:** 2026-12-08, the town diagnostic of the RTS starter's integration fixes.
- **Suggested fix:** refuse a step that enters a cell closed to the unit's class (`NavGrid::passable(at, radius)`)
  from one open to it, as a `BLOCKED` cell is refused now, and slide along the axis that stays open. That changes
  the movement rule, so it needs the controller's ruling first.

## starters/rts: the arrival line counts a unit that gave up as arrived

- **What:** `note_arrivals` counts every `Arrived`, also those with `held_back: true`, so "Every unit has arrived:
  N arrived" and the walks' greps on it cannot tell a give-up from an arrival.
- **Shows:** the town and compound walks' log checks pass when units give up short of their slots.
- **Where:** `starters/rts/src/units.rs` (`note_arrivals`, `Arrivals`).
- **Found:** 2026-12-08, the fix 4 re-review (`.superpowers/sdd/2026-12-08-rts-starter/fix-4-review.md`, Minor).
- **Suggested fix:** count the held-back ones apart and print them in the line ("N arrived, M held back, F failed"),
  then have the walks' greps require `0 held back`.

## gt_path: nothing gives way between units

- **What:** units do not avoid each other; only the game's separation push keeps them apart. Units whose ways cross
  head-on in a passage push against each other until one is shoved aside, or until `held_back_s` ends their orders
  with `Arrived { held_back: true }` (the backstop). The spec keeps avoidance out of scope.
- **Shows:** not shown since the 2026-12-08 steering fix. Before it, the town's 3 stranded units were not a head-on
  jam but a steering gap (they all waited at the goal's centre for a sight of their slots; fixed). Whether a real jam
  remains, the town test and `town_diagnostic` show.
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
