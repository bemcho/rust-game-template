//! The Bevy side: mouse input moves the orbit, and the orbit places the camera.

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::transform::TransformSystems;

use crate::Orbit;

/// Radians of rotation per pixel of mouse motion.
const ROTATE_PER_PIXEL: f32 = 0.004;
/// Pan per pixel of mouse motion, as a fraction of the orbit distance; about
/// what keeps the focus under the cursor in a 720 pixel high window.
const PAN_PER_PIXEL: f32 = 0.001;
/// Scroll pixels that count as one wheel line, so a trackpad, which reports
/// pixels, does not make the zoom jump.
const PIXELS_PER_LINE: f32 = 16.0;

/// Marks the camera the rig drives, and holds its orbit.
#[derive(Component, Default)]
pub struct OrbitCamera(pub Orbit);

/// Drives every [`OrbitCamera`]: left-drag rotates, middle or Shift+left drag
/// pans, and the wheel zooms. Needs Bevy's input resources, and spawns nothing.
pub struct OrbitCameraPlugin;

impl Plugin for OrbitCameraPlugin {
    fn build(&self, app: &mut App) {
        // After `Update`, so a focus the game moves there shows this frame.
        app.add_systems(
            PostUpdate,
            drive_orbit_cameras.before(TransformSystems::Propagate),
        );
    }
}

fn drive_orbit_cameras(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut cameras: Query<(&mut OrbitCamera, &mut Transform)>,
) {
    let left = buttons.pressed(MouseButton::Left);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let panning = buttons.pressed(MouseButton::Middle) || (left && shift);
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_LINE,
    };
    // Screen y points down.
    let drag = motion.delta;

    for (mut camera, mut transform) in &mut cameras {
        let orbit = &mut camera.0;
        if panning {
            // The scene follows the cursor, so the focus moves against it.
            orbit.pan(-drag.x * PAN_PER_PIXEL, drag.y * PAN_PER_PIXEL);
        } else if left {
            orbit.rotate(-drag.x * ROTATE_PER_PIXEL, drag.y * ROTATE_PER_PIXEL);
        }
        orbit.zoom(lines);
        *transform = Transform::from_translation(Vec3::from_array(orbit.eye()))
            .looking_at(Vec3::from_array(orbit.focus), Vec3::Y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, OrbitCameraPlugin))
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<AccumulatedMouseMotion>()
            .insert_resource(AccumulatedMouseScroll {
                unit: MouseScrollUnit::Line,
                delta: Vec2::ZERO,
            });
        let camera = app
            .world_mut()
            .spawn((OrbitCamera::default(), Transform::default()))
            .id();
        (app, camera)
    }

    /// One frame with this much mouse motion and scroll; both are set every
    /// frame because nothing here resets them.
    fn frame(app: &mut App, motion: Vec2, unit: MouseScrollUnit, lines: f32) {
        app.insert_resource(AccumulatedMouseMotion { delta: motion })
            .insert_resource(AccumulatedMouseScroll {
                unit,
                delta: Vec2::new(0.0, lines),
            });
        app.update();
    }

    fn orbit(app: &App, camera: Entity) -> Orbit {
        app.world().get::<OrbitCamera>(camera).unwrap().0
    }

    /// A drag of `motion` pixels with these inputs held, from the default orbit.
    fn drag(buttons: &[MouseButton], keys: &[KeyCode], motion: Vec2) -> Orbit {
        let (mut app, camera) = app();
        for &button in buttons {
            app.world_mut()
                .resource_mut::<ButtonInput<MouseButton>>()
                .press(button);
        }
        for &key in keys {
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(key);
        }
        frame(&mut app, motion, MouseScrollUnit::Line, 0.0);
        orbit(&app, camera)
    }

    #[test]
    fn transform_follows_the_orbit() {
        let (mut app, camera) = app();
        for focus in [[0.0; 3], [4.0, 1.0, -2.0]] {
            app.world_mut()
                .get_mut::<OrbitCamera>(camera)
                .unwrap()
                .0
                .focus = focus;
            frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);

            let eye = Vec3::from_array(orbit(&app, camera).eye());
            let transform = app.world().get::<Transform>(camera).unwrap();
            assert!(transform.translation.abs_diff_eq(eye, 1e-4));
            let towards_focus = (Vec3::from_array(focus) - eye).normalize();
            assert!(transform.forward().abs_diff_eq(towards_focus, 1e-4));
        }
    }

    #[test]
    fn left_drag_rotates() {
        let start = Orbit::default();
        let motion = Vec2::new(10.0, 10.0);

        assert_eq!(drag(&[], &[], motion), start);

        // Dragging right and down swings the eye left and up.
        let turned = drag(&[MouseButton::Left], &[], motion);
        assert!(turned.yaw < start.yaw && turned.pitch > start.pitch);
        assert_eq!(turned.focus, start.focus);
    }

    #[test]
    fn middle_or_shift_left_drag_pans() {
        let start = Orbit::default();
        let motion = Vec2::new(0.0, 10.0);

        let middle = drag(&[MouseButton::Middle], &[], motion);
        // The scene follows the cursor: dragging down raises the focus.
        assert!(middle.focus[1] > start.focus[1]);
        assert_eq!((middle.yaw, middle.pitch), (start.yaw, start.pitch));

        for shift in [KeyCode::ShiftLeft, KeyCode::ShiftRight] {
            assert_eq!(drag(&[MouseButton::Left], &[shift], motion), middle);
        }
    }

    #[test]
    fn wheel_zooms_and_trackpad_pixels_count_as_a_fraction_of_a_line() {
        let (mut app, camera) = app();
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 1.0);
        let one_line = orbit(&app, camera).distance;
        assert!((one_line - 27.0).abs() < 1e-4);

        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Pixel, -16.0);
        assert!((orbit(&app, camera).distance - 30.0).abs() < 1e-4);
    }
}
