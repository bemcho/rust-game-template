//! The walk grid: a cost and a clearance per cell, in tiles that snapshots share.

use std::sync::Arc;

/// The cost of a cell nothing can walk on.
pub const BLOCKED: u8 = 0;
/// The cost of open ground; a cost of 2 to 255 is that many times slower.
pub const OPEN: u8 = 1;

/// Cells along one side of a tile.
pub(crate) const TILE: i32 = 32;
pub(crate) const TILE_CELLS: usize = (TILE * TILE) as usize;
/// The most cells along one side of a map: a cell's index then fits an `i32`.
const MAX_SIDE: i32 = 1 << 15;

#[derive(Clone)]
struct Tile {
    cost: [u8; TILE_CELLS],
    clearance: [u8; TILE_CELLS],
}

/// A rectangle of cells (or of tiles), both corners included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CellRect {
    pub min: [i32; 2],
    pub max: [i32; 2],
}

impl CellRect {
    pub(crate) fn intersects(&self, other: &CellRect) -> bool {
        (0..2).all(|k| self.min[k] <= other.max[k] && other.min[k] <= self.max[k])
    }

    /// The tiles these cells lie in, in tile coordinates.
    pub(crate) fn tiles(&self) -> CellRect {
        CellRect {
            min: self.min.map(|v| v.div_euclid(TILE)),
            max: self.max.map(|v| v.div_euclid(TILE)),
        }
    }

    /// This rectangle with `by` more cells on every side.
    pub(crate) fn grown(&self, by: i32) -> CellRect {
        CellRect {
            min: self.min.map(|v| v - by),
            max: self.max.map(|v| v + by),
        }
    }

    fn overlap(&self, other: &CellRect) -> CellRect {
        CellRect {
            min: [0, 1].map(|k| self.min[k].max(other.min[k])),
            max: [0, 1].map(|k| self.max[k].min(other.max[k])),
        }
    }

    /// Row by row.
    fn cells(self) -> impl Iterator<Item = [i32; 2]> {
        (self.min[1]..=self.max[1])
            .flat_map(move |z| (self.min[0]..=self.max[0]).map(move |x| [x, z]))
    }
}

/// A square map of walking costs on the (x, z) plane. Cloning it takes a cheap snapshot: the
/// two share their tiles until one of them is filled.
///
/// A cell's clearance is the largest `k`, up to the class of `max_radius`, such that every cell
/// within `k - 1` cells of it (diagonals counting one) is on the map and not [`BLOCKED`]. A unit
/// of class `k` fits on a cell of clearance `k` or more.
#[derive(Clone)]
pub struct Grid {
    low: [f32; 2],
    size: f32,
    cell: f32,
    side: i32,
    max_class: u8,
    tiles: Vec<Arc<Tile>>,
    revision: u64,
    changes: Vec<CellRect>,
}

impl Grid {
    /// A map from `low` with sides of `size` metres in cells of `cell` metres, all [`OPEN`], for
    /// units up to `max_radius` metres.
    ///
    /// # Panics
    ///
    /// If `size`, `cell` or `max_radius` is not positive and finite, or the map would be more
    /// than 32,768 cells a side.
    pub fn new(low: [f32; 2], size: f32, cell: f32, max_radius: f32) -> Grid {
        for (name, value) in [("size", size), ("cell", cell), ("max_radius", max_radius)] {
            assert!(
                value.is_finite() && value > 0.0,
                "{name} must be positive and finite, not {value}"
            );
        }
        let side = (size / cell).ceil();
        assert!(
            side <= MAX_SIDE as f32,
            "a map is at most {MAX_SIDE} cells a side, not {side}"
        );
        let side = side as i32;
        let blank = Arc::new(Tile {
            cost: [BLOCKED; TILE_CELLS],
            clearance: [0; TILE_CELLS],
        });
        let mut grid = Grid {
            low,
            size,
            cell,
            side,
            max_class: class_for(max_radius, cell),
            tiles: Vec::new(),
            revision: 0,
            changes: Vec::new(),
        };
        let per_side = grid.tiles_per_side() as usize;
        grid.tiles = vec![blank; per_side * per_side];
        let map = grid.map_cells();
        grid.write(map, |tile| &mut tile.cost, |_| OPEN);
        grid.update_clearance(map);
        grid
    }

