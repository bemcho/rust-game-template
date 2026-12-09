//! Open ground: the ground of a world drawn from a live height function, with fine tiles
//! near the middle and coarser rings out to the horizon, nothing sampled up front. The
//! game passes its height function, a pure function of the world `[x, z]` in metres, to
//! each call. It shares no code with [`Heightfield`](crate::Heightfield), the frozen grid
//! of a big map, and the two can differ in the last bit on the same function: a game uses
//! one.

use crate::flat::{chebyshev, clamp_index, length2, lerp};

/// How far a ratio of two lengths may be from a whole number.
const WHOLE_TOLERANCE: f32 = 1e-3;

/// How open ground is cut. Lengths in metres; the lattices are anchored at the origin.
///
/// Fine tiles cover `±fine_reach()` along x and z. Every tile line (a multiple of `tile`)
/// is drawn as the straight segment between the vertices of the coarser ring beside it,
/// so that a fine tile meets a coarse one with no crack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rings {
    /// The side of a tile; fine and coarse tiles meet on its multiples.
    pub tile: f32,
    /// Fine cells along a tile's side: the fine spacing is `tile / cells`.
    pub cells: usize,
    /// The fine lattice reaches this many tiles from the origin along x and z.
    pub fine_tiles: i32,
    /// The spacing of the ring round the fine tiles.
    pub coarse: f32,
    /// The spacing of the far ring, from `far_from` out.
    pub far: f32,
    /// Where the far ring starts: the larger of |x| and |z|.
    pub far_from: f32,
}

