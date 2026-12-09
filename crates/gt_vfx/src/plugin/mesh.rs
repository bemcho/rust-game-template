//! Mesh wrecking, part two: a mesh's vertex data, bent with its normals and tangents.

use bevy::math::{Affine3A, Mat3, Vec3, Vec4};
use bevy::mesh::{Mesh, MeshAccessError, MeshVertexAttribute, VertexAttributeValues};

use super::{Deformation, scorch};
use crate::deform::PROBE;

/// Vertex data of one mesh, ready to deform: what a clone of the mesh's
/// attributes holds, as vectors.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VertexData {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub tangents: Option<Vec<Vec4>>,
    /// Only a scorch sets these.
    pub colors: Option<Vec<[f32; 4]>>,
}

impl VertexData {
    /// Reads a mesh's positions, normals and, if baked, tangents. `None` if
    /// the mesh lacks positions or normals, or its CPU data was extracted.
    pub fn from_mesh(mesh: &Mesh) -> Option<Self> {
        let positions = read_vec3s(mesh, Mesh::ATTRIBUTE_POSITION)?;
        let normals = read_vec3s(mesh, Mesh::ATTRIBUTE_NORMAL)?;
        let tangents = match mesh.try_attribute_option(Mesh::ATTRIBUTE_TANGENT).ok()? {
            Some(VertexAttributeValues::Float32x4(values)) => {
                Some(values.iter().map(|&t| Vec4::from(t)).collect::<Vec<_>>())
            }
            _ => None,
        };
        let sound = normals.len() == positions.len()
            && tangents
                .as_ref()
                .is_none_or(|tangents| tangents.len() == positions.len());
        sound.then_some(Self {
            positions,
            normals,
            tangents,
            colors: None,
        })
    }

    /// Writes this data over a mesh's attributes (colors only if set).
    pub fn write_to(&self, mesh: &mut Mesh) -> Result<(), MeshAccessError> {
        let arrays = |vectors: &[Vec3]| vectors.iter().map(|v| v.to_array()).collect::<Vec<_>>();
        mesh.try_insert_attribute(Mesh::ATTRIBUTE_POSITION, arrays(&self.positions))?;
        mesh.try_insert_attribute(Mesh::ATTRIBUTE_NORMAL, arrays(&self.normals))?;
        if let Some(tangents) = &self.tangents {
            let tangents = tangents.iter().map(|t| t.to_array()).collect::<Vec<_>>();
            mesh.try_insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents)?;
        }
        if let Some(colors) = &self.colors {
            mesh.try_insert_attribute(Mesh::ATTRIBUTE_COLOR, colors.clone())?;
        }
        Ok(())
    }

    /// This data with `deformation` run to `progress` (0 to 1), as a new
    /// value. `to_bounds` places the mesh in the space the deformation is
    /// given in (a child mesh's transform under its owner); positions come
    /// back in the mesh's own space.
    pub fn deformed(&self, deformation: &Deformation, progress: f32, to_bounds: Affine3A) -> Self {
        if let Deformation::Scorch { amount, seed } = *deformation {
            let amount = amount * progress.clamp(0.0, 1.0);
            let colors = self
                .positions
                .iter()
                .map(|&p| scorch(to_bounds.transform_point3(p), amount, seed))
                .collect();
            return Self {
                colors: Some(colors),
                ..self.clone()
            };
        }
        let from_bounds = to_bounds.inverse();
        self.warp(|p| {
            let in_bounds = to_bounds.transform_point3(p);
            let moved = deformation.apply(in_bounds, progress);
            // A point the deformation leaves alone must come back exactly.
            if moved == in_bounds {
                p
            } else {
                from_bounds.transform_point3(moved)
            }
        })
    }

    /// Moves every vertex through `f` (mesh space to mesh space) and turns
    /// each normal and tangent with the surface. A vertex whose neighbourhood
    /// `f` leaves entirely alone keeps its normal and tangent bit for bit.
    fn warp(&self, f: impl Fn(Vec3) -> Vec3) -> Self {
        let mut out = self.clone();
        for (i, &p) in self.positions.iter().enumerate() {
            out.positions[i] = f(p);
            let Some(jac) = jacobian(&f, p) else {
                continue;
            };
            out.normals[i] = follow_normal(jac, self.normals[i]);
            if let (Some(tangents), Some(original)) = (&mut out.tangents, &self.tangents) {
                tangents[i] = follow_tangent(jac, original[i]);
            }
        }
        out
    }
}