    /// Sets the cost of every cell whose centre lies in the rectangle between the two corners,
    /// asking `cost` once for each, with that centre. A corner that is not finite fills nothing.
    pub fn fill(&mut self, low: [f32; 2], high: [f32; 2], mut cost: impl FnMut([f32; 2]) -> u8) {
        let Some(filled) = self.cells_within(low, high) else {
            return;
        };
        let (origin, cell) = (self.low, self.cell);
        self.write(
            filled,
            |tile| &mut tile.cost,
            |c| cost(center_of(origin, cell, c)),
        );
        self.update_clearance(filled);
        self.revision += 1;
        self.changes.push(filled);
    }

    /// The cost of the cell under `at`; [`BLOCKED`] off the map.
    pub fn cost_at(&self, at: [f32; 2]) -> u8 {
        self.cell_of(at).map_or(BLOCKED, |c| self.cost(c))
    }

    /// Whether a unit of `radius` metres fits on the cell under `at`.
    pub fn passable(&self, at: [f32; 2], radius: f32) -> bool {
        self.cell_of(at)
            .is_some_and(|c| self.passable_cell(c, self.class_of(radius)))
    }

    /// The corner of the map with the smallest x and z.
    pub fn low(&self) -> [f32; 2] {
        self.low
    }

    /// The length of a side of the map, in metres.
    pub fn size(&self) -> f32 {
        self.size
    }

    /// The length of a side of a cell, in metres.
    pub fn cell_size(&self) -> f32 {
        self.cell
    }

    /// Cells along one side of the map.
    pub(crate) fn side(&self) -> i32 {
        self.side
    }

    pub(crate) fn tiles_per_side(&self) -> i32 {
        (self.side + TILE - 1) / TILE
    }

    /// The size class of a unit: the clearance it needs, from 1 to [`Grid::max_class`].
    pub(crate) fn class_of(&self, radius: f32) -> u8 {
        class_for(radius, self.cell).min(self.max_class())
    }

    pub(crate) fn max_class(&self) -> u8 {
        self.max_class
    }

    /// The cell under `at`, if it is on the map.
    pub(crate) fn cell_of(&self, at: [f32; 2]) -> Option<[i32; 2]> {
        let c = [0, 1].map(|k| ((at[k] - self.low[k]) / self.cell).floor());
        c.iter()
            .all(|v| (0.0..self.side as f32).contains(v))
            .then(|| c.map(|v| v as i32))
    }

    /// The cell on the map nearest to `at`.
    pub(crate) fn clamp_cell(&self, at: [f32; 2]) -> [i32; 2] {
        [0, 1].map(|k| {
            let c = ((at[k] - self.low[k]) / self.cell).floor() as i32;
            c.clamp(0, self.side - 1)
        })
    }

    pub(crate) fn center(&self, c: [i32; 2]) -> [f32; 2] {
        center_of(self.low, self.cell, c)
    }

    pub(crate) fn cost(&self, c: [i32; 2]) -> u8 {
        self.tile_of(c)
            .map_or(BLOCKED, |tile| tile.cost[within_tile(c)])
    }

    pub(crate) fn clearance(&self, c: [i32; 2]) -> u8 {
        self.tile_of(c)
            .map_or(0, |tile| tile.clearance[within_tile(c)])
    }

    pub(crate) fn passable_cell(&self, c: [i32; 2], class: u8) -> bool {
        self.clearance(c) >= class
    }

    /// Whether every cell that the straight line between the centres of `a` and `b` touches is
    /// passable for `class`. A line through a corner touches the cells on both sides of it.
    pub(crate) fn line_clear(&self, a: [i32; 2], b: [i32; 2], class: u8) -> bool {
        let passable = |c| self.passable_cell(c, class);
        let steps = [0, 1].map(|k| i64::from(b[k] - a[k]).abs());
        let sign = [0, 1].map(|k| (b[k] - a[k]).signum());
        let mut taken = [0_i64; 2];
        let mut c = a;
        while passable(c) {
            if taken == steps {
                return true;
            }
            // Which cell edge the line crosses first: the next one in x (negative) or in z.
            let next = (1 + 2 * taken[0]) * steps[1] - (1 + 2 * taken[1]) * steps[0];
            if next == 0 && !(passable([c[0] + sign[0], c[1]]) && passable([c[0], c[1] + sign[1]]))
            {
                return false;
            }
            if next <= 0 {
                c[0] += sign[0];
                taken[0] += 1;
            }
            if next >= 0 {
                c[1] += sign[1];
                taken[1] += 1;
            }
        }
        false
    }

