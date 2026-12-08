//! The overlay of the `gizmos` feature: every indexed footprint and unit disc, flat on the ground.

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;

use super::{SolidIndex, UnitIndex};
use crate::shape::Shape;

/// How far above its entity's origin an outline is drawn, in metres.
const LIFT: f32 = 0.05;
const SOLID_COLOUR: Color = Color::srgb(1.0, 0.55, 0.0);
const UNIT_COLOUR: Color = Color::srgb(0.0, 0.9, 1.0);

/// Draws what the indices hold, so a moving unit's disc trails it by a frame. An entry whose
/// entity has been despawned since is not drawn.
pub(super) fn draw(
    solids: Res<SolidIndex>,
    units: Res<UnitIndex>,
    transforms: Query<&GlobalTransform>,
    mut gizmos: Gizmos,
) {
    let height = |entity| Some(transforms.get(entity).ok()?.translation().y);
    for (entity, footprint) in solids.in_rect(Vec2::NEG_INFINITY, Vec2::INFINITY) {
        let Some(height) = height(entity) else {
            continue;
        };
        let pose = flat(footprint.center().into(), height, footprint.yaw());
        match footprint.shape() {
            Shape::Circle { radius } => {
                gizmos.circle(pose, radius, SOLID_COLOUR);
            }
            Shape::Rect { half } => gizmos.rect(pose, Vec2::from(half) * 2.0, SOLID_COLOUR),
        }
    }
    for (entity, position, radius) in units.in_rect(Vec2::NEG_INFINITY, Vec2::INFINITY) {
        if let Some(height) = height(entity) {
            gizmos.circle(flat(position, height, 0.0), radius, UNIT_COLOUR);
        }
    }
}

/// Lays a gizmo's XY plane on the ground: centred at `center` on (x, z), turned by `yaw`, just
/// above `height`.
fn flat(center: Vec2, height: f32, yaw: f32) -> Isometry3d {
    let rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-FRAC_PI_2);
    Isometry3d::new(vec3(center.x, height + LIFT, center.y), rotation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CollisionPlugin, Solid, Unit};
    use bevy::asset::AssetPlugin;
    use bevy::gizmos::{GizmoAsset, GizmoPlugin};
    use bevy::mesh::MeshPlugin;
    use bevy::transform::TransformPlugin;
    use std::f32::consts::PI;

    /// A circle, a turned and scaled rectangle and a unit, each at its own height.
    fn app(show: bool) -> App {
        let mut app = App::new();
        let plugin = CollisionPlugin {
            show,
            ..CollisionPlugin::new()
        };
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            AssetPlugin::default(),
            // Bevy's own gizmos need the mesh assets.
            MeshPlugin,
            GizmoPlugin,
            plugin,
        ));
        app.world_mut().spawn((
            Solid(Shape::Circle { radius: 2.0 }),
            Transform::from_xyz(10.0, 3.0, 5.0),
        ));
        app.world_mut().spawn((
            Solid(Shape::Rect { half: [2.0, 1.0] }),
            Transform::from_xyz(-10.0, 1.0, 0.0)
                .with_rotation(Quat::from_rotation_y(PI / 6.0))
                .with_scale(Vec3::splat(3.0)),
        ));
        app.world_mut()
            .spawn((Unit::new(0.5), Transform::from_xyz(0.0, 2.0, 20.0)));
        // The first frame propagates the transforms, the second indexes them.
        app.update();
        app.update();
        app
    }

    /// The vertices of the outlines drawn in `colour` in the last frame.
    fn drawn(app: &App, colour: Color) -> Vec<Vec3> {
        let wanted = LinearRgba::from(colour);
        app.world()
            .resource::<Assets<GizmoAsset>>()
            .iter()
            .flat_map(|(_, gizmo)| {
                let buffer = gizmo.buffer();
                buffer.strip_positions.iter().zip(&buffer.strip_colors)
            })
            .filter(|(vertex, colour)| vertex.is_finite() && **colour == wanted)
            .map(|(vertex, _)| *vertex)
            .collect()
    }

    /// Splits off the vertices within 5 m of `(x, z)`, checking each is at `height`.
    fn around(vertices: &[Vec3], x: f32, z: f32, height: f32) -> Vec<Vec2> {
        let near: Vec<Vec3> = vertices
            .iter()
            .copied()
            .filter(|v| v.xz().distance(vec2(x, z)) < 5.0)
            .collect();
        assert!(!near.is_empty(), "nothing drawn around ({x}, {z})");
        for vertex in &near {
            assert!((vertex.y - height).abs() < 1e-4, "{vertex}");
        }
        near.iter().map(|v| v.xz()).collect()
    }

    #[test]
    fn footprints_are_outlined_just_above_their_entities() {
        let solids = drawn(&app(true), SOLID_COLOUR);
        let circle = around(&solids, 10.0, 5.0, 3.05);
        for vertex in &circle {
            assert!((vertex.distance(vec2(10.0, 5.0)) - 2.0).abs() < 1e-4);
        }
        let rect = around(&solids, -10.0, 0.0, 1.05);
        assert_eq!(circle.len() + rect.len(), solids.len());
        // The corners where Bevy's rotation puts them, without the scale.
        let turn = Quat::from_rotation_y(PI / 6.0);
        let corners = [(2.0, 1.0), (-2.0, 1.0), (-2.0, -1.0), (2.0, -1.0)]
            .map(|(x, z)| (vec3(-10.0, 0.0, 0.0) + turn * vec3(x, 0.0, z)).xz());
        for corner in corners {
            assert!(rect.iter().any(|v| v.distance(corner) < 1e-4), "{corner}");
        }
        for vertex in &rect {
            assert!(corners.iter().any(|c| c.distance(*vertex) < 1e-4));
        }
    }

    #[test]
    fn units_are_drawn_as_discs_in_their_own_colour() {
        let units = drawn(&app(true), UNIT_COLOUR);
        let disc = around(&units, 0.0, 20.0, 2.05);
        assert_eq!(disc.len(), units.len());
        for vertex in disc {
            assert!((vertex.distance(vec2(0.0, 20.0)) - 0.5).abs() < 1e-4);
        }
    }

    #[test]
    fn nothing_is_drawn_unless_shown() {
        let app = app(false);
        assert_eq!(drawn(&app, SOLID_COLOUR), []);
        assert_eq!(drawn(&app, UNIT_COLOUR), []);
    }
}