impl Rings {
    /// Checks that the lengths are positive and finite, `cells` and `fine_tiles` at least 1,
    /// `coarse` a whole number of fine cells and `tile` a whole number of `coarse` and of
    /// `far` cells. The error names the field and its value ("Rings.cells ...").
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("tile", self.tile),
            ("coarse", self.coarse),
            ("far", self.far),
            ("far_from", self.far_from),
        ] {
            if !(value.is_finite() && value > 0.0) {
                return Err(format!(
                    "Rings.{name} must be a positive number, not {value}"
                ));
            }
        }
        if self.cells < 1 {
            return Err(format!(
                "Rings.cells must be at least 1, not {}",
                self.cells
            ));
        }
        if self.fine_tiles < 1 {
            return Err(format!(
                "Rings.fine_tiles must be at least 1, not {}",
                self.fine_tiles
            ));
        }
        whole_multiple(("coarse", self.coarse), ("fine", self.fine()))?;
        whole_multiple(("tile", self.tile), ("coarse", self.coarse))?;
        whole_multiple(("tile", self.tile), ("far", self.far))
    }

    /// The fine spacing, `tile / cells`.
    pub fn fine(&self) -> f32 {
        self.tile / self.cells as f32
    }

    /// How far the fine tiles reach from the origin along x and z.
    pub fn fine_reach(&self) -> f32 {
        self.fine_tiles as f32 * self.tile
    }

    /// For a vertex on a tile line but off the coarser lattice: the two coarse vertices
    /// around it and how far along it lies (0..1). The far spacing applies where the
    /// larger of |x| and |z| is at least `far_from`.
    pub fn stitch(&self, at: [f32; 2]) -> Option<([f32; 2], [f32; 2], f32)> {
        let (axis, coordinate) = if at[0] % self.tile == 0.0 {
            ([0.0, 1.0], at[1])
        } else if at[1] % self.tile == 0.0 {
            ([1.0, 0.0], at[0])
        } else {
            return None;
        };
        let step = if chebyshev(at) >= self.far_from {
            self.far
        } else {
            self.coarse
        };
        let offset = coordinate.rem_euclid(step);
        if offset == 0.0 {
            return None;
        }
        let a = [at[0] - axis[0] * offset, at[1] - axis[1] * offset];
        Some((
            a,
            [a[0] + axis[0] * step, a[1] + axis[1] * step],
            offset / step,
        ))
    }

    /// The drawn height of a lattice vertex whose own sample is `sampled`: the sample, or
    /// on a tile line the coarse segment's height there.
    pub fn vertex_height(
        &self,
        at: [f32; 2],
        sampled: f32,
        height: impl Fn([f32; 2]) -> f32,
    ) -> f32 {
        self.stitch(at)
            .map_or(sampled, |(a, b, t)| lerp(height(a), height(b), t))
    }

    /// The height of the drawn triangles at `at`: on the fine lattice within the fine
    /// reach, else on the coarse one, or on the far one where the larger of |x| and |z|
    /// is more than `far_from`. Each cell is split from `(x1, z0)` to `(x0, z1)`.
    pub fn surface_height(&self, at: [f32; 2], height: impl Fn([f32; 2]) -> f32) -> f32 {
        if chebyshev(at) > self.fine_reach() {
            self.scenic_height(at, &height)
        } else {
            self.lattice_height(at, self.fine(), &height)
        }
    }

    /// The fine vertices over `low..high`, sampled now without touching any cache; `None`
    /// if either corner is past the fine reach.
    pub fn sampled_patch(
        &self,
        low: [f32; 2],
        high: [f32; 2],
        height: impl Fn([f32; 2]) -> f32,
    ) -> Option<GroundPatch> {
        let reach = self.fine_reach();
        (chebyshev(low) <= reach && chebyshev(high) <= reach).then(|| {
            GroundPatch::gather(low, high, self.fine(), |vertex| {
                self.sample_vertex(vertex, &height)
            })
        })
    }

    /// The height of the drawn triangles past the fine tiles: on the coarse lattice, or
    /// the far one where the larger of |x| and |z| is more than `far_from`.
    fn scenic_height(&self, at: [f32; 2], height: &impl Fn([f32; 2]) -> f32) -> f32 {
        let spacing = if chebyshev(at) > self.far_from {
            self.far
        } else {
            self.coarse
        };
        self.lattice_height(at, spacing, height)
    }

    /// The height of `spacing`'s lattice at `at`, each vertex drawn as `vertex_height`.
    pub(crate) fn lattice_height(
        &self,
        at: [f32; 2],
        spacing: f32,
        height: &impl Fn([f32; 2]) -> f32,
    ) -> f32 {
        let grid = [at[0] / spacing, at[1] / spacing];
        let cell = [grid[0].floor() * spacing, grid[1].floor() * spacing];
        let uv = [grid[0] - grid[0].floor(), grid[1] - grid[1].floor()];
        let x = cell[0] + spacing;
        let z = cell[1] + spacing;
        let b = self.vertex_height([x, cell[1]], height([x, cell[1]]), height);
        let c = self.vertex_height([cell[0], z], height([cell[0], z]), height);
        if uv[0] + uv[1] <= 1.0 {
            let a = self.vertex_height(cell, height(cell), height);
            a + (b - a) * uv[0] + (c - a) * uv[1]
        } else {
            let d = self.vertex_height([x, z], height([x, z]), height);
            d + (c - d) * (1.0 - uv[0]) + (b - d) * (1.0 - uv[1])
        }
    }

    /// The drawn height at lattice vertex `vertex` (`fine()` apart), sampled now.
    pub(crate) fn sample_vertex(&self, vertex: [i32; 2], height: &impl Fn([f32; 2]) -> f32) -> f32 {
        let fine = self.fine();
        let at = [vertex[0] as f32 * fine, vertex[1] as f32 * fine];
        self.vertex_height(at, height(at), height)
    }
}

/// The fine vertices over a box, sampled once, for many queries of the drawn ground there.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundPatch {
    origin: [i32; 2],
    size: [i32; 2],
    spacing: f32,
    heights: Vec<f32>,
}

