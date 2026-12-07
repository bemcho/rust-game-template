//! The flow field of a plan: the corridor of tiles round its path, the cost from every cell of
//! them to the goal, and the steering of a unit by those costs.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};
use std::iter::successors;

use crate::grid::{CellRect, Grid};
use crate::search::{neighbours, step_cost};
use crate::tiles::{TileMap, tile_of};

/// The distance of a cell the field did not reach.
const UNREACHED: u32 = u32::MAX;
/// How near its slot, in metres, a unit that sees it heads straight there.
const SLOT_RANGE: f32 = 16.0;
/// How many cells down the field a unit looks for the farthest one it can head straight to.
const LOOK_AHEAD: usize = 8;
/// How far, in cells, a unit off the field looks for a way back onto it.
const REJOIN: i32 = 2;

/// Where a [`Field`] sends a unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Steer {
    /// The way to go on the (x, z) plane, of length 1, or less as the unit brakes for its slot.
    Direction([f32; 2]),
    /// The field knows no way from here: the unit needs a new plan.
    Lost,
}

/// The way to one goal for units of one size, over the corridor of tiles round a path.
pub struct Field {
    class: u8,
    goal: [f32; 2],
    /// The cost from each cell of the corridor to the goal.
    distances: TileMap<u32>,
    path: Vec<[f32; 2]>,
}

/// The tiles a plan covers, in tile coordinates, sorted: those of the path's and the units'
/// cells, each with the tiles round it, and those of the slots.
pub(crate) fn corridor(
    grid: &Grid,
    path: &[[i32; 2]],
    units: &[[i32; 2]],
    slots: &[[i32; 2]],
) -> Vec<[i32; 2]> {
    let on_map = 0..grid.tiles_per_side();
    let grown: BTreeSet<_> = path.iter().chain(units).map(|&c| tile_of(c)).collect();
    let mut tiles: BTreeSet<_> = slots.iter().map(|&c| tile_of(c)).collect();
    for [x, z] in grown {
        for near in (x - 1..=x + 1).flat_map(|x| (z - 1..=z + 1).map(move |z| [x, z])) {
            if near.iter().all(|v| on_map.contains(v)) {
                tiles.insert(near);
            }
        }
    }
    tiles.into_iter().collect()
}

impl Field {
    /// The field to `goal`, a cell passable for `class`, over the cells of `tiles`. A step
    /// costs what it does in A*, and `path` is the A* path the tiles were taken round.
    pub(crate) fn integrate(
        grid: &Grid,
        goal: [i32; 2],
        class: u8,
        tiles: &[[i32; 2]],
        path: Vec<[f32; 2]>,
    ) -> Field {
        debug_assert!(grid.passable_cell(goal, class), "{goal:?} is not passable");
        let mut distances = TileMap::new(grid.tiles_per_side(), UNREACHED);
        for &tile in tiles {
            distances.allocate(tile);
        }
        distances.set(goal, 0);
        let mut open = BinaryHeap::from([Reverse((0, goal))]);
        while let Some(Reverse((so_far, c))) = open.pop() {
            // A cell is pushed again when a cheaper way from it turns up.
            if so_far > distances.get(c) {
                continue;
            }
            for (from, diagonal) in neighbours(grid, c, class) {
                // The search runs backwards: the unit's step from `from` enters `c`.
                let cost = so_far.saturating_add(step_cost(grid, c, diagonal));
                if distances.has_tile(tile_of(from)) && cost < distances.get(from) {
                    distances.set(from, cost);
                    open.push(Reverse((cost, from)));
                }
            }
        }
        Field {
            class,
            goal: grid.center(goal),
            distances,
            path,
        }
    }

    /// Where a unit of `radius` metres at `at` goes on its way to `slot`, over the `grid` as it
    /// is now. It brakes over the last two radii before the slot.
    pub fn direction(&self, grid: &Grid, at: [f32; 2], slot: [f32; 2], radius: f32) -> Steer {
        let Some(cell) = grid.cell_of(at) else {
            return Steer::Direction(back_onto_the_map(grid, at));
        };
        let to_slot = (slot[0] - at[0]).hypot(slot[1] - at[1]);
        if to_slot == 0.0 {
            return Steer::Direction([0.0, 0.0]);
        }
        let target = if self.heads_for_slot(grid, cell, slot, to_slot) {
            slot
        } else if let Some(aim) = self.aim(grid, cell) {
            grid.center(aim)
        } else {
            return Steer::Lost;
        };
        let speed = (to_slot / (2.0 * radius)).min(1.0);
        Steer::Direction(unit_vector(at, target).map(|v| v * speed))
    }