/// A copy of `source` bent whole: the source, which other entities may
/// share, is only read. For a big mesh, bend `VertexData` a slice at a time
/// instead. `None` if its CPU data is missing. An `Aabb` on the entity is
/// stale afterwards.
pub fn deformed_mesh(
    source: &Mesh,
    deformation: &Deformation,
    progress: f32,
    to_bounds: Affine3A,
) -> Option<Mesh> {
    let data = VertexData::from_mesh(source)?.deformed(deformation, progress, to_bounds);
    let mut mesh = source.clone();
    data.write_to(&mut mesh).ok()?;
    Some(mesh)
}

/// How `f` stretches space around `p`, by central differences; `None` where
/// `f` leaves the whole neighbourhood alone.
fn jacobian(f: &impl Fn(Vec3) -> Vec3, p: Vec3) -> Option<Mat3> {
    let mut untouched = true;
    let mut column = |axis: Vec3| {
        let (ahead, behind) = (p + axis * PROBE, p - axis * PROBE);
        let (moved_ahead, moved_behind) = (f(ahead), f(behind));
        untouched &= moved_ahead == ahead && moved_behind == behind;
        (moved_ahead - moved_behind) / (2.0 * PROBE)
    };
    let jac = Mat3::from_cols(column(Vec3::X), column(Vec3::Y), column(Vec3::Z));
    (!untouched).then_some(jac)
}

/// The normal of a surface stretched by `jac`: the cofactor matrix times `n`
/// (the inverse transpose without dividing by the determinant, so a box
/// pressed flat keeps a finite normal).
fn follow_normal(jac: Mat3, n: Vec3) -> Vec3 {
    let (c0, c1, c2) = (jac.x_axis, jac.y_axis, jac.z_axis);
    let cofactor_n = c1.cross(c2) * n.x + c2.cross(c0) * n.y + c0.cross(c1) * n.z;
    let sign = jac.determinant().signum();
    (cofactor_n * sign).try_normalize().unwrap_or(n)
}

/// A tangent, which lies in the surface, stretches with it; the handedness
/// in `w` stays.
fn follow_tangent(jac: Mat3, tangent: Vec4) -> Vec4 {
    let t = tangent.truncate();
    (jac * t).try_normalize().unwrap_or(t).extend(tangent.w)
}

fn read_vec3s(mesh: &Mesh, attribute: MeshVertexAttribute) -> Option<Vec<Vec3>> {
    let values = mesh.try_attribute_option(attribute).ok()??;
    Some(values.as_float3()?.iter().map(|&v| Vec3::from(v)).collect())
}

#[cfg(test)]
mod tests {
    use bevy::asset::{Assets, RenderAssetUsages};
    use bevy::math::{Quat, Vec2};
    use bevy::mesh::{Indices, PrimitiveTopology};

    use crate::deform::HOOK_REACH;
    use crate::plugin::samples::deformations;

    use super::*;

