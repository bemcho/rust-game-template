//! One mover's trip: a grid the size of the trip's box, filled by the game when it asks,
//! searched with 8-connected A* and thinned to waypoints. It shares nothing with
//! [`Grid`](crate::Grid), which covers the whole map for group orders.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

use crate::flat::{distance, larger, lerp, smaller};

/// How a trip is searched. All lengths in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TripRules {
    /// The finest cell; long trips take coarser ones, as `max_cells` says.
    pub cell: f32,
    /// Room round the box of the trip's two ends, for detours.
    pub margin: f32,
    /// The room searched once more when no way lies within `margin` (a road that winds
    /// out of the trip's box).
    pub wide_margin: f32,
    /// Cells grow so that the box of one search holds at most this many (rounding each
    /// side up to whole cells can add a row and a column). Keep it far below `u32::MAX`:
    /// the grid counts its cells in `u32`.
    pub max_cells: usize,
}

/// How near a path must come to where it was asked to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// All the way, or no path.
    Goal,
    /// As near as the mover can get (no path only if it can get no nearer than it stands).
    Nearest,
}

/// The grid of one search: free cells until the game's fill blocks them. World (x, z).
pub struct TripGrid {
    low: [f32; 2],
    high: [f32; 2],
    cell: f32,
    size: [u32; 2],
    blocked: Vec<bool>,
}

impl TripGrid {
    pub(crate) fn new(low: [f32; 2], high: [f32; 2], cell: f32, size: [u32; 2]) -> Self {
        Self {
            low,
            high,
            cell,
            size,
            blocked: vec![false; (size[0] * size[1]) as usize],
        }
    }

    /// The low corner of the trip's box (its two ends grown by the margin), where the
    /// grid starts.
    pub fn low(&self) -> [f32; 2] {
        self.low
    }

    /// The high corner of the trip's box. The grid covers at least up to here.
    pub fn high(&self) -> [f32; 2] {
        self.high
    }

    /// The side of a cell.
    pub fn cell_size(&self) -> f32 {
        self.cell
    }

    /// Cells along x and z.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The centre of a cell (any cell, also one past the grid's edge).
    pub fn center(&self, cell: [i32; 2]) -> [f32; 2] {
        [
            self.low[0] + (cell[0] as f32 + 0.5) * self.cell,
            self.low[1] + (cell[1] as f32 + 0.5) * self.cell,
        ]
    }

    /// Sets every cell, in index order (x fastest), from `blocked` at its centre. It also
    /// frees cells, so call it before the other blocking methods.
    pub fn mark_each(&mut self, mut blocked: impl FnMut([f32; 2]) -> bool) {
        for i in 0..self.blocked.len() {
            let at = self.center(self.cell_of(i));
            self.blocked[i] = blocked(at);
        }
    }

    /// Blocks every cell between the cells of `low` and `high` whose centre is `near`.
    pub fn block_near(&mut self, low: [f32; 2], high: [f32; 2], near: impl Fn([f32; 2]) -> bool) {
        let (low, high) = (self.cell_at(low), self.cell_at(high));
        for y in low[1]..=high[1] {
            for x in low[0]..=high[0] {
                let cell = [x, y];
                if let Some(i) = self.index(cell)
                    && near(self.center(cell))
                {
                    self.blocked[i] = true;
                }
            }
        }
    }

    /// Blocks the cells within `reach` of `center`, grown by half a cell diagonal so that
    /// every point of a free cell stays clear. Grow `reach` by the mover's radius yourself.
    pub fn block_disc(&mut self, center: [f32; 2], reach: f32) {
        let reach = reach + self.cell * FRAC_1_SQRT_2;
        self.block_near(
            [center[0] - reach, center[1] - reach],
            [center[0] + reach, center[1] + reach],
            |at| distance(at, center) < reach,
        );
    }

    pub(crate) fn cell_at(&self, at: [f32; 2]) -> [i32; 2] {
        [
            ((at[0] - self.low[0]) / self.cell).floor() as i32,
            ((at[1] - self.low[1]) / self.cell).floor() as i32,
        ]
    }