    /// The centres of the cells of the A* path this field was built round.
    pub fn path(&self) -> &[[f32; 2]] {
        &self.path
    }

    /// The centre of the cell the field leads to.
    pub fn goal(&self) -> [f32; 2] {
        self.goal
    }

    /// The memory the field takes.
    pub fn bytes(&self) -> usize {
        self.distances.bytes() + size_of_val(self.path.as_slice())
    }

    /// The cost from `c` to the goal, if the field reached it.
    pub(crate) fn distance(&self, c: [i32; 2]) -> Option<u32> {
        let distance = self.distances.get(c);
        (distance != UNREACHED).then_some(distance)
    }

    /// The size class the field was built for.
    pub(crate) fn class(&self) -> u8 {
        self.class
    }

    /// Whether any of the field's tiles holds a cell of `rect`.
    pub(crate) fn touches(&self, rect: &CellRect) -> bool {
        let rect = rect.tiles();
        self.distances.tiles().any(|tile| {
            rect.intersects(&CellRect {
                min: tile,
                max: tile,
            })
        })
    }

    /// Whether a unit on `cell` heads straight for its slot: it sees it, and it is near it or
    /// already as near the goal as the slot is. (The slots of a large group lie farther than
    /// [`SLOT_RANGE`] past the goal, where the field alone would hold a unit at the goal.)
    fn heads_for_slot(&self, grid: &Grid, cell: [i32; 2], slot: [f32; 2], to_slot: f32) -> bool {
        let Some(slot) = grid.cell_of(slot) else {
            return false;
        };
        let as_near_the_goal = || {
            let distances = self.distance(cell).zip(self.distance(slot));
            distances.is_some_and(|(here, there)| here <= there)
        };
        (to_slot <= SLOT_RANGE || as_near_the_goal()) && grid.line_clear(cell, slot, self.class)
    }

    /// The cell to head for from `cell`: on the field, the farthest one down it that is in a
    /// straight clear line; off it, the way back on, if one is near.
    fn aim(&self, grid: &Grid, cell: [i32; 2]) -> Option<[i32; 2]> {
        if !grid.passable_cell(cell, self.class) || self.distance(cell).is_none() {
            return self.rejoin(grid, cell);
        }
        let ahead = successors(self.downhill(grid, cell), |&c| self.downhill(grid, c));
        let seen = ahead
            .take(LOOK_AHEAD)
            .filter(|&c| grid.line_clear(cell, c, self.class))
            .last();
        // At the goal there is nothing further down.
        Some(seen.unwrap_or(cell))
    }

    /// The next cell on the cheapest way from `c`: the neighbour with the least distance plus
    /// the cost of the step into it (the distance alone would run into slow ground). Only a
    /// neighbour nearer the goal counts, so a descent always ends.
    fn downhill(&self, grid: &Grid, c: [i32; 2]) -> Option<[i32; 2]> {
        let here = self.distance(c)?;
        // `neighbours` goes row by row and `min_by_key` keeps the first of equals, so a tie
        // goes to the lowest cell index.
        neighbours(grid, c, self.class)
            .filter_map(|(next, diagonal)| {
                let distance = self.distance(next).filter(|&distance| distance < here)?;
                let by_here = distance.saturating_add(step_cost(grid, next, diagonal));
                Some((by_here, next))
            })
            .min_by_key(|&(by_here, _)| by_here)
            .map(|(_, next)| next)
    }

    /// The reached cell of the least distance within [`REJOIN`] cells of `c`.
    fn rejoin(&self, grid: &Grid, c: [i32; 2]) -> Option<[i32; 2]> {
        let near = -REJOIN..=REJOIN;
        near.clone()
            .flat_map(|dz| near.clone().map(move |dx| [c[0] + dx, c[1] + dz]))
            .filter(|&n| grid.passable_cell(n, self.class))
            .filter_map(|n| Some((self.distance(n)?, n)))
            .min_by_key(|&(distance, _)| distance)
            .map(|(_, n)| n)
    }
}

