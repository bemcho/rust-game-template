//! The std maths of open ground against glam and against the `Vec2` code it was moved
//! from, bit for bit: one ulp moves a vertex, and a vertex can move a cell of a path
//! search.

use bevy::prelude::{IVec2, Vec2, Vec3};

use crate::flat::{chebyshev, clamp_index, length2, normalize3};
use crate::{GroundPatch, OpenGround, Rings, TileGrid};

/// The rings of the code the open ground was moved from, in metres.
const RINGS: Rings = Rings {
    tile: 128.0,
    cells: 64,
    fine_tiles: 14,
    coarse: 8.0,
    far: 16.0,
    far_from: 2048.0,
};

/// A rolling field with hills and ripples: steep enough for rims at grade 0.6.
fn field(p: [f32; 2]) -> f32 {
    30.0 * (p[0] / 37.0).sin() * (p[1] / 23.0).cos() + 2.5 * (p[0] * 0.9).sin() * (p[1] * 1.3).sin()
}

/// `field` as the moved code takes it, a function of x and z.
fn moved_field(x: f32, z: f32) -> f32 {
    field([x, z])
}

struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0
    }

    /// A point within ±`scale / 2` in x and z.
    fn point(&mut self, scale: f32) -> [f32; 2] {
        [(); 2].map(|()| (self.next() as f32 / u32::MAX as f32 - 0.5) * scale)
    }

    /// A lattice index spread widely enough to cross zero and both ends.
    fn index(&mut self) -> i32 {
        (self.next() >> 16) as i32 % 20_000 - 10_000
    }
}

/// The code the open ground was moved from, on `Vec2` and `IVec2`, as the oracle. Its
/// height function is a parameter; everything else is as written there.
mod moved {
    use bevy::prelude::{IVec2, Vec2, Vec3};

    const TILE_SIZE: f32 = 128.0;
    const CELLS: usize = 64;
    const SPACING: f32 = TILE_SIZE / CELLS as f32;
    const TILE_RADIUS: i32 = 14;
    const SCENIC_HALF_SIZE: f32 = 2048.0;
    const DISTANT_SPACING: f32 = 8.0;
    const HORIZON_TILE_SIZE: f32 = TILE_SIZE * 4.0;
    const HORIZON_SPACING: f32 = 16.0;
    const COLLISION_TILE_SIZE: f32 = TILE_SIZE / 8.0;

    /// A tile's lattice, as the moved code cuts it.
    #[derive(Clone, Copy)]
    pub(super) struct TerrainGrid {
        pub origin: Vec2,
        pub spacing: f32,
        pub cells: usize,
    }

    impl TerrainGrid {
        pub(super) fn detail(tile: IVec2) -> Self {
            Self {
                origin: tile.as_vec2() * TILE_SIZE,
                spacing: SPACING,
                cells: CELLS,
            }
        }

        pub(super) fn distant(tile: IVec2) -> Self {
            Self {
                origin: tile.as_vec2() * TILE_SIZE,
                spacing: DISTANT_SPACING,
                cells: (TILE_SIZE / DISTANT_SPACING) as usize,
            }
        }

        pub(super) fn horizon(tile: IVec2) -> Self {
            Self {
                origin: tile.as_vec2() * HORIZON_TILE_SIZE,
                spacing: HORIZON_SPACING,
                cells: (HORIZON_TILE_SIZE / HORIZON_SPACING) as usize,
            }
        }

        pub(super) fn collision(tile: IVec2) -> Self {
            Self {
                origin: tile.as_vec2() * COLLISION_TILE_SIZE,
                spacing: SPACING,
                cells: CELLS / 8,
            }
        }
    }

    /// Height on the rendered tile triangles, including between grid vertices.
    pub(super) fn mesh_height_at(at: Vec2, h: &dyn Fn(f32, f32) -> f32) -> f32 {
        if at.abs().max_element() > TILE_RADIUS as f32 * TILE_SIZE {
            scenic_height_at(at, h)
        } else {
            interpolated_height(at, SPACING, h)
        }
    }