impl GroundPatch {
    /// The drawn height at `at`, inside the patch's box (where `covers` holds it equals
    /// `Rings::surface_height`); outside, the nearest edge square's plane.
    pub fn height_at(&self, at: [f32; 2]) -> f32 {
        let grid = [
            at[0] / self.spacing - self.origin[0] as f32,
            at[1] / self.spacing - self.origin[1] as f32,
        ];
        let square = [
            clamp_index(grid[0].floor() as i32, 0, self.size[0] - 2),
            clamp_index(grid[1].floor() as i32, 0, self.size[1] - 2),
        ];
        let uv = [grid[0] - square[0] as f32, grid[1] - square[1] as f32];
        let height = |dx: i32, dz: i32| {
            let vertex = [square[0] + dx, square[1] + dz];
            self.heights[(vertex[1] * self.size[0] + vertex[0]) as usize]
        };
        let (b, c) = (height(1, 0), height(0, 1));
        if uv[0] + uv[1] <= 1.0 {
            let a = height(0, 0);
            a + (b - a) * uv[0] + (c - a) * uv[1]
        } else {
            let d = height(1, 1);
            d + (c - d) * (1.0 - uv[0]) + (b - d) * (1.0 - uv[1])
        }
    }

    /// The slope (rise over run) of the drawn triangle under `at`, clamped into the patch.
    pub fn grade_at(&self, at: [f32; 2]) -> f32 {
        let grid = [
            at[0] / self.spacing - self.origin[0] as f32,
            at[1] / self.spacing - self.origin[1] as f32,
        ];
        let square = [
            clamp_index(grid[0].floor() as i32, 0, self.size[0] - 2),
            clamp_index(grid[1].floor() as i32, 0, self.size[1] - 2),
        ];
        let uv = [grid[0] - square[0] as f32, grid[1] - square[1] as f32];
        self.grade(square, uv[0] + uv[1] > 1.0)
    }

    /// Whether `at` lies on the patch's triangles.
    pub fn covers(&self, at: [f32; 2]) -> bool {
        let square = [
            (at[0] / self.spacing).floor() as i32 - self.origin[0],
            (at[1] / self.spacing).floor() as i32 - self.origin[1],
        ];
        square[0] >= 0
            && square[1] >= 0
            && square[0] <= self.size[0] - 2
            && square[1] <= self.size[1] - 2
    }

    /// The triangles steeper than `max_grade` that share an edge with a gentler one, by
    /// their corners: every point within some reach of steep ground is within that reach
    /// of a rim.
    pub fn steep_rims(&self, max_grade: f32) -> Vec<[[f32; 2]; 3]> {
        let squares = [self.size[0] - 1, self.size[1] - 1];
        let inside = |square: [i32; 2]| {
            square[0] >= 0 && square[1] >= 0 && square[0] < squares[0] && square[1] < squares[1]
        };
        let gentle =
            |square: [i32; 2], upper| inside(square) && self.grade(square, upper) <= max_grade;
        let mut rims = Vec::new();
        for z in 0..squares[1] {
            for x in 0..squares[0] {
                let square = [x, z];
                let corner = |dx, dz| {
                    [
                        (self.origin[0] + square[0] + dx) as f32 * self.spacing,
                        (self.origin[1] + square[1] + dz) as f32 * self.spacing,
                    ]
                };
                // A lower triangle borders the upper ones of its own, the
                // previous and the lower square; an upper one the lower ones
                // of its own, the next and the upper square.
                if !gentle(square, false)
                    && (gentle(square, true)
                        || gentle([square[0] - 1, square[1]], true)
                        || gentle([square[0], square[1] - 1], true))
                {
                    rims.push([corner(0, 0), corner(1, 0), corner(0, 1)]);
                }
                if !gentle(square, true)
                    && (gentle(square, false)
                        || gentle([square[0] + 1, square[1]], false)
                        || gentle([square[0], square[1] + 1], false))
                {
                    rims.push([corner(1, 1), corner(0, 1), corner(1, 0)]);
                }
            }
        }
        rims
    }

    /// The slope of one of a lattice square's two triangles (as in `Rings::lattice_height`):
    /// the lower one at its corner (0, 0), or the upper.
    fn grade(&self, square: [i32; 2], upper: bool) -> f32 {
        let height = |dx: i32, dz: i32| {
            let vertex = [square[0] + dx, square[1] + dz];
            self.heights[(vertex[1] * self.size[0] + vertex[0]) as usize]
        };
        let rise = if upper {
            [height(1, 1) - height(0, 1), height(1, 1) - height(1, 0)]
        } else {
            [height(1, 0) - height(0, 0), height(0, 1) - height(0, 0)]
        };
        length2(rise) / self.spacing
    }

