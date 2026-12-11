//! The bodies on the ground plane (world x, z), filed by square cell so that
//! "what is near here" does not look at all of them.

use crate::route::distance;

/// A body as the grid files it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Entry {
    pub id: u64,
    pub at: [f32; 2],
    /// Height of the body, metres; the way rule's band compares it.
    pub y: f32,
    pub radius: f32,
    pub tags: u32,
    /// The unit direction an NPC walking a route heads in; `None` for any
    /// other body.
    pub heading: Option<[f32; 2]>,
    /// Free space an NPC keeps ahead of itself, metres.
    pub gap: f32,
}

/// A square cell as (row along z, column along x), which is the filing order.
type Cell = (i32, i32);

/// Bodies filed by the cell their centre is in.
pub(crate) struct BodyGrid {
    /// A cell's side, metres.
    side: f32,
    /// The largest radius filed: how far past its reach a query looks.
    widest: f32,
    /// Sorted by cell, so the cells of one row lie together.
    entries: Vec<(Cell, Entry)>,
}

impl BodyGrid {
    /// An empty grid of cells `cell` metres a side, which is above 0.
    pub fn new(cell: f32) -> BodyGrid {
        BodyGrid {
            side: cell,
            widest: 0.0,
            entries: Vec::new(),
        }
    }

    /// Files `entries` in place of the ones before, keeping the buffer.
    pub fn rebuild(&mut self, entries: impl IntoIterator<Item = Entry>) {
        let side = self.side;
        self.entries.clear();
        self.entries.extend(entries.into_iter().map(|entry| {
            let [x, z] = entry.at;
            ((index(z, side), index(x, side)), entry)
        }));
        self.entries.sort_unstable_by_key(|&(cell, _)| cell);
        self.widest = self
            .entries
            .iter()
            .fold(0.0, |widest, (_, entry)| widest.max(entry.radius));
    }

    /// The largest radius filed; 0 when empty.
    pub fn widest(&self) -> f32 {
        self.widest
    }

    /// Every body whose disc comes within `reach` metres of `at`.
    pub fn near(&self, at: [f32; 2], reach: f32) -> impl Iterator<Item = &Entry> {
        // A body filed this much farther than `reach` may still reach in.
        let span = reach + self.widest;
        let [west, north] = at.map(|v| index(v - span, self.side));
        let [east, south] = at.map(|v| index(v + span, self.side));
        // Only the rows that hold something are looked at, jumped to by search
        // rather than stepped through, and each is cut to its own columns: a
        // row that holds a body every metre across the map costs its cells in
        // reach, not all of them.
        let entries = &self.entries;
        // The first cell to look at, and then the row after the one in hand.
        let mut next = entries.partition_point(|&(cell, _)| cell < (north, west));
        // The cells of the row in hand that are in reach, left to visit.
        let mut run = next..next;
        std::iter::from_fn(move || {
            loop {
                if run.is_empty() {
                    let &((row, _), _) = entries.get(next)?;
                    if row > south {
                        return None;
                    }
                    let first = entries.partition_point(|&(cell, _)| cell < (row, west));
                    let last = entries.partition_point(|&(cell, _)| cell <= (row, east));
                    next = entries.partition_point(|&(cell, _)| cell.0 <= row);
                    run = first..last;
                } else {
                    let entry = &entries[run.start].1;
                    run.start += 1;
                    if distance(at, entry.at) <= reach + entry.radius {
                        return Some(entry);
                    }
                }
            }
        })
    }

    /// How many bodies are filed.
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// The row or column of the coordinate `v`, for cells `side` metres a side.
fn index(v: f32, side: f32) -> i32 {
    (v / side).floor() as i32
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;
    use std::time::Instant;

    use super::*;

    /// A linear congruential generator: the same seed gives the same bodies.
    struct Lcg(u32);

    impl Lcg {
        /// A number from `low` to `high`.
        fn between(&mut self, low: f32, high: f32) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            low + (high - low) * (self.0 >> 16) as f32 / 65_535.0
        }

        /// A spot within 200 m of the origin along each axis.
        fn spot(&mut self) -> [f32; 2] {
            [self.between(-200.0, 200.0), self.between(-200.0, 200.0)]
        }
    }

