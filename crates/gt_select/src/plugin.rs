//! Bevy adapter for projecting a rendered mesh outline into logical pixels.

use bevy::mesh::{Mesh, VertexAttributeValues};
use bevy::prelude::{Camera, GlobalTransform, Vec3};

use crate::hits_outline;

/// Project the mesh's transformed vertices and test the resulting convex outline.
/// A missing, malformed, or unprojectable vertex rejects the complete outline.
pub fn hit_mesh_outline(
    camera: &Camera,
    view: &GlobalTransform,
    mesh: &Mesh,
    unit_transform: &GlobalTransform,
    cursor: [f32; 2],
    allowance_px: f32,
) -> bool {
    let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return false;
    };
    let projected: Option<Vec<_>> = positions
        .iter()
        .map(|position| {
            camera
                .world_to_viewport(
                    view,
                    unit_transform.transform_point(Vec3::from_array(*position)),
                )
                .ok()
                .map(|point| point.to_array())
        })
        .collect();
    projected.is_some_and(|vertices| hits_outline(cursor, &vertices, allowance_px))
}

#[cfg(test)]
mod select_geometry {
    use super::*;
    use bevy::camera::CameraProjection;
    use bevy::camera::RenderTargetInfo;
    use bevy::math::UVec2;
    use bevy::mesh::{Mesh, PrimitiveTopology};
    use bevy::prelude::{OrthographicProjection, Transform};

    #[test]
    fn allowance_tracks_the_mesh_edge_across_zoom_resolution_and_scale() {
        let mesh = Mesh::from(bevy::math::primitives::Cuboid::new(2.0, 4.0, 1.0));
        let view = GlobalTransform::from(Transform::from_xyz(0.0, 0.0, 10.0));
        for physical_size in [UVec2::new(1280, 720), UVec2::new(3840, 2160)] {
            for scale_factor in [1.0, 2.0] {
                let size = physical_size.as_vec2() / scale_factor;
                for scale in [0.02, 0.1] {
                    let mut projection = OrthographicProjection::default_3d();
                    projection.scale = scale;
                    projection.update(size.x, size.y);
                    let mut camera = Camera::default();
                    camera.computed.clip_from_view = projection.get_clip_from_view();
                    camera.computed.target_info = Some(RenderTargetInfo {
                        physical_size,
                        scale_factor,
                    });
                    // WindowSize projects the one-metre half width to 1 / scale logical pixels.
                    let right = size.x * 0.5 + 1.0 / scale;
                    let hit = |offset| {
                        hit_mesh_outline(
                            &camera,
                            &view,
                            &mesh,
                            &GlobalTransform::IDENTITY,
                            [right + offset, size.y * 0.5],
                            10.0,
                        )
                    };
                    assert!(hit(9.99));
                    assert!(!hit(10.01));
                }
            }
        }
    }

    #[test]
    fn projects_an_upright_mesh_and_applies_viewport_origin_once() {
        let mut projection = OrthographicProjection::default_3d();
        projection.area = bevy::math::Rect::new(-5.0, -5.0, 5.0, 5.0);
        projection.update(1000.0, 1000.0);
        let mut camera = Camera::default();
        camera.computed.clip_from_view = projection.get_clip_from_view();
        camera.computed.target_info = Some(RenderTargetInfo {
            physical_size: UVec2::splat(1000),
            scale_factor: 1.0,
        });
        camera.viewport = Some(bevy::camera::Viewport {
            physical_position: UVec2::new(100, 50),
            physical_size: UVec2::new(800, 800),
            depth: 0.0..1.0,
        });
        let view = GlobalTransform::from(Transform::from_xyz(0.0, 0.0, 10.0));
        let unit = GlobalTransform::IDENTITY;
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, Default::default());
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![
                [-1.0, -1.0, 0.0],
                [1.0, -1.0, 0.0],
                [1.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0],
            ],
        );

        assert!(hit_mesh_outline(
            &camera,
            &view,
            &mesh,
            &unit,
            [500.0, 450.0],
            0.0
        ));
        assert!(!hit_mesh_outline(
            &camera,
            &view,
            &mesh,
            &unit,
            [400.0, 400.0],
            0.0
        ));
    }

    #[test]
    fn an_unprojectable_mesh_vertex_rejects_the_whole_outline() {
        let mut camera = Camera::default();
        camera.computed.target_info = Some(RenderTargetInfo {
            physical_size: UVec2::splat(1000),
            scale_factor: 1.0,
        });
        let view = GlobalTransform::IDENTITY;
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, Default::default());
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, -1.0]],
        );
        assert!(!hit_mesh_outline(
            &camera,
            &view,
            &mesh,
            &GlobalTransform::IDENTITY,
            [0.0, 0.0],
            10.0
        ));
    }
}