    fn index(&self, cell: [i32; 2]) -> Option<usize> {
        (cell[0] >= 0
            && cell[1] >= 0
            && cell[0] < self.size[0] as i32
            && cell[1] < self.size[1] as i32)
            .then(|| (cell[1] as u32 * self.size[0] + cell[0] as u32) as usize)
    }

    fn cell_of(&self, index: usize) -> [i32; 2] {
        let width = self.size[0] as usize;
        [(index % width) as i32, (index / width) as i32]
    }

    fn free(&self, cell: [i32; 2]) -> bool {
        self.index(cell).is_some_and(|i| !self.blocked[i])
    }

    /// Whether a straight walk between two points stays on free cells.
    fn clear_line(&self, from: [f32; 2], to: [f32; 2]) -> bool {
        let steps = (distance(from, to) / (self.cell * 0.5)).ceil().max(1.0) as usize;
        (0..=steps).all(|i| self.free(self.cell_at(lerp(from, to, i as f32 / steps as f32))))
    }
}

impl TripRules {
    /// Waypoints from `from` to `to` (the start left out), or `None`. `fill` blocks what the
    /// mover cannot cross; it runs once on a fresh grid for `margin`, and once more for
    /// `wide_margin` should no way lie within the first. With `Reach::Nearest`, a path to the
    /// reached cell nearest `to` when no way gets there; it comes from the wider search.
    pub fn find(
        &self,
        from: [f32; 2],
        to: [f32; 2],
        reach: Reach,
        mut fill: impl FnMut(&mut TripGrid),
    ) -> Option<Vec<[f32; 2]>> {
        let mut nearest = None;
        for margin in [self.margin, self.wide_margin] {
            match self.find_within(from, to, margin, &mut fill) {
                Some((path, true)) => return Some(path),
                found => nearest = found.map(|(path, _)| path),
            }
        }
        nearest.filter(|_| reach == Reach::Nearest)
    }

    /// The free grid for the box of `from` and `to` grown by `margin`.
    pub(crate) fn grid(&self, from: [f32; 2], to: [f32; 2], margin: f32) -> TripGrid {
        let low = [0, 1].map(|axis| smaller(from[axis], to[axis]) - margin);
        let high = [0, 1].map(|axis| larger(from[axis], to[axis]) + margin);
        let area = (high[0] - low[0]) * (high[1] - low[1]);
        let cell = self.cell.max((area / self.max_cells as f32).sqrt());
        let size = [0, 1].map(|axis| (((high[axis] - low[axis]) / cell).ceil() as u32).max(1));
        TripGrid::new(low, high, cell, size)
    }

    /// The path within one margin, and whether it goes all the way.
    fn find_within(
        &self,
        from: [f32; 2],
        to: [f32; 2],
        margin: f32,
        fill: &mut impl FnMut(&mut TripGrid),
    ) -> Option<(Vec<[f32; 2]>, bool)> {
        let mut grid = self.grid(from, to, margin);
        fill(&mut grid);

        // A mover pressed into a solid (or climbing it, after it stalled there)
        // sets off from the nearest free spot, as an order ends at one.
        let start = nearest_free(&grid, grid.cell_at(from))?;
        let goal = nearest_free(&grid, grid.cell_at(to)).unwrap_or(grid.cell_at(to));
        let (cells, whole) = search(&grid, start, goal)?;
        if !whole && cells.len() < 2 {
            return None;
        }
        let mut points: Vec<[f32; 2]> = cells.iter().map(|&c| grid.center(c)).collect();
        if whole && goal == grid.cell_at(to) {
            *points.last_mut()? = to;
        }
        Some((smooth(&grid, from, points), whole))
    }
}

