//! Snapping a point to a cell a unit fits on, and A* between two cells.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::grid::Grid;
use crate::tiles::TileMap;

/// The cost of one straight and one diagonal step over open ground.
pub(crate) const STRAIGHT: u32 = 10;
pub(crate) const DIAGONAL: u32 = 14;
/// The most one step can cost: diagonally into the slowest ground.
pub(crate) const MAX_STEP: u32 = DIAGONAL * u8::MAX as u32;

/// The bit of a cell's search state that says it has been expanded. The bits below it hold the
/// step that reached the cell.
const CLOSED: u8 = 0x80;

/// The cost of the step into `to`.
pub(crate) fn step_cost(grid: &Grid, to: [i32; 2], diagonal: bool) -> u32 {
    let step = if diagonal { DIAGONAL } else { STRAIGHT };
    u32::from(grid.cost(to)) * step
}

/// The cells a unit of `class` can step to from `c`, each with whether the step is diagonal.
/// A diagonal step needs both cells beside it passable: no cutting a blocked corner.
pub(crate) fn neighbours(
    grid: &Grid,
    c: [i32; 2],
    class: u8,
) -> impl Iterator<Item = ([i32; 2], bool)> {
    const STEPS: [[i32; 2]; 8] = [
        [-1, -1],
        [0, -1],
        [1, -1],
        [-1, 0],
        [1, 0],
        [-1, 1],
        [0, 1],
        [1, 1],
    ];
    let passable = move |c| grid.passable_cell(c, class);
    STEPS.into_iter().filter_map(move |[dx, dz]| {
        let to = [c[0] + dx, c[1] + dz];
        let diagonal = dx != 0 && dz != 0;
        let open =
            passable(to) && (!diagonal || passable([to[0], c[1]]) && passable([c[0], to[1]]));
        open.then_some((to, diagonal))
    })
}

/// The cell a unit of `class` fits on whose centre is nearest to `at`, no farther than
/// `max_dist`; of equally near cells, the one with the lowest index. A point off the map is
/// first moved onto its edge.
pub(crate) fn snap(grid: &Grid, at: [f32; 2], class: u8, max_dist: f32) -> Option<[i32; 2]> {
    let (low, cell) = (grid.low(), grid.cell_size());
    let width = grid.side() as f32 * cell;
    let at = [0, 1].map(|k| at[k].clamp(low[k], low[k] + width));
    let start = grid.clamp_cell(at);
    // The squared distance and the cell of the best so far.
    let mut best: Option<(f32, [i32; 2])> = None;
    for r in 0..grid.side() {
        // No cell of this ring or a later one is nearer than this.
        let nearest = (r as f32 - 0.5).max(0.0) * cell;
        let limit = best.map_or(max_dist * max_dist, |(distance, _)| distance);
        if nearest * nearest > limit {
            break;
        }
        for c in ring(start, r) {
            if !grid.passable_cell(c, class) {
                continue;
            }
            let centre = grid.center(c);
            let distance = (centre[0] - at[0]).powi(2) + (centre[1] - at[1]).powi(2);
            let nearer = best.is_none_or(|(least, kept)| {
                distance < least || distance == least && index(grid, c) < index(grid, kept)
            });
            if distance <= max_dist * max_dist && nearer {
                best = Some((distance, c));
            }
        }
    }
    best.map(|(_, c)| c)
}

/// The cells `r` steps from `centre`, diagonals counting one: the edge of a square.
fn ring(centre: [i32; 2], r: i32) -> impl Iterator<Item = [i32; 2]> {
    (-r..=r).flat_map(move |dz| {
        // The first and last rows are whole; the others have only their two ends.
        let stride = if dz.abs() == r { 1 } else { 2 * r as usize };
        (-r..=r)
            .step_by(stride)
            .map(move |dx| [centre[0] + dx, centre[1] + dz])
    })
}

/// The number that orders cells when nothing else does: row by row.
fn index(grid: &Grid, c: [i32; 2]) -> u32 {
    (c[1] * grid.side() + c[0]) as u32
}

/// What [`astar`] found.
pub(crate) struct Path {
    /// From the start to the goal, or to where the search got nearest to it; both included.
    pub cells: Vec<[i32; 2]>,
    /// Whether the path reaches the goal.
    pub complete: bool,
    /// Whether the search gave up at its limit of expansions.
    pub capped: bool,
    /// How many cells the search expanded.
    pub expanded: usize,
}

