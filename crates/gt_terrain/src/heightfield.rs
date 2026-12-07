//! The stitched height grid and the queries on the surface it draws.
//!
//! Each cell `(x0, z0)-(x1, z1)` is two triangles, split on the diagonal from
//! `(x1, z0)` to `(x0, z1)`. A query reads the triangle under the point, so it
//! gives exactly the surface that the fine meshes draw.

use std::ops::Range;
use std::sync::Arc;

use crate::Layout;

/// The ground's heights: one sample every `Layout::cell` over the whole map.
///
/// Points are `[x, z]` in metres. A query outside the map reads the nearest point
/// on its edge, and a non-finite coordinate counts as 0. A clone is cheap: it
/// shares the samples.
#[derive(Clone, Debug)]
pub struct Heightfield {
    layout: Layout,
    /// Samples along a side of the map.
    side: usize,
    /// Row by row: sample `(ix, iz)` sits at `min_corner + [ix, iz] * cell`.
    heights: Arc<[f32]>,
    height_range: [f32; 2],
}

/// The samples that were not finite and became 0.
pub(crate) struct Repaired {
    pub count: usize,
    /// Where the first one is, row by row.
    pub first: Option<[f32; 2]>,
}

/// One triangle of a cell, as a plane over the cell's fractions `u` (along x)
/// and `v` (along z).
///
/// In `f64`, so that two triangles agree along their shared edge closely enough
/// for the ray cast not to slip between them.
pub(crate) struct Triangle {
    /// The half towards `(x1, z1)`.
    upper: bool,
    /// The plane's height at `u = v = 0`.
    base: f64,
    /// The rise across the cell along x.
    pub du: f64,
    /// The rise across the cell along z.
    pub dv: f64,
}

impl Triangle {
    pub fn height(&self, u: f64, v: f64) -> f64 {
        self.base + self.du * u + self.dv * v
    }

    /// Whether `(u, v)` is on this triangle, or within `tolerance` of it.
    pub fn covers(&self, u: f64, v: f64, tolerance: f64) -> bool {
        // The upper half is the lower one turned half round the cell's centre.
        let (u, v) = if self.upper {
            (1.0 - u, 1.0 - v)
        } else {
            (u, v)
        };
        u >= -tolerance && v >= -tolerance && u + v <= 1.0 + tolerance
    }
}

impl Heightfield {
    /// Samples `height` over the whole map on this thread, for tests and tools.
    ///
    /// The layout must pass [`Layout::validate`]. A height that is not finite
    /// becomes 0. Samples on tile edges are moved onto the straight line between
    /// their coarse neighbours, so that fine and coarse tiles meet with no
    /// crack: keep cuts and ramps off the tile edges.
    pub fn build(layout: Layout, height: &(dyn Fn([f32; 2]) -> f32 + Sync)) -> Heightfield {
        debug_assert_eq!(layout.validate(), Ok(()));
        let layout = layout.snapped();
        let samples = sample_rows(&layout, height, 0..layout.samples_per_side());
        Heightfield::from_samples(layout, samples).0
    }

    /// The snapped layout the heights were sampled on.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The height of the ground at `at`.
    pub fn height_at(&self, at: [f32; 2]) -> f32 {
        let (triangle, u, v) = self.triangle_at(at);
        triangle.height(u, v) as f32
    }

    /// The unit normal of the triangle under `at`.
    pub fn normal_at(&self, at: [f32; 2]) -> [f32; 3] {
        let (triangle, ..) = self.triangle_at(at);
        let cell = self.spacing();
        unit_normal((triangle.du / cell) as f32, (triangle.dv / cell) as f32)
    }

    /// The angle of the triangle under `at` from level, in radians.
    pub fn slope_at(&self, at: [f32; 2]) -> f32 {
        self.normal_at(at)[1].acos()
    }

    /// The lowest and highest sampled heights, including the stitched edges.
    pub fn height_range(&self) -> [f32; 2] {
        self.height_range
    }

