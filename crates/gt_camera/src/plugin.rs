//! The Bevy side: mouse and key input move the orbit, and the orbit places
//! the camera.

use bevy::input::mouse::{
    AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine,
};
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use bevy::window::PrimaryWindow;

use crate::{Orbit, edge_direction};

// Drag sensitivities, tuned by feel. `AccumulatedMouseMotion` is raw device
// motion, so its units are not window pixels and the view does not track the
// cursor exactly.
/// Radians of rotation per unit of mouse motion.
const ROTATE_SENSITIVITY: f32 = 0.004;
/// Pan per unit of mouse motion, as a fraction of the orbit distance.
const PAN_SENSITIVITY: f32 = 0.001;
/// Radians per second A and D turn the view, with `turn_keys` on.
const KEY_TURN_RATE: f32 = 1.5;
/// Orbit distances per second that keys and the window's edge pan.
const KEY_PAN_RATE: f32 = 1.0;

/// The rig's systems, in `PostUpdate`. A game holds the rig, for UI, menus or
/// pause, with a run condition:
/// `app.configure_sets(PostUpdate, OrbitCameraSystems.run_if(...))`.
/// While held, input is ignored and the camera transform is left alone.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrbitCameraSystems;

/// The drag and wheel systems, inside the rig. Hold this set to leave key
/// panning and camera placement active while UI owns the pointer.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrbitCameraMouse;

/// A game may put orbit constraints here, after all input and before camera
/// placement. Runs inside [`OrbitCameraSystems`], including its hold condition.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrbitCameraAdjust;

/// Marks the camera the rig drives, and holds its orbit.
#[derive(Component, Default)]
#[require(OrbitControls)]
pub struct OrbitCamera(pub Orbit);

/// What moves one camera, beside the wheel that zooms it. Every [`OrbitCamera`]
/// has one; the default is left-drag to rotate and middle or Shift+left drag to
/// pan.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct OrbitControls {
    /// Dragging with this button rotates; with Shift held it pans.
    pub rotate_button: MouseButton,
    /// Dragging with this button pans too. It wins over `rotate_button`: a game
    /// that rotates with the middle button sets this to `None` or another one.
    pub pan_button: Option<MouseButton>,
    /// Keys that pan level over the ground, if any.
    pub pan_keys: Option<PanKeys>,
    /// Pans level over the ground while the cursor is within this many logical
    /// pixels of an edge of the focused primary window.
    pub edge_pan: Option<f32>,
}

impl Default for OrbitControls {
    fn default() -> Self {
        Self {
            rotate_button: MouseButton::Left,
            pan_button: Some(MouseButton::Middle),
            pan_keys: None,
            edge_pan: None,
        }
    }
}

/// The keys that pan, W, S, A and D by default. With
/// [`OrbitCameraPlugin::turn_keys`] on, A and D would turn the view as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanKeys {
    /// Moves the focus away from the eye.
    pub forward: KeyCode,
    /// Moves the focus towards the eye.
    pub back: KeyCode,
    /// Moves the focus left across the view.
    pub left: KeyCode,
    /// Moves the focus right across the view.
    pub right: KeyCode,
}

impl Default for PanKeys {
    fn default() -> Self {
        Self {
            forward: KeyCode::KeyW,
            back: KeyCode::KeyS,
            left: KeyCode::KeyA,
            right: KeyCode::KeyD,
        }
    }
}

impl PanKeys {
    /// Right and forward of the keys held, each -1, 0 or 1.
    fn direction(&self, held: &ButtonInput<KeyCode>) -> Vec2 {
        let axis = |positive, negative| {
            f32::from(held.pressed(positive) as i8 - held.pressed(negative) as i8)
        };
        Vec2::new(axis(self.right, self.left), axis(self.forward, self.back))
    }
}

/// Drives every [`OrbitCamera`]: drags rotate and pan, as its
/// [`OrbitControls`] say, and the wheel zooms. Needs Bevy's input resources, and
/// spawns nothing. [`OrbitCameraSystems`] turns it off while the game wants the
/// mouse.
#[derive(Default)]
pub struct OrbitCameraPlugin {
    /// A and D turn the view too. Off by default, so a game can move with
    /// WASD and still orbit with the mouse.
    pub turn_keys: bool,
}

