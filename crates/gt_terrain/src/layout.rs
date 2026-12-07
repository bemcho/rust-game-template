//! The map's size and how it is cut into tiles and cells.

/// Fine meshes use 16-bit indices.
const MAX_TILE_VERTICES: f64 = 65536.0;
/// How far a ratio of two lengths may be from a whole number.
const WHOLE_TOLERANCE: f32 = 1e-3;

/// The measures of a square map centred on the origin of the ground plane, in metres.
///
/// The map is cut into square tiles, indexed from the min corner. Each tile is a
/// grid of cells: fine ones, and coarse ones for its far-away mesh.
///
/// The accessors expect a layout that passes [`Layout::validate`]. Terrain
/// construction snaps accepted lengths to whole counts of fine cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The length of a side of the map.
    pub size: f32,
    /// The length of a side of a tile.
    pub tile: f32,
    /// The spacing of a coarse mesh.
    pub coarse_cell: f32,
    /// The spacing of a fine mesh and of the height samples.
    pub cell: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            size: 4096.0,
            tile: 128.0,
            coarse_cell: 8.0,
            cell: 2.0,
        }
    }
}

impl Layout {
    /// Checks that the lengths are positive, that each divides the next one up and
    /// that a fine tile fits 16-bit indices. The error names the field and value.
    pub fn validate(&self) -> Result<(), String> {
        let lengths = [
            ("size", self.size),
            ("tile", self.tile),
            ("coarse_cell", self.coarse_cell),
            ("cell", self.cell),
        ];
        for (name, value) in lengths {
            if !(value.is_finite() && value > 0.0) {
                return Err(format!(
                    "Layout.{name} must be a positive number, not {value}"
                ));
            }
        }
        whole_multiple(("tile", self.tile), ("coarse_cell", self.coarse_cell))?;
        whole_multiple(("coarse_cell", self.coarse_cell), ("cell", self.cell))?;
        whole_multiple(("size", self.size), ("tile", self.tile))?;

        // In f64, so that an absurd ratio is reported rather than overflowing.
        let cells = f64::from(self.tile_ratio()) * f64::from(self.coarse_ratio());
        let vertices = (cells + 1.0).powi(2);
        if vertices > MAX_TILE_VERTICES {
            return Err(format!(
                "Layout.tile {} over Layout.cell {} gives {vertices} vertices in a fine tile, more than {MAX_TILE_VERTICES}",
                self.tile, self.cell
            ));
        }
        Ok(())
    }

    /// The canonical dimensions of an accepted layout. Keep the fine cell
    /// spacing, round the three ratios once, and rebuild lengths from them.
    pub(crate) fn snapped(&self) -> Self {
        let tile = self.cells_per_tile() as f32 * self.cell;
        Self {
            size: self.tiles_per_side() as f32 * tile,
            tile,
            coarse_cell: self.coarse_step() as f32 * self.cell,
            cell: self.cell,
        }
    }

    /// Height samples along a side of the map, both edges included.
    pub fn samples_per_side(&self) -> usize {
        self.tiles_per_side() as usize * self.cells_per_tile() + 1
    }

    /// Tiles along a side of the map.
    pub fn tiles_per_side(&self) -> u32 {
        (self.size / self.tile).round() as u32
    }

    /// Fine cells along a side of a tile.
    pub fn cells_per_tile(&self) -> usize {
        self.tile_ratio() as usize * self.coarse_step()
    }

    /// Fine cells along a side of a coarse cell.
    pub fn coarse_step(&self) -> usize {
        self.coarse_ratio() as usize
    }

    /// The corner of the map with the smallest x and z.
    pub fn min_corner(&self) -> [f32; 2] {
        [-self.snapped().size / 2.0; 2]
    }

    /// The corner of `tile` with the smallest x and z.
    pub fn tile_min(&self, tile: [u32; 2]) -> [f32; 2] {
        let layout = self.snapped();
        tile.map(|index| layout.sample_coordinate(index as usize * layout.cells_per_tile()))
    }

    /// Spacing on the snapped grid, using the rounded map length as the
    /// authority even for non-binary cell sizes such as 0.1 m.
    pub(crate) fn spacing(&self) -> f64 {
        f64::from(self.size) / (self.samples_per_side() - 1) as f64
    }

    /// A world coordinate on the snapped grid, including both map edges.
    pub(crate) fn sample_coordinate(&self, index: usize) -> f32 {
        (index as f64 * self.spacing() - f64::from(self.size) / 2.0) as f32
    }

    /// Coarse cells along a side of a tile.
    fn tile_ratio(&self) -> f32 {
        (self.tile / self.coarse_cell).round()
    }

    fn coarse_ratio(&self) -> f32 {
        (self.coarse_cell / self.cell).round()
    }
}

/// Checks that `whole` is one or more times `part`.
fn whole_multiple(whole: (&str, f32), part: (&str, f32)) -> Result<(), String> {
    let ratio = whole.1 / part.1;
    if ratio.round() >= 1.0 && (ratio - ratio.round()).abs() <= WHOLE_TOLERANCE {
        return Ok(());
    }
    Err(format!(
        "Layout.{} {} is not a multiple of Layout.{} {}",
        whole.0, whole.1, part.0, part.1
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_valid_and_sized() {
        let l = Layout::default();
        assert_eq!(l.validate(), Ok(()));
        assert_eq!(
            (
                l.samples_per_side(),
                l.tiles_per_side(),
                l.cells_per_tile(),
                l.coarse_step()
            ),
            (2049, 32, 64, 4)
        );
        assert_eq!(l.min_corner(), [-2048.0, -2048.0]);
        assert_eq!(l.tile_min([1, 2]), [-1920.0, -1792.0]);
    }

    #[test]
    fn bad_layouts_name_the_field() {
        let bad = |l: Layout, needle: &str| {
            assert!(l.validate().unwrap_err().contains(needle), "{needle}")
        };
        let d = Layout::default();
        bad(Layout { size: 0.0, ..d }, "Layout.size");
        bad(
            Layout {
                cell: f32::NAN,
                ..d
            },
            "cell",
        );
        bad(Layout { tile: -128.0, ..d }, "tile");
        bad(Layout { tile: 100.0, ..d }, "Layout.tile"); // 100 is not a multiple of 8
        bad(Layout { cell: 3.0, ..d }, "multiple of Layout.cell"); // only 8 / 3 is bad
        bad(Layout { size: 4000.0, ..d }, "size"); // not a multiple of 128
        bad(Layout { tile: 512.0, ..d }, "65536"); // 257 x 257 vertices in a fine tile
        bad(Layout { tile: 512.0, ..d }, "Layout.tile");
    }

    #[test]
    fn a_ratio_may_be_off_by_rounding_but_not_zero() {
        let d = Layout::default();
        let nearly = Layout {
            coarse_cell: 0.3,
            cell: 0.1,
            tile: 19.2,
            size: 57.6,
        };
        assert_eq!(nearly.validate(), Ok(()));
        assert_eq!((nearly.coarse_step(), nearly.tiles_per_side()), (3, 3));
        // A ratio near zero is within tolerance of a whole number, but is no multiple.
        let tiny = Layout { size: 0.01, ..d };
        assert!(tiny.validate().unwrap_err().contains("size"));
    }

    #[test]
    fn a_one_tile_map_is_valid() {
        let l = Layout {
            size: 128.0,
            ..Layout::default()
        };
        assert_eq!((l.validate(), l.tiles_per_side()), (Ok(()), 1));
    }
}