    /// [`Grid::line_clear`] for the straight line between any two points: whether every cell it
    /// touches is passable for `class`. A point on an edge is in the cell [`Grid::cell_of`] says.
    pub(crate) fn segment_clear(&self, a: [f32; 2], b: [f32; 2], class: u8) -> bool {
        let passable = |c| self.passable_cell(c, class);
        // In cells, rounded as in `cell_of`. In `f64` the products below are exact for lines
        // from centre to centre.
        let in_cells = |at: [f32; 2]| [0, 1].map(|k| f64::from((at[k] - self.low[k]) / self.cell));
        let (from, to) = (in_cells(a), in_cells(b));
        let length = [0, 1].map(|k| (to[k] - from[k]).abs());
        let mut c = from.map(|v| v.floor() as i32);
        let end = to.map(|v| v.floor() as i32);
        let sign = [0, 1].map(|k| (end[k] - c[k]).signum());
        while passable(c) {
            if c == end {
                return true;
            }
            // Which cell edge the line crosses first: the next one in x (negative) or in z.
            let to_edge =
                [0, 1].map(|k| (f64::from(c[k] + i32::from(sign[k] > 0)) - from[k]).abs());
            let next = if c[0] == end[0] {
                1.0
            } else if c[1] == end[1] {
                -1.0
            } else {
                to_edge[0] * length[1] - to_edge[1] * length[0]
            };
            if next == 0.0
                && !(passable([c[0] + sign[0], c[1]]) && passable([c[0], c[1] + sign[1]]))
            {
                return false;
            }
            if next <= 0.0 {
                c[0] += sign[0];
            }
            if next >= 0.0 {
                c[1] += sign[1];
            }
        }
        false
    }

    /// How many fills have changed the grid.
    #[allow(dead_code)] // Used by the next task, replanning on grid changes.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// The rectangles filled since the last call.
    #[allow(dead_code)] // Used by the next task, replanning on grid changes.
    pub(crate) fn take_changes(&mut self) -> Vec<CellRect> {
        std::mem::take(&mut self.changes)
    }

    fn map_cells(&self) -> CellRect {
        CellRect {
            min: [0, 0],
            max: [self.side - 1; 2],
        }
    }

    /// The cells on the map whose centres lie in the rectangle with corners `a` and `b`.
    fn cells_within(&self, a: [f32; 2], b: [f32; 2]) -> Option<CellRect> {
        if !a.iter().chain(&b).all(|v| v.is_finite()) {
            return None;
        }
        // In these units the centre of cell `i` is at `i`.
        let units = |at: f32, k: usize| (at - self.low[k]) / self.cell - 0.5;
        let min = [0, 1].map(|k| (units(a[k].min(b[k]), k).ceil() as i32).max(0));
        let max = [0, 1].map(|k| (units(a[k].max(b[k]), k).floor() as i32).min(self.side - 1));
        (min[0] <= max[0] && min[1] <= max[1]).then_some(CellRect { min, max })
    }

    fn tile_of(&self, c: [i32; 2]) -> Option<&Tile> {
        let on_map = c.iter().all(|v| (0..self.side).contains(v));
        on_map.then(|| &*self.tiles[self.tile_index(c.map(|v| v / TILE))])
    }

    fn tile_index(&self, tile: [i32; 2]) -> usize {
        (tile[1] * self.tiles_per_side() + tile[0]) as usize
    }

    /// Writes one value for each of these cells of the map, into the layer `layer` picks.
    /// A tile that a snapshot shares is copied first.
    fn write(
        &mut self,
        cells: CellRect,
        layer: fn(&mut Tile) -> &mut [u8; TILE_CELLS],
        mut value: impl FnMut([i32; 2]) -> u8,
    ) {
        for tile in cells.tiles().cells() {
            let index = self.tile_index(tile);
            let values = layer(Arc::make_mut(&mut self.tiles[index]));
            let min = tile.map(|v| v * TILE);
            let max = min.map(|v| v + TILE - 1);
            for c in cells.overlap(&CellRect { min, max }).cells() {
                values[within_tile(c)] = value(c);
            }
        }
    }