    /// Vertices over the box with assorted normals and baked tangents. The
    /// spacing keeps them off the kinks of the deformations (the plane, the
    /// ends of the twist), where finite differences are meaningless.
    fn lattice() -> VertexData {
        let normals = [
            Vec3::X,
            Vec3::Y,
            Vec3::NEG_Z,
            Vec3::new(1.0, 2.0, 3.0).normalize(),
            Vec3::new(-2.0, 1.0, -1.0).normalize(),
        ];
        let mut data = VertexData::default();
        let mut tangents = Vec::new();
        for xi in 0..5 {
            for yi in 0..5 {
                for zi in 0..11 {
                    let n = normals[(xi + yi + zi) % normals.len()];
                    data.positions.push(Vec3::new(
                        -1.0 + 0.5 * xi as f32,
                        0.1 + 0.4 * yi as f32,
                        -2.4 + 0.48 * zi as f32,
                    ));
                    data.normals.push(n);
                    tangents.push(n.any_orthonormal_vector().extend(1.0));
                }
            }
        }
        data.tangents = Some(tangents);
        data
    }

    fn lattice_mesh() -> Mesh {
        let data = lattice();
        let uvs: Vec<[f32; 2]> = data
            .positions
            .iter()
            .map(|p| [p.x * 0.5 + 0.5, p.z * 0.2 + 0.5])
            .collect();
        let mut mesh = Mesh::new(PrimitiveTopology::PointList, RenderAssetUsages::default());
        data.write_to(&mut mesh)
            .expect("fresh mesh takes attributes");
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
        mesh.insert_indices(Indices::U32(
            (0..data.positions.len() as u32).collect::<Vec<_>>(),
        ));
        mesh
    }

    fn assert_near(a: Vec3, b: Vec3, tolerance: f32) {
        assert!(a.distance(b) <= tolerance, "{a} is not near {b}");
    }

    fn float_bits(values: impl IntoIterator<Item = f32>) -> Vec<u32> {
        values.into_iter().map(f32::to_bits).collect()
    }

    #[test]
    fn squash_leaves_distant_vertices_exactly_as_they_were() {
        let source = lattice();
        let [squash, ..] = deformations();
        let Deformation::Squash { footprint, .. } = squash else {
            panic!("first is the squash");
        };
        let pressed = source.deformed(&squash, 1.0, Affine3A::IDENTITY);
        let (mut untouched, mut moved) = (0, 0);
        for (i, p) in source.positions.iter().enumerate() {
            if footprint.edge_distance(*p) >= HOOK_REACH {
                untouched += 1;
                assert_eq!(pressed.positions[i], *p);
                assert_eq!(pressed.normals[i], source.normals[i]);
                assert_eq!(
                    pressed.tangents.as_ref().map(|t| t[i]),
                    source.tangents.as_ref().map(|t| t[i])
                );
            } else if pressed.positions[i] != *p {
                moved += 1;
            }
        }
        assert!(
            untouched > 20 && moved > 20,
            "{untouched} kept, {moved} moved"
        );
    }

    #[test]
    fn progress_zero_changes_nothing_and_one_changes_the_shape() {
        let source = lattice();
        for deformation in deformations() {
            let intact = source.deformed(&deformation, 0.0, Affine3A::IDENTITY);
            for i in 0..source.positions.len() {
                assert_near(intact.positions[i], source.positions[i], 1e-5);
                assert_near(intact.normals[i], source.normals[i], 1e-3);
            }
            let wrecked = source.deformed(&deformation, 1.0, Affine3A::IDENTITY);
            let shape_changed = wrecked.positions != source.positions;
            let is_paint = matches!(deformation, Deformation::Scorch { .. });
            assert_eq!(shape_changed, !is_paint, "{deformation:?}");
        }
    }

