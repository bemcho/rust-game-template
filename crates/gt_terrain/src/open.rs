//! Open ground: the ground of a world drawn from a live height function, with fine tiles
//! near the middle and coarser rings out to the horizon, nothing sampled up front. The
//! game passes its height function, a pure function of the world `[x, z]` in metres, to
//! each call. It shares no code with [`Heightfield`](crate::Heightfield), the frozen grid
//! of a big map, and the two can differ in the last bit on the same function: a game uses
//! one.

use std::sync::{Arc, OnceLock};

use crate::flat::{chebyshev, clamp_index, length2, lerp, normalize3};

/// How open ground is cut. Lengths in metres; the lattices are anchored at the origin.
///
/// Fine tiles cover `±fine_reach()` along x and z. Every tile line (a multiple of `tile`)
/// is drawn as the straight segment between the vertices of the coarser ring beside it,
/// so that a fine tile meets a coarse one with no crack.
///
/// That rule matches a vertex of one ring to another's by its position, compared exactly in
/// `f32` (`at % tile == 0.0`, a whole `coarse` step), so every length must be a binary
/// fraction (a whole number of 1/1024 m) and `tile / cells`, `tile / coarse` and
/// `tile / far` whole numbers exactly in `f32`; [`Rings::validate`] rejects any other. A
/// decimal length such as 2.4 m puts a fine tile's last column a last bit off the next
/// tile's first, and the two tiles crack apart.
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
    /// Checks that the lengths are positive, finite and binary fractions (a whole number of
    /// 1/1024 m), `cells` and `fine_tiles` at least 1, `fine()` exactly `tile / cells`, and
    /// `coarse` and `tile` exactly a whole number of the ring below them (`tile` also of
    /// `far`). The rings' vertices are matched by comparing positions exactly in `f32`, so
    /// a length or ratio that is only nearly whole cracks. The error names the field and
    /// its value ("Rings.cells ...").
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
        for (name, value) in [
            ("tile", self.tile),
            ("coarse", self.coarse),
            ("far", self.far),
            ("fine", self.fine()),
        ] {
            if (value * 1024.0).fract() != 0.0 {
                return Err(format!(
                    "Rings.{name} {value} must be a binary fraction, a whole number of 1/1024 m"
                ));
            }
        }
        if self.fine() * self.cells as f32 != self.tile {
            return Err(format!(
                "Rings.fine {} must be Rings.tile {} / Rings.cells {} exactly",
                self.fine(),
                self.tile,
                self.cells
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

    /// The fine vertices over `low..high` (`low <= high` on both axes), sampled now without
    /// touching any cache; `None` if either corner is past the fine reach.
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
    /// The drawn height at `at` where `covers` holds and `at` is within
    /// `Rings::fine_reach()` (there it equals `Rings::surface_height`); a patch is always
    /// the fine lattice, so past the fine reach it is not the drawn ground. Outside the
    /// box, the nearest edge square's plane.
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

/// The vertices of one tile's mesh: `(cells + 1)²` of them, `spacing` apart, from `origin`
/// (the corner with the smallest x and z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileGrid {
    /// The corner with the smallest x and z, in metres.
    pub origin: [f32; 2],
    /// The distance between neighbouring vertices, in metres.
    pub spacing: f32,
    /// Cells along a side: `(cells + 1)²` vertices.
    pub cells: usize,
}

/// A tile's triangles: world positions, unit normals, a triangle list split as the
/// surface is (from `(x1, z0)` to `(x0, z1)`), row by row from `origin`.
#[derive(Clone, Debug, PartialEq)]
pub struct TileGeometry {
    /// The world position of each vertex, row by row from the grid's origin.
    pub positions: Vec<[f32; 3]>,
    /// The unit normal of each vertex.
    pub normals: Vec<[f32; 3]>,
    /// The triangle list: a lower and an upper triangle per cell, `[a, c, b, b, c, d]`.
    pub indices: Vec<u16>,
}

/// What the game's `sample` gave at a vertex, for its own vertex data (colours, water).
#[derive(Clone, Debug, PartialEq)]
pub struct TileVertex<S> {
    /// The vertex's own sample (its height may differ from the drawn one on a tile line).
    pub sample: S,
    /// On a tile line: what to stitch the game's data from, as the height was.
    pub stitch: Option<Stitch<S>>,
}

/// A stitched vertex: the height and sample at the two coarse vertices around it, and how
/// far along it lies. Lerp the game's data with `a + (b - a) * t` to match the height.
#[derive(Clone, Debug, PartialEq)]
pub struct Stitch<S> {
    /// The height and the game's sample at the coarse vertex before it.
    pub a: (f32, S),
    /// The height and the game's sample at the coarse vertex after it.
    pub b: (f32, S),
    /// How far along the segment it lies, in `0..1`.
    pub t: f32,
}

/// Open ground: its rings and each fine tile's vertex heights, sampled once a session (when
/// the tile is built, or the first time a patch reads it). Clones share the heights, which
/// are never sampled again: the height function must not change during a session.
#[derive(Clone)]
pub struct OpenGround {
    rings: Rings,
    fine: Arc<[OnceLock<Box<[f32]>>]>,
}

impl OpenGround {
    /// Panics if `rings` fails [`Rings::validate`] ("OpenGround: Rings.cells ...").
    pub fn new(rings: Rings) -> Self {
        if let Err(error) = rings.validate() {
            panic!("OpenGround: {error}");
        }
        let side = 2 * rings.fine_tiles as usize;
        Self {
            rings,
            fine: (0..side * side)
                .map(|_| OnceLock::new())
                .collect::<Vec<_>>()
                .into(),
        }
    }

    /// The rings this ground is cut in.
    pub fn rings(&self) -> &Rings {
        &self.rings
    }

    /// The fine vertices over `low..high` (`low <= high` on both axes), read from the fine
    /// tiles' heights (sampling a whole tile the first time one of its vertices is read);
    /// past the fine reach, the fine lattice sampled now (not the drawn ground there: use
    /// `Rings::surface_height`).
    pub fn patch(
        &self,
        low: [f32; 2],
        high: [f32; 2],
        height: impl Fn([f32; 2]) -> f32,
    ) -> GroundPatch {
        GroundPatch::gather(low, high, self.rings.fine(), |vertex| {
            self.fine_vertex(vertex, &height)
        })
    }

    /// `patch`, unless the box holds more than `limit` vertices or leaves the fine reach;
    /// `low <= high` on both axes.
    pub fn small_patch(
        &self,
        low: [f32; 2],
        high: [f32; 2],
        limit: usize,
        height: impl Fn([f32; 2]) -> f32,
    ) -> Option<GroundPatch> {
        let fine = self.rings.fine();
        let reach = self.rings.fine_reach();
        let cells = [
            ((high[0] - low[0]) / fine).ceil() + 2.0,
            ((high[1] - low[1]) / fine).ceil() + 2.0,
        ];
        (chebyshev(low) <= reach && chebyshev(high) <= reach && cells[0] * cells[1] <= limit as f32)
            .then(|| self.patch(low, high, height))
    }

    /// One tile's geometry from `sample` (the height and the game's data at a point), with
    /// the game's data per vertex. Normals are central differences of the unstitched samples
    /// (from one ring of samples round the tile); on the edges of a tile coarser than the
    /// fine lattice, of the heights one fine cell away. A fine tile's drawn heights are kept
    /// for `patch`, but only when the grid is cut exactly as that tile: the fine spacing and
    /// cells, and an origin on the tile lines. Panics if `(cells + 1)²` exceeds 65,536.
    pub fn tile<S>(
        &self,
        grid: TileGrid,
        sample: impl Fn([f32; 2]) -> (f32, S),
    ) -> (TileGeometry, Vec<TileVertex<S>>) {
        let TileGrid {
            origin,
            spacing,
            cells,
        } = grid;
        let fine = self.rings.fine();
        let n = cells + 1;
        let halo = n + 2;
        assert!(
            n * n <= 65_536,
            "a tile of {n} by {n} vertices is more than a u16 index holds"
        );
        let sample = &sample;
        let samples: Vec<(f32, S)> = (0..halo)
            .flat_map(|z| {
                (0..halo).map(move |x| {
                    sample([
                        origin[0] + (x as f32 - 1.0) * spacing,
                        origin[1] + (z as f32 - 1.0) * spacing,
                    ])
                })
            })
            .collect();
        let mut positions = Vec::with_capacity(n * n);
        let mut normals = Vec::with_capacity(n * n);
        let mut stitches = Vec::with_capacity(n * n);
        for iz in 0..n {
            let z = origin[1] + iz as f32 * spacing;
            for ix in 0..n {
                let x = origin[0] + ix as f32 * spacing;
                let i = (iz + 1) * halo + ix + 1;
                // On a tile line the vertex sits on the coarser ring's segment; the ends'
                // samples go back with it, so the game stitches its data the same way.
                let stitch = self.rings.stitch([x, z]).map(|(a, b, t)| {
                    let (ha, sa) = sample(a);
                    let (hb, sb) = sample(b);
                    Stitch {
                        a: (ha, sa),
                        b: (hb, sb),
                        t,
                    }
                });
                let drawn = stitch.as_ref().map_or(samples[i].0, |stitch| {
                    lerp(stitch.a.0, stitch.b.0, stitch.t)
                });
                let normal =
                    if spacing != fine && (ix == 0 || iz == 0 || ix == cells || iz == cells) {
                        normalize3([
                            sample([x - fine, z]).0 - sample([x + fine, z]).0,
                            2.0 * fine,
                            sample([x, z - fine]).0 - sample([x, z + fine]).0,
                        ])
                    } else {
                        normalize3([
                            samples[i - 1].0 - samples[i + 1].0,
                            2.0 * spacing,
                            samples[i - halo].0 - samples[i + halo].0,
                        ])
                    };
                positions.push([x, drawn, z]);
                normals.push(normal);
                stitches.push(stitch);
            }
        }
        // A fine tile's heights are the ones `patch` reads: keep them, but only from a grid
        // cut exactly as the tile. One that rounds to the same tile from elsewhere holds
        // shifted vertices, which would poison the slot of `patch`.
        if (spacing, cells) == (fine, self.rings.cells) {
            let tile = [
                (origin[0] / self.rings.tile).round() as i32,
                (origin[1] / self.rings.tile).round() as i32,
            ];
            let cut = [
                tile[0] as f32 * self.rings.tile,
                tile[1] as f32 * self.rings.tile,
            ];
            if origin == cut
                && let Some(slot) = self.slot(tile)
            {
                let _ = slot.set(positions.iter().map(|position| position[1]).collect());
            }
        }
        let mut indices = Vec::with_capacity(cells * cells * 6);
        for iz in 0..cells {
            for ix in 0..cells {
                let a = (iz * n + ix) as u16;
                let b = a + 1;
                let c = a + n as u16;
                let d = c + 1;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        let inside = |i: usize| {
            let row = i / halo;
            let column = i % halo;
            (1..=n).contains(&row) && (1..=n).contains(&column)
        };
        let vertices = samples
            .into_iter()
            .enumerate()
            .filter(|(i, _)| inside(*i))
            .map(|(_, (_, data))| data)
            .zip(stitches)
            .map(|(sample, stitch)| TileVertex { sample, stitch })
            .collect();
        (
            TileGeometry {
                positions,
                normals,
                indices,
            },
            vertices,
        )
    }

    /// The fine lattice vertex `vertex`'s drawn height, from its tile's heights or, past
    /// the fine reach, sampled now.
    fn fine_vertex(&self, vertex: [i32; 2], height: &impl Fn([f32; 2]) -> f32) -> f32 {
        let cells = self.rings.cells as i32;
        let tile = [vertex[0].div_euclid(cells), vertex[1].div_euclid(cells)];
        let local = [vertex[0] - tile[0] * cells, vertex[1] - tile[1] * cells];
        match self.slot(tile) {
            Some(slot) => {
                let heights = slot.get_or_init(|| self.sample_fine_tile(tile, height));
                heights[(local[1] * (cells + 1) + local[0]) as usize]
            }
            None => self.rings.sample_vertex(vertex, height),
        }
    }

    /// One fine tile's drawn heights at its lattice vertices, row by row.
    fn sample_fine_tile(&self, tile: [i32; 2], height: &impl Fn([f32; 2]) -> f32) -> Box<[f32]> {
        let cells = self.rings.cells as i32;
        let first = [tile[0] * cells, tile[1] * cells];
        let side = cells + 1;
        (0..side)
            .flat_map(|z| (0..side).map(move |x| [first[0] + x, first[1] + z]))
            .map(|vertex| self.rings.sample_vertex(vertex, height))
            .collect()
    }

    /// The heights a built fine tile keeps (`None` past the fine tiles or before it is
    /// built).
    #[cfg(test)]
    pub(crate) fn kept(&self, tile: [i32; 2]) -> Option<&[f32]> {
        self.slot(tile)?.get().map(|heights| &heights[..])
    }

    /// The fine-tile slot of `tile`; `None` past the fine tiles.
    fn slot(&self, tile: [i32; 2]) -> Option<&OnceLock<Box<[f32]>>> {
        let side = 2 * self.rings.fine_tiles;
        let at = [
            tile[0] + self.rings.fine_tiles,
            tile[1] + self.rings.fine_tiles,
        ];
        (at[0] >= 0 && at[1] >= 0 && at[0] < side && at[1] < side)
            .then(|| &self.fine[(at[1] * side + at[0]) as usize])
    }
}

/// `whole` must be a whole number of `part`s, exactly in `f32`: the rings' vertices are
/// matched by comparing their positions bit for bit, so a ratio that is only nearly whole
/// leaves a tile line short of the next tile's vertices.
fn whole_multiple(whole: (&str, f32), part: (&str, f32)) -> Result<(), String> {
    let ratio = whole.1 / part.1;
    if ratio.is_finite() && ratio >= 1.0 && ratio == ratio.round() {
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
        // Nearly whole ratios, on a spacing that is no binary fraction: the coarse
        // lattice misses the tile lines (0, 4.0005, ..., 16.002).
        bad(
            Rings {
                coarse: 4.0005,
                ..RINGS
            },
            "Rings.coarse",
        );
        // Whole ratios (coarse / fine 5, tile / coarse 10), but a fine spacing of 2.4 m:
        // a fine tile's last column lands at 120.00001, off the next tile's first, and the
        // two tiles crack.
        bad(
            Rings {
                tile: 120.0,
                cells: 50,
                coarse: 12.0,
                far: 24.0,
                ..RINGS
            },
            "Rings.fine",
        );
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

    fn ground() -> OpenGround {
        OpenGround::new(RINGS)
    }

    /// The lattice of fine tile `tile`: its corner, `fine()` apart.
    fn fine_grid(tile: [i32; 2]) -> TileGrid {
        TileGrid {
            origin: [tile[0] as f32 * RINGS.tile, tile[1] as f32 * RINGS.tile],
            spacing: RINGS.fine(),
            cells: RINGS.cells,
        }
    }

    #[test]
    #[should_panic(expected = "Rings.cells")]
    fn open_ground_panics_on_bad_rings() {
        let _ = OpenGround::new(Rings { cells: 0, ..RINGS });
    }

    #[test]
    fn tile_vertices_carry_their_samples_and_stitches() {
        let grid = fine_grid([-1, 0]);
        let n = grid.cells + 1;
        let (geometry, vertices) = ground().tile(grid, |p| (bumpy(p), p));
        for (i, vertex) in vertices.iter().enumerate() {
            let at = [geometry.positions[i][0], geometry.positions[i][2]];
            assert_eq!(
                vertex.sample.map(f32::to_bits),
                at.map(f32::to_bits),
                "sample of {at:?}"
            );
        }

        // x = 0 is a tile line: z = 6 sits on the coarse segment from z = 4 to z = 8.
        let at = [0.0, 6.0];
        let ix = ((at[0] - grid.origin[0]) / grid.spacing) as usize;
        let iz = ((at[1] - grid.origin[1]) / grid.spacing) as usize;
        let stitch = vertices[iz * n + ix]
            .stitch
            .clone()
            .expect("on a tile line");
        assert_eq!(
            stitch,
            Stitch {
                a: (bumpy([0.0, 4.0]), [0.0, 4.0]),
                b: (bumpy([0.0, 8.0]), [0.0, 8.0]),
                t: 0.5,
            }
        );
        let drawn = geometry.positions[iz * n + ix][1];
        assert_eq!(
            drawn.to_bits(),
            lerp(stitch.a.0, stitch.b.0, stitch.t).to_bits()
        );
        // Off the tile lines nothing is stitched.
        for iz in 1..grid.cells {
            for ix in 1..grid.cells {
                assert_eq!(vertices[iz * n + ix].stitch, None);
            }
        }
    }

    #[test]
    fn indices_split_from_x1z0_to_x0z1() {
        let grid = TileGrid {
            origin: [2.0, 2.0],
            spacing: 2.0,
            cells: 2,
        };
        let (geometry, _) = ground().tile(grid, |p| (bumpy(p), p));
        assert_eq!(&geometry.indices[..6], &[0, 3, 1, 1, 3, 4]);
        assert_eq!(geometry.indices.len(), 24);
    }

    #[test]
    fn neighbouring_fine_tiles_share_their_edge() {
        let n = RINGS.cells + 1;
        let (left, _) = ground().tile(fine_grid([-1, 0]), |p| (bumpy(p), p));
        let (right, _) = ground().tile(fine_grid([0, 0]), |p| (bumpy(p), p));
        for row in 0..n {
            let seam = row * n;
            assert_eq!(
                left.positions[seam + RINGS.cells].map(f32::to_bits),
                right.positions[seam].map(f32::to_bits),
                "position on row {row}"
            );
            assert_eq!(
                left.normals[seam + RINGS.cells].map(f32::to_bits),
                right.normals[seam].map(f32::to_bits),
                "normal on row {row}"
            );
        }
    }

    #[test]
    fn fine_and_coarse_tiles_meet() {
        let coarse = RINGS.tile / RINGS.coarse;
        for (finer_grid, coarser_grid) in [
            (
                fine_grid([1, 0]),
                TileGrid {
                    origin: [32.0, 0.0],
                    spacing: RINGS.coarse,
                    cells: coarse as usize,
                },
            ),
            (
                TileGrid {
                    origin: [32.0, 32.0],
                    spacing: RINGS.coarse,
                    cells: coarse as usize,
                },
                TileGrid {
                    origin: [48.0, 32.0],
                    spacing: RINGS.far,
                    cells: 2,
                },
            ),
        ] {
            let (finer, _) = ground().tile(finer_grid, |p| (bumpy(p), p));
            let (coarser, _) = ground().tile(coarser_grid, |p| (bumpy(p), p));
            let finer_row = finer_grid.cells + 1;
            let coarser_row = coarser_grid.cells + 1;
            // Every vertex of the coarser tile's shared edge is a finer vertex too.
            for row in 0..=coarser_grid.cells {
                let theirs = coarser.positions[row * coarser_row];
                let at = ((theirs[2] - finer_grid.origin[1]) / finer_grid.spacing) as usize;
                let ours = finer.positions[at * finer_row + finer_grid.cells];
                assert_eq!(
                    ours.map(f32::to_bits),
                    theirs.map(f32::to_bits),
                    "at {theirs:?}"
                );
            }
            // The finer edge's heights are the coarse segments between those vertices.
            for row in 0..=finer_grid.cells {
                let ours = finer.positions[row * finer_row + finer_grid.cells];
                let skip = (ours[2] - coarser_grid.origin[1]) / coarser_grid.spacing;
                let (lower, upper) = (skip.floor() as usize, skip.ceil() as usize);
                let at = |row: usize| coarser.positions[row * coarser_row][1];
                let drawn = lerp(at(lower), at(upper), skip.fract());
                assert_eq!(ours[1].to_bits(), drawn.to_bits(), "at {ours:?}");
            }
        }
    }

    #[test]
    fn coarse_tile_edges_take_the_fine_normal() {
        let grid = TileGrid {
            origin: [32.0, 0.0],
            spacing: RINGS.coarse,
            cells: 4,
        };
        let (geometry, _) = ground().tile(grid, |p| (bumpy(p), p));
        let n = grid.cells + 1;

        // An edge vertex's normal comes from the unstitched heights one fine cell away.
        let at = [32.0, 4.0];
        let edge = normalize3([
            bumpy([at[0] - RINGS.fine(), at[1]]) - bumpy([at[0] + RINGS.fine(), at[1]]),
            2.0 * RINGS.fine(),
            bumpy([at[0], at[1] - RINGS.fine()]) - bumpy([at[0], at[1] + RINGS.fine()]),
        ]);
        assert_eq!(
            geometry.normals[n].map(f32::to_bits),
            edge.map(f32::to_bits)
        );

        // An interior one's from the 4 m halo round the vertex at (36, 4).
        let at = [36.0, 4.0];
        let interior = normalize3([
            bumpy([32.0, 4.0]) - bumpy([40.0, 4.0]),
            2.0 * grid.spacing,
            bumpy([36.0, 0.0]) - bumpy([36.0, 8.0]),
        ]);
        assert_eq!(
            geometry.normals[n + 1].map(f32::to_bits),
            interior.map(f32::to_bits),
            "at {at:?}"
        );
    }

    #[test]
    fn a_built_fine_tile_keeps_the_heights_a_patch_samples() {
        let built = ground();
        let tile = [-1, 0];
        built.tile(fine_grid(tile), |p| (bumpy(p), p));

        let first = [tile[0] * RINGS.cells as i32, tile[1] * RINGS.cells as i32];
        let sampled: Vec<u32> = (0..=RINGS.cells as i32)
            .flat_map(|z| (0..=RINGS.cells as i32).map(move |x| [first[0] + x, first[1] + z]))
            .map(|vertex| RINGS.sample_vertex(vertex, &bumpy).to_bits())
            .collect();
        let kept: Vec<u32> = built
            .kept(tile)
            .expect("a built fine tile keeps its heights")
            .iter()
            .map(|height| height.to_bits())
            .collect();
        assert_eq!(kept, sampled);

        // Only a grid cut exactly like a fine tile fills the cache.
        let coarse = ground();
        coarse.tile(
            TileGrid {
                origin: [-16.0, 0.0],
                spacing: RINGS.coarse,
                cells: 4,
            },
            |p| (bumpy(p), p),
        );
        assert_eq!(coarse.kept(tile), None);
    }

    #[test]
    fn a_fine_cut_off_the_tile_lattice_fills_no_slot() {
        // The fine spacing and cells of a tile, but an origin 8 m off tile [1, 0]'s corner,
        // which rounds to that tile: its heights must not stand in for the tile's.
        let open = ground();
        open.tile(
            TileGrid {
                origin: [8.0, 0.0],
                spacing: RINGS.fine(),
                cells: RINGS.cells,
            },
            |p| (bumpy(p), p),
        );
        assert_eq!(open.kept([1, 0]), None);

        let (low, high) = ([16.0, 0.0], [20.0, 4.0]);
        assert_eq!(
            open.patch(low, high, bumpy),
            RINGS
                .sampled_patch(low, high, bumpy)
                .expect("inside the fine reach")
        );
    }

    #[test]
    fn patches_read_the_cache_or_sample() {
        let inside = ([7.0, 5.0], [21.0, 26.0]);
        assert_eq!(
            ground().patch(inside.0, inside.1, bumpy),
            RINGS
                .sampled_patch(inside.0, inside.1, bumpy)
                .expect("inside the fine reach")
        );

        let past = ([30.0, 30.0], [50.0, 50.0]);
        let sampled = GroundPatch::gather(past.0, past.1, RINGS.fine(), |vertex| {
            RINGS.sample_vertex(vertex, &bumpy)
        });
        assert_eq!(ground().patch(past.0, past.1, bumpy), sampled);
    }

    #[test]
    fn small_patch_refuses_big_or_far_boxes() {
        let open = ground();
        let (low, high) = ([-5.0, 5.0], [5.0, 15.0]);
        assert!(open.small_patch(low, high, 64, bumpy).is_some());
        assert!(open.small_patch(low, high, 10, bumpy).is_none());
        assert!(
            open.small_patch([30.0, 30.0], [40.0, 40.0], 64, bumpy)
                .is_none()
        );
    }
}