    /// The map's min and max corners.
    pub fn bounds(&self) -> ([f32; 2], [f32; 2]) {
        let min = [-self.layout.size / 2.0; 2];
        (min, min.map(|c| -c))
    }

    /// Repairs and stitches `samples`, one for each point of the grid, row by row.
    pub(crate) fn from_samples(layout: Layout, mut samples: Vec<f32>) -> (Heightfield, Repaired) {
        debug_assert_eq!(layout.validate(), Ok(()));
        let layout = layout.snapped();
        let side = layout.samples_per_side();
        assert_eq!(samples.len(), side * side, "wrong number of samples");
        // Repair first, so that the stitch does not spread a bad value.
        let repaired = repair(&layout, &mut samples);
        stitch(&layout, &mut samples);
        let height_range = samples.iter().fold(
            [f32::INFINITY, f32::NEG_INFINITY],
            |[low, high], &height| [low.min(height), high.max(height)],
        );
        let field = Heightfield {
            layout,
            side,
            heights: samples.into(),
            height_range,
        };
        (field, repaired)
    }

    pub(crate) fn spacing(&self) -> f64 {
        f64::from(self.layout.size) / (self.side - 1) as f64
    }

    pub(crate) fn sample(&self, ix: usize, iz: usize) -> f32 {
        self.heights[iz * self.side + ix]
    }

    /// The normal at a sample, from central differences, one-sided on the border.
    pub(crate) fn vertex_normal(&self, ix: usize, iz: usize) -> [f32; 3] {
        let last = self.side - 1;
        let (x0, x1) = (ix.saturating_sub(1), (ix + 1).min(last));
        let (z0, z1) = (iz.saturating_sub(1), (iz + 1).min(last));
        let slope =
            |from: f32, to: f32, cells: usize| (to - from) / (cells as f32 * self.spacing() as f32);
        unit_normal(
            slope(self.sample(x0, iz), self.sample(x1, iz), x1 - x0),
            slope(self.sample(ix, z0), self.sample(ix, z1), z1 - z0),
        )
    }

    /// The lower (`upper == false`) or upper triangle of cell `(ix, iz)`.
    pub(crate) fn triangle(&self, ix: usize, iz: usize, upper: bool) -> Triangle {
        let corner = |dx, dz| f64::from(self.sample(ix + dx, iz + dz));
        let (b, c) = (corner(1, 0), corner(0, 1));
        let (base, du, dv) = if upper {
            let d = corner(1, 1);
            (b + c - d, d - c, d - b)
        } else {
            let a = corner(0, 0);
            (a, b - a, c - a)
        };
        Triangle {
            upper,
            base,
            du,
            dv,
        }
    }

    /// The triangle under `at` and the point's fractions in its cell.
    fn triangle_at(&self, at: [f32; 2]) -> (Triangle, f64, f64) {
        let (min, max) = self.bounds();
        let [(ix, u), (iz, v)] = [0, 1].map(|axis| {
            let coordinate = if at[axis].is_finite() { at[axis] } else { 0.0 };
            let cells = ((f64::from(coordinate.clamp(min[axis], max[axis]))
                - f64::from(min[axis]))
                / self.spacing())
            .clamp(0.0, (self.side - 1) as f64);
            // The max edge belongs to the last cell.
            let index = (cells as usize).min(self.side - 2);
            (index, cells - index as f64)
        });
        (self.triangle(ix, iz, u + v > 1.0), u, v)
    }
}

/// The heights of the sample rows `rows`, as `height` gives them.
pub(crate) fn sample_rows(
    layout: &Layout,
    height: &(dyn Fn([f32; 2]) -> f32 + Sync),
    rows: Range<usize>,
) -> Vec<f32> {
    let side = layout.samples_per_side();
    rows.flat_map(|iz| (0..side).map(move |ix| height(position(layout, ix, iz))))
        .collect()
}