    /// The vertices of `spacing`'s lattice over `low..high`, `height` sampled at each.
    pub(crate) fn gather(
        low: [f32; 2],
        high: [f32; 2],
        spacing: f32,
        height: impl Fn([i32; 2]) -> f32,
    ) -> Self {
        let origin = [
            (low[0] / spacing).floor() as i32,
            (low[1] / spacing).floor() as i32,
        ];
        let size = [
            (high[0] / spacing).floor() as i32 + 2 - origin[0],
            (high[1] / spacing).floor() as i32 + 2 - origin[1],
        ];
        let heights = (0..size[1])
            .flat_map(|z| (0..size[0]).map(move |x| [origin[0] + x, origin[1] + z]))
            .map(height)
            .collect();
        Self {
            origin,
            size,
            spacing,
            heights,
        }
    }
}

/// Checks that `whole` is one or more times `part`.
fn whole_multiple(whole: (&str, f32), part: (&str, f32)) -> Result<(), String> {
    let ratio = whole.1 / part.1;
    if ratio.round() >= 1.0 && (ratio - ratio.round()).abs() <= WHOLE_TOLERANCE {
        return Ok(());
    }
    Err(format!(
        "Rings.{} {} is not a multiple of Rings.{} {}",
        whole.0, whole.1, part.0, part.1
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Layout;
    use crate::testing::{bumpy, plane, pseudo_random_points};

    /// Fine 2 m, a coarse ring at 4 m, a far ring at 8 m from 48 m out; the fine tiles
    /// reach 32 m.
    const RINGS: Rings = Rings {
        tile: 16.0,
        cells: 8,
        fine_tiles: 2,
        coarse: 4.0,
        far: 8.0,
        far_from: 48.0,
    };

    #[test]
    fn bad_rings_name_the_field() {
        let bad = |rings: Rings, field: &str| {
            assert!(rings.validate().unwrap_err().contains(field), "{field}");
        };
        bad(Rings { cells: 0, ..RINGS }, "Rings.cells");
        bad(
            Rings {
                tile: f32::NAN,
                ..RINGS
            },
            "Rings.tile",
        );
        bad(
            Rings {
                coarse: 3.0,
                ..RINGS
            },
            "Rings.coarse",
        );
        bad(Rings { far: 12.0, ..RINGS }, "Rings.far");
        assert_eq!(RINGS.validate(), Ok(()));
    }

    #[test]
    fn tile_lines_follow_the_coarse_segment() {
        assert_eq!(
            RINGS.stitch([16.0, 3.0]),
            Some(([16.0, 0.0], [16.0, 4.0], 0.75))
        );
        assert_eq!(
            RINGS.stitch([3.0, 16.0]),
            Some(([0.0, 16.0], [4.0, 16.0], 0.75))
        );
        assert_eq!(RINGS.stitch([16.0, 4.0]), None);
        assert_eq!(RINGS.stitch([3.0, 5.0]), None);
        assert_eq!(
            RINGS.stitch([-16.0, -3.0]),
            Some(([-16.0, -4.0], [-16.0, 0.0], 0.25))
        );
        // The stitch takes the far step from `far_from` on, the surface only past it.
        assert_eq!(
            RINGS.stitch([48.0, 3.0]),
            Some(([48.0, 0.0], [48.0, 8.0], 0.375))
        );

        let (ha, hb) = (bumpy([16.0, 0.0]), bumpy([16.0, 4.0]));
        let stitched = RINGS.vertex_height([16.0, 3.0], 99.0, bumpy);
        assert_eq!(stitched.to_bits(), (ha + (hb - ha) * 0.75).to_bits());
        assert_eq!(RINGS.vertex_height([3.0, 5.0], 99.0, bumpy), 99.0);
    }

    #[test]
    fn a_plane_is_drawn_as_itself_in_every_ring() {
        let bounded = Layout {
            size: 240.0,
            ..Layout::default()
        };
        for at in pseudo_random_points(1_000, bounded) {
            let drawn = RINGS.surface_height(at, plane);
            assert!((drawn - plane(at)).abs() < 1e-3, "{drawn} at {at:?}");
        }
    }

    #[test]
    fn the_far_lattice_starts_past_far_from() {
        for (at, spacing) in [
            ([48.0, 1.3], 4.0),
            ([48.01, 1.3], 8.0),
            ([31.9, 1.3], 2.0),
            ([32.1, 1.3], 4.0),
        ] {
            let height = RINGS.lattice_height(at, spacing, &bumpy);
            let drawn = RINGS.surface_height(at, bumpy);
            assert_eq!(drawn.to_bits(), height.to_bits(), "at {at:?}");
        }
    }

    #[test]
    fn a_sampled_patch_reads_the_surface() {
        // One centre inside a tile and one on two tile lines.
        for centre in [[-12.5, 7.5], [16.0, -16.0]] {
            let low = [centre[0] - 2.0, centre[1] - 2.0];
            let patch = RINGS
                .sampled_patch(low, [centre[0] + 2.0, centre[1] + 2.0], bumpy)
                .expect("inside the fine reach");
            for x in 0..=16 {
                for z in 0..=16 {
                    let at = [low[0] + x as f32 * 0.25, low[1] + z as f32 * 0.25];
                    assert_eq!(
                        patch.height_at(at).to_bits(),
                        RINGS.surface_height(at, bumpy).to_bits(),
                        "at {at:?}"
                    );
                }
            }
        }
        assert!(
            RINGS
                .sampled_patch([33.0, 33.0], [33.0, 33.0], bumpy)
                .is_none()
        );
    }

    #[test]
    fn a_patch_gives_the_surface_where_it_covers() {
        let (low, high) = ([-20.3, 1.7], [11.2, 25.9]);
        let patch = RINGS
            .sampled_patch(low, high, bumpy)
            .expect("inside the fine reach");
        let span = [high[0] - low[0] + 6.0, high[1] - low[1] + 6.0];
        let mut covered = 0;
        for i in 0..=200 {
            for j in 0..=200 {
                let at = [
                    low[0] - 3.0 + (i as f32 * span[0]) / 200.0,
                    low[1] - 3.0 + (j as f32 * span[1]) / 200.0,
                ];
                if patch.covers(at) {
                    covered += 1;
                    assert_eq!(
                        patch.height_at(at).to_bits(),
                        RINGS.surface_height(at, bumpy).to_bits(),
                        "at {at:?}"
                    );
                } else {
                    assert!(
                        at[0] < low[0] || at[1] < low[1] || at[0] >= high[0] || at[1] >= high[1],
                        "{at:?} is in the box"
                    );
                }
            }
        }
        assert!(covered > 30_000, "{covered} points covered");
    }

    #[test]
    fn a_cliff_has_its_rims_on_its_foot() {
        // Independent of z, so the stitched columns x = 0 and x = 16 keep their heights.
        let cliff = |p: [f32; 2]| 3.0 * (p[0] - 10.0).max(0.0);
        let patch = RINGS
            .sampled_patch([0.0, 2.0], [14.0, 10.0], cliff)
            .expect("inside the fine reach");
        assert_eq!(patch.grade_at([11.0, 3.0]), 3.0);
        assert_eq!(patch.grade_at([5.0, 3.0]), 0.0);
        // Only the lower triangles of the column at x = 10 border a gentle one.
        let rims: Vec<[[f32; 2]; 3]> = [2.0, 4.0, 6.0, 8.0, 10.0]
            .map(|z| [[10.0, z], [12.0, z], [10.0, z + 2.0]])
            .to_vec();
        assert_eq!(patch.steep_rims(1.0), rims);
        assert!(patch.steep_rims(5.0).is_empty());
    }
}