impl Path {
    /// The last cell: the goal, or as near as the search got.
    pub(crate) fn end(&self) -> [i32; 2] {
        *self.cells.last().expect("a path holds its start")
    }
}

/// The cost of the cheapest path from `a` to `b` over open ground with nothing in the way.
fn heuristic(a: [i32; 2], b: [i32; 2]) -> u32 {
    let [x, z] = [0, 1].map(|k| a[k].abs_diff(b[k]));
    STRAIGHT * x.max(z) + (DIAGONAL - STRAIGHT) * x.min(z)
}

/// A step between neighbouring cells as a number from 0 to 8, and back.
fn step_code(from: [i32; 2], to: [i32; 2]) -> u8 {
    ((to[1] - from[1] + 1) * 3 + (to[0] - from[0] + 1)) as u8
}

fn step_back(to: [i32; 2], code: u8) -> [i32; 2] {
    let code = i32::from(code);
    [to[0] - (code % 3 - 1), to[1] - (code / 3 - 1)]
}

/// An 8-connected path for a unit of `class` from `from`, which it must fit on, to `to`.
///
/// With a `weight` of 1 it is the cheapest one. A larger weight makes the search favour cells
/// near the goal. The completed path's cost bound of at most `weight` times the cheapest
/// has been shown for 1.0 and 1.5. A weight below 1, or not finite, counts as 1.
///
/// When the goal is not reached, because no way leads there or after `max_expansions`
/// cells, the path ends at the expanded cell with the smallest heuristic to the goal (then the
/// smallest cost from the start, then the lowest index).
pub(crate) fn astar(
    grid: &Grid,
    from: [i32; 2],
    to: [i32; 2],
    class: u8,
    max_expansions: usize,
    weight: f32,
) -> Path {
    debug_assert!(grid.passable_cell(from, class), "{from:?} is not passable");
    // The cost from the start, and the state, of each cell seen.
    let mut costs = TileMap::new(grid.tiles_per_side(), u32::MAX);
    let mut states = TileMap::new(grid.tiles_per_side(), 0_u8);
    let weight = if weight.is_finite() {
        weight.max(1.0)
    } else {
        1.0
    };
    // Rounded down, so the estimate stays within `weight` times the true cost.
    let weighted = |h: u32| (h as f32 * weight) as u32;
    // Least first: the cost plus the weighted heuristic, then the heuristic, then the index.
    let mut open = BinaryHeap::new();
    costs.set(from, 0);
    let start = heuristic(from, to);
    open.push(Reverse((weighted(start), start, index(grid, from))));
    // The heuristic, cost and index of the expanded cell nearest the goal.
    let mut nearest = (start, 0, index(grid, from));
    let (mut complete, mut capped, mut expanded) = (false, false, 0);
    let cell = |i: u32| [i as i32 % grid.side(), i as i32 / grid.side()];

    while let Some(Reverse((_, h, i))) = open.pop() {
        let c = cell(i);
        let state = states.get(c);
        // A cell is pushed again when a cheaper way to it turns up; only the first counts.
        if state & CLOSED != 0 {
            continue;
        }
        if c == to {
            complete = true;
            break;
        }
        if expanded == max_expansions {
            capped = true;
            break;
        }
        states.set(c, state | CLOSED);
        expanded += 1;
        let so_far = costs.get(c);
        nearest = nearest.min((h, so_far, i));
        for (next, diagonal) in neighbours(grid, c, class) {
            // A closed cell stays closed. With a weight above 1 a cheaper way to it can turn
            // up. At the tested weights the path stays within the bound without it, and opening
            // cells again can expand several times as many as no weight at all.
            let cost = so_far.saturating_add(step_cost(grid, next, diagonal));
            if cost < costs.get(next) && states.get(next) & CLOSED == 0 {
                costs.set(next, cost);
                states.set(next, step_code(c, next));
                let h = heuristic(next, to);
                open.push(Reverse((
                    cost.saturating_add(weighted(h)),
                    h,
                    index(grid, next),
                )));
            }
        }
    }

    let mut c = if complete { to } else { cell(nearest.2) };
    let mut cells = vec![c];
    while c != from {
        c = step_back(c, states.get(c) & !CLOSED);
        cells.push(c);
    }
    cells.reverse();
    Path {
        cells,
        complete,
        capped,
        expanded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::Field;
    use crate::grid::tests::Lcg;
    use crate::grid::{BLOCKED, OPEN};

    const SIDE: i32 = 128;

    /// A 128 x 128 map of 1 m cells; cell `[x, z]` starts at `(x, z)`.
    fn open_map() -> Grid {
        Grid::new([0.0, 0.0], SIDE as f32, 1.0, 3.0)
    }

    /// Sets the cost of the cells `x` by `z`.
    fn paint(grid: &mut Grid, x: std::ops::Range<i32>, z: std::ops::Range<i32>, cost: u8) {
        let low = [x.start as f32, z.start as f32];
        let high = [x.end as f32, z.end as f32];
        grid.fill(low, high, |_| cost);
    }

    /// A wall in column 64 for rows 0..100.
    fn walled_map() -> Grid {
        let mut grid = open_map();
        paint(&mut grid, 64..65, 0..100, BLOCKED);
        grid
    }

    fn search(grid: &Grid, from: [i32; 2], to: [i32; 2], class: u8) -> Path {
        astar(grid, from, to, class, usize::MAX, 1.0)
    }

    /// The summed step cost of a path, after checking that a unit of `class` may walk it.
    fn walked_cost(grid: &Grid, cells: &[[i32; 2]], class: u8) -> u32 {
        for &c in cells {
            assert!(grid.passable_cell(c, class), "{c:?} is not passable");
        }
        cells
            .windows(2)
            .map(|step| {
                let [a, b] = [step[0], step[1]];
                let gap = [0, 1].map(|k| (b[k] - a[k]).abs());
                assert_eq!(gap[0].max(gap[1]), 1, "{a:?} to {b:?} is not a step");
                let diagonal = gap == [1, 1];
                if diagonal {
                    assert!(
                        grid.passable_cell([b[0], a[1]], class)
                            && grid.passable_cell([a[0], b[1]], class),
                        "{a:?} to {b:?} cuts a corner"
                    );
                }
                step_cost(grid, b, diagonal)
            })
            .sum()
    }

    #[test]
    fn a_step_costs_the_entered_cell_times_10_or_14() {
        let mut grid = open_map();
        paint(&mut grid, 5..6, 5..6, 3);
        assert_eq!(step_cost(&grid, [4, 4], false), 10);
        assert_eq!(step_cost(&grid, [4, 4], true), 14);
        assert_eq!(step_cost(&grid, [5, 5], false), 30);
        assert_eq!(step_cost(&grid, [5, 5], true), 42);
    }

    #[test]
    fn open_field_is_octile_optimal() {
        let grid = open_map();
        let path = search(&grid, [10, 10], [110, 50], 1);
        assert!(path.complete && !path.capped);
        assert_eq!(path.cells.first(), Some(&[10, 10]));
        assert_eq!(path.cells.last(), Some(&[110, 50]));
        assert_eq!(walked_cost(&grid, &path.cells, 1), 10 * 60 + 14 * 40);
    }

    #[test]
    fn a_path_to_its_own_start_is_one_cell() {
        let path = search(&open_map(), [10, 10], [10, 10], 1);
        assert!(path.complete);
        assert_eq!(path.cells, [[10, 10]]);
        assert_eq!(path.expanded, 0);
    }

    #[test]
    fn detours_round_a_wall() {
        let grid = walled_map();
        let path = search(&grid, [20, 50], [100, 50], 1);
        assert!(path.complete);
        assert_eq!(path.cells.last(), Some(&[100, 50]));
        assert!(walked_cost(&grid, &path.cells, 1) > 800);
    }

    #[test]
    fn never_cuts_a_blocked_corner() {
        let mut grid = open_map();
        paint(&mut grid, 50..51, 50..51, BLOCKED);
        paint(&mut grid, 51..52, 51..52, BLOCKED);
        for (from, to) in [([50, 51], [51, 50]), ([51, 50], [50, 51])] {
            let path = search(&grid, from, to, 1);
            assert!(path.complete);
            // `walked_cost` refuses a cut corner; the long way round is the only one.
            assert!(walked_cost(&grid, &path.cells, 1) > 14);
        }
    }

    #[test]
    fn a_gap_lets_small_classes_through_and_not_large() {
        let mut grid = open_map();
        paint(&mut grid, 64..65, 0..60, BLOCKED);
        paint(&mut grid, 64..65, 63..120, BLOCKED);
        for class in 1..=3 {
            let path = search(&grid, [20, 61], [100, 61], class);
            assert!(path.complete, "class {class}");
            walked_cost(&grid, &path.cells, class);
            let through_gap = path
                .cells
                .iter()
                .any(|c| c[0] == 64 && (60..63).contains(&c[1]));
            let farthest_z = path.cells.iter().map(|c| c[1]).max().unwrap();
            if class < 3 {
                assert!(through_gap, "class {class} missed the gap");
            } else {
                assert!(farthest_z >= 118, "class 3 went to z {farthest_z} only");
            }
        }
    }

    #[test]
    fn an_enclosed_goal_gives_the_nearest_reached_cell() {
        let mut grid = open_map();
        paint(&mut grid, 86..95, 86..95, BLOCKED);
        paint(&mut grid, 87..94, 87..94, OPEN);
        let goal = [90, 90];
        let path = search(&grid, [20, 20], goal, 1);
        assert!(!path.complete && !path.capped);
        walked_cost(&grid, &path.cells, 1);
        assert_eq!(path.cells.first(), Some(&[20, 20]));

        let outside = |c: &[i32; 2]| (c[0] - 90).abs().max((c[1] - 90).abs()) > 4;
        let nearest = (0..SIDE)
            .flat_map(|z| (0..SIDE).map(move |x| [x, z]))
            .filter(|c| outside(c) && grid.passable_cell(*c, 1))
            .map(|c| heuristic(c, goal))
            .min()
            .unwrap();
        let end = *path.cells.last().unwrap();
        assert!(outside(&end));
        assert_eq!(heuristic(end, goal), nearest);
        // Two such cells are equally cheap to reach from [20, 20]: the lower index wins.
        assert_eq!(end, [90, 85]);
    }

    #[test]
    fn the_fallback_takes_the_cheaper_of_equally_near_cells() {
        let mut grid = open_map();
        paint(&mut grid, 86..95, 86..95, BLOCKED);
        paint(&mut grid, 87..94, 87..94, OPEN);
        // Four cells are equally near the enclosed goal. From this side [90, 95] is the cheapest
        // to reach and also has the highest index, so cost must be compared before the index.
        let path = search(&grid, [90, 120], [90, 90], 1);
        assert!(!path.complete && !path.capped);
        assert_eq!(path.cells.last(), Some(&[90, 95]));
    }

    #[test]
    fn the_expansion_cap_is_honoured() {
        let grid = walled_map();
        let path = astar(&grid, [20, 50], [100, 50], 1, 100, 1.0);
        assert!(path.capped && !path.complete);
        assert!(path.expanded <= 100);
        // What was reached still leads towards the goal.
        walked_cost(&grid, &path.cells, 1);
        let end = *path.cells.last().unwrap();
        assert!(heuristic(end, [100, 50]) < heuristic([20, 50], [100, 50]));
    }

    #[test]
    fn slow_cells_are_avoided_when_a_detour_is_cheaper() {
        let mut grid = open_map();
        paint(&mut grid, 60..68, 4..SIDE, 5);
        let path = search(&grid, [20, 10], [100, 10], 1);
        assert!(path.complete);
        walked_cost(&grid, &path.cells, 1);
        let in_band: Vec<_> = path
            .cells
            .iter()
            .filter(|c| (60..68).contains(&c[0]))
            .collect();
        assert!(!in_band.is_empty());
        assert!(in_band.iter().all(|c| c[1] < 4), "{in_band:?}");
    }

    /// A map with a quarter of its cells blocked or slow.
    fn random_map(seed: u32) -> Grid {
        let mut rng = Lcg(seed);
        let mut grid = open_map();
        grid.fill([0.0, 0.0], [128.0, 128.0], |_| match rng.below(100) {
            0..15 => BLOCKED,
            15..25 => 4,
            _ => OPEN,
        });
        // Both ends of the searches below.
        paint(&mut grid, 0..3, 0..3, OPEN);
        paint(&mut grid, 125..128, 125..128, OPEN);
        grid
    }

    /// Searches across [`random_map`] corner to corner with `weight`, and says what the path
    /// costs, what the cheapest one does, and how many cells were expanded.
    fn across(seed: u32, weight: f32) -> (u32, u32, usize) {
        let grid = random_map(seed);
        let (from, to) = ([1, 1], [126, 126]);
        let path = astar(&grid, from, to, 1, usize::MAX, weight);
        assert!(path.complete, "seed {seed}");
        assert_eq!(path.cells.first(), Some(&from));
        assert_eq!(path.cells.last(), Some(&to));
        // A field over the whole map knows the cheapest cost from every cell.
        let tiles: Vec<[i32; 2]> = (0..4).flat_map(|z| (0..4).map(move |x| [x, z])).collect();
        let field = Field::integrate(&grid, to, 1, &tiles, Vec::new(), 64.0);
        let cost = walked_cost(&grid, &path.cells, 1);
        (cost, field.distance(from).unwrap(), path.expanded)
    }

    #[test]
    fn a_weight_of_1_finds_the_cheapest_path() {
        for seed in 1..=20 {
            let (cost, cheapest, _) = across(seed, 1.0);
            assert_eq!(cost, cheapest, "seed {seed}");
        }
    }

    #[test]
    fn a_weighted_path_costs_at_most_the_weight_times_the_cheapest() {
        let mut expanded = [0, 0];
        for seed in 1..=20 {
            let (cost, cheapest, weighted) = across(seed, 1.5);
            assert!(2 * cost <= 3 * cheapest, "seed {seed}: {cost}, {cheapest}");
            expanded[0] += across(seed, 1.0).2;
            expanded[1] += weighted;
        }
        // What the weight is for.
        assert!(2 * expanded[1] < expanded[0], "{expanded:?}");
    }

    #[test]
    fn a_weight_below_1_or_not_finite_counts_as_1() {
        let plain = across(3, 1.0);
        for weight in [0.0, 0.5, -2.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(across(3, weight), plain, "weight {weight}");
        }
    }

    #[test]
    fn the_search_is_deterministic() {
        let first = search(&random_map(11), [1, 1], [126, 126], 1);
        let second = search(&random_map(11), [1, 1], [126, 126], 1);
        assert!(first.complete);
        assert_eq!(first.cells, second.cells);
        assert_eq!(first.expanded, second.expanded);
    }

    #[test]
    fn snap_leaves_a_solid_and_returns_onto_the_map() {
        let mut grid = open_map();
        paint(&mut grid, 40..51, 40..51, BLOCKED);

        // Four cells are 6 m from the centre: the one of the lowest index wins.
        let out = snap(&grid, [45.5, 45.5], 1, 64.0).unwrap();
        assert_eq!(out, [45, 39]);
        let centre = grid.center(out);
        assert!(grid.passable_cell(out, 1));
        assert!((centre[0] - 45.5).hypot(centre[1] - 45.5) <= 6.5);

        assert_eq!(snap(&grid, [-80.0, 0.0], 1, 64.0).unwrap()[0], 0);
        assert_eq!(snap(&grid, [45.5, 45.5], 1, 3.0), None);
        assert_eq!(snap(&grid, [f32::NAN, 45.5], 1, 64.0), None);
    }

    #[test]
    fn snap_finds_the_nearest_cell_of_all() {
        let mut rng = Lcg(5);
        let mut grid = open_map();
        grid.fill([0.0, 0.0], [128.0, 128.0], |_| {
            if rng.below(100) < 60 { BLOCKED } else { OPEN }
        });
        let mut found = 0;
        for _ in 0..200 {
            // Points on the map and a little past its edges, at tenths of a metre.
            let at = [0, 1].map(|_| rng.below(1400) as f32 / 10.0 - 6.0);
            let onto = at.map(|v| v.clamp(0.0, 128.0));
            let class = 1 + rng.below(2) as u8;
            let distance = |c: [i32; 2]| {
                let centre = grid.center(c);
                (centre[0] - onto[0]).hypot(centre[1] - onto[1])
            };
            let expected = (0..SIDE)
                .flat_map(|z| (0..SIDE).map(move |x| [x, z]))
                .filter(|&c| grid.passable_cell(c, class) && distance(c) <= 4.0)
                // `min_by` keeps the first of equals, which is the lowest index here.
                .min_by(|&a, &b| distance(a).total_cmp(&distance(b)));
            assert_eq!(
                snap(&grid, at, class, 4.0),
                expected,
                "{at:?} class {class}"
            );
            found += u32::from(expected.is_some());
        }
        assert!((20..200).contains(&found), "one-sided sample: {found}");
    }
}