/// The free cell closest to `cell`, searching outward ring by ring.
fn nearest_free(grid: &TripGrid, cell: [i32; 2]) -> Option<[i32; 2]> {
    (0..48).find_map(|ring: i32| {
        (-ring..=ring)
            .flat_map(|y| (-ring..=ring).map(move |x| [x, y]))
            .filter(|offset| offset[0].abs().max(offset[1].abs()) == ring)
            .map(|offset| [cell[0] + offset[0], cell[1] + offset[1]])
            .filter(|&c| grid.free(c))
            .min_by_key(|&c| {
                let (x, y) = (c[0] - cell[0], c[1] - cell[1]);
                x * x + y * y
            })
    })
}

/// The octile distance from `cell` to `goal`, in cells.
pub(crate) fn heuristic(goal: [i32; 2], cell: [i32; 2]) -> f32 {
    let x = (goal[0] - cell[0]).abs() as f32;
    let y = (goal[1] - cell[1]).abs() as f32;
    larger(x, y) + (SQRT_2 - 1.0) * smaller(x, y)
}

/// 8-connected A* with an octile heuristic; diagonals may not cut blocked corners.
/// The cells to `goal` and `true`, or, when it can't be reached, to the reached
/// cell nearest it (the cheapest of equals) and `false`.
pub(crate) fn search(
    grid: &TripGrid,
    start: [i32; 2],
    goal: [i32; 2],
) -> Option<(Vec<[i32; 2]>, bool)> {
    const STEPS: [([i32; 2], f32); 8] = [
        ([1, 0], 1.0),
        ([-1, 0], 1.0),
        ([0, 1], 1.0),
        ([0, -1], 1.0),
        ([1, 1], SQRT_2),
        ([1, -1], SQRT_2),
        ([-1, 1], SQRT_2),
        ([-1, -1], SQRT_2),
    ];
    let start_index = grid.index(start)?;
    let mut cost = vec![f32::INFINITY; grid.blocked.len()];
    let mut came_from = vec![usize::MAX; grid.blocked.len()];
    let mut open = BinaryHeap::new();
    cost[start_index] = 0.0;
    open.push((
        Reverse((heuristic(goal, start) * 1024.0) as u32),
        start_index,
    ));
    let mut nearest = (heuristic(goal, start), 0.0, start_index);
    while let Some((_, here)) = open.pop() {
        let cell = grid.cell_of(here);
        if cell == goal {
            return Some((trace(grid, &came_from, here), true));
        }
        let left = heuristic(goal, cell);
        if (left, cost[here]) < (nearest.0, nearest.1) {
            nearest = (left, cost[here], here);
        }
        for (step, length) in STEPS {
            let next = [cell[0] + step[0], cell[1] + step[1]];
            let corners_free = step[0] == 0
                || step[1] == 0
                || grid.free([cell[0] + step[0], cell[1]])
                    && grid.free([cell[0], cell[1] + step[1]]);
            let Some(there) = grid.index(next).filter(|&i| !grid.blocked[i]) else {
                continue;
            };
            let through = cost[here] + length;
            if corners_free && through < cost[there] {
                cost[there] = through;
                came_from[there] = here;
                open.push((
                    Reverse(((through + heuristic(goal, next)) * 1024.0) as u32),
                    there,
                ));
            }
        }
    }
    Some((trace(grid, &came_from, nearest.2), false))
}

/// The cells from the search's start to cell `index`, following `came_from`.
fn trace(grid: &TripGrid, came_from: &[usize], mut index: usize) -> Vec<[i32; 2]> {
    let mut path = vec![grid.cell_of(index)];
    while came_from[index] != usize::MAX {
        index = came_from[index];
        path.push(grid.cell_of(index));
    }
    path.reverse();
    path
}