impl Plugin for OrbitCameraPlugin {
    fn build(&self, app: &mut App) {
        // After `Update`, so a focus the game moves there shows this frame.
        app.configure_sets(
            PostUpdate,
            OrbitCameraSystems.before(TransformSystems::Propagate),
        )
        .configure_sets(
            PostUpdate,
            (OrbitCameraAdjust, OrbitCameraMouse).in_set(OrbitCameraSystems),
        )
        .add_systems(
            PostUpdate,
            (
                pan_with_keys_and_edge.before(apply_mouse_input),
                apply_mouse_input
                    .in_set(OrbitCameraMouse)
                    .before(OrbitCameraAdjust),
                place_orbit_cameras.after(OrbitCameraAdjust),
            )
                .in_set(OrbitCameraSystems),
        );
        if self.turn_keys {
            app.add_systems(
                PostUpdate,
                // Before the pan, so that it follows this frame's view.
                turn_with_keys
                    .in_set(OrbitCameraSystems)
                    .before(pan_with_keys_and_edge),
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

/// Pans the cameras that ask for it, at one rate however many inputs agree.
fn pan_with_keys_and_edge(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<(&mut OrbitCamera, &OrbitControls)>,
) {
    let step = KEY_PAN_RATE * time.delta_secs();
    // The cursor over a window without the focus is not the player's.
    let window = window.single().ok().filter(|window| window.focused);
    for (mut camera, controls) in &mut cameras {
        let from_keys = controls
            .pan_keys
            .map_or(Vec2::ZERO, |pan| pan.direction(&keys));
        let from_edge = controls
            .edge_pan
            .zip(window)
            .map_or(Vec2::ZERO, |(margin, window)| {
                let cursor = window.cursor_position().map(|at| at.to_array());
                Vec2::from_array(edge_direction(cursor, window.size().to_array(), margin))
            });
        let pan = (from_keys + from_edge).clamp(Vec2::NEG_ONE, Vec2::ONE) * step;
        // Only borrow mutably on input, as below.
        if pan != Vec2::ZERO {
            camera.0.pan_ground(pan.x, pan.y);
        }
    }
}

fn apply_mouse_input(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    mut cameras: Query<(&mut OrbitCamera, &OrbitControls), With<Transform>>,
) {
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let lines = scroll.to_lines(&pixels_per_line).delta.y;
    // Screen y points down.
    let drag = motion.delta;

    for (mut camera, controls) in &mut cameras {
        let rotating = buttons.pressed(controls.rotate_button);
        let panning = controls
            .pan_button
            .is_some_and(|button| buttons.pressed(button))
            || (rotating && shift);
        let moved = lines != 0.0 || ((rotating || panning) && drag != Vec2::ZERO);
        // Only borrow mutably on input, so change detection stays meaningful.
        if moved {
            let orbit = &mut camera.0;
            if panning {
                // The scene follows the cursor, so the focus moves against it.
                orbit.pan(-drag.x * PAN_SENSITIVITY, drag.y * PAN_SENSITIVITY);
            } else if rotating {
                orbit.rotate(-drag.x * ROTATE_SENSITIVITY, drag.y * ROTATE_SENSITIVITY);
            }
            orbit.zoom(lines);
        }
    }
}

/// Places the camera at the orbit that input and the game have settled on.
fn place_orbit_cameras(mut cameras: Query<(&OrbitCamera, &mut Transform)>) {
    for (camera, mut transform) in &mut cameras {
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
    use bevy::math::DVec2;
    use bevy::time::TimeUpdateStrategy;
    use bevy::window::{PrimaryWindow, WindowResolution};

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
    fn adjustment_sees_mouse_input_and_is_held_with_the_rig() {
        #[derive(Resource)]
        struct Live(bool);

        let (mut app, camera) = app();
        app.insert_resource(Live(true))
            .configure_sets(
                PostUpdate,
                OrbitCameraSystems.run_if(|live: Res<Live>| live.0),
            )
            .add_systems(
                PostUpdate,
                (|mut cameras: Query<&mut OrbitCamera>| {
                    for mut camera in &mut cameras {
                        camera.0.focus[1] = camera.0.distance;
                    }
                })
                .in_set(OrbitCameraAdjust),
            );

        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 1.0);
        let adjusted = orbit(&app, camera);
        assert_ne!(adjusted.distance, Orbit::default().distance);
        assert_eq!(adjusted.focus[1], adjusted.distance);
        let placed = *app.world().get::<Transform>(camera).unwrap();
        assert!(
            placed
                .translation
                .abs_diff_eq(Vec3::from_array(adjusted.eye()), 1e-4)
        );

        app.world_mut().resource_mut::<Live>().0 = false;
        // Even a game changing the orbit while held cannot move the camera or
        // trigger the adjustment hook.
        app.world_mut()
            .get_mut::<OrbitCamera>(camera)
            .unwrap()
            .0
            .focus[1] = -42.0;
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 1.0);
        let held = orbit(&app, camera);
        assert_eq!(held.distance, adjusted.distance);
        assert_eq!(held.focus[1], -42.0);
        assert_eq!(*app.world().get::<Transform>(camera).unwrap(), placed);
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
    fn orbit_camera_mouse_is_inside_orbit_camera_systems() {
        let (mut app, camera) = app_controls(OrbitControls {
            pan_keys: Some(PanKeys::default()),
            ..default()
        });
        app.configure_sets(PostUpdate, OrbitCameraMouse.run_if(|| false));
        press_button(&mut app, MouseButton::Left);
        press_key(&mut app, KeyCode::KeyD);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        for _ in 0..2 {
            frame(&mut app, Vec2::splat(10.0), MouseScrollUnit::Line, 1.0);
        }
        let moved = orbit(&app, camera);
        assert_ne!(moved.focus, Orbit::default().focus);
        assert_eq!(moved.yaw, Orbit::default().yaw);
        assert_eq!(moved.pitch, Orbit::default().pitch);
        assert_eq!(moved.distance, Orbit::default().distance);
        assert!(
            app.world()
                .get::<Transform>(camera)
                .unwrap()
                .translation
                .abs_diff_eq(Vec3::from_array(moved.eye()), 1e-4)
        );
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

    /// The default app, with these controls on its camera.
    fn app_controls(controls: OrbitControls) -> (App, Entity) {
        let (mut app, camera) = app();
        app.world_mut().entity_mut(camera).insert(controls);
        (app, camera)
    }

    fn press_button(app: &mut App, button: MouseButton) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(button);
    }

    fn press_key(app: &mut App, key: KeyCode) {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
    }

    /// 100 ms of game time with nothing from the mouse.
    fn tenth_of_a_second(app: &mut App) {
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        // The clock's first update has no delta, so the second one moves.
        for _ in 0..2 {
            frame(app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        }
    }

    /// Asserts that the focus moved `metres` along the level `direction`.
    fn assert_moved(app: &App, camera: Entity, direction: [f32; 3], metres: f32) {
        let moved = Vec3::from_array(orbit(app, camera).focus);
        let expected = Vec3::from_array(direction) * metres;
        assert!(moved.abs_diff_eq(expected, 1e-4), "{moved} != {expected}");
    }

    /// The ground directions of the default orbit's view.
    fn forward() -> [f32; 3] {
        [-0.6f32.sin(), 0.0, -0.6f32.cos()]
    }

    fn right() -> [f32; 3] {
        [0.6f32.cos(), 0.0, -0.6f32.sin()]
    }

    /// A focused 800 x 600 primary window with the cursor here.
    fn window(app: &mut App, cursor: Option<DVec2>) -> Entity {
        let mut window = Window {
            resolution: WindowResolution::new(800, 600),
            focused: true,
            ..default()
        };
        window.set_physical_cursor_position(cursor);
        app.world_mut().spawn((window, PrimaryWindow)).id()
    }

    fn edge_controls() -> OrbitControls {
        OrbitControls {
            edge_pan: Some(10.0),
            ..default()
        }
    }

    fn middle_rotates() -> OrbitControls {
        OrbitControls {
            rotate_button: MouseButton::Middle,
            pan_button: None,
            ..default()
        }
    }

    #[test]
    fn the_default_controls_are_todays() {
        let today = OrbitControls {
            rotate_button: MouseButton::Left,
            pan_button: Some(MouseButton::Middle),
            pan_keys: None,
            edge_pan: None,
        };
        assert_eq!(OrbitControls::default(), today);
        let (app, camera) = app();
        assert_eq!(app.world().get::<OrbitControls>(camera), Some(&today));
    }

    #[test]
    fn middle_drag_rotates_when_it_is_the_rotate_button() {
        let start = Orbit::default();
        for button in [MouseButton::Middle, MouseButton::Left, MouseButton::Right] {
            let (mut app, camera) = app_controls(middle_rotates());
            press_button(&mut app, button);
            frame(&mut app, Vec2::new(10.0, 10.0), MouseScrollUnit::Line, 0.0);

            let orbit = orbit(&app, camera);
            if button == MouseButton::Middle {
                assert!(orbit.yaw < start.yaw && orbit.pitch > start.pitch);
                assert_eq!(orbit.focus, start.focus);
            } else {
                assert_eq!(orbit, start, "{button:?}");
            }
        }
    }

    #[test]
    fn shift_and_the_rotate_button_pans() {
        let (mut app, camera) = app_controls(middle_rotates());
        press_button(&mut app, MouseButton::Middle);
        press_key(&mut app, KeyCode::ShiftLeft);
        frame(&mut app, Vec2::new(0.0, 10.0), MouseScrollUnit::Line, 0.0);

        let panned = orbit(&app, camera);
        assert_ne!(panned.focus, Orbit::default().focus);
        assert_eq!(panned.yaw, Orbit::default().yaw);
    }

    #[test]
    fn pan_keys_move_the_focus_level() {
        let keys = PanKeys::default();
        let cases = [
            (keys.forward, forward(), 3.0),
            (keys.back, forward(), -3.0),
            (keys.right, right(), 3.0),
            (keys.left, right(), -3.0),
        ];
        for (key, direction, metres) in cases {
            let (mut app, camera) = app_controls(OrbitControls {
                pan_keys: Some(keys),
                ..default()
            });
            press_key(&mut app, key);
            tenth_of_a_second(&mut app);
            assert_moved(&app, camera, direction, metres);
        }
    }

    #[test]
    fn edge_pan_moves_toward_the_edge_under_the_cursor() {
        let (mut app, camera) = app_controls(edge_controls());
        window(&mut app, Some(DVec2::new(2.0, 300.0)));
        tenth_of_a_second(&mut app);
        assert_moved(&app, camera, right(), -3.0);
    }

    #[test]
    fn edge_pan_needs_the_cursor_in_a_focused_window() {
        let at_the_edge = Some(DVec2::new(2.0, 300.0));
        let outside = Some(DVec2::new(-20.0, 300.0));
        for (cursor, focused) in [(None, true), (outside, true), (at_the_edge, false)] {
            let (mut app, camera) = app_controls(edge_controls());
            let window = window(&mut app, cursor);
            app.world_mut().get_mut::<Window>(window).unwrap().focused = focused;
            tenth_of_a_second(&mut app);
            assert!(app.world().resource::<Time>().delta_secs() > 0.0);
            assert_eq!(
                orbit(&app, camera),
                Orbit::default(),
                "{cursor:?} {focused}"
            );
        }
    }

    #[test]
    fn keys_and_edge_together_keep_to_one_rate() {
        let (mut app, camera) = app_controls(OrbitControls {
            pan_keys: Some(PanKeys::default()),
            ..edge_controls()
        });
        window(&mut app, Some(DVec2::new(2.0, 300.0)));
        press_key(&mut app, KeyCode::KeyA);
        tenth_of_a_second(&mut app);
        assert_moved(&app, camera, right(), -3.0);
    }

    #[test]
    fn a_held_rig_does_not_pan_with_keys_or_the_edge() {
        let (mut app, camera) = app_controls(OrbitControls {
            pan_keys: Some(PanKeys::default()),
            ..edge_controls()
        });
        app.configure_sets(PostUpdate, OrbitCameraSystems.run_if(|| false));
        window(&mut app, Some(DVec2::new(2.0, 300.0)));
        press_key(&mut app, KeyCode::KeyW);
        tenth_of_a_second(&mut app);
        assert!(app.world().resource::<Time>().delta_secs() > 0.0);
        assert_eq!(orbit(&app, camera), Orbit::default());
    }

    #[test]
    fn a_pan_follows_the_turn_of_the_same_frame() {
        let (mut app, camera) = app_with(OrbitCameraPlugin { turn_keys: true });
        app.world_mut().entity_mut(camera).insert(OrbitControls {
            // D turns, so it must not pan too.
            pan_keys: Some(PanKeys {
                forward: KeyCode::ArrowUp,
                right: KeyCode::ArrowRight,
                ..default()
            }),
            ..default()
        });
        press_key(&mut app, KeyCode::KeyD);
        press_key(&mut app, KeyCode::ArrowUp);
        tenth_of_a_second(&mut app);

        // One frame of both: 3 m forward along the turned view.
        let yaw = orbit(&app, camera).yaw;
        assert!((yaw - (Orbit::default().yaw + KEY_TURN_RATE * 0.1)).abs() < 1e-4);
        assert_moved(&app, camera, [-yaw.sin(), 0.0, -yaw.cos()], 3.0);
    }
}