    fn scenic_height_at(at: Vec2, h: &dyn Fn(f32, f32) -> f32) -> f32 {
        let spacing = if at.abs().max_element() > SCENIC_HALF_SIZE {
            HORIZON_SPACING
        } else {
            DISTANT_SPACING
        };
        interpolated_height(at, spacing, h)
    }

    fn interpolated_height(at: Vec2, spacing: f32, h: &dyn Fn(f32, f32) -> f32) -> f32 {
        let grid = at / spacing;
        let cell = grid.floor() * spacing;
        let uv = grid - grid.floor();
        let x = cell.x + spacing;
        let z = cell.y + spacing;
        let b = vertex_height(Vec2::new(x, cell.y), h(x, cell.y), h);
        let c = vertex_height(Vec2::new(cell.x, z), h(cell.x, z), h);
        if uv.x + uv.y <= 1.0 {
            let a = vertex_height(cell, h(cell.x, cell.y), h);
            a + (b - a) * uv.x + (c - a) * uv.y
        } else {
            let d = vertex_height(Vec2::new(x, z), h(x, z), h);
            d + (c - d) * (1.0 - uv.x) + (b - d) * (1.0 - uv.y)
        }
    }

    fn vertex_height(at: Vec2, sampled: f32, h: &dyn Fn(f32, f32) -> f32) -> f32 {
        edge_segment(at).map_or(sampled, |(a, b, t)| lerp(h(a.x, a.y), h(b.x, b.y), t))
    }

    /// Intermediate land and water vertices share the straight segments of the coarser
    /// tile.
    pub(super) fn edge_segment(at: Vec2) -> Option<(Vec2, Vec2, f32)> {
        let (axis, coordinate) = if at.x % TILE_SIZE == 0.0 {
            (Vec2::Y, at.y)
        } else if at.y % TILE_SIZE == 0.0 {
            (Vec2::X, at.x)
        } else {
            return None;
        };
        let step = if at.abs().max_element() >= SCENIC_HALF_SIZE {
            HORIZON_SPACING
        } else {
            DISTANT_SPACING
        };
        let offset = coordinate.rem_euclid(step);
        if offset == 0.0 {
            return None;
        }
        let a = at - axis * offset;
        Some((a, a + axis * step, offset / step))
    }

    fn lerp(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }

    /// The vertices of a spacing's lattice over a box, sampled once.
    pub(super) struct MeshPatch {
        origin: IVec2,
        size: IVec2,
        heights: Vec<f32>,
    }

    impl MeshPatch {
        pub(super) fn gather(low: Vec2, high: Vec2, height: impl Fn(IVec2) -> f32) -> Self {
            let origin = (low / SPACING).floor().as_ivec2();
            let size = (high / SPACING).floor().as_ivec2() + 2 - origin;
            let heights = (0..size.y)
                .flat_map(|z| (0..size.x).map(move |x| origin + IVec2::new(x, z)))
                .map(height)
                .collect();
            MeshPatch {
                origin,
                size,
                heights,
            }
        }

        /// The slope (rise over run) of the drawn triangle under `at`, which lies inside
        /// the patch's box.
        pub(super) fn grade_at(&self, at: Vec2) -> f32 {
            let grid = at / SPACING - self.origin.as_vec2();
            let square = grid.floor().as_ivec2().clamp(IVec2::ZERO, self.size - 2);
            let uv = grid - square.as_vec2();
            self.grade(square, uv.x + uv.y > 1.0)
        }

        /// Whether `at` lies on the patch's triangles, so that `height_at` holds there.
        pub(super) fn covers(&self, at: Vec2) -> bool {
            let square = (at / SPACING).floor().as_ivec2() - self.origin;
            square.cmpge(IVec2::ZERO).all() && square.cmple(self.size - 2).all()
        }

        /// The drawn height at `at`, inside the patch's box: what the surface gives,
        /// from vertices sampled once.
        pub(super) fn height_at(&self, at: Vec2) -> f32 {
            let grid = at / SPACING - self.origin.as_vec2();
            let square = grid.floor().as_ivec2().clamp(IVec2::ZERO, self.size - 2);
            let uv = grid - square.as_vec2();
            let height = |dx: i32, dz: i32| {
                let vertex = square + IVec2::new(dx, dz);
                self.heights[(vertex.y * self.size.x + vertex.x) as usize]
            };
            let (b, c) = (height(1, 0), height(0, 1));
            if uv.x + uv.y <= 1.0 {
                let a = height(0, 0);
                a + (b - a) * uv.x + (c - a) * uv.y
            } else {
                let d = height(1, 1);
                d + (c - d) * (1.0 - uv.x) + (b - d) * (1.0 - uv.y)
            }
        }