    /// Recomputes the clearance that new costs in the `filled` cells can have moved.
    fn update_clearance(&mut self, filled: CellRect) {
        let reach = i32::from(self.max_class);
        let stale = filled.grown(reach).overlap(&self.map_cells());
        // The distance to the nearest blocked cell, capped at `max_class`, over a window wide
        // enough for every stale cell. Cells off the map read as blocked.
        let window = stale.grown(reach);
        let width = (window.max[0] - window.min[0] + 1) as usize;
        let mut distance: Vec<u8> = window
            .cells()
            .map(|c| {
                if self.cost(c) == BLOCKED {
                    0
                } else {
                    self.max_class
                }
            })
            .collect();
        spread_distances(&mut distance, width);
        self.write(
            stale,
            |tile| &mut tile.clearance,
            |c| {
                let [x, z] = [0, 1].map(|k| (c[k] - window.min[k]) as usize);
                distance[z * width + x]
            },
        );
    }
}

/// The two-pass chessboard distance transform of a window `width` cells wide: each cell inside
/// the one-cell rim ends no more than one above any of its eight neighbours.
fn spread_distances(distance: &mut [u8], width: usize) {
    let height = distance.len() / width;
    // Forwards from the neighbours already passed, then backwards from the others.
    for z in 1..height - 1 {
        for i in z * width + 1..(z + 1) * width - 1 {
            let least = distance[i - 1]
                .min(distance[i - width - 1])
                .min(distance[i - width])
                .min(distance[i - width + 1]);
            distance[i] = distance[i].min(least.saturating_add(1));
        }
    }
    for z in (1..height - 1).rev() {
        for i in (z * width + 1..(z + 1) * width - 1).rev() {
            let least = distance[i + 1]
                .min(distance[i + width + 1])
                .min(distance[i + width])
                .min(distance[i + width - 1]);
            distance[i] = distance[i].min(least.saturating_add(1));
        }
    }
}

/// The class a radius asks for, before the map's largest one caps it.
fn class_for(radius: f32, cell: f32) -> u8 {
    ((radius / cell + 0.5).ceil() as u8).max(1)
}

fn center_of(low: [f32; 2], cell: f32, c: [i32; 2]) -> [f32; 2] {
    [0, 1].map(|k| low[k] + (c[k] as f32 + 0.5) * cell)
}

/// Where a cell of the map sits in its tile's arrays.
pub(crate) fn within_tile(c: [i32; 2]) -> usize {
    ((c[1] % TILE) * TILE + c[0] % TILE) as usize
}

#[cfg(test)]
pub(crate) mod tests {
    use std::f32::consts::SQRT_2;
    use std::sync::Arc;

    use super::*;

    /// A linear congruential generator: the same seed gives the same map.
    pub(crate) struct Lcg(pub(crate) u32);