    #[test]
    fn deformed_normals_stay_unit_and_follow_the_surface() {
        let source = lattice();
        let tangents = source.tangents.as_ref().expect("lattice has tangents");
        for deformation in deformations() {
            for progress in [0.3, 0.7, 1.0] {
                let f = |p: Vec3| deformation.apply(p, progress);
                let wrecked = source.deformed(&deformation, progress, Affine3A::IDENTITY);
                for i in 0..source.positions.len() {
                    let (p, n) = (source.positions[i], source.normals[i]);
                    let normal = wrecked.normals[i];
                    assert!(
                        (normal.length() - 1.0).abs() < 1e-4,
                        "{deformation:?} at {progress}: {normal}"
                    );
                    // a step along the surface stays perpendicular to the new normal
                    let (u, v) = n.any_orthonormal_pair();
                    for step in [u, v] {
                        let moved = f(p + step * 0.002) - f(p);
                        let slant = normal.dot(moved) / moved.length().max(1e-6);
                        assert!(
                            slant.abs() < 0.05,
                            "{deformation:?} at {progress}, vertex {i}: slant {slant}"
                        );
                    }
                    let tangent = wrecked.tangents.as_ref().expect("tangents kept")[i];
                    assert!((tangent.truncate().length() - 1.0).abs() < 1e-4);
                    assert!(tangent.truncate().dot(normal).abs() < 0.05);
                    assert_eq!(tangent.w, tangents[i].w, "handedness is kept");
                }
            }
        }
    }

    #[test]
    fn a_twisted_wall_turns_its_normals_with_it() {
        let wring = Deformation::Twist {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            len: 5.0,
            turns: 0.25,
        };
        let wall = VertexData {
            positions: vec![Vec3::new(1.0, 0.0, 6.0)],
            normals: vec![Vec3::X],
            tangents: None,
            colors: None,
        };
        let turned = wall.deformed(&wring, 1.0, Affine3A::IDENTITY);
        assert_near(turned.positions[0], Vec3::new(0.0, 1.0, 6.0), 1e-5);
        assert_near(turned.normals[0], Vec3::Y, 1e-3);
    }

    #[test]
    fn a_child_mesh_deforms_in_its_owners_space_and_comes_back_in_its_own() {
        let frame = Affine3A::from_rotation_translation(
            Quat::from_rotation_y(0.7),
            Vec3::new(0.3, 0.2, -0.4),
        );
        let sag = deformations()[2];
        let source = lattice();
        let moved = source.deformed(&sag, 0.6, frame);
        for (i, p) in source.positions.iter().enumerate() {
            let expected = frame
                .inverse()
                .transform_point3(sag.apply(frame.transform_point3(*p), 0.6));
            assert_near(moved.positions[i], expected, 1e-5);
            assert!((moved.normals[i].length() - 1.0).abs() < 1e-4);
        }
        assert_ne!(moved.positions, source.positions);
    }

    #[test]
    fn scorching_tints_vertices_and_keeps_the_shape() {
        let source = lattice();
        let [.., scorch] = deformations();
        let paint = source.deformed(&scorch, 1.0, Affine3A::IDENTITY);
        assert_eq!(paint.positions, source.positions);
        assert_eq!(paint.normals, source.normals);
        let colors = paint.colors.expect("scorch sets colors");
        assert_eq!(colors.len(), source.positions.len());
        assert!(colors.iter().any(|c| c[0] < 0.7), "somewhere it is dark");
        let fresh = source.deformed(&scorch, 0.0, Affine3A::IDENTITY);
        assert!(fresh.colors.expect("colors").iter().all(|c| *c == [1.0; 4]));
    }

    #[test]
    fn deforming_is_deterministic_and_leaves_its_input_alone() {
        let source = lattice();
        let snapshot = source.clone();
        for deformation in deformations() {
            let first = source.deformed(&deformation, 0.8, Affine3A::IDENTITY);
            let second = source.deformed(&deformation, 0.8, Affine3A::IDENTITY);
            assert_eq!(first, second);
            assert_eq!(source, snapshot, "{deformation:?} wrote through its input");
        }
    }

    #[test]
    fn a_bend_that_reaches_nothing_returns_the_data_bit_for_bit() {
        let source = lattice();
        let far = Deformation::Squash {
            footprint: crate::Footprint {
                center: Vec2::new(100.0, 100.0),
                radius: 1.5,
            },
            top: 1.8,
            ground: 0.0,
        };
        let same = source.deformed(&far, 1.0, Affine3A::IDENTITY);
        assert_eq!(same, source);
    }