        /// The drawn triangles steeper than `max_grade` that share an edge with a gentler
        /// one, by their corners.
        pub(super) fn steep_rims(&self, max_grade: f32) -> Vec<[Vec2; 3]> {
            let squares = self.size - 1;
            let inside =
                |square: IVec2| square.cmpge(IVec2::ZERO).all() && square.cmplt(squares).all();
            let gentle =
                |square: IVec2, upper| inside(square) && self.grade(square, upper) <= max_grade;
            let mut rims = Vec::new();
            for z in 0..squares.y {
                for x in 0..squares.x {
                    let square = IVec2::new(x, z);
                    let corner =
                        |dx, dz| (self.origin + square + IVec2::new(dx, dz)).as_vec2() * SPACING;
                    // A lower triangle borders the upper ones of its own, the
                    // previous and the lower square; an upper one the lower ones
                    // of its own, the next and the upper square.
                    if !gentle(square, false)
                        && (gentle(square, true)
                            || gentle(square - IVec2::X, true)
                            || gentle(square - IVec2::Y, true))
                    {
                        rims.push([corner(0, 0), corner(1, 0), corner(0, 1)]);
                    }
                    if !gentle(square, true)
                        && (gentle(square, false)
                            || gentle(square + IVec2::X, false)
                            || gentle(square + IVec2::Y, false))
                    {
                        rims.push([corner(1, 1), corner(0, 1), corner(1, 0)]);
                    }
                }
            }
            rims
        }

        /// The slope of one of a lattice square's two triangles (as in
        /// `interpolated_height`): the lower one at its corner (0, 0), or the upper.
        fn grade(&self, square: IVec2, upper: bool) -> f32 {
            let height = |dx: i32, dz: i32| {
                let vertex = square + IVec2::new(dx, dz);
                self.heights[(vertex.y * self.size.x + vertex.x) as usize]
            };
            let rise = if upper {
                Vec2::new(height(1, 1) - height(0, 1), height(1, 1) - height(1, 0))
            } else {
                Vec2::new(height(1, 0) - height(0, 0), height(0, 1) - height(0, 0))
            };
            rise.length() / SPACING
        }
    }

    /// The drawn height at lattice vertex `vertex` (`SPACING` apart), sampled now.
    fn sample_vertex(vertex: IVec2, h: &dyn Fn(f32, f32) -> f32) -> f32 {
        let at = vertex.as_vec2() * SPACING;
        vertex_height(at, h(at.x, at.y), h)
    }

    /// A box's lattice vertices, sampled now; `None` if either corner leaves the fine
    /// tiles.
    pub(super) fn sampled_mesh_patch(
        low: Vec2,
        high: Vec2,
        h: &dyn Fn(f32, f32) -> f32,
    ) -> Option<MeshPatch> {
        let detail = TILE_RADIUS as f32 * TILE_SIZE;
        (low.abs().max_element() <= detail && high.abs().max_element() <= detail)
            .then(|| MeshPatch::gather(low, high, |vertex| sample_vertex(vertex, h)))
    }

    /// A built tile's geometry: positions, normals, the triangle list, and the heights a
    /// fine tile keeps for its patches.
    pub(super) struct Grid {
        pub positions: Vec<[f32; 3]>,
        pub normals: Vec<[f32; 3]>,
        pub indices: Vec<u16>,
        pub kept: Option<Vec<f32>>,
    }