/// Drops waypoints that a straight walk can skip.
fn smooth(grid: &TripGrid, from: [f32; 2], points: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    let mut kept = Vec::new();
    let mut anchor = from;
    for (i, &point) in points.iter().enumerate() {
        let next = points.get(i + 1);
        if next.is_none_or(|&next| !grid.clear_line(anchor, next)) {
            kept.push(point);
            anchor = point;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: TripRules = TripRules {
        cell: 0.5,
        margin: 28.0,
        wide_margin: 84.0,
        max_cells: 260_000,
    };
    /// A 0.6 m post grown by a 0.35 m body.
    const REACH: f32 = 0.95;

    fn block_posts(grid: &mut TripGrid, posts: &[[f32; 2]]) {
        for &post in posts {
            grid.block_disc(post, REACH);
        }
    }

    /// A closed ring of posts 6 m round the origin.
    fn ring() -> Vec<[f32; 2]> {
        (0..48)
            .map(|i| {
                let angle = i as f32 * std::f32::consts::TAU / 48.0;
                [angle.cos() * 6.0, angle.sin() * 6.0]
            })
            .collect()
    }

    #[test]
    fn an_open_trip_is_one_straight_leg() {
        let path = RULES.find([0.0, 0.0], [0.0, 10.0], Reach::Goal, |_| {});
        assert_eq!(path, Some(vec![[0.0, 10.0]]));
    }

    #[test]
    fn a_wall_is_walked_round_and_every_leg_stays_clear() {
        let wall: Vec<[f32; 2]> = (-3..=3).map(|x| [x as f32, 5.0]).collect();
        let (from, to) = ([0.0, 0.0], [0.0, 10.0]);
        let path = RULES
            .find(from, to, Reach::Goal, |grid| block_posts(grid, &wall))
            .expect("detour");
        assert_eq!(path.last(), Some(&to));
        assert!(path.len() >= 2, "the walk bends round the wall: {path:?}");
        let mut previous = from;
        for &point in &path {
            for i in 0..=20 {
                let at = lerp(previous, point, i as f32 / 20.0);
                assert!(
                    wall.iter().all(|&post| distance(at, post) >= REACH),
                    "path crosses the wall at {at:?}"
                );
            }
            previous = point;
        }
    }

    #[test]
    fn a_walled_in_goal_is_refused_or_neared() {
        let posts = ring();
        let find = |reach| {
            RULES.find([0.0, -20.0], [0.0, 0.0], reach, |grid| {
                block_posts(grid, &posts)
            })
        };
        assert_eq!(find(Reach::Goal), None, "the goal is walled in");
        let path = find(Reach::Nearest).expect("a route to the ring");
        let gap = distance(*path.last().expect("waypoints"), [0.0, 0.0]);
        assert!(
            (6.6..8.0).contains(&gap),
            "the route stops outside the ring, {gap} m from the goal"
        );
    }

    /// A wall along z = 0 from x = -8 to 8, wider than a 4 m margin round a short trip.
    fn block_long_wall(grid: &mut TripGrid) {
        for i in -16..=16 {
            grid.block_disc([i as f32 * 0.5, 0.0], 0.5);
        }
    }

    const NARROW: TripRules = TripRules {
        cell: 0.5,
        margin: 4.0,
        wide_margin: 12.0,
        max_cells: 50_000,
    };

    #[test]
    fn no_way_within_the_margin_searches_the_wide_one() {
        let mut lows = Vec::new();
        let path = NARROW
            .find([0.0, -2.0], [0.0, 2.0], Reach::Goal, |grid| {
                lows.push(grid.low());
                block_long_wall(grid);
            })
            .expect("a way round in the wide margin");
        assert_eq!(lows, [[-4.0, -6.0], [-12.0, -14.0]]);
        assert!(path.iter().any(|point| point[0].abs() > 8.0), "{path:?}");
    }

    #[test]
    fn a_failed_wide_search_drops_the_narrow_ones_nearest_path() {
        let mut fills = 0;
        let path = NARROW.find([0.0, -2.0], [0.0, 2.0], Reach::Nearest, |grid| {
            fills += 1;
            if fills == 1 {
                block_long_wall(grid);
            } else {
                grid.mark_each(|_| true);
            }
        });
        assert_eq!(fills, 2);
        assert_eq!(path, None);
    }

    #[test]
    fn a_long_trip_coarsens_its_cells_and_the_fill_sees_the_box() {
        let coarse = TripRules {
            cell: 0.5,
            margin: 0.0,
            wide_margin: 0.0,
            max_cells: 100,
        };
        let mut seen = None;
        coarse.find([0.0, 0.0], [100.0, 100.0], Reach::Goal, |grid| {
            seen = Some((grid.low(), grid.high(), grid.cell_size(), grid.size()));
        });
        assert_eq!(seen, Some(([0.0, 0.0], [100.0, 100.0], 10.0, [10, 10])));

        let mut cell = None;
        RULES.find([0.0, 0.0], [3.0, 4.0], Reach::Goal, |grid| {
            cell = Some(grid.cell_size());
        });
        assert_eq!(cell, Some(0.5), "a short trip keeps the finest cell");
    }

    #[test]
    fn a_blocked_start_sets_off_from_the_nearest_free_cell() {
        let (from, to) = ([0.0, 0.0], [0.0, 10.0]);
        let path = RULES
            .find(from, to, Reach::Goal, |grid| grid.block_disc(from, 1.0))
            .expect("a way out");
        assert!(distance(path[0], from) > 1.0, "{path:?}");
        assert_eq!(path.last(), Some(&to));
    }

    #[test]
    fn a_blocked_goal_ends_on_the_nearest_free_cell() {
        let (from, to) = ([0.0, 0.0], [0.0, 10.0]);
        let path = RULES
            .find(from, to, Reach::Goal, |grid| grid.block_disc(to, 1.0))
            .expect("a way up to it");
        let end = *path.last().expect("waypoints");
        assert!(distance(end, to) > 1.0, "{end:?}");
        let grid = RULES.grid(from, to, RULES.margin);
        assert_eq!(grid.center(grid.cell_at(end)), end);
    }

    #[test]
    fn diagonals_cut_no_blocked_corner() {
        let mut grid = TripGrid::new([0.0, 0.0], [3.0, 3.0], 1.0, [3, 3]);
        assert_eq!(
            search(&grid, [0, 0], [1, 1]),
            Some((vec![[0, 0], [1, 1]], true))
        );
        grid.block_near([1.5, 0.5], [1.5, 0.5], |_| true);
        assert_eq!(
            search(&grid, [0, 0], [1, 1]),
            Some((vec![[0, 0], [0, 1], [1, 1]], true))
        );
    }

    #[test]
    fn an_unreachable_goal_gives_the_reached_cell_nearest_it() {
        let mut grid = TripGrid::new([0.0, 0.0], [5.0, 5.0], 1.0, [5, 5]);
        grid.block_near([2.5, 0.5], [2.5, 4.5], |_| true);
        let (cells, whole) = search(&grid, [0, 2], [4, 2]).expect("a start");
        assert!(!whole);
        assert_eq!(cells.last(), Some(&[1, 2]));
    }

    #[test]
    fn mark_each_sets_every_cell_from_its_centre_in_order() {
        let mut grid = TripGrid::new([0.0, 0.0], [3.0, 2.0], 1.0, [3, 2]);
        grid.block_near([0.5, 0.5], [0.5, 0.5], |_| true);
        let mut centres = Vec::new();
        grid.mark_each(|at| {
            centres.push(at);
            at[0] > 2.0
        });
        assert_eq!(
            centres,
            [
                [0.5, 0.5],
                [1.5, 0.5],
                [2.5, 0.5],
                [0.5, 1.5],
                [1.5, 1.5],
                [2.5, 1.5]
            ]
        );
        assert_eq!(grid.blocked, [false, false, true, false, false, true]);
    }

    #[test]
    fn a_disc_is_grown_by_half_a_cell_diagonal() {
        let mut grid = TripGrid::new([0.0, 0.0], [4.0, 4.0], 1.0, [4, 4]);
        grid.block_disc([2.0, 2.0], 0.01);
        let blocked: Vec<[i32; 2]> = (0..16)
            .filter(|&i| grid.blocked[i])
            .map(|i| grid.cell_of(i))
            .collect();
        assert_eq!(blocked, [[1, 1], [2, 1], [1, 2], [2, 2]]);
    }
}
