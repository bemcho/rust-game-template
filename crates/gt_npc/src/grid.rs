//! The bodies on the ground plane (world x, z), filed by square cell so that
//! "what is near here" does not look at all of them.

use crate::route::distance;

/// A body as the grid files it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Entry {
    pub id: u64,
    pub at: [f32; 2],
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
        // The cells of the rows in reach are one run of the filing order, from
        // the first cell to look at to the first cell past the last, so the
        // rows between that hold nothing cost nothing, however many there are.
        let first = self
            .entries
            .partition_point(|&(cell, _)| cell < (north, west));
        let last = self
            .entries
            .partition_point(|&(cell, _)| cell <= (south, east));
        let cells = self.entries.get(first..last).unwrap_or(&[]);
        cells
            .iter()
            .filter(move |&&((_, column), entry)| {
                // The run holds every column of the rows between the first and
                // the last; only their own columns are cut.
                column >= west && column <= east && distance(at, entry.at) <= reach + entry.radius
            })
            .map(|(_, entry)| entry)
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
