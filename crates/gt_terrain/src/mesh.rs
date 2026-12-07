//! The vertices and triangles of one tile's mesh.

use crate::Heightfield;

/// How detailed a tile's mesh is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tier {
    /// A vertex every `Layout::coarse_cell`.
    Coarse,
    /// A vertex every `Layout::cell`: the surface the queries read.
    Fine,
}

/// A tile's mesh as a triangle list, row by row.
///
/// Positions count x and z from the tile's min corner; y is the world height.
pub(crate) struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Counter-clockwise seen from above, split as the queries split a cell.
    pub indices: Vec<u16>,
}

/// The mesh of `tile` (x and z index) in the detail of `tier`.
pub(crate) fn tile_mesh(field: &Heightfield, tile: [u32; 2], tier: Tier) -> MeshData {
    let layout = field.layout();
    // Fine cells per cell of this mesh.
    let step = match tier {
        Tier::Coarse => layout.coarse_step(),
        Tier::Fine => 1,
    };
    let cells = layout.cells_per_tile() / step;
    let side = cells + 1;
    let [first_x, first_z] = tile.map(|index| index as usize * layout.cells_per_tile());

    let [x, z] = layout.tile_min(tile);
    let mut positions = Vec::with_capacity(side * side);
    let mut normals = Vec::with_capacity(side * side);
    for dz in (0..side).map(|row| row * step) {
        for dx in (0..side).map(|column| column * step) {
            let (ix, iz) = (first_x + dx, first_z + dz);
            positions.push([
                layout.sample_coordinate(ix) - x,
                field.sample(ix, iz),
                layout.sample_coordinate(iz) - z,
            ]);
            normals.push(field.vertex_normal(ix, iz));
        }
    }

    let mut indices = Vec::with_capacity(cells * cells * 6);
    for row in 0..cells {
        for column in 0..cells {
            // A valid layout keeps every vertex of a tile within 16 bits.
            let a = (row * side + column) as u16;
            let (b, c) = (a + 1, a + side as u16);
            indices.extend([a, c, b, b, c, c + 1]);
        }
    }

    MeshData {
        positions,
        normals,
        indices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;
    use crate::{Heightfield, Layout};

    /// A map of four by four default tiles.
    fn four_tiles_a_side() -> Layout {
        Layout {
            size: 512.0,
            ..Layout::default()
        }
    }

    #[test]
    fn a_fine_tile_has_65_by_65_vertices_and_the_pinned_triangles() {
        let m = tile_mesh(&Heightfield::build(small(), &|_| 1.0), [0, 0], Tier::Fine);
        assert_eq!((m.positions.len(), m.indices.len()), (4225, 64 * 64 * 6));
        assert_eq!(m.normals.len(), 4225);
        assert_eq!(&m.indices[..6], &[0, 65, 1, 1, 65, 66]);
        assert_eq!(
            (m.positions[0], m.positions[4224]),
            ([0.0, 1.0, 0.0], [128.0, 1.0, 128.0])
        );
    }

    #[test]
    fn a_coarse_tile_has_17_by_17_vertices() {
        let m = tile_mesh(&Heightfield::build(small(), &|_| 1.0), [1, 1], Tier::Coarse);
        assert_eq!((m.positions.len(), m.indices.len()), (289, 16 * 16 * 6));
        assert_eq!(m.normals.len(), 289);
        assert_eq!(&m.indices[..6], &[0, 17, 1, 1, 17, 18]);
        assert_eq!(
            (m.positions[0], m.positions[288]),
            ([0.0, 1.0, 0.0], [128.0, 1.0, 128.0])
        );
    }

    /// The vertices on one edge of a tile, as world position and normal, in
    /// order along the edge. The edge is where `axis` (x or z) is `at` metres
    /// from the tile's min corner.
    fn edge(
        field: &Heightfield,
        tile: [u32; 2],
        tier: Tier,
        axis: usize,
        at: f32,
    ) -> Vec<([f32; 3], [f32; 3])> {
        let mesh = tile_mesh(field, tile, tier);
        let [x, z] = field.layout().tile_min(tile);
        mesh.positions
            .iter()
            .zip(&mesh.normals)
            .filter(|(p, _)| p[[0, 2][axis]] == at)
            .map(|(p, &normal)| ([p[0] + x, p[1], p[2] + z], normal))
            .collect()
    }

    #[test]
    fn near_integral_layout_has_joined_tiles_and_a_queryable_max_edge() {
        let layout = Layout {
            size: 512.015_6,
            tile: 128.003_9,
            ..Layout::default()
        };
        assert_eq!(layout.validate(), Ok(()));
        let field = Heightfield::build(layout, &plane);
        for near in [Tier::Fine, Tier::Coarse] {
            for far in [Tier::Fine, Tier::Coarse] {
                let a = edge(&field, [0, 0], near, 0, 128.0);
                let b = edge(&field, [1, 0], far, 0, 0.0);
                assert_eq!(a.first(), b.first());
                assert_eq!(a.last(), b.last());
            }
        }
        let (_, max) = field.bounds();
        assert_eq!(max, [256.0; 2]);
        assert_eq!(field.height_at(max), plane(max));
        assert_eq!(
            field.raycast([max[0], 500.0, max[1]], [0.0, -1.0, 0.0], 1000.0),
            Some([max[0], plane(max), max[1]])
        );
    }

    #[test]
    fn decimal_cells_use_the_same_grid_at_seams_and_max_edge() {
        let layout = Layout {
            cell: 0.1,
            coarse_cell: 0.3,
            tile: 19.2,
            size: 57.6,
        };
        assert_eq!(layout.validate(), Ok(()));
        let field = Heightfield::build(layout, &plane);
        let layout = field.layout();
        for axis in [0, 1] {
            let mut neighbour = [0, 0];
            neighbour[axis] = 1;
            let width = layout.tile_min(neighbour)[axis] - layout.tile_min([0, 0])[axis];
            let a = edge(&field, [0, 0], Tier::Fine, axis, width);
            let b = edge(&field, neighbour, Tier::Coarse, axis, 0.0);
            assert_eq!(a.len(), (b.len() - 1) * 3 + 1);
            for (i, &(position, normal)) in b.iter().enumerate() {
                assert!(close3(a[i * 3].0, position, 1e-5));
                assert!(close3(a[i * 3].1, normal, 1e-5));
            }
        }
        let (_, max) = field.bounds();
        assert!((field.height_at(max) - plane(max)).abs() < 1e-5);
        let hit = field.raycast([max[0], 100.0, max[1]], [0.0, -1.0, 0.0], 200.0);
        assert!(close3(hit.unwrap(), [max[0], plane(max), max[1]], 1e-5));
    }

    #[test]
    fn neighbouring_tiles_meet_in_every_tier_pairing() {
        let layout = four_tiles_a_side();
        let f = Heightfield::build(layout, &bumpy);
        let tiers = [Tier::Coarse, Tier::Fine];
        for (axis, neighbour) in [(0, [1, 0]), (1, [0, 1])] {
            for (near_tier, far_tier) in tiers.iter().flat_map(|&a| tiers.map(|b| (a, b))) {
                let a = edge(&f, [0, 0], near_tier, axis, layout.tile);
                let b = edge(&f, neighbour, far_tier, axis, 0.0);
                let (fine, coarse) = if a.len() >= b.len() { (a, b) } else { (b, a) };
                // Fine vertices per segment of the other edge.
                let step = (fine.len() - 1) / (coarse.len() - 1);
                assert!(step == 1 || step == 4, "{step}");
                for (i, &(position, normal)) in fine.iter().enumerate() {
                    let from = coarse[i / step];
                    let to = coarse[(i / step + 1).min(coarse.len() - 1)];
                    let t = (i % step) as f32 / step as f32;
                    let blend = [0, 1, 2].map(|c| from.0[c] + (to.0[c] - from.0[c]) * t);
                    let what = format!("{axis} {near_tier:?} {far_tier:?} {i}");
                    if i % step == 0 {
                        assert!(close3(position, from.0, 1e-5), "{what}");
                        assert!(close3(normal, from.1, 1e-5), "{what}");
                    } else {
                        assert!(close3(position, blend, 1e-4), "{what}");
                    }
                }
            }
        }
    }

    /// The height of the mesh's triangle over or under `(x, z)`.
    fn mesh_height(mesh: &MeshData, x: f32, z: f32) -> f32 {
        let (x, z) = (f64::from(x), f64::from(z));
        mesh.indices
            .chunks(3)
            .find_map(|triangle| {
                let [a, b, c] =
                    [0, 1, 2].map(|i| mesh.positions[usize::from(triangle[i])].map(f64::from));
                // Barycentric weights of `b` and `c` on the ground plane.
                let area = (b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2]);
                let u = ((x - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (z - a[2])) / area;
                let v = ((b[0] - a[0]) * (z - a[2]) - (x - a[0]) * (b[2] - a[2])) / area;
                (u >= -1e-9 && v >= -1e-9 && u + v <= 1.0 + 1e-9)
                    .then(|| (a[1] + (b[1] - a[1]) * u + (c[1] - a[1]) * v) as f32)
            })
            .expect("a point on the tile")
    }

    #[test]
    fn height_at_matches_the_fine_mesh() {
        let layout = four_tiles_a_side();
        let f = Heightfield::build(layout, &bumpy);
        let mesh = tile_mesh(&f, [1, 2], Tier::Fine);
        let [x, z] = layout.tile_min([1, 2]);
        let one_tile = Layout {
            size: layout.tile,
            ..layout
        };
        for p in pseudo_random_points(1000, one_tile) {
            let at = [x + 64.0 + p[0], z + 64.0 + p[1]];
            let drawn = mesh_height(&mesh, at[0] - x, at[1] - z);
            assert!((f.height_at(at) - drawn).abs() < 1e-4, "{at:?}");
        }
    }
}
