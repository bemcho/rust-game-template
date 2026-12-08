# Open defects

Known limits and bugs in this repository. Delete an entry in the commit that fixes it.

## gt_path: large units deadlock head-on in narrow passages

- **What:** units whose paths cross in a passage too narrow for two push into each other for good. Nothing sidesteps or
  gives way; `held_back_s` (3 s) ends their orders where they stand, with `Arrived { held_back: true }`.
- **Shows:** 60 radius-2 units ordered into the `starters/rts` town leave 3 touching each other at a lane mouth, all
  steering on their field and all pushed. `cargo test -p rts town_diagnostic -- --ignored --nocapture` prints them.
- **Where:** `crates/gt_path/src/plugin.rs` (steering), `starters/rts/src/units.rs` (the motor). One of the three also
  stood in a cell closed to its size class: the motor refuses only blocked cells.
- **Found:** 2026-12-08, first playtest walks of the RTS starter.
- **Suggested fix:** give way by priority or sidestep when pushed against the steering direction; measure progress by
  the field's distance to the goal instead of displacement, so a swirling unit also ends; have the motor refuse cells
  closed to the unit's class.