    // --- meshes ---

    #[test]
    fn vertex_data_round_trips_through_a_mesh() {
        let mut data = lattice();
        data.colors = Some(vec![[0.5, 0.25, 0.125, 1.0]; data.positions.len()]);
        let mut mesh = Mesh::new(PrimitiveTopology::PointList, RenderAssetUsages::default());
        data.write_to(&mut mesh)
            .expect("fresh mesh takes attributes");
        let read = VertexData::from_mesh(&mesh).expect("the mesh has CPU data");

        let flat = |vectors: &[Vec3]| float_bits(vectors.iter().flat_map(|v| v.to_array()));
        assert_eq!(flat(&read.positions), flat(&data.positions));
        assert_eq!(flat(&read.normals), flat(&data.normals));
        let tangents = |data: &VertexData| {
            float_bits(
                data.tangents
                    .as_ref()
                    .expect("tangents")
                    .iter()
                    .flat_map(|t| t.to_array()),
            )
        };
        assert_eq!(tangents(&read), tangents(&data));
        assert_eq!(read.colors, None, "from_mesh reads no colors");
    }

    #[test]
    fn two_copies_of_one_source_mesh_leave_it_as_loaded() {
        let mut meshes = Assets::<Mesh>::default();
        let source = meshes.add(lattice_mesh());
        let before = meshes.get(&source).expect("source").clone();
        let [squash, twist, ..] = deformations();

        let first = deformed_mesh(
            meshes.get(&source).expect("source"),
            &squash,
            1.0,
            Affine3A::IDENTITY,
        )
        .expect("the lattice has CPU data");
        let second = deformed_mesh(
            meshes.get(&source).expect("source"),
            &twist,
            1.0,
            Affine3A::IDENTITY,
        )
        .expect("the lattice has CPU data");
        let (first, second) = (meshes.add(first), meshes.add(second));

        assert_eq!(
            meshes.get(&source),
            Some(&before),
            "the shared asset is unchanged"
        );
        assert_ne!(first.id(), source.id());
        assert_ne!(first.id(), second.id());
        let (a, b) = (
            meshes.get(&first).expect("first"),
            meshes.get(&second).expect("second"),
        );
        for mesh in [a, b] {
            assert_ne!(mesh, &before);
            assert_eq!(mesh.count_vertices(), before.count_vertices());
            assert_eq!(mesh.indices(), before.indices());
            assert_eq!(
                mesh.attribute(Mesh::ATTRIBUTE_UV_0),
                before.attribute(Mesh::ATTRIBUTE_UV_0)
            );
        }
        assert_ne!(
            a.attribute(Mesh::ATTRIBUTE_POSITION),
            b.attribute(Mesh::ATTRIBUTE_POSITION),
            "each copy bends on its own"
        );
    }

    #[test]
    fn a_scorched_copy_gains_vertex_colors_the_source_lacks() {
        let source = lattice_mesh();
        let [.., scorch] = deformations();
        let copy = deformed_mesh(&source, &scorch, 1.0, Affine3A::IDENTITY).expect("deforms");
        assert!(copy.contains_attribute(Mesh::ATTRIBUTE_COLOR));
        assert!(!source.contains_attribute(Mesh::ATTRIBUTE_COLOR));
    }

    #[test]
    fn a_mesh_without_normals_or_cpu_data_is_declined() {
        let bare = Mesh::new(PrimitiveTopology::PointList, RenderAssetUsages::default());
        assert!(VertexData::from_mesh(&bare).is_none());
        let [squash, ..] = deformations();
        assert!(deformed_mesh(&bare, &squash, 1.0, Affine3A::IDENTITY).is_none());
        let mut flat = Mesh::new(PrimitiveTopology::PointList, RenderAssetUsages::default());
        flat.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0, 0.0, 0.0]]);
        assert!(VertexData::from_mesh(&flat).is_none(), "normals are needed");
    }
}
