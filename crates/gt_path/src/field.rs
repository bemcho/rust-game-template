//! The flow field of a plan: the corridor of tiles round its path, the cost from every cell of
//! them to the goal, and the steering of a unit by those costs.

use std::collections::BTreeSet;
use std::iter::successors;

use crate::grid::{CellRect, Grid};
use crate::queue::DialQueue;
use crate::search::{MAX_STEP, neighbours, step_cost};
use crate::tiles::{TileMap, tile_of};

/// The distance of a cell the field did not reach.
const UNREACHED: u32 = u32::MAX;
/// How many cells down the field a unit looks for the farthest one it can head straight to.
const LOOK_AHEAD: usize = 8;
/// How far, in cells, a unit off the field looks for a way back onto it.
const REJOIN: i32 = 2;

/// Where a [`Field`] sends a unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Steer {
    /// The way to go on the (x, z) plane, of length 1, or less as the unit brakes for its slot,
    /// for the goal or for a point past the goal. A motor's step is to be as much shorter.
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
    /// How many cells the distances were worked out for.
    cells: usize,
    /// How far from the goal, in metres, a slot may be spread.
    max_spread: f32,
}

/// The tiles a plan covers, in tile coordinates, sorted: those of the path's and the units'
/// cells, each with the tiles round it, and those of the slots.
///
/// The tiles of `slots` are taken as they are, with none round them. The planner passes a cell of
/// every tile of the rectangle round the goal and the slots, not the slots alone: a straight line
/// from the goal to a slot may cross a tile that holds neither.
pub(crate) fn corridor(
    grid: &Grid,
    path: &[[i32; 2]],
    units: &[[i32; 2]],
    slots: &[[i32; 2]],
) -> Vec<[i32; 2]> {
    let on_map = 0..grid.tiles_per_side();
    let grown: BTreeSet<_> = path.iter().chain(units).map(|&c| tile_of(c)).collect();
    let near =
        |[x, z]: [i32; 2]| (x - 1..=x + 1).flat_map(move |x| (z - 1..=z + 1).map(move |z| [x, z]));
    let tiles: BTreeSet<_> = grown
        .into_iter()
        .flat_map(near)
        .chain(slots.iter().map(|&c| tile_of(c)))
        .filter(|tile| tile.iter().all(|v| on_map.contains(v)))
        .collect();
    tiles.into_iter().collect()
}

impl Field {
    /// The field to `goal`, a cell passable for `class`, over the cells of `tiles`. A step
    /// costs what it does in A*, and `path` is the A* path the tiles were taken round.
    /// `max_spread` is the distance the slots round the goal were spread within.
    pub(crate) fn integrate(
        grid: &Grid,
        goal: [i32; 2],
        class: u8,
        tiles: &[[i32; 2]],
        path: Vec<[f32; 2]>,
        max_spread: f32,
    ) -> Field {
        debug_assert!(grid.passable_cell(goal, class), "{goal:?} is not passable");
        let mut distances = TileMap::new(grid.tiles_per_side(), UNREACHED);
        for &tile in tiles {
            distances.allocate(tile);
        }
        distances.set(goal, 0);
        let mut open = DialQueue::new(MAX_STEP);
        open.push(0, goal);
        let mut cells = 0;
        while let Some((so_far, c)) = open.pop() {
            // A cell is pushed again when a cheaper way from it turns up.
            if so_far > distances.get(c) {
                continue;
            }
            cells += 1;
            for (from, diagonal) in neighbours(grid, c, class) {
                // The search runs backwards: the unit's step from `from` enters `c`.
                let cost = so_far.saturating_add(step_cost(grid, c, diagonal));
                if distances.has_tile(tile_of(from)) && cost < distances.get(from) {
                    distances.set(from, cost);
                    open.push(cost, from);
                }
            }
        }
        Field {
            class,
            goal: grid.center(goal),
            distances,
            path,
            cells,
            max_spread,
        }
    }

    /// Where a unit of `radius` metres at `at` goes on its way to `slot`, over the `grid` as it
    /// is now: towards its [`Field::target`]. It brakes over the last two radii before the slot,
    /// and before the goal's centre or a point past it while that is where it heads.
    pub fn direction(&self, grid: &Grid, at: [f32; 2], slot: [f32; 2], radius: f32) -> Steer {
        let Some(cell) = grid.cell_of(at) else {
            return Steer::Direction(back_onto_the_map(grid, at));
        };
        let to_slot = apart(at, slot);
        if to_slot == 0.0 {
            return Steer::Direction([0.0, 0.0]);
        }
        let Some((target, sight)) = self.heading(grid, at, cell, slot) else {
            return Steer::Lost;
        };
        // Long steps would bounce over a point the unit must reach to see its slot, and a slot
        // whose line from the goal's centre grazes a corner is only in sight from very near
        // that line: brake for such a point too.
        let ahead = if sight {
            to_slot.min(apart(at, target))
        } else {
            to_slot
        };
        let speed = (ahead / (2.0 * radius)).min(1.0);
        Steer::Direction(unit_vector(at, target).map(|v| v * speed))
    }

