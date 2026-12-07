//! A sparse uniform grid on the ground plane. Only occupied cells are stored, so memory follows
//! the items rather than the map, and the grid has no edges.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::shape::Bounds;

/// A cell's column and row.
type Cell = [i32; 2];

#[derive(Clone, Copy)]
struct Entry {
    slot: u32,
    /// The lowest cell the item covers, by which a query reports it only once.
    min_cell: Cell,
}

/// Slot numbers filed in every cell their bounds cover.
pub(crate) struct CellMap {
    size: f32,
    cells: HashMap<Cell, Vec<Entry>, BuildHasherDefault<CellHasher>>,
}

impl CellMap {
    /// `cell` is the side of a cell in metres.
    pub(crate) fn new(cell: f32) -> Self {
        assert!(
            cell.is_finite() && cell > 0.0,
            "cell size must be finite and above zero, not {cell}"
        );
        Self {
            size: cell,
            cells: HashMap::default(),
        }
    }

    pub(crate) fn insert(&mut self, slot: u32, bounds: Bounds) {
        let range = self.range(bounds);
        let entry = Entry {
            slot,
            min_cell: range.0,
        };
        for cell in cells_in(range) {
            self.cells.entry(cell).or_default().push(entry);
        }
    }

    /// `bounds` must be those the slot was inserted with.
    pub(crate) fn remove(&mut self, slot: u32, bounds: Bounds) {
        for cell in cells_in(self.range(bounds)) {
            if let Some(entries) = self.cells.get_mut(&cell) {
                entries.retain(|entry| entry.slot != slot);
                if entries.is_empty() {
                    self.cells.remove(&cell);
                }
            }
        }
    }

    /// Empties every cell but keeps its storage for the next fill.
    pub(crate) fn clear(&mut self) {
        self.cells.values_mut().for_each(Vec::clear);
    }

    pub(crate) fn drop_empty(&mut self) {
        self.cells.retain(|_, entries| !entries.is_empty());
    }

    /// Each slot that shares a cell with `bounds`, once and in no set order. Those may still
    /// lie outside `bounds`.
    pub(crate) fn query(&self, bounds: Bounds) -> impl Iterator<Item = u32> + '_ {
        let range = self.range(bounds);
        // A huge or infinite query covers far more cells than hold anything: visit the fewer.
        self.query_cells(range, cell_total(range) > self.cell_count() as u128)
    }

    /// `query` over a cell range, visiting either every cell of the range or, `by_occupied`,
    /// the stored cells that lie in it.
    fn query_cells(
        &self,
        (low, high): (Cell, Cell),
        by_occupied: bool,
    ) -> impl Iterator<Item = u32> + '_ {
        let walked = (!by_occupied)
            .then(|| cells_in((low, high)).filter_map(|cell| Some((cell, self.cells.get(&cell)?))));
        let scanned = by_occupied.then(|| {
            let in_range = move |cell: &Cell| {
                (0..2).all(|axis| (low[axis]..=high[axis]).contains(&cell[axis]))
            };
            self.cells
                .iter()
                .filter(move |(cell, _)| in_range(cell))
                .map(|(&cell, entries)| (cell, entries))
        });
        let visited = walked.into_iter().flatten();
        let visited = visited.chain(scanned.into_iter().flatten());
        visited.flat_map(move |(cell, entries)| {
            entries
                .iter()
                // An item shares several cells with a wide query: report it only in the first.
                .filter(move |entry| {
                    cell == [low[0].max(entry.min_cell[0]), low[1].max(entry.min_cell[1])]
                })
                .map(|entry| entry.slot)
        })
    }

    pub(crate) fn cell_count(&self) -> usize {
        self.cells.len()
    }

    /// The lowest and highest cells `bounds` covers. The cast saturates, so far coordinates
    /// share the outermost cells instead of wrapping.
    fn range(&self, (min, max): Bounds) -> (Cell, Cell) {
        let cell_of = |point: [f32; 2]| point.map(|v| (v / self.size).floor() as i32);
        (cell_of(min), cell_of(max))
    }
}

fn cells_in((low, high): (Cell, Cell)) -> impl Iterator<Item = Cell> {
    (low[1]..=high[1]).flat_map(move |row| (low[0]..=high[0]).map(move |column| [column, row]))
}

/// How many cells the range holds. Wide integers, as a side can be 2^32 cells.
fn cell_total((low, high): (Cell, Cell)) -> u128 {
    let side = |axis: usize| (i64::from(high[axis]) - i64::from(low[axis]) + 1).max(0) as u128;
    side(0) * side(1)
}

/// The multiply-rotate hash of rustc's FxHash: cell keys are two small integers, hashed on
/// every visited cell, and need no defence against chosen keys as SipHash gives.
#[derive(Default)]
struct CellHasher(u64);

impl Hasher for CellHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(4) {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            let mixed = self.0.rotate_left(5) ^ u64::from(u32::from_le_bytes(word));
            self.0 = mixed.wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    /// The only `usize` a cell sends is its array length, which is the same for every key.
    fn write_usize(&mut self, _: usize) {}

