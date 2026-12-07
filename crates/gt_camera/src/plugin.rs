//! The Bevy side: mouse and key input move the orbit, and the orbit places
//! the camera.

use bevy::input::mouse::{
    AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine,
};
use bevy::prelude::*;
use bevy::transform::TransformSystems;

use crate::Orbit;

// Drag sensitivities, tuned by feel. `AccumulatedMouseMotion` is raw device
// motion, so its units are not window pixels and the view does not track the
// cursor exactly.
/// Radians of rotation per unit of mouse motion.
const ROTATE_SENSITIVITY: f32 = 0.004;
/// Pan per unit of mouse motion, as a fraction of the orbit distance.
const PAN_SENSITIVITY: f32 = 0.001;
/// Radians per second A and D turn the view, with `turn_keys` on.
const KEY_TURN_RATE: f32 = 1.5;

/// The rig's systems, in `PostUpdate`. A game holds the rig, for UI, menus or
/// pause, with a run condition:
/// `app.configure_sets(PostUpdate, OrbitCameraSystems.run_if(...))`.
/// While held, input is ignored and the camera transform is left alone.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrbitCameraSystems;

/// Marks the camera the rig drives, and holds its orbit.
#[derive(Component, Default)]
pub struct OrbitCamera(pub Orbit);

/// Drives every [`OrbitCamera`]: left-drag rotates, middle or Shift+left drag
/// pans, and the wheel zooms. Needs Bevy's input resources, and spawns
/// nothing. [`OrbitCameraSystems`] turns it off while the game wants the mouse.
#[derive(Default)]
pub struct OrbitCameraPlugin {
    /// A and D turn the view too. Off by default, so a game can move with
    /// WASD and still orbit with the mouse.
    pub turn_keys: bool,
}

impl Plugin for OrbitCameraPlugin {
    fn build(&self, app: &mut App) {
        // After `Update`, so a focus the game moves there shows this frame.
        app.add_systems(
            PostUpdate,
            drive_orbit_cameras
                .in_set(OrbitCameraSystems)
                .before(TransformSystems::Propagate),
        );
        if self.turn_keys {
            app.add_systems(
                PostUpdate,
                turn_with_keys
                    .in_set(OrbitCameraSystems)
                    .before(drive_orbit_cameras),
            );
        }
    }
}

/// A and D turn every orbit. D swings the eye right, as dragging left does.
fn turn_with_keys(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut cameras: Query<&mut OrbitCamera>,
) {
    let turning = keys.pressed(KeyCode::KeyD) as i8 - keys.pressed(KeyCode::KeyA) as i8;
    let turn = f32::from(turning) * KEY_TURN_RATE * time.delta_secs();
    // Only borrow mutably on input, as below.
    if turn != 0.0 {
        for mut camera in &mut cameras {
            camera.0.rotate(turn, 0.0);
        }
    }
}

fn drive_orbit_cameras(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    mut cameras: Query<(&mut OrbitCamera, &mut Transform)>,
) {
    let left = buttons.pressed(MouseButton::Left);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let panning = buttons.pressed(MouseButton::Middle) || (left && shift);
    let lines = scroll.to_lines(&pixels_per_line).delta.y;
    // Screen y points down.
    let drag = motion.delta;
    let moved = lines != 0.0 || ((left || panning) && drag != Vec2::ZERO);

    for (mut camera, mut transform) in &mut cameras {
        // Only borrow mutably on input, so change detection stays meaningful.
        if moved {
            let orbit = &mut camera.0;
            if panning {
                // The scene follows the cursor, so the focus moves against it.
                orbit.pan(-drag.x * PAN_SENSITIVITY, drag.y * PAN_SENSITIVITY);
            } else if left {
                orbit.rotate(-drag.x * ROTATE_SENSITIVITY, drag.y * ROTATE_SENSITIVITY);
            }
            orbit.zoom(lines);
        }
        let orbit = &camera.0;
        transform.set_if_neq(
            Transform::from_translation(Vec3::from_array(orbit.eye()))
                .looking_at(Vec3::from_array(orbit.focus), Vec3::Y),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::input::mouse::MouseScrollUnit;
    use bevy::time::TimeUpdateStrategy;

    use super::*;

    fn app() -> (App, Entity) {
        app_with(OrbitCameraPlugin::default())
    }

    fn app_with(plugin: OrbitCameraPlugin) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, plugin))
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<AccumulatedMouseMotion>()
            .init_resource::<AccumulatedMouseScroll>()
            .init_resource::<MouseScrollPixelsPerLine>();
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
    fn a_and_d_turn_at_a_steady_rate() {
        for (key, sign) in [(KeyCode::KeyA, -1.0), (KeyCode::KeyD, 1.0)] {
            let (mut app, camera) = app_with(OrbitCameraPlugin { turn_keys: true });
            app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                100,
            )));
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(key);
            for _ in 0..3 {
                frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
            }
            let turned = orbit(&app, camera);
            let seconds = app.world().resource::<Time>().elapsed_secs();
            assert!(seconds > 0.0);
            let expected = Orbit::default().yaw + sign * KEY_TURN_RATE * seconds;
            assert!((turned.yaw - expected).abs() < 1e-4, "{key:?}: {turned:?}");
            assert_eq!(turned.pitch, Orbit::default().pitch);
        }
    }

    #[test]
    fn a_and_d_are_left_to_the_game_by_default() {
        for key in [KeyCode::KeyA, KeyCode::KeyD] {
            let (mut app, camera) = app();
            app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                100,
            )));
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(key);
            for _ in 0..3 {
                frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
            }
            assert!(app.world().resource::<Time>().elapsed_secs() > 0.0);
            assert_eq!(orbit(&app, camera), Orbit::default(), "{key:?}");
        }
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

        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Pixel, -100.0);
        assert!((orbit(&app, camera).distance - 30.0).abs() < 1e-4);
    }

    #[test]
    fn a_gated_off_set_holds_the_input() {
        let (mut app, camera) = app_with(OrbitCameraPlugin { turn_keys: true });
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyA);
        app.configure_sets(PostUpdate, OrbitCameraSystems.run_if(|| false));
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        for _ in 0..2 {
            frame(&mut app, Vec2::new(10.0, 10.0), MouseScrollUnit::Line, 1.0);
        }
        assert_eq!(orbit(&app, camera), Orbit::default());
    }

    #[test]
    fn a_camera_without_input_is_not_marked_changed() {
        let (mut app, camera) = app();
        let changed_at = |app: &App| {
            let camera = app.world().entity(camera);
            (
                camera.get_ref::<OrbitCamera>().unwrap().last_changed(),
                camera.get_ref::<Transform>().unwrap().last_changed(),
            )
        };
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        let placed = changed_at(&app);

        // Neither motion without a button nor a button without motion.
        frame(&mut app, Vec2::new(10.0, 10.0), MouseScrollUnit::Line, 0.0);
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        assert_eq!(changed_at(&app), placed);

        frame(&mut app, Vec2::new(10.0, 10.0), MouseScrollUnit::Line, 0.0);
        let (orbit, transform) = changed_at(&app);
        assert!(orbit != placed.0 && transform != placed.1);
    }
}