    /// The point a unit at `at` heads for on its way to `slot`; `None` off the map, where
    /// [`Field::direction`] leads back onto it, and when the unit is lost.
    ///
    /// A unit that sees its slot, no farther off than slots are spread (and a cell more), heads
    /// straight for it. Walking a clear line keeps it clear and only brings the slot nearer, so
    /// it does not turn back. The straight line may cross slow ground.
    ///
    /// Slots are spread in sight of the goal's centre, but in a crowd no unit stands there for
    /// long: one that sees the centre and not its slot heads past the centre, for the farthest
    /// point it sees on the line from the centre to the slot. Heading for the centre itself
    /// would bring the units that wait for a sight of their slots to one point, where they push
    /// each other aside for good. Any other unit follows the field.
    pub fn target(&self, grid: &Grid, at: [f32; 2], slot: [f32; 2]) -> Option<[f32; 2]> {
        let cell = grid.cell_of(at)?;
        self.heading(grid, at, cell, slot).map(|(target, _)| target)
    }

    /// [`Field::target`] from `at`, on `cell`, and whether it is a point the unit must reach to
    /// see its slot: the goal's centre or a point past it.
    fn heading(
        &self,
        grid: &Grid,
        at: [f32; 2],
        cell: [i32; 2],
        slot: [f32; 2],
    ) -> Option<([f32; 2], bool)> {
        // A cell more than the spread: a unit beside the goal's centre can be that much farther
        // from an outermost slot than the centre is.
        let in_range = apart(at, slot) <= self.max_spread + grid.cell_size();
        if in_range && grid.segment_clear(at, slot, self.class) {
            return Some((slot, false));
        }
        if let Some(past) = in_range
            .then(|| self.past_the_goal(grid, at, slot))
            .flatten()
        {
            return Some((past, true));
        }
        let aim = grid.center(self.aim(grid, at, cell)?);
        Some((aim, aim == self.goal))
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

    /// How many cells the field reached.
    pub(crate) fn cells(&self) -> usize {
        self.cells
    }

    /// The size class the field was built for.
    #[cfg(test)]
    pub(crate) fn class(&self) -> u8 {
        self.class
    }

    /// Whether new costs in `rect` can change the field: one of its tiles holds a cell within
    /// `class` cells of it. (Clearance carries a blocked cell `class - 1` cells, and a diagonal
    /// step also asks about the cells beside it.)
    pub(crate) fn touches(&self, rect: &CellRect) -> bool {
        let rect = rect.grown(i32::from(self.class)).tiles();
        self.distances.tiles().any(|tile| {
            rect.intersects(&CellRect {
                min: tile,
                max: tile,
            })
        })
    }

    /// The farthest point on the line from the goal's centre to `slot` that `at` sees, short of
    /// the slot, if `at` sees the centre, the centre sees the slot and one such point is nearer
    /// the slot than the centre is.
    ///
    /// The points `at` sees on that line are taken to run from the centre up to some point: an
    /// island inside the triangle of `at`, the centre and the slot would break that, and then
    /// the point found is still one `at` sees, only not the farthest.
    fn past_the_goal(&self, grid: &Grid, at: [f32; 2], slot: [f32; 2]) -> Option<[f32; 2]> {
        let clear = |a, b| grid.segment_clear(a, b, self.class);
        if !clear(at, self.goal) || !clear(self.goal, slot) {
            return None;
        }
        let along = |t: f32| [0, 1].map(|k| self.goal[k] + t * (slot[k] - self.goal[k]));
        // The fractions of the way to the slot: `seen` is in sight, `hidden` is not (the caller
        // found the slot itself out of sight). Halve until they are a cell apart.
        let (mut seen, mut hidden) = (0.0, 1.0);
        let length = apart(self.goal, slot);
        while (hidden - seen) * length > grid.cell_size() {
            let middle = 0.5 * (seen + hidden);
            if clear(at, along(middle)) {
                seen = middle;
            } else {
                hidden = middle;
            }
        }
        (seen > 0.0).then(|| along(seen))
    }

    /// The cell to head for from `at`, on `cell`: on the field, the farthest one down it that
    /// is in a straight clear line from `at`; off it, the way back on, if one is near.
    fn aim(&self, grid: &Grid, at: [f32; 2], cell: [i32; 2]) -> Option<[i32; 2]> {
        if !grid.passable_cell(cell, self.class) || self.distance(cell).is_none() {
            return self.rejoin(grid, cell);
        }
        let mut down = successors(self.downhill(grid, cell), |&c| self.downhill(grid, c));
        let ahead: [_; LOOK_AHEAD] = std::array::from_fn(|_| down.next());
        // From the far end: on open ground the first line tried is clear.
        let seen = ahead
            .into_iter()
            .rev()
            .flatten()
            .find(|&c| grid.segment_clear(at, grid.center(c), self.class));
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

/// The distance between two points.
pub(crate) fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// The direction from `from` to `to` with length 1; zero when there is none.
fn unit_vector(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let length = apart(from, to);
    if length > 0.0 {
        [0, 1].map(|k| (to[k] - from[k]) / length)
    } else {
        [0.0, 0.0]
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Reverse;
    use std::collections::{BTreeMap, BinaryHeap};

    use super::*;
    use crate::grid::tests::Lcg;
    use crate::grid::{BLOCKED, CellRect, Grid, OPEN};
    use crate::search::{astar, step_cost};

    const SIDE: i32 = 256;
    const GOAL: [i32; 2] = [128, 128];
    const MAX_SPREAD: f32 = 64.0;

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
        let path = vec![grid.center(goal)];
        Field::integrate(grid, goal, class, &all_tiles(), path, MAX_SPREAD)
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

    /// Whether a unit of 0.5 m, with steps of 0.5 m or less as it brakes, comes within 1 m of
    /// `slot`.
    fn walks_to(field: &Field, grid: &Grid, at: [f32; 2], slot: [f32; 2]) -> bool {
        walks(field, grid, at, slot, |_| true)
    }

    /// [`walks_to`] with a motor that refuses a step to a point `may_stand` says no to.
    fn walks(
        field: &Field,
        grid: &Grid,
        mut at: [f32; 2],
        slot: [f32; 2],
        may_stand: impl Fn([f32; 2]) -> bool,
    ) -> bool {
        for _ in 0..4 * SIDE {
            if (slot[0] - at[0]).hypot(slot[1] - at[1]) <= 1.0 {
                return true;
            }
            let [x, z] = heading(field.direction(grid, at, slot, 0.5));
            if [x, z] == [0.0, 0.0] {
                return false;
            }
            let next = [at[0] + x * 0.5, at[1] + z * 0.5];
            if may_stand(next) {
                at = next;
            }
        }
        false
    }

    /// A map of small buildings, two to seven cells a side, with open ground round the goal.
    fn built_map(seed: u32) -> Grid {
        let mut rng = Lcg(seed);
        let mut grid = open_map();
        for _ in 0..900 {
            let [x, z] = [(); 2].map(|()| rng.below(SIDE as u32) as i32);
            let [w, d] = [(); 2].map(|()| 2 + rng.below(6) as i32);
            paint(&mut grid, x..x + w, z..z + d, BLOCKED);
        }
        paint(&mut grid, 124..133, 124..133, OPEN);
        grid
    }

    /// A point anywhere in the cell `c` of a map of 1 m cells from the origin.
    fn somewhere_in(rng: &mut Lcg, c: [i32; 2]) -> [f32; 2] {
        c.map(|v| v as f32 + (rng.below(1000) as f32 + 0.5) / 1000.0)
    }

    #[test]
    fn a_field_can_be_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Field>();
    }

    /// A plain Dijkstra on a binary heap, to check the field against: the cost to `goal` from
    /// every cell of `tiles` that has a way there.
    fn dijkstra(
        grid: &Grid,
        goal: [i32; 2],
        class: u8,
        tiles: &[[i32; 2]],
    ) -> BTreeMap<[i32; 2], u32> {
        let mut distances = BTreeMap::from([(goal, 0)]);
        let mut open = BinaryHeap::from([Reverse((0, goal))]);
        while let Some(Reverse((so_far, c))) = open.pop() {
            if so_far > distances[&c] {
                continue;
            }
            for (from, diagonal) in neighbours(grid, c, class) {
                let cost = so_far + step_cost(grid, c, diagonal);
                let known = distances.get(&from).is_some_and(|&known| known <= cost);
                if tiles.contains(&tile_of(from)) && !known {
                    distances.insert(from, cost);
                    open.push(Reverse((cost, from)));
                }
            }
        }
        distances
    }

    #[test]
    fn the_distances_are_those_of_a_plain_dijkstra() {
        for (seed, percent, class) in [(1, 10, 1), (2, 25, 1), (3, 2, 2), (4, 0, 3)] {
            // Blocked cells, and slow ones of every cost, many of them the slowest.
            let mut rng = Lcg(seed);
            let mut grid = open_map();
            grid.fill([0.0, 0.0], [256.0, 256.0], |_| match rng.below(100) {
                n if n < percent => BLOCKED,
                n if n < 40 => 2 + rng.below(254) as u8,
                n if n < 55 => u8::MAX,
                _ => OPEN,
            });
            paint(&mut grid, 124..133, 124..133, OPEN);
            // The whole map, and a corridor with holes in it.
            let mut holed = all_tiles();
            holed.retain(|&tile| tile == tile_of(GOAL) || rng.below(4) > 0);
            for tiles in [all_tiles(), holed] {
                let field = Field::integrate(&grid, GOAL, class, &tiles, Vec::new(), MAX_SPREAD);
                let expected = dijkstra(&grid, GOAL, class, &tiles);
                assert!(expected.len() > 80, "seed {seed}: {}", expected.len());
                assert_eq!(field.cells(), expected.len(), "seed {seed}");
                for c in all_cells() {
                    let distance = expected.get(&c).copied();
                    assert_eq!(field.distance(c), distance, "seed {seed}: {c:?}");
                }
            }
        }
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
    fn the_field_never_points_into_a_blocked_cell_from_anywhere_in_a_cell() {
        let mut rng = Lcg(21);
        for grid in [random_map(1, 10), built_map(2)] {
            for (class, radius) in [(1, 0.5), (2, 1.0)] {
                let field = field_to(&grid, GOAL, class);
                for c in reached(&field) {
                    let at = somewhere_in(&mut rng, c);
                    let [x, z] = heading(field.direction(&grid, at, field.goal(), radius));
                    // A motor's step of half a cell, or less when the slot is nearer.
                    let to_slot = (field.goal()[0] - at[0]).hypot(field.goal()[1] - at[1]);
                    let step = to_slot.min(0.5) / x.hypot(z);
                    let ahead = grid.cell_of([at[0] + x * step, at[1] + z * step]).unwrap();
                    assert!(
                        grid.passable_cell(ahead, class),
                        "class {class}: {at:?} points into {ahead:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_unit_whose_motor_refuses_blocked_steps_reaches_its_slot() {
        let mut rng = Lcg(31);
        for seed in 1..=5 {
            let grid = built_map(seed);
            for class in [1, 2] {
                let field = field_to(&grid, GOAL, class);
                let cells = reached(&field);
                // The slots of a group: in sight of the goal, up to 48 m from it.
                let slots: Vec<[i32; 2]> = cells
                    .iter()
                    .copied()
                    .filter(|&c| (c[0] - GOAL[0]).pow(2) + (c[1] - GOAL[1]).pow(2) <= 48 * 48)
                    .filter(|&c| grid.line_clear(GOAL, c, class))
                    .collect();
                let fits = |at| {
                    grid.cell_of(at)
                        .is_some_and(|c| grid.passable_cell(c, class))
                };
                for walk in 0..100 {
                    let c = cells[rng.below(cells.len() as u32) as usize];
                    let from = somewhere_in(&mut rng, c);
                    // Every other unit goes to the goal itself.
                    let slot = if walk % 2 == 0 {
                        field.goal()
                    } else {
                        grid.center(slots[rng.below(slots.len() as u32) as usize])
                    };
                    assert!(
                        walks(&field, &grid, from, slot, fits),
                        "map {seed} class {class}: from {from:?} to {slot:?}"
                    );
                }
            }
        }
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
            let path = astar(&grid, c, GOAL, 1, usize::MAX, 1.0);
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
        let field = Field::integrate(&grid, [180, 140], 1, &tiles, path.clone(), MAX_SPREAD);
        assert_eq!(field.cells(), 3 * 1024);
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
    fn a_field_is_touched_by_fills_within_its_class_of_its_tiles() {
        let grid = open_map();
        let rect = |min, max| CellRect { min, max };
        for class in [1, 2] {
            // The tile of cells 96..=127 by 128..=159.
            let tile = [[3, 4]];
            let field = Field::integrate(&grid, [100, 140], class, &tile, Vec::new(), MAX_SPREAD);
            let reach = i32::from(class);
            assert!(field.touches(&rect([127, 159], [140, 170])));
            assert!(field.touches(&rect([0, 0], [255, 255])));
            // A fill that near changes what fits inside the tile, or past its corners.
            let (past, short) = (127 + reach, 96 - reach);
            assert!(field.touches(&rect([past, 140], [past, 140])));
            assert!(field.touches(&rect([short, 140], [short, 140])));
            assert!(field.touches(&rect([past, 159 + reach], [200, 200])));
            assert!(!field.touches(&rect([past + 1, 140], [past + 1, 140])));
            assert!(!field.touches(&rect([0, 140], [short - 1, 140])));
            assert!(!field.touches(&rect([100, 160 + reach], [100, 200])));
        }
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
        let tiles = corridor(&open_map(), &[], &[], &[[-1, 5], [5, 256], [40, 40]]);
        assert_eq!(tiles, [[1, 1]]);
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
            // Ties go to the lowest cell index: row by row.
            .filter_map(|c| Some((field.distance(c)?, [c[1], c[0]])))
            .min()
            .map(|(_, [z, x])| grid.center([x, z]))
            .unwrap();
        let to = [nearest[0] - edge[0], nearest[1] - edge[1]];
        let [x, z] = heading(field.direction(&grid, edge, field.goal(), 0.5));
        assert!((x.hypot(z) - 1.0).abs() < 1e-3);
        assert!((x * to[0] + z * to[1]) / to[0].hypot(to[1]) >= 0.999);
    }

    #[test]
    fn a_wall_between_goal_and_straight_line_does_not_make_a_unit_loop() {
        // The unit and its slot see each other past the far side of a wall, where the way to the
        // goal is longer than from either end of the line.
        let mut grid = open_map();
        paint(&mut grid, 113..144, 96..98, BLOCKED);
        let (from, slot) = ([108.5, 94.5], [148.5, 94.5]);
        for class in [1, 2] {
            let field = field_to(&grid, GOAL, class);
            let [start, middle, end] = [from, [128.5, 94.5], slot]
                .map(|at| field.distance(grid.cell_of(at).unwrap()).unwrap());
            assert!(start <= end && middle > end, "{start} {middle} {end}");
            assert!(grid.line_clear(GOAL, grid.cell_of(slot).unwrap(), class));
            assert!(walks_to(&field, &grid, from, slot), "class {class}");
        }
    }

    #[test]
    fn long_steps_do_not_bounce_over_the_goal_centre() {
        // The line from the goal's centre to the slot passes 1 cm from a block corner on each
        // side, so from 0.25 m beside the centre, on either side, the slot is hidden.
        let mut grid = open_map();
        paint(&mut grid, 151..153, 129..133, BLOCKED);
        paint(&mut grid, 154..156, 125..129, BLOCKED);
        let field = field_to(&grid, GOAL, 1);
        let slot = [178.5, 129.5];
        assert!(grid.segment_clear(field.goal(), slot, 1));
        for from in [[128.5, 128.25], [128.5, 128.75]] {
            assert!(!grid.segment_clear(from, slot, 1), "{from:?}");
            assert!(walks_to(&field, &grid, from, slot), "from {from:?}");
        }
    }

    #[test]
    fn a_slot_spread_exactly_to_the_range_is_headed_for_from_beside_the_goal() {
        let grid = open_map();
        let field = field_to(&grid, GOAL, 1);
        let slot = [field.goal()[0] + MAX_SPREAD, field.goal()[1]];
        // Behind the goal's centre and beside it, or only beside: both farther off than the spread.
        for at in [[128.25, 128.75], [128.5, 128.75]] {
            let to = [slot[0] - at[0], slot[1] - at[1]];
            let [x, z] = heading(field.direction(&grid, at, slot, 0.5));
            let along = (x * to[0] + z * to[1]) / to[0].hypot(to[1]);
            assert!(along >= 0.9999, "from {at:?}: [{x}, {z}]");
        }
    }

    #[test]
    fn a_slot_in_sight_beyond_the_spread_is_left_to_the_field() {
        let grid = open_map();
        let field = field_to(&grid, GOAL, 1);
        // 112 m off: the unit heads down the field, due +z, not across to the slot.
        let steer = field.direction(&grid, [128.5, 20.5], [158.5, 128.5], 0.5);
        assert_eq!(steer, Steer::Direction([0.0, 1.0]));
    }

    #[test]
    fn a_slot_far_past_the_goal_is_still_reached() {
        // A large group's outer slots are tens of metres from the goal.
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