    /// `build_grid`'s geometry, without its colours and water.
    pub(super) fn build_grid(grid: TerrainGrid, h: &dyn Fn(f32, f32) -> f32) -> Grid {
        let TerrainGrid {
            origin,
            spacing,
            cells,
        } = grid;
        let n = cells + 1;
        let halo = n + 2;
        let samples: Vec<_> = (0..halo)
            .flat_map(|z| {
                (0..halo).map(move |x| {
                    h(
                        origin.x + (x as f32 - 1.0) * spacing,
                        origin.y + (z as f32 - 1.0) * spacing,
                    )
                })
            })
            .collect();
        let mut positions = Vec::with_capacity(n * n);
        let mut normals = Vec::with_capacity(n * n);

        for iz in 0..n {
            let z = origin.y + iz as f32 * spacing;
            for ix in 0..n {
                let x = origin.x + ix as f32 * spacing;
                let i = (iz + 1) * halo + ix + 1;
                let sampled = samples[i];
                let drawn = vertex_height(Vec2::new(x, z), sampled, h);
                let normal =
                    if spacing != SPACING && (ix == 0 || iz == 0 || ix == cells || iz == cells) {
                        Vec3::new(
                            h(x - SPACING, z) - h(x + SPACING, z),
                            2.0 * SPACING,
                            h(x, z - SPACING) - h(x, z + SPACING),
                        )
                        .normalize()
                    } else {
                        Vec3::new(
                            samples[i - 1] - samples[i + 1],
                            2.0 * spacing,
                            samples[i - halo] - samples[i + halo],
                        )
                        .normalize()
                    };
                positions.push([x, drawn, z]);
                normals.push(normal.to_array());
            }
        }
        // A detail tile's heights are kept, but only in its slot of the fine tiles.
        let slot = (origin / TILE_SIZE).round().as_ivec2() + IVec2::splat(TILE_RADIUS);
        let in_tiles =
            slot.cmpge(IVec2::ZERO).all() && slot.cmplt(IVec2::splat(2 * TILE_RADIUS)).all();
        let kept = ((spacing, cells) == (SPACING, CELLS) && in_tiles)
            .then(|| positions.iter().map(|position| position[1]).collect());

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

        Grid {
            positions,
            normals,
            indices,
            kept,
        }
    }
}

#[test]
fn flat_ops_match_glam_bit_for_bit() {
    const SCALES: [f32; 7] = [1e-3, 1e-2, 1e-1, 1.0, 1e1, 1e2, 1e3];
    let mut lcg = Lcg(1);
    for i in 0..10_000 {
        let scale = SCALES[i % SCALES.len()];
        let v = [(); 3].map(|()| (lcg.next() as f32 / u32::MAX as f32 - 0.5) * scale);
        if v != [0.0; 3] {
            assert_eq!(
                normalize3(v).map(f32::to_bits),
                Vec3::from(v).normalize().to_array().map(f32::to_bits),
                "{v:?}"
            );
        }
        let flat = [v[0], v[1]];
        assert_eq!(length2(flat).to_bits(), Vec2::from(flat).length().to_bits());
        assert_eq!(
            chebyshev(flat).to_bits(),
            Vec2::from(flat).abs().max_element().to_bits()
        );

        // `IVec2::clamp` per component, from a `lo` and `hi` that are in order.
        let (a, b, c, d) = (lcg.index(), lcg.index(), lcg.index(), lcg.index());
        let (lo, hi) = ([a.min(b), c.min(d)], [a.max(b), c.max(d)]);
        let v = [lcg.index(), lcg.index()];
        assert_eq!(
            [
                clamp_index(v[0], lo[0], hi[0]),
                clamp_index(v[1], lo[1], hi[1])
            ],
            IVec2::from(v)
                .clamp(IVec2::from(lo), IVec2::from(hi))
                .to_array()
        );
    }
}

