//! A value per cell, in tiles that exist only once something is written to them.

use crate::grid::{TILE, TILE_CELLS, within_tile};

/// The index entry of a tile that does not exist.
const NONE: u32 = u32::MAX;

/// One `T` for each cell of a square map; cells nothing was written to read as `empty`.
pub(crate) struct TileMap<T: Copy> {
    per_side: i32,
    empty: T,
    /// Where each tile of the map, row by row, is in `tiles`: no hashing.
    index: Vec<u32>,
    tiles: Vec<Box<[T; TILE_CELLS]>>,
}

impl<T: Copy> TileMap<T> {
    pub(crate) fn new(tiles_per_side: i32, empty: T) -> Self {
        let per_side = tiles_per_side as usize;
        TileMap {
            per_side: tiles_per_side,
            empty,
            index: vec![NONE; per_side * per_side],
            tiles: Vec::new(),
        }
    }

    pub(crate) fn get(&self, c: [i32; 2]) -> T {
        self.tile(tile_of(c))
            .map_or(self.empty, |tile| self.tiles[tile][within_tile(c)])
    }

    /// # Panics
    ///
    /// If the cell is outside the map's tiles.
    pub(crate) fn set(&mut self, c: [i32; 2], value: T) {
        let tile = self.allocate(tile_of(c));
        self.tiles[tile][within_tile(c)] = value;
    }

    /// Makes the tile exist, filled with `empty` if it is new, and says where it is.
    ///
    /// # Panics
    ///
    /// If the tile is outside the map.
    pub(crate) fn allocate(&mut self, tile: [i32; 2]) -> usize {
        let at = self.index_of(tile).expect("a tile of the map");
        if self.index[at] == NONE {
            self.index[at] = self.tiles.len() as u32;
            self.tiles.push(Box::new([self.empty; TILE_CELLS]));
        }
        self.index[at] as usize
    }

    pub(crate) fn has_tile(&self, tile: [i32; 2]) -> bool {
        self.tile(tile).is_some()
    }

    /// The tiles that exist, row by row.
    pub(crate) fn tiles(&self) -> impl Iterator<Item = [i32; 2]> {
        let per_side = self.per_side;
        (0..)
            .zip(&self.index)
            .filter(|&(_, &tile)| tile != NONE)
            .map(move |(at, _)| [at % per_side, at / per_side])
    }

    /// The memory the index and the tiles take.
    pub(crate) fn bytes(&self) -> usize {
        size_of_val(self.index.as_slice()) + self.tiles.len() * size_of::<[T; TILE_CELLS]>()
    }

    fn index_of(&self, tile: [i32; 2]) -> Option<usize> {
        let on_map = tile.iter().all(|v| (0..self.per_side).contains(v));
        on_map.then(|| (tile[1] * self.per_side + tile[0]) as usize)
    }

    fn tile(&self, tile: [i32; 2]) -> Option<usize> {
        let slot = self.index[self.index_of(tile)?];
        (slot != NONE).then_some(slot as usize)
    }
}

/// The tile a cell lies in.
pub(crate) fn tile_of(c: [i32; 2]) -> [i32; 2] {
    c.map(|v| v.div_euclid(TILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unset_cell_reads_empty_and_costs_no_tile() {
        let map = TileMap::new(4, u32::MAX);
        let index_only = map.bytes();
        assert_eq!(index_only, 16 * size_of::<u32>());
        for c in [[0, 0], [127, 127], [-1, 5], [5, -1], [128, 5], [5, 128]] {
            assert_eq!(map.get(c), u32::MAX, "cell {c:?}");
        }
        assert!(!map.has_tile([0, 0]));
        assert!(!map.has_tile([-1, 0]));
        assert_eq!(map.tiles().count(), 0);
        assert_eq!(map.bytes(), index_only);
    }

    #[test]
    fn set_allocates_one_tile_of_1024_cells() {
        let mut map = TileMap::new(4, 0_u16);
        let before = map.bytes();
        map.set([33, 70], 7);
        assert_eq!(map.bytes() - before, 1024 * size_of::<u16>());
        assert!(map.has_tile([1, 2]));
        assert_eq!(map.get([33, 70]), 7);
        assert_eq!(map.get([32, 70]), 0);
        // A second cell of the same tile, and allocating it again, cost nothing.
        map.set([63, 95], 9);
        map.allocate([1, 2]);
        assert_eq!(map.bytes() - before, 1024 * size_of::<u16>());
        assert_eq!(map.get([33, 70]), 7);
        assert_eq!(map.get([63, 95]), 9);
    }

    #[test]
    fn tiles_lists_allocated_tiles_in_index_order() {
        let mut map = TileMap::new(4, 0_u8);
        for tile in [[3, 2], [0, 3], [1, 0], [2, 2]] {
            map.allocate(tile);
        }
        let tiles: Vec<[i32; 2]> = map.tiles().collect();
        assert_eq!(tiles, [[1, 0], [2, 2], [3, 2], [0, 3]]);
    }
}