    fn finish(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::BuildHasher;

    fn found(map: &CellMap, bounds: Bounds) -> Vec<u32> {
        let mut slots: Vec<u32> = map.query(bounds).collect();
        slots.sort_unstable();
        slots
    }

    struct Lcg(u64);

    impl Lcg {
        fn range(&mut self, min: f32, max: f32) -> f32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            min + (max - min) * ((self.0 >> 40) as f32 / (1u32 << 24) as f32)
        }

        /// A box with its min corner within `span` of the origin and sides up to `size`.
        fn bounds(&mut self, span: f32, size: f32) -> Bounds {
            let min = [self.range(-span, span), self.range(-span, span)];
            let max = [
                min[0] + self.range(0.0, size),
                min[1] + self.range(0.0, size),
            ];
            (min, max)
        }
    }

    #[test]
    fn big_item_is_found_once_from_any_cell() {
        let mut map = CellMap::new(8.0);
        map.insert(7, ([-20.0, -20.0], [20.0, 20.0]));
        assert_eq!(found(&map, ([-1.0, -1.0], [1.0, 1.0])), vec![7]);
        assert_eq!(found(&map, ([-30.0, -30.0], [30.0, 30.0])), vec![7]);
    }

    #[test]
    fn remove_drops_the_item_and_its_cells() {
        let mut map = CellMap::new(8.0);
        let bounds = ([-10.0, 0.0], [10.0, 5.0]);
        map.insert(3, bounds);
        map.remove(3, bounds);
        assert_eq!(
            found(&map, ([-30.0, -30.0], [30.0, 30.0])),
            Vec::<u32>::new()
        );
        assert_eq!(map.cell_count(), 0);
    }

    #[test]
    fn negative_and_far_coordinates() {
        let mut map = CellMap::new(8.0);
        map.insert(1, ([-1.0e6, -1.0e6], [-1.0e6 + 1.0, -1.0e6 + 1.0]));
        map.insert(2, ([1.0e9, 1.0e9], [1.0e9 + 1.0, 1.0e9 + 1.0]));
        let around = |v: f32| ([v - 100.0, v - 100.0], [v + 100.0, v + 100.0]);
        assert_eq!(found(&map, around(-1.0e6)), vec![1]);
        assert_eq!(found(&map, around(1.0e9)), vec![2]);
        assert_eq!(found(&map, around(0.0)), Vec::<u32>::new());
    }

    #[test]
    fn clear_then_drop_empty_leaves_nothing() {
        let mut map = CellMap::new(8.0);
        map.insert(1, ([0.0, 0.0], [20.0, 20.0]));
        map.clear();
        assert_eq!(
            found(&map, ([-30.0, -30.0], [30.0, 30.0])),
            Vec::<u32>::new()
        );
        map.drop_empty();
        assert_eq!(map.cell_count(), 0);
    }

    #[test]
    #[should_panic(expected = "cell size")]
    fn zero_cell_size_panics() {
        CellMap::new(0.0);
    }

    #[test]
    fn query_finds_every_overlapping_item_exactly_once() {
        let mut lcg = Lcg(1);
        let mut map = CellMap::new(8.0);
        let boxes: Vec<Bounds> = (0..500).map(|_| lcg.bounds(1000.0, 40.0)).collect();
        for (slot, &bounds) in boxes.iter().enumerate() {
            map.insert(slot as u32, bounds);
        }
        let mut overlaps = 0;
        for _ in 0..200 {
            let query = lcg.bounds(1000.0, 200.0);
            let slots = found(&map, query);
            assert!(slots.windows(2).all(|pair| pair[0] != pair[1]), "{slots:?}");
            for (slot, (min, max)) in boxes.iter().enumerate() {
                if (0..2).all(|i| min[i] <= query.1[i] && max[i] >= query.0[i]) {
                    overlaps += 1;
                    assert!(slots.contains(&(slot as u32)), "{slot} in {query:?}");
                }
            }
        }
        assert!(overlaps > 100, "the scene is too sparse: {overlaps}");
    }

    #[test]
    fn walking_the_range_and_the_occupied_cells_agree() {
        let mut lcg = Lcg(3);
        let mut map = CellMap::new(8.0);
        for slot in 0..300 {
            map.insert(slot, lcg.bounds(500.0, 40.0));
        }
        let mut hits = 0;
        for _ in 0..100 {
            let range = map.range(lcg.bounds(500.0, 200.0));
            let sorted = |by_occupied| {
                let mut slots: Vec<u32> = map.query_cells(range, by_occupied).collect();
                slots.sort_unstable();
                slots
            };
            let walked = sorted(false);
            hits += walked.len();
            assert_eq!(sorted(true), walked, "{range:?}");
        }
        assert!(hits > 100, "the scene is too sparse: {hits}");
    }

    #[test]
    fn a_cell_hashes_in_one_round_per_coordinate() {
        let cell: Cell = [3, -7];
        let mut rounds = CellHasher::default();
        rounds.write(&cell[0].to_ne_bytes());
        rounds.write(&cell[1].to_ne_bytes());
        let hashed = BuildHasherDefault::<CellHasher>::default().hash_one(cell);
        assert_eq!(hashed, rounds.finish());
    }
}