/// 19,400 points: random over the whole ground, on tile lines, at the ring borders and on
/// the fine and the coarse lattice.
fn surface_points() -> Vec<[f32; 2]> {
    let mut lcg = Lcg(2);
    let mut points = Vec::new();
    // Random over ±4,800 m, past every ring.
    for _ in 0..16_000 {
        points.push(lcg.point(9_600.0));
    }
    // On tile lines: one coordinate a multiple of the tile, the other free.
    for i in 0..2_000u32 {
        let along = ((lcg.next() % 76) as f32 - 38.0) * RINGS.tile;
        let free = lcg.point(9_600.0);
        points.push(if i.is_multiple_of(2) {
            [along, free[1]]
        } else {
            [free[0], along]
        });
    }
    // At the ring borders, on the line and a hair either side of it.
    for _ in 0..10 {
        for edge in [1_792.0f32, 2_048.0] {
            for offset in [0.0f32, 1e-3, -1e-3, 0.5, -0.5] {
                for axis in [0, 1] {
                    for sign in [1.0f32, -1.0] {
                        let mut at = lcg.point(9_600.0);
                        at[axis] = sign * (edge + offset);
                        points.push(at);
                    }
                }
            }
        }
    }
    // On the fine and the coarse lattice.
    for _ in 0..1_000 {
        let spacing = if lcg.next().is_multiple_of(2) {
            RINGS.fine()
        } else {
            RINGS.coarse
        };
        points.push([(); 2].map(|()| ((lcg.next() % 600) as f32 - 300.0) * spacing));
    }
    points
}

#[test]
fn the_surface_matches_the_moved_code() {
    for at in surface_points() {
        let drawn = RINGS.surface_height(at, field);
        let moved = moved::mesh_height_at(Vec2::from(at), &moved_field);
        assert_eq!(drawn.to_bits(), moved.to_bits(), "at {at:?}");
    }
}

fn assert_patches_agree(patch: &GroundPatch, moved: &moved::MeshPatch, at: [f32; 2]) {
    assert_eq!(
        patch.covers(at),
        moved.covers(Vec2::from(at)),
        "covers at {at:?}"
    );
    assert_eq!(
        patch.height_at(at).to_bits(),
        moved.height_at(Vec2::from(at)).to_bits(),
        "height at {at:?}"
    );
    assert_eq!(
        patch.grade_at(at).to_bits(),
        moved.grade_at(Vec2::from(at)).to_bits(),
        "grade at {at:?}"
    );
}

/// A box of 0-60 m a side with a corner in ±1,700 m; the first four straddle the fine
/// reach's x border, where both refusals must agree.
fn box_of(lcg: &mut Lcg, case: usize) -> ([f32; 2], [f32; 2]) {
    let corner = lcg.point(3_400.0);
    let side = [(); 2].map(|()| lcg.next() as f32 / u32::MAX as f32 * 60.0);
    if case < 4 {
        let half = 2.0 + case as f32 * 16.0;
        return (
            [1_792.0 - half, corner[1]],
            [1_792.0 + half, corner[1] + side[1]],
        );
    }
    (corner, [corner[0] + side[0], corner[1] + side[1]])
}

#[test]
fn patches_match_the_moved_code() {
    let mut lcg = Lcg(3);
    for case in 0..20 {
        let (low, high) = box_of(&mut lcg, case);
        let ours = RINGS.sampled_patch(low, high, field);
        let theirs = moved::sampled_mesh_patch(Vec2::from(low), Vec2::from(high), &moved_field);
        let (patch, moved_patch) = match (ours, theirs) {
            (None, None) => continue,
            (Some(patch), Some(moved_patch)) => (patch, moved_patch),
            _ => panic!("one patch, not both, for {low:?}..{high:?}"),
        };

        // Every fine vertex point of the patch and a ring of lattice points around it.
        let spacing = RINGS.fine();
        let first = [
            (low[0] / spacing).floor() as i32 - 1,
            (low[1] / spacing).floor() as i32 - 1,
        ];
        let last = [
            (high[0] / spacing).floor() as i32 + 2,
            (high[1] / spacing).floor() as i32 + 2,
        ];
        for x in first[0]..=last[0] {
            for z in first[1]..=last[1] {
                assert_patches_agree(
                    &patch,
                    &moved_patch,
                    [x as f32 * spacing, z as f32 * spacing],
                );
            }
        }
        for _ in 0..100 {
            let at = [
                low[0] - 3.0 + lcg.next() as f32 / u32::MAX as f32 * (high[0] - low[0] + 6.0),
                low[1] - 3.0 + lcg.next() as f32 / u32::MAX as f32 * (high[1] - low[1] + 6.0),
            ];
            assert_patches_agree(&patch, &moved_patch, at);
        }

        for max_grade in [0.6, 1.2] {
            let theirs: Vec<[[f32; 2]; 3]> = moved_patch
                .steep_rims(max_grade)
                .into_iter()
                .map(|rim| rim.map(|corner| corner.to_array()))
                .collect();
            assert_eq!(patch.steep_rims(max_grade), theirs, "rims at {max_grade}");
        }
    }
}