    impl Lcg {
        pub(crate) fn below(&mut self, bound: u32) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 16) % bound
        }
    }

    const RANDOM_SIDE: i32 = 96;

    /// A 96 x 96 map of 1 m cells with 15 % of them blocked; cell `[x, z]` starts at `(x, z)`.
    fn random_map(rng: &mut Lcg) -> Grid {
        let mut grid = Grid::new([0.0, 0.0], RANDOM_SIDE as f32, 1.0, 3.0);
        grid.fill([0.0, 0.0], [96.0, 96.0], |_| {
            if rng.below(100) < 15 { BLOCKED } else { OPEN }
        });
        grid
    }

    fn cells(side: i32) -> impl Iterator<Item = [i32; 2]> {
        (0..side).flat_map(move |z| (0..side).map(move |x| [x, z]))
    }

    /// The pinned definition of clearance, cell by cell.
    fn brute_clearance(grid: &Grid, c: [i32; 2]) -> u8 {
        let free_within = |d: i32| {
            (-d..=d).all(|dz| (-d..=d).all(|dx| grid.cost([c[0] + dx, c[1] + dz]) != BLOCKED))
        };
        (1..=grid.max_class())
            .take_while(|&k| free_within(i32::from(k) - 1))
            .count() as u8
    }

    fn assert_clearance_is_exact(grid: &Grid) {
        for c in cells(grid.side()) {
            assert_eq!(grid.clearance(c), brute_clearance(grid, c), "cell {c:?}");
        }
    }

    #[test]
    fn a_new_grid_is_open() {
        let grid = Grid::new([-64.0, -64.0], 128.0, 1.0, 3.0);
        assert_eq!(grid.low(), [-64.0, -64.0]);
        assert_eq!(grid.size(), 128.0);
        assert_eq!(grid.cell_size(), 1.0);
        assert_eq!(grid.side(), 128);
        assert_eq!(grid.cost_at([0.0, 0.0]), OPEN);
        assert_eq!(grid.clearance([64, 64]), 4);
        assert_eq!(grid.clearance([0, 0]), 1);
        assert_eq!(grid.revision(), 0);
        assert_clearance_is_exact(&grid);
    }

    #[test]
    fn points_off_the_map_are_blocked() {
        let grid = Grid::new([-64.0, -64.0], 128.0, 1.0, 3.0);
        assert_eq!(grid.cost_at([-65.0, 0.0]), BLOCKED);
        assert_eq!(grid.cost_at([0.0, 64.0]), BLOCKED);
        assert_eq!(grid.cost_at([f32::NAN, 0.0]), BLOCKED);
        assert!(grid.passable([0.0, 0.0], 0.3));
        assert!(!grid.passable([200.0, 0.0], 0.3));
        assert_eq!(grid.cell_of([-65.0, 0.0]), None);
        assert_eq!(grid.cell_of([0.2, -0.2]), Some([64, 63]));
        assert_eq!(grid.clamp_cell([-500.0, 0.0]), [0, 64]);
        assert_eq!(grid.clamp_cell([500.0, 500.0]), [127, 127]);
        assert_eq!(grid.center([0, 64]), [-63.5, 0.5]);
    }

    #[test]
    fn a_partial_last_tile_is_off_map() {
        let grid = Grid::new([0.0, 0.0], 1000.0, 1.0, 3.0);
        assert_eq!(grid.side(), 1000);
        assert_eq!(grid.tiles_per_side(), 32);
        assert_eq!(grid.cost([999, 5]), OPEN);
        assert_eq!(grid.cost([1000, 5]), BLOCKED);
        assert_eq!(grid.cost([5, 1000]), BLOCKED);
        assert_eq!(grid.clearance([1000, 5]), 0);
        assert_eq!(grid.clearance([999, 500]), 1);
    }

    #[test]
    fn class_of_clamps() {
        let grid = Grid::new([0.0, 0.0], 64.0, 1.0, 3.0);
        assert_eq!(grid.max_class(), 4);
        for (radius, class) in [(0.0, 1), (0.3, 1), (0.5, 1), (1.0, 2), (3.0, 4), (10.0, 4)] {
            assert_eq!(grid.class_of(radius), class, "radius {radius}");
        }
    }

    #[test]
    fn fill_writes_the_cost_at_cell_centres() {
        let mut grid = Grid::new([-64.0, -64.0], 128.0, 1.0, 3.0);
        let mut asked = Vec::new();
        grid.fill([10.0, 10.0], [12.0, 12.0], |at| {
            asked.push(at);
            BLOCKED
        });
        asked.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(
            asked,
            [[10.5, 10.5], [10.5, 11.5], [11.5, 10.5], [11.5, 11.5]]
        );
        for c in cells(128) {
            let blocked = grid.center(c).iter().all(|v| (10.0..=12.0).contains(v));
            assert_eq!(grid.cost(c) == BLOCKED, blocked, "cell {c:?}");
        }
        grid.fill([10.0, 10.0], [12.0, 12.0], |_| 3);
        assert_eq!(grid.cost_at([11.0, 11.0]), 3);
        assert_eq!(grid.cost_at([12.5, 11.0]), OPEN);
    }

    #[test]
    fn fill_normalises_and_clips_its_rectangle() {
        let mut ordered = Grid::new([-64.0, -64.0], 128.0, 1.0, 3.0);
        let mut swapped = ordered.clone();
        ordered.fill([10.0, 10.0], [12.0, 12.0], |_| BLOCKED);
        swapped.fill([12.0, 12.0], [10.0, 10.0], |_| BLOCKED);
        for c in cells(128) {
            assert_eq!(ordered.cost(c), swapped.cost(c), "cell {c:?}");
            assert_eq!(ordered.clearance(c), swapped.clearance(c), "cell {c:?}");
        }

        let mut grid = Grid::new([-64.0, -64.0], 128.0, 1.0, 3.0);
        let mut calls = 0;
        grid.fill([-500.0, -500.0], [-60.0, -60.0], |_| {
            calls += 1;
            BLOCKED
        });
        assert_eq!(calls, 16);
        assert_eq!(cells(128).filter(|&c| grid.cost(c) == BLOCKED).count(), 16);
        grid.fill([200.0, 0.0], [300.0, 10.0], |_| unreachable!("off the map"));
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            grid.fill([bad, bad], [bad, bad], |_| unreachable!("not a rectangle"));
            grid.fill([0.0, bad], [10.0, 10.0], |_| {
                unreachable!("not a rectangle")
            });
            grid.fill([0.0, 0.0], [bad, 10.0], |_| unreachable!("not a rectangle"));
        }
        assert_eq!(grid.revision(), 1);
    }

    #[test]
    #[should_panic(expected = "cells a side")]
    fn a_map_of_too_many_cells_is_refused() {
        Grid::new([0.0, 0.0], 1.0e12, 1.0, 3.0);
    }

    #[test]
    fn a_grid_can_go_to_a_planning_task() {
        fn send_and_sync<T: Send + Sync>() {}
        send_and_sync::<Grid>();
    }

    /// The distance from `p` to the segment from `a` to `b`.
    fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
        let along = [b[0] - a[0], b[1] - a[1]];
        let to = [p[0] - a[0], p[1] - a[1]];
        let t = (to[0] * along[0] + to[1] * along[1]) / (along[0] * along[0] + along[1] * along[1]);
        let t = t.clamp(0.0, 1.0);
        (to[0] - along[0] * t).hypot(to[1] - along[1] * t)
    }

    #[test]
    fn a_touching_footprint_blocks_its_cells() {
        let mut grid = Grid::new([-32.0, -32.0], 64.0, 1.0, 3.0);
        let (sin, cos) = 30.0_f32.to_radians().sin_cos();
        let a = [-8.7, -5.2];
        let b = [a[0] + 20.0 * cos, a[1] + 20.0 * sin];
        grid.fill([-32.0, -32.0], [32.0, 32.0], |at| {
            let footprint = segment_distance(at, a, b) - 0.1;
            if footprint < SQRT_2 / 2.0 {
                BLOCKED
            } else {
                OPEN
            }
        });

        // The blocked cells reach from one end to the other, corner to corner at least.
        let start = grid.cell_of(a).unwrap();
        let mut chain = vec![start];
        let mut next = 0;
        while let Some(&c) = chain.get(next) {
            next += 1;
            for (dx, dz) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz))) {
                let n = [c[0] + dx, c[1] + dz];
                if grid.cell_of(grid.center(n)).is_some()
                    && grid.cost(n) == BLOCKED
                    && !chain.contains(&n)
                {
                    chain.push(n);
                }
            }
        }
        assert!(chain.contains(&grid.cell_of(b).unwrap()));

        // A point `along` metres from `a`, `aside` metres off the wall.
        let beside = |along: f32, aside: f32| {
            let at = [
                a[0] + along * cos - aside * sin,
                a[1] + along * sin + aside * cos,
            ];
            grid.cell_of(at).unwrap()
        };
        for from in 4..=16 {
            for to in from - 2..=from + 2 {
                let across = (beside(from as f32, 3.0), beside(to as f32, -3.0));
                assert!(!grid.line_clear(across.0, across.1, 1), "{from} to {to}");
            }
        }
        assert!(grid.line_clear(beside(2.0, 3.0), beside(18.0, 3.0), 1));
        assert!(grid.line_clear(beside(2.0, -3.0), beside(18.0, -3.0), 1));
    }

    #[test]
    fn clearance_matches_brute_force() {
        for seed in 1..=5 {
            let mut rng = Lcg(seed);
            let mut grid = random_map(&mut rng);
            assert_clearance_is_exact(&grid);

            // Small fills recompute only a window, which must leave the rest right too.
            for turn in 0..20 {
                let low = [rng.below(96) as f32, rng.below(96) as f32];
                let high = [low[0] + rng.below(12) as f32, low[1] + rng.below(12) as f32];
                let cost = if turn % 2 == 0 { OPEN } else { BLOCKED };
                grid.fill(low, high, |_| cost);
            }
            assert_clearance_is_exact(&grid);
        }
    }

    #[test]
    fn a_unit_on_a_passable_cell_overlaps_nothing_blocked() {
        let maps: Vec<Grid> = (1..=5).map(|seed| random_map(&mut Lcg(seed))).collect();
        for radius in [0.3_f32, 0.5, 1.0, 1.5, 2.0, 3.0] {
            let reach = radius.ceil() as i32 + 1;
            let mut stood = 0;
            for grid in &maps {
                for c in cells(grid.side()) {
                    if !grid.passable(grid.center(c), radius) {
                        continue;
                    }
                    stood += 1;
                    for dz in -reach..=reach {
                        for dx in -reach..=reach {
                            if grid.cost([c[0] + dx, c[1] + dz]) != BLOCKED {
                                continue;
                            }
                            let gap = |d: i32| (d.abs() as f32 - 0.5).max(0.0);
                            assert!(
                                gap(dx).hypot(gap(dz)) >= radius,
                                "radius {radius} at {c:?} overlaps the cell at +[{dx}, {dz}]"
                            );
                        }
                    }
                }
            }
            assert!(stood > 0, "no cell tried radius {radius}");
        }
    }

    /// The tiles of `grid` that are no longer the ones `snapshot` holds.
    fn copied_tiles(grid: &Grid, snapshot: &Grid) -> Vec<[i32; 2]> {
        let per_side = grid.tiles_per_side();
        cells(per_side)
            .filter(|t| {
                let index = (t[1] * per_side + t[0]) as usize;
                !Arc::ptr_eq(&grid.tiles[index], &snapshot.tiles[index])
            })
            .collect()
    }

    #[test]
    fn a_fill_copies_only_the_tiles_it_touches() {
        let mut grid = Grid::new([0.0, 0.0], 256.0, 1.0, 3.0);

        // The middle of tile [3, 3]: the clearance margin stays inside it.
        let snapshot = grid.clone();
        grid.fill([112.0, 112.0], [113.0, 113.0], |_| BLOCKED);
        assert_eq!(snapshot.cost([112, 112]), OPEN);
        assert_eq!(snapshot.clearance([112, 112]), 4);
        assert_eq!(grid.cost([112, 112]), BLOCKED);
        assert_eq!(copied_tiles(&grid, &snapshot), [[3, 3]]);

        // Its first cell: the margin reaches the three tiles before it.
        let snapshot = grid.clone();
        grid.fill([96.0, 96.0], [97.0, 97.0], |_| BLOCKED);
        assert_eq!(snapshot.cost([96, 96]), OPEN);
        assert_eq!(snapshot.clearance([95, 95]), 4);
        assert_eq!(grid.clearance([95, 95]), 1);
        assert_eq!(
            copied_tiles(&grid, &snapshot),
            [[2, 2], [3, 2], [2, 3], [3, 3]]
        );
    }

    #[test]
    fn fills_are_logged_once_and_drained() {
        let mut grid = Grid::new([0.0, 0.0], 64.0, 1.0, 3.0);
        grid.fill([1.0, 2.0], [3.0, 5.0], |_| BLOCKED);
        grid.fill([40.0, 40.0], [41.0, 41.0], |_| OPEN);
        assert_eq!(grid.revision(), 2);
        let changes = grid.take_changes();
        assert_eq!(changes.len(), 2);
        assert_eq!(
            changes[0],
            CellRect {
                min: [1, 2],
                max: [2, 4]
            }
        );
        assert!(grid.take_changes().is_empty());
        assert_eq!(grid.revision(), 2);
    }

    #[test]
    fn cell_rects_meet_when_they_share_a_cell() {
        let rect = |min, max| CellRect { min, max };
        let one = rect([10, 10], [40, 70]);
        assert!(one.intersects(&rect([40, 70], [50, 80])));
        assert!(!one.intersects(&rect([41, 10], [50, 70])));
        assert!(!one.intersects(&rect([10, 71], [40, 80])));
        assert_eq!(one.tiles(), rect([0, 0], [1, 2]));
    }

    #[test]
    fn line_clear_sees_through_open_and_not_through_walls() {
        let mut grid = Grid::new([0.0, 0.0], 64.0, 1.0, 3.0);
        assert!(grid.line_clear([10, 10], [50, 30], 4));
        assert!(grid.line_clear([10, 10], [10, 10], 1));
        assert!(!grid.line_clear([10, 10], [64, 10], 1));

        // A wall in column 30 for rows 0..40.
        grid.fill([30.0, 0.0], [31.0, 40.0], |_| BLOCKED);
        assert!(!grid.line_clear([10, 10], [50, 30], 1));
        assert!(!grid.line_clear([50, 30], [10, 10], 1));
        // One cell past the wall's end is room for class 1, not for class 3.
        assert!(grid.line_clear([10, 41], [50, 41], 1));
        assert!(!grid.line_clear([10, 41], [50, 41], 3));

        // Through the corner between two blocked cells.
        grid.fill([50.0, 50.0], [51.0, 51.0], |_| BLOCKED);
        grid.fill([51.0, 51.0], [52.0, 52.0], |_| BLOCKED);
        assert!(!grid.line_clear([50, 51], [51, 50], 1));
        assert!(!grid.line_clear([51, 50], [50, 51], 1));
    }

    #[test]
    fn line_clear_checks_exactly_the_cells_the_segment_touches() {
        let mut rng = Lcg(9);
        let grid = random_map(&mut rng);
        let mut clear = 0;
        for _ in 0..2000 {
            let a = [rng.below(96) as i32, rng.below(96) as i32];
            let b = [
                (a[0] + rng.below(17) as i32 - 8).clamp(0, 95),
                (a[1] + rng.below(17) as i32 - 8).clamp(0, 95),
            ];
            let d = [b[0] - a[0], b[1] - a[1]];
            // The segment meets the square of `c` when the square's corners are not all on one side.
            let touched = |c: &[i32; 2]| {
                let cross = d[0] * (c[1] - a[1]) - d[1] * (c[0] - a[0]);
                2 * cross.abs() <= d[0].abs() + d[1].abs()
            };
            let box_of = |k: usize| a[k].min(b[k])..=a[k].max(b[k]);
            let expected = box_of(1)
                .flat_map(|z| box_of(0).map(move |x| [x, z]))
                .filter(touched)
                .all(|c| grid.passable_cell(c, 1));
            assert_eq!(grid.line_clear(a, b, 1), expected, "{a:?} to {b:?}");
            clear += u32::from(expected);
        }
        assert!((100..1900).contains(&clear), "one-sided sample: {clear}");
    }

    #[test]
    fn segment_clear_between_centres_is_line_clear() {
        let mut rng = Lcg(11);
        for _ in 0..5 {
            let grid = random_map(&mut rng);
            for _ in 0..4000 {
                let a = [rng.below(96) as i32, rng.below(96) as i32];
                // Short lines, many of them through corners.
                let b = [0, 1].map(|k| (a[k] + rng.below(17) as i32 - 8).clamp(0, 95));
                for class in [1, 2] {
                    assert_eq!(
                        grid.segment_clear(grid.center(a), grid.center(b), class),
                        grid.line_clear(a, b, class),
                        "{a:?} to {b:?}, class {class}"
                    );
                }
            }
        }
    }

    #[test]
    fn segment_clear_starts_where_the_unit_stands() {
        let mut grid = Grid::new([0.0, 0.0], 16.0, 1.0, 3.0);
        grid.fill([5.0, 5.0], [6.0, 6.0], |_| BLOCKED);
        let clear = |a, b| {
            let there = grid.segment_clear(a, b, 1);
            assert_eq!(grid.segment_clear(b, a, 1), there, "{a:?} to {b:?}");
            there
        };
        // From the centre of cell [4, 4] this passes under the block; from its top it does not.
        assert!(clear([4.5, 4.5], [7.5, 5.2]));
        assert!(!clear([4.5, 4.95], [7.5, 5.2]));
        // Through a corner of the block, with both ends off centre.
        assert!(!clear([4.75, 5.25], [5.25, 4.75]));
        // Within one cell, either way, and ending on an edge, which is the next cell's.
        assert!(clear([4.9, 4.1], [4.1, 4.9]));
        assert!(clear([4.5, 5.5], [4.9, 5.5]));
        assert!(!clear([4.5, 5.5], [5.0, 5.5]));
        assert!(!clear([4.5, 5.5], [16.0, 5.5]));
    }
}