/// The way to the nearest point at least half a cell inside the map. (Aiming at the edge
/// itself would leave a unit on the far edge, which is off the map, with nowhere to go.)
fn back_onto_the_map(grid: &Grid, at: [f32; 2]) -> [f32; 2] {
    let (low, cell) = (grid.low(), grid.cell_size());
    let last = (grid.side() as f32 - 0.5) * cell;
    let inside = [0, 1].map(|k| at[k].clamp(low[k] + 0.5 * cell, low[k] + last));
    unit_vector(at, inside)
}

/// The direction from `from` to `to` with length 1; zero when there is none.
fn unit_vector(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let way = [to[0] - from[0], to[1] - from[1]];
    let length = way[0].hypot(way[1]);
    if length > 0.0 {
        way.map(|v| v / length)
    } else {
        [0.0, 0.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::tests::Lcg;
    use crate::grid::{BLOCKED, CellRect, Grid, OPEN};
    use crate::search::{astar, step_cost};

    const SIDE: i32 = 256;
    const GOAL: [i32; 2] = [128, 128];

    /// A 256 x 256 map of 1 m cells; cell `[x, z]` starts at `(x, z)`.
    fn open_map() -> Grid {
        Grid::new([0.0, 0.0], SIDE as f32, 1.0, 3.0)
    }

    /// Sets the cost of the cells `x` by `z`.
    fn paint(grid: &mut Grid, x: std::ops::Range<i32>, z: std::ops::Range<i32>, cost: u8) {
        let low = [x.start as f32, z.start as f32];
        let high = [x.end as f32, z.end as f32];
        grid.fill(low, high, |_| cost);
    }

    /// A map with `percent` of its cells blocked, and room round the goal for the larger class.
    fn random_map(seed: u32, percent: u32) -> Grid {
        let mut rng = Lcg(seed);
        let mut grid = open_map();
        grid.fill([0.0, 0.0], [256.0, 256.0], |_| {
            if rng.below(100) < percent {
                BLOCKED
            } else {
                OPEN
            }
        });
        paint(&mut grid, 126..131, 126..131, OPEN);
        grid
    }

    fn all_tiles() -> Vec<[i32; 2]> {
        (0..8).flat_map(|z| (0..8).map(move |x| [x, z])).collect()
    }

    fn all_cells() -> impl Iterator<Item = [i32; 2]> {
        (0..SIDE).flat_map(|z| (0..SIDE).map(move |x| [x, z]))
    }

    /// The field to `goal` over the whole map.
    fn field_to(grid: &Grid, goal: [i32; 2], class: u8) -> Field {
        Field::integrate(grid, goal, class, &all_tiles(), vec![grid.center(goal)])
    }

    fn reached(field: &Field) -> Vec<[i32; 2]> {
        all_cells()
            .filter(|&c| field.distance(c).is_some())
            .collect()
    }

    fn heading(steer: Steer) -> [f32; 2] {
        match steer {
            Steer::Direction(direction) => direction,
            Steer::Lost => panic!("lost"),
        }
    }

    /// Whether a unit of 0.5 m that steps 0.5 m at a time comes within 1 m of `slot`.
    fn walks_to(field: &Field, grid: &Grid, mut at: [f32; 2], slot: [f32; 2]) -> bool {
        for _ in 0..4 * SIDE {
            if (slot[0] - at[0]).hypot(slot[1] - at[1]) <= 1.0 {
                return true;
            }
            let [x, z] = heading(field.direction(grid, at, slot, 0.5));
            let length = x.hypot(z);
            if length == 0.0 {
                return false;
            }
            at = [at[0] + x / length * 0.5, at[1] + z / length * 0.5];
        }
        false
    }

    #[test]
    fn a_field_can_be_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Field>();
    }

    #[test]
    fn following_the_field_reaches_the_goal_from_every_reached_cell() {
        for seed in [1, 2, 3] {
            let grid = random_map(seed, 10);
            let field = field_to(&grid, GOAL, 1);
            let cells = reached(&field);
            assert!(cells.len() > 50_000, "seed {seed}: {}", cells.len());
            let mut rng = Lcg(seed + 100);
            for _ in 0..500 {
                let c = cells[rng.below(cells.len() as u32) as usize];
                assert!(
                    walks_to(&field, &grid, grid.center(c), field.goal()),
                    "seed {seed}: from {c:?}"
                );
            }
        }
    }

    #[test]
    fn the_field_never_points_into_a_blocked_cell() {
        // A unit of class 2 gets only a little way with a tenth blocked: the last map is its.
        let mut large = 0;
        for (seed, percent) in [(1, 10), (2, 10), (3, 10), (4, 2)] {
            let grid = random_map(seed, percent);
            for (class, radius) in [(1, 0.5), (2, 1.0)] {
                let field = field_to(&grid, GOAL, class);
                let cells = reached(&field);
                large += if class == 2 { cells.len() } else { 0 };
                for c in cells {
                    let at = grid.center(c);
                    let [x, z] = heading(field.direction(&grid, at, field.goal(), radius));
                    let length = x.hypot(z);
                    assert!(length > 0.0 || c == GOAL, "no way on from {c:?}");
                    let step = if length > 0.0 { 1.0 / length } else { 0.0 };
                    let ahead = grid.cell_of([at[0] + x * step, at[1] + z * step]).unwrap();
                    assert!(
                        grid.passable_cell(ahead, class),
                        "seed {seed} class {class}: {c:?} points into {ahead:?}"
                    );
                }
            }
        }
        assert!(large > 40_000, "{large}");
    }

    #[test]
    fn distances_are_the_costs_of_astar_paths() {
        let mut rng = Lcg(9);
        let mut grid = open_map();
        grid.fill([0.0, 0.0], [256.0, 256.0], |_| match rng.below(100) {
            0..15 => BLOCKED,
            15..25 => 4,
            _ => OPEN,
        });
        paint(&mut grid, 126..131, 126..131, OPEN);
        let field = field_to(&grid, GOAL, 1);
        let cells = reached(&field);
        for _ in 0..100 {
            let c = cells[rng.below(cells.len() as u32) as usize];
            let path = astar(&grid, c, GOAL, 1, usize::MAX);
            assert!(path.complete, "{c:?}");
            let cost: u32 = path
                .cells
                .windows(2)
                .map(|step| {
                    let diagonal = step[0][0] != step[1][0] && step[0][1] != step[1][1];
                    step_cost(&grid, step[1], diagonal)
                })
                .sum();
            assert_eq!(field.distance(c), Some(cost), "{c:?}");
        }
    }

    #[test]
    fn the_field_stays_inside_its_corridor() {
        let grid = open_map();
        let tiles = [[3, 4], [4, 4], [5, 4]];
        let path: Vec<[f32; 2]> = (100..=180).map(|x| grid.center([x, 140])).collect();
        let path_bytes = size_of_val(path.as_slice());
        let field = Field::integrate(&grid, [180, 140], 1, &tiles, path.clone());
        for c in all_cells() {
            let inside = tiles.contains(&c.map(|v| v / 32));
            assert_eq!(field.distance(c).is_some(), inside, "{c:?}");
        }
        assert!(field.bytes() <= 3 * 4096 + 8 * 8 * 4 + path_bytes);
        assert!(field.bytes() >= 3 * 4096 + path_bytes);
        assert_eq!(field.path(), path);
        assert_eq!(field.goal(), [180.5, 140.5]);
        assert_eq!(field.class(), 1);
    }

    #[test]
    fn a_field_is_touched_by_fills_on_its_tiles_only() {
        let grid = open_map();
        let field = Field::integrate(&grid, [100, 140], 1, &[[3, 4]], Vec::new());
        let rect = |min, max| CellRect { min, max };
        assert!(field.touches(&rect([127, 159], [140, 170])));
        assert!(field.touches(&rect([0, 0], [255, 255])));
        assert!(!field.touches(&rect([128, 128], [159, 159])));
        assert!(!field.touches(&rect([96, 160], [127, 191])));
    }

    #[test]
    fn the_corridor_grows_the_path_by_one_tile() {
        let path: Vec<[i32; 2]> = (32..7 * 32).map(|x| [x, 4 * 32 + 16]).collect();
        let tiles = corridor(&open_map(), &path, &[], &[]);
        let expected: Vec<[i32; 2]> = (0..=7).flat_map(|x| (3..=5).map(move |z| [x, z])).collect();
        assert_eq!(tiles, expected);
    }

    #[test]
    fn the_corridor_grows_units_clips_to_the_map_and_takes_slots_as_they_are() {
        // A unit in the first tile, one slot far away and one in a tile already taken.
        let tiles = corridor(&open_map(), &[], &[[5, 5]], &[[200, 100], [40, 40]]);
        assert_eq!(tiles, [[0, 0], [0, 1], [1, 0], [1, 1], [6, 3]]);
        let tiles = corridor(&open_map(), &[[255, 255]], &[], &[]);
        assert_eq!(tiles, [[6, 6], [6, 7], [7, 6], [7, 7]]);
    }

    #[test]
    fn slow_cells_bend_the_descent() {
        let mut grid = open_map();
        paint(&mut grid, 60..68, 4..SIDE, 5);
        let field = field_to(&grid, [100, 10], 1);
        let mut c = [20, 10];
        let mut in_band = Vec::new();
        while let Some(next) = field.downhill(&grid, c) {
            c = next;
            if (60..68).contains(&c[0]) {
                in_band.push(c);
            }
        }
        assert_eq!(c, [100, 10]);
        assert!(!in_band.is_empty());
        assert!(in_band.iter().all(|c| c[1] < 4), "{in_band:?}");
    }

    #[test]
    fn near_the_slot_it_steers_straight_and_brakes() {
        let grid = open_map();
        let field = field_to(&grid, GOAL, 1);
        let slot = [131.2, 130.9];
        let at = [slot[0] - 0.6, slot[1] - 0.8];
        let [x, z] = heading(field.direction(&grid, at, slot, 1.0));
        let length = x.hypot(z);
        assert!((length - 0.5).abs() < 1e-3, "{length}");
        assert!((x * 0.6 + z * 0.8) / length >= 0.999, "[{x}, {z}]");
    }

    #[test]
    fn on_the_slot_the_direction_is_zero_not_nan() {
        let mut grid = open_map();
        let field = field_to(&grid, GOAL, 1);
        let slot = [140.2, 135.7];
        for radius in [0.0, 0.5] {
            let steer = field.direction(&grid, slot, slot, radius);
            assert_eq!(steer, Steer::Direction([0.0, 0.0]));
        }
        // Also when something has since been built on it.
        paint(&mut grid, 138..143, 133..138, BLOCKED);
        let steer = field.direction(&grid, slot, slot, 0.5);
        assert_eq!(steer, Steer::Direction([0.0, 0.0]));
    }

    #[test]
    fn off_the_map_it_points_back_on() {
        let grid = open_map();
        let field = field_to(&grid, GOAL, 1);
        let steer = |at| field.direction(&grid, at, field.goal(), 0.5);
        assert_eq!(steer([-10.0, 50.0]), Steer::Direction([1.0, 0.0]));
        assert_eq!(steer([50.0, 300.0]), Steer::Direction([0.0, -1.0]));
        // The far edge itself is already off the map.
        assert_eq!(steer([256.0, 50.0]), Steer::Direction([-1.0, 0.0]));
        assert_eq!(steer([f32::NAN, 50.0]), Steer::Direction([0.0, 0.0]));
    }

    #[test]
    fn a_lost_unit_is_reported() {
        let mut grid = open_map();
        paint(&mut grid, 60..67, 60..67, BLOCKED);
        let field = field_to(&grid, GOAL, 1);

        let middle = grid.center([63, 63]);
        assert_eq!(
            field.direction(&grid, middle, field.goal(), 0.5),
            Steer::Lost
        );

        let edge = grid.center([60, 63]);
        let nearest = (58..=62)
            .flat_map(|x| (61..=65).map(move |z| [x, z]))
            .filter_map(|c| Some((field.distance(c)?, c)))
            .min()
            .map(|(_, c)| grid.center(c))
            .unwrap();
        let to = [nearest[0] - edge[0], nearest[1] - edge[1]];
        let [x, z] = heading(field.direction(&grid, edge, field.goal(), 0.5));
        assert!((x.hypot(z) - 1.0).abs() < 1e-3);
        assert!((x * to[0] + z * to[1]) / to[0].hypot(to[1]) >= 0.999);
    }

    #[test]
    fn a_slot_far_past_the_goal_is_still_reached() {
        // A large group's outer slots are more than 16 m from the goal.
        let grid = open_map();
        let field = field_to(&grid, GOAL, 1);
        for slot in [[158.5, 128.5], [128.5, 90.5], [150.5, 160.5]] {
            for from in [[100.5, 128.5], field.goal(), [128.5, 200.5]] {
                assert!(
                    walks_to(&field, &grid, from, slot),
                    "from {from:?} to {slot:?}"
                );
            }
        }
    }
}