/// Fine, coarse, far and collision tiles as the moved code cuts them: the fine tiles reach
/// the border at ±14, and the rings meet on their shared edges.
fn tile_cases() -> Vec<moved::TerrainGrid> {
    let mut cases = Vec::new();
    for (x, z) in [(-1, 2), (0, 2), (-14, 2), (13, -14)] {
        cases.push(moved::TerrainGrid::detail(IVec2::new(x, z)));
    }
    // The coarse ring's tiles are 128 m too, cut at 8 m; the far ones are 512 m at 16 m.
    for (x, z) in [(-15, 2), (-16, 2), (15, 15), (-16, -16)] {
        cases.push(moved::TerrainGrid::distant(IVec2::new(x, z)));
    }
    for (x, z) in [(-5, 0), (4, -4)] {
        cases.push(moved::TerrainGrid::horizon(IVec2::new(x, z)));
    }
    for (x, z) in [(-80, 0), (52, -8)] {
        cases.push(moved::TerrainGrid::collision(IVec2::new(x, z)));
    }
    cases
}

#[test]
fn tiles_match_the_moved_code() {
    for moved_grid in tile_cases() {
        // The crate's grid is built from the moved one, so the two cannot drift.
        let ours_grid = TileGrid {
            origin: moved_grid.origin.to_array(),
            spacing: moved_grid.spacing,
            cells: moved_grid.cells,
        };
        let ground = OpenGround::new(RINGS);
        let (geometry, vertices) = ground.tile(ours_grid, |p| (field(p), ()));
        let moved = moved::build_grid(moved_grid, &moved_field);

        assert_eq!(geometry.indices, moved.indices);
        assert_eq!(geometry.positions.len(), moved.positions.len(), "positions");
        assert_eq!(geometry.normals.len(), moved.normals.len(), "normals");
        for (i, (ours, theirs)) in geometry.positions.iter().zip(&moved.positions).enumerate() {
            assert_eq!(
                ours.map(f32::to_bits),
                theirs.map(f32::to_bits),
                "position {i}"
            );
        }
        for (i, (ours, theirs)) in geometry.normals.iter().zip(&moved.normals).enumerate() {
            assert_eq!(
                ours.map(f32::to_bits),
                theirs.map(f32::to_bits),
                "normal {i}"
            );
        }

        // Each vertex's stitch is the moved code's edge segment: the same fraction, and
        // the game's sample at its ends is the height function's value there.
        for (i, (position, vertex)) in geometry.positions.iter().zip(&vertices).enumerate() {
            let at = Vec2::new(position[0], position[2]);
            match (&vertex.stitch, moved::edge_segment(at)) {
                (None, None) => {}
                (Some(stitch), Some((a, b, t))) => {
                    assert_eq!(stitch.t.to_bits(), t.to_bits(), "stitch t of vertex {i}");
                    assert_eq!(
                        stitch.a.0.to_bits(),
                        moved_field(a.x, a.y).to_bits(),
                        "stitch a of vertex {i}"
                    );
                    assert_eq!(
                        stitch.b.0.to_bits(),
                        moved_field(b.x, b.y).to_bits(),
                        "stitch b of vertex {i}"
                    );
                }
                _ => panic!("one stitch, not both, at {at:?}"),
            }
        }

        // A fine tile's drawn heights are kept for its patches, and no other grid's.
        let tile = [
            (moved_grid.origin.x / RINGS.tile).round() as i32,
            (moved_grid.origin.y / RINGS.tile).round() as i32,
        ];
        let kept: Option<Vec<u32>> = ground
            .kept(tile)
            .map(|heights| heights.iter().map(|height| height.to_bits()).collect());
        let moved_kept: Option<Vec<u32>> = moved
            .kept
            .map(|heights| heights.iter().map(|height| height.to_bits()).collect());
        assert_eq!(kept, moved_kept, "kept heights of tile {tile:?}");
    }
}