/// The sample rows cut into one range per tile row, to build them in parallel.
pub(crate) fn row_chunks(layout: &Layout) -> Vec<Range<usize>> {
    let cells = layout.cells_per_tile();
    let tiles = layout.tiles_per_side() as usize;
    (0..tiles)
        .map(|tile| {
            // The last tile row also takes the map's closing row of samples.
            let closing = usize::from(tile + 1 == tiles);
            tile * cells..(tile + 1) * cells + closing
        })
        .collect()
}

fn position(layout: &Layout, ix: usize, iz: usize) -> [f32; 2] {
    [ix, iz].map(|index| layout.sample_coordinate(index))
}

fn repair(layout: &Layout, samples: &mut [f32]) -> Repaired {
    let side = layout.samples_per_side();
    let mut repaired = Repaired {
        count: 0,
        first: None,
    };
    for (index, height) in samples.iter_mut().enumerate() {
        if !height.is_finite() {
            *height = 0.0;
            repaired.count += 1;
            repaired
                .first
                .get_or_insert_with(|| position(layout, index % side, index / side));
        }
    }
    repaired
}

/// Puts every sample on a tile-edge line onto the straight segment between the
/// two coarse samples around it, which is the edge a coarse tile draws.
fn stitch(layout: &Layout, samples: &mut [f32]) {
    let side = layout.samples_per_side();
    let step = layout.coarse_step();
    for line in (0..side).step_by(layout.cells_per_tile()) {
        // The column `ix == line`, then the row `iz == line`: first index and stride.
        for (first, stride) in [(line, side), (line * side, 1)] {
            for along in 0..side {
                let past = along % step;
                if past == 0 {
                    continue;
                }
                let index = |i: usize| first + i * stride;
                let near = samples[index(along - past)];
                let far = samples[index(along - past + step)];
                samples[index(along)] = near + (far - near) * (past as f32 / step as f32);
            }
        }
    }
}