    fn entry(id: u64, at: [f32; 2], radius: f32) -> Entry {
        Entry {
            id,
            at,
            y: 0.0,
            radius,
            tags: 0,
            heading: None,
            gap: 0.0,
        }
    }

    /// `count` bodies of radius 0.3 to 3 m.
    fn scattered(rng: &mut Lcg, count: u64) -> Vec<Entry> {
        (0..count)
            .map(|id| {
                let at = rng.spot();
                entry(id, at, rng.between(0.3, 3.0))
            })
            .collect()
    }

    /// The ids `near` returns, in order of id; a body returned twice stays twice.
    fn found(grid: &BodyGrid, at: [f32; 2], reach: f32) -> Vec<u64> {
        let mut ids: Vec<u64> = grid.near(at, reach).map(|body| body.id).collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn near_finds_every_disc_that_reaches() {
        let mut rng = Lcg(7);
        let bodies = scattered(&mut rng, 1_000);
        let mut grid = BodyGrid::new(16.0);
        grid.rebuild(bodies.iter().copied());
        let mut total = 0;

        for query in 0..200 {
            let at = rng.spot();
            let reach = rng.between(0.0, 40.0);
            let expected: Vec<u64> = bodies
                .iter()
                .filter(|body| distance(at, body.at) <= reach + body.radius)
                .map(|body| body.id)
                .collect();

            assert_eq!(found(&grid, at, reach), expected, "query {query}");
            total += expected.len();
        }
        assert!(total > 1_000, "the queries found only {total}");
    }

    #[test]
    fn a_large_body_across_cells_is_found() {
        let mut grid = BodyGrid::new(16.0);
        grid.rebuild([entry(1, [40.0, 0.0], 30.0)]);

        assert_eq!(found(&grid, [0.0, 0.0], 11.0), [1]);
        assert_eq!(found(&grid, [0.0, 0.0], 9.0), Vec::<u64>::new());
    }

    #[test]
    fn a_reach_past_every_body_finds_them_all() {
        let mut grid = BodyGrid::new(16.0);
        grid.rebuild([
            entry(1, [-100.0, -100.0], 0.5),
            entry(2, [100.0, 100.0], 0.5),
        ]);

        assert_eq!(found(&grid, [0.0, 0.0], 1e9), [1, 2]);
    }

    #[test]
    fn a_sparse_grid_does_not_walk_the_rows_between_bodies() {
        // Cells a thousandth of a millimetre across, and two bodies 20 m
        // apart: twenty million rows hold nothing. A query that looked at each
        // row in reach would spend its frame there.
        let mut grid = BodyGrid::new(0.000001);
        grid.rebuild([entry(1, [0.0, -10.0], 0.5), entry(2, [0.0, 10.0], 0.5)]);

        for _ in 0..1_000 {
            assert_eq!(found(&grid, [0.0, 0.0], 23.0), [1, 2]);
        }

        // One row, with a body beyond the query's columns beside the other.
        grid.rebuild([entry(3, [0.0, 0.0], 0.5), entry(4, [1000.0, 0.0], 0.5)]);
        assert_eq!(found(&grid, [0.0, 0.0], 23.0), [3]);
        // A reach below nothing looks at none of them, and does not panic.
        assert_eq!(found(&grid, [0.0, 0.0], -1.0), Vec::<u64>::new());
    }

    #[test]
    fn a_wide_map_returns_only_the_bodies_in_reach() {
        // Nine rows of a map, each holding a body beside the query and one a
        // kilometre along x, plus a body in the cells but out of the discs and
        // one far along the other way. Each row is cut to its own columns: the
        // far bodies of the rows in reach are never returned, and the near ones
        // are, whichever columns the row's bodies were filed in.
        let mut grid = BodyGrid::new(1.0);
        let bodies: Vec<Entry> = (-4i32..=4)
            .flat_map(|row| {
                let id = (row + 4) as u64 * 2;
                let z = row as f32;
                [entry(id, [0.0, z], 0.5), entry(id + 1, [1_000.0, z], 0.5)]
            })
            .chain([
                entry(100, [2.0, 2.0], 0.5),
                entry(101, [-1_000.0, 0.0], 0.5),
            ])
            .collect();
        grid.rebuild(bodies);

        // Five of the nine near bodies are in reach, and the one filed in the
        // cells but past the discs is not.
        assert_eq!(found(&grid, [0.0, 0.0], 2.0), [4, 6, 8, 10, 12]);
        // A metre short of the far bodies: only the near ones and the one in
        // the cells at [2, 2] are in reach.
        let near: Vec<u64> = (0..9u64).map(|id| id * 2).chain([100]).collect();
        assert_eq!(found(&grid, [0.0, 0.0], 999.0), near);
        // Their cells are just in reach now, and so are their discs: cut the
        // columns a cell short and these are lost.
        let all: Vec<u64> = (0..18u64).chain([100, 101]).collect();
        assert_eq!(found(&grid, [0.0, 0.0], 1_000.0), all);
    }

    #[test]
    fn an_entry_keeps_its_height() {
        let mut grid = BodyGrid::new(16.0);
        let high = Entry {
            y: 2.5,
            ..entry(7, [1.0, 1.0], 0.5)
        };
        grid.rebuild([high, entry(8, [2.0, 2.0], 0.5)]);

        let heights: Vec<(u64, f32)> = grid
            .near([0.0, 0.0], 10.0)
            .map(|body| (body.id, body.y))
            .collect();

        assert_eq!(heights, [(7, 2.5), (8, 0.0)]);
    }

    #[test]
    fn rebuild_forgets_the_last_frame() {
        let row = |ids: std::ops::Range<u64>| ids.map(|id| entry(id, [id as f32, 0.0], 0.5));
        let mut grid = BodyGrid::new(16.0);
        grid.rebuild(row(0..10));

        grid.rebuild(row(20..23));
        assert_eq!(grid.len(), 3);
        assert_eq!(found(&grid, [0.0, 0.0], 100.0), [20, 21, 22]);

        grid.rebuild(row(0..0));
        assert_eq!(grid.len(), 0);
        assert_eq!(found(&grid, [0.0, 0.0], 100.0), Vec::<u64>::new());
    }

    /// Mean microseconds of one call of `work`.
    fn micros(mut work: impl FnMut()) -> f64 {
        const ROUNDS: u32 = 100;
        let start = Instant::now();
        for _ in 0..ROUNDS {
            work();
        }
        start.elapsed().as_secs_f64() * 1e6 / f64::from(ROUNDS)
    }

    #[test]
    #[ignore = "prints timings: run with --release --ignored --nocapture"]
    fn timing() {
        let mut rng = Lcg(11);
        let bodies = scattered(&mut rng, 5_000);
        let spots: Vec<[f32; 2]> = (0..1_000).map(|_| rng.spot()).collect();
        let mut grid = BodyGrid::new(16.0);

        let rebuild = micros(|| grid.rebuild(black_box(&bodies).iter().copied()));
        let queries = |grid: &BodyGrid, count: usize, reach| {
            micros(|| {
                for &at in &spots[..count] {
                    black_box(grid.near(black_box(at), reach).count());
                }
            })
        };

        println!("rebuild, 5,000 bodies: {rebuild:.1} us");
        println!("1,000 queries of 3 m: {:.1} us", queries(&grid, 1_000, 3.0));
        println!("67 queries of 23 m: {:.1} us", queries(&grid, 67, 23.0));

        // One large body widens every query by its radius.
        let large = entry(5_000, [0.0, 0.0], 100.0);
        grid.rebuild(bodies.iter().copied().chain([large]));
        let short = queries(&grid, 1_000, 3.0);
        println!("1,000 queries of 3 m, one body of 100 m: {short:.1} us");
        let long = queries(&grid, 67, 23.0);
        println!("67 queries of 23 m, one body of 100 m: {long:.1} us");
    }
}