/// The unit normal of ground that rises by `dx` per metre along x and `dz` along z.
fn unit_normal(dx: f32, dz: f32) -> [f32; 3] {
    let length = (dx * dx + 1.0 + dz * dz).sqrt();
    [-dx / length, 1.0 / length, -dz / length]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;

    #[test]
    fn a_plane_is_exact_everywhere() {
        let f = Heightfield::build(small(), &plane);
        for p in pseudo_random_points(1000, small()) {
            assert!((f.height_at(p) - plane(p)).abs() < 1e-4, "{p:?}");
            assert!(close3(f.normal_at(p), normalize([-0.5, 1.0, 0.25]), 1e-5));
            let slope = (1.0 / (1.0f32 + 0.25 + 0.0625).sqrt()).acos();
            assert!((f.slope_at(p) - slope).abs() < 1e-5);
        }
        assert_eq!(f.bounds(), ([-128.0, -128.0], [128.0, 128.0]));
        assert_eq!(f.layout(), &small());
    }

    #[test]
    fn row_split_builds_equal_the_serial_build() {
        let l = small();
        let rows = row_chunks(&l);
        assert_eq!(rows.len(), l.tiles_per_side() as usize);
        assert_eq!(rows.first().unwrap().start, 0);
        assert_eq!(rows.last().unwrap().end, l.samples_per_side());
        assert!(rows.windows(2).all(|w| w[0].end == w[1].start));
        let split: Vec<f32> = rows
            .into_iter()
            .flat_map(|r| sample_rows(&l, &bumpy, r))
            .collect();
        assert_eq!(split, sample_rows(&l, &bumpy, 0..l.samples_per_side()));
    }

    #[test]
    fn non_finite_samples_become_zero_and_are_counted() {
        let h = |p: [f32; 2]| {
            if p == [-126.0, -126.0] {
                f32::NAN
            } else if p == [-120.0, -126.0] {
                f32::INFINITY
            } else {
                1.0
            }
        };
        let (f, repaired) = Heightfield::from_samples(small(), sample_rows(&small(), &h, 0..129));
        assert_eq!(
            (repaired.count, repaired.first),
            (2, Some([-126.0, -126.0]))
        );
        assert_eq!((f.sample(1, 1), f.sample(4, 1)), (0.0, 0.0));
    }

    #[test]
    #[should_panic(expected = "samples")]
    fn a_wrong_number_of_samples_panics() {
        Heightfield::from_samples(small(), vec![0.0; 129]);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "Layout.size")]
    fn an_invalid_layout_panics_with_its_error() {
        let empty = Layout {
            size: 0.0,
            ..Layout::default()
        };
        Heightfield::from_samples(empty, vec![0.0]);
    }

    #[test]
    fn tile_edges_lie_on_coarse_segments() {
        let l = small();
        let f = Heightfield::build(l, &bumpy);
        let side = l.samples_per_side();
        let on_edge = |i: usize| i.is_multiple_of(64);
        for line in (0..side).filter(|&i| on_edge(i)) {
            for i in (0..side).filter(|i| !i.is_multiple_of(4)) {
                let start = i - i % 4;
                let t = (i % 4) as f32 / 4.0;
                let blend = |a: f32, b: f32| a + (b - a) * t;
                let along_z = blend(f.sample(line, start), f.sample(line, start + 4));
                assert!((f.sample(line, i) - along_z).abs() < 1e-5, "{line} {i}");
                let along_x = blend(f.sample(start, line), f.sample(start + 4, line));
                assert!((f.sample(i, line) - along_x).abs() < 1e-5, "{i} {line}");
            }
        }
        for iz in (0..side).filter(|&i| !on_edge(i)) {
            for ix in (0..side).filter(|&i| !on_edge(i)) {
                let at = [-128.0 + ix as f32 * 2.0, -128.0 + iz as f32 * 2.0];
                assert_eq!(f.sample(ix, iz), bumpy(at), "{ix} {iz}");
            }
        }
    }

    #[test]
    fn the_diagonal_runs_from_x1_z0_to_x0_z1() {
        let l = Layout {
            size: 8.0,
            tile: 8.0,
            coarse_cell: 8.0,
            cell: 2.0,
        };
        let mut s = vec![0.0; 25];
        s[2 * 5 + 2] = 4.0; // d of the cell ix 1..2, iz 1..2 (off the tile edges)
        let (f, _) = Heightfield::from_samples(l, s);
        // u = v = 0.25: the flat triangle a, b, c
        assert_eq!(f.height_at([-4.0 + 2.5, -4.0 + 2.5]), 0.0);
        // u = v = 0.75
        assert!((f.height_at([-4.0 + 3.5, -4.0 + 3.5]) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn queries_on_the_max_edge_and_corners() {
        let f = Heightfield::build(small(), &plane);
        for p in [
            [128.0, 128.0],
            [-128.0, 128.0],
            [128.0, -128.0],
            [128.0, 0.0],
            [0.0, 128.0],
        ] {
            assert!((f.height_at(p) - plane(p)).abs() < 1e-4, "{p:?}");
            assert!(f.normal_at(p)[1] > 0.0);
        }
    }

    #[test]
    fn outside_and_non_finite_points_clamp() {
        let f = Heightfield::build(small(), &plane);
        assert_eq!(f.height_at([1000.0, 5.0]), f.height_at([128.0, 5.0]));
        assert_eq!(f.height_at([f32::NAN, 5.0]), f.height_at([0.0, 5.0]));
        assert_eq!(
            f.height_at([f32::INFINITY, f32::NEG_INFINITY]),
            f.height_at([0.0, 0.0])
        );
        assert!(f.slope_at([f32::NAN, f32::NAN]).is_finite());
    }

    #[test]
    fn vertex_normals_match_the_plane_to_the_border() {
        let f = Heightfield::build(small(), &plane);
        for (ix, iz) in [(0, 0), (128, 128), (64, 3)] {
            let normal = f.vertex_normal(ix, iz);
            assert!(close3(normal, normalize([-0.5, 1.0, 0.25]), 1e-5));
        }
    }
}
