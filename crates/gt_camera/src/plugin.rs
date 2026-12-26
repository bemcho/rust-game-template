//! The Bevy side: mouse and key input move the orbit, and the orbit places
//! the camera.

mod eye;
mod roof;

pub use eye::{Eye, EyeError, EyeRules};
pub use roof::{Crown, RoofError, RoofMap, RoofRules};

use bevy::ecs::schedule::{InternedScheduleLabel, ScheduleLabel};
use bevy::input::mouse::{
    AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine,
};
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use crate::view::Shown;
use crate::{Lag, Orbit, edge_direction};

/// Radians of rotation per unit of mouse motion, tuned by feel.
/// `AccumulatedMouseMotion` is raw device motion, so its units are not window
/// pixels and a drag does not track the cursor exactly.
const ROTATE_SENSITIVITY: f32 = 0.004;
/// Radians per second A and D turn the view, with `turn_keys` on.
const KEY_TURN_RATE: f32 = 1.5;

/// The rig's systems, in the plugin's schedule (`PostUpdate` by default). A
/// game holds the rig, for UI, menus or pause, with a run condition in the
/// plugin's `schedule`:
/// `app.configure_sets(schedule, OrbitCameraSystems.run_if(...))`.
/// While held, input is ignored and the camera transform is left alone.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrbitCameraSystems;

/// The drag and wheel systems, inside the rig. Hold this set to leave key
/// panning and camera placement active while UI owns the pointer. A
/// [`DragPan::Ground`] drag is a pan: it is in [`OrbitCameraPan`].
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrbitCameraMouse;

/// The key, edge and [`DragPan::Ground`] pans, inside the rig, after the turns.
/// Hold this set to stop the pans alone, say behind a map that owns the arrows.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrbitCameraPan;

/// A game may put orbit constraints here, after all input and before camera
/// placement. Runs inside [`OrbitCameraSystems`], including its hold condition.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrbitCameraAdjust;

/// The placement, inside the rig, after [`OrbitCameraAdjust`]: pending turns
/// ease in, each [`OrbitView`] takes up its orbit, [`OrbitCameraFloor`] runs
/// and the camera moves. Hold this set to leave the camera where it is.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrbitCameraPlace;

/// Inside [`OrbitCameraPlace`]: a game writes [`OrbitView::floor`] here, under
/// the eye this frame shows ([`OrbitView::eye`]).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct OrbitCameraFloor;

/// Marks the camera the rig drives, and holds its orbit.
#[derive(Component, Default)]
#[require(OrbitControls, OrbitView)]
pub struct OrbitCamera(pub Orbit);

/// How one camera shows its orbit. Every [`OrbitCamera`] has one; the default
/// puts the camera on the orbit's eye. A game changes the fields of a default
/// one.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct OrbitView {
    /// The shown focus and distance trail the orbit's.
    pub lag: Option<Lag>,
    /// Keeps the camera at least this far above `floor`.
    pub clearance: Option<f32>,
    /// The ground's height under the eye, as the game last gave it.
    pub floor: f32,
    /// How fast a pending turn eases in, per second.
    pub turn_rate: f32,
    /// What a lag trails from; none shows the orbit as it is.
    shown: Option<Shown>,
    eye: [f32; 3],
    focus: [f32; 3],
}

impl Default for OrbitView {
    fn default() -> Self {
        Self {
            lag: None,
            clearance: None,
            floor: 0.0,
            turn_rate: 10.0,
            shown: None,
            eye: [0.0; 3],
            focus: [0.0; 3],
        }
    }
}

impl OrbitView {
    /// The next placement shows the orbit as it is, with no lag: after the game
    /// has moved the focus somewhere else.
    pub fn snap(&mut self) {
        self.shown = None;
    }

    /// Where the last placement put the eye, before the floor lifted it.
    pub fn eye(&self) -> [f32; 3] {
        self.eye
    }

    /// What the last placement looked at.
    pub fn focus(&self) -> [f32; 3] {
        self.focus
    }
}

/// How a drag with the pan button moves the focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragPan {
    /// Across the screen, up included. The pan button wins over rotate, and
    /// Shift with the rotate button pans too.
    #[default]
    Screen,
    /// Level over the ground. Rotate and pan drags are independent, Shift
    /// changes nothing, and the edge does not pan while the pan button is held.
    Ground,
}

/// What moves one camera, beside the wheel that zooms it. Every [`OrbitCamera`]
/// has one; the default is left-drag to rotate and middle or Shift+left drag to
/// pan.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct OrbitControls {
    /// Dragging with this button rotates; with Shift held it pans, in
    /// [`DragPan::Screen`].
    pub rotate_button: MouseButton,
    /// Dragging with this button pans too. In [`DragPan::Screen`] it wins over
    /// `rotate_button`: a game that rotates with the middle button sets this to
    /// `None` or another one.
    pub pan_button: Option<MouseButton>,
    /// Keys that pan level over the ground, if any.
    pub pan_keys: Option<PanKeys>,
    /// Pans level over the ground while the cursor is within this many logical
    /// pixels of an edge of the focused primary window.
    pub edge_pan: Option<f32>,
    /// How a drag pan moves.
    pub drag_pan: DragPan,
    /// Drag pan per unit of mouse motion, as a share of the orbit distance.
    pub drag_pan_rate: f32,
    /// Orbit distances per second that keys and the window's edge pan.
    pub pan_rate: f32,
    /// A diagonal key or edge pan is no faster than a straight one.
    pub round_pan: bool,
    /// Locks and hides the primary window's cursor while the rotate button is
    /// held, and ignores the drag of the frame that pressed it. A held rig
    /// frees the cursor. Without it, the rig never touches the cursor.
    pub grab_cursor: bool,
}

impl Default for OrbitControls {
    fn default() -> Self {
        Self {
            rotate_button: MouseButton::Left,
            pan_button: Some(MouseButton::Middle),
            pan_keys: None,
            edge_pan: None,
            drag_pan: DragPan::Screen,
            drag_pan_rate: 0.001,
            pan_rate: 1.0,
            round_pan: false,
            grab_cursor: false,
        }
    }
}

impl OrbitControls {
    /// Whether the pan button is dragging the ground.
    fn drags_ground(&self, held: &ButtonInput<MouseButton>) -> bool {
        self.drag_pan == DragPan::Ground
            && self.pan_button.is_some_and(|button| held.pressed(button))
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
pub struct OrbitCameraPlugin {
    /// A and D turn the view too. Off by default, so a game can move with
    /// WASD and still orbit with the mouse.
    pub turn_keys: bool,
    /// Where the rig runs. `PostUpdate` by default, so a focus the game moves
    /// in `Update` shows the same frame.
    pub schedule: InternedScheduleLabel,
}

impl Default for OrbitCameraPlugin {
    fn default() -> Self {
        Self {
            turn_keys: false,
            schedule: PostUpdate.intern(),
        }
    }
}

impl Plugin for OrbitCameraPlugin {
    fn build(&self, app: &mut App) {
        let schedule = self.schedule;
        app.init_resource::<GrabWanted>()
            .configure_sets(
                schedule,
                OrbitCameraSystems.before(TransformSystems::Propagate),
            )
            .configure_sets(
                schedule,
                (
                    OrbitCameraMouse,
                    OrbitCameraPan,
                    OrbitCameraAdjust,
                    OrbitCameraPlace,
                )
                    .chain()
                    .in_set(OrbitCameraSystems),
            )
            .configure_sets(schedule, OrbitCameraFloor.in_set(OrbitCameraPlace))
            .add_systems(
                schedule,
                (
                    apply_mouse_input.in_set(OrbitCameraMouse),
                    // Chained, so that `focus_bounds` clamps in one order.
                    (drag_pan_ground, pan_with_keys_and_edge)
                        .chain()
                        .in_set(OrbitCameraPan),
                    (
                        show_orbits.before(OrbitCameraFloor),
                        place_orbit_cameras.after(OrbitCameraFloor),
                    )
                        .in_set(OrbitCameraPlace),
                    // Outside the rig, so that a held rig frees the cursor.
                    grab_cursor.after(OrbitCameraSystems),
                ),
            );
        if self.turn_keys {
            app.add_systems(
                schedule,
                // Before the drags and pans, so that they follow this frame's
                // view.
                turn_with_keys
                    .in_set(OrbitCameraSystems)
                    .before(OrbitCameraMouse),
            );
        }
    }
}

/// Whether a rotate drag asked for the cursor this frame.
#[derive(Resource, Default)]
struct GrabWanted(bool);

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

/// A [`DragPan::Ground`] drag: the ground follows the cursor.
fn drag_pan_ground(
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    mut cameras: Query<(&mut OrbitCamera, &OrbitControls)>,
) {
    for (mut camera, controls) in &mut cameras {
        // Only borrow mutably on input, as below.
        if controls.drags_ground(&buttons) && motion.delta != Vec2::ZERO {
            // Screen y points down.
            let drag = motion.delta * controls.drag_pan_rate;
            camera.0.pan_ground(-drag.x, drag.y);
        }
    }
}

/// Pans the cameras that ask for it, at one rate however many inputs agree.
fn pan_with_keys_and_edge(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<(&mut OrbitCamera, &OrbitControls)>,
) {
    // The cursor over a window without the focus is not the player's.
    let window = window.single().ok().filter(|window| window.focused);
    for (mut camera, controls) in &mut cameras {
        let from_keys = controls
            .pan_keys
            .map_or(Vec2::ZERO, |pan| pan.direction(&keys));
        let from_edge = controls
            .edge_pan
            .filter(|_| !controls.drags_ground(&buttons))
            .zip(window)
            .map_or(Vec2::ZERO, |(margin, window)| {
                let cursor = window.cursor_position().map(|at| at.to_array());
                Vec2::from_array(edge_direction(cursor, window.size().to_array(), margin))
            });
        let asked = from_keys + from_edge;
        let direction = if controls.round_pan {
            asked.clamp_length_max(1.0)
        } else {
            asked.clamp(Vec2::NEG_ONE, Vec2::ONE)
        };
        let pan = direction * controls.pan_rate * time.delta_secs();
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
    mut grab: ResMut<GrabWanted>,
    mut cameras: Query<(&mut OrbitCamera, &OrbitControls), With<Transform>>,
) {
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let lines = scroll.to_lines(&pixels_per_line).delta.y;

    for (mut camera, controls) in &mut cameras {
        let rotating = buttons.pressed(controls.rotate_button);
        let panning = controls.drag_pan == DragPan::Screen
            && (controls
                .pan_button
                .is_some_and(|button| buttons.pressed(button))
                || (rotating && shift));
        grab.0 |= controls.grab_cursor && rotating;
        // A hand on the view overrides an eased turn.
        if rotating && camera.0.pending_turn != 0.0 {
            camera.0.cancel_turn();
        }
        // Motion from before the grab, or caused by it, would jerk the view.
        let grabbing = controls.grab_cursor && buttons.just_pressed(controls.rotate_button);
        // Screen y points down.
        let drag = if grabbing { Vec2::ZERO } else { motion.delta };
        let moved = lines != 0.0 || ((rotating || panning) && drag != Vec2::ZERO);
        // Only borrow mutably on input, so change detection stays meaningful.
        if moved {
            let orbit = &mut camera.0;
            if panning {
                // The scene follows the cursor, so the focus moves against it.
                let pan = drag * controls.drag_pan_rate;
                orbit.pan(-pan.x, pan.y);
            } else if rotating {
                orbit.rotate(-drag.x * ROTATE_SENSITIVITY, drag.y * ROTATE_SENSITIVITY);
            }
            orbit.zoom(lines);
        }
    }
}

/// Locks and hides the cursor while a rotate drag asks for it, and frees it
/// otherwise. A game where no camera grabs keeps its cursor to itself.
fn grab_cursor(
    mut wanted: ResMut<GrabWanted>,
    // Whether the last write here locked the cursor.
    mut locked: Local<bool>,
    controls: Query<&OrbitControls>,
    mut cursors: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    // Taken, so that a frame in which the rig is held frees the cursor.
    let orbiting = std::mem::take(&mut wanted.0);
    // A cursor locked here is freed even when the camera that asked is gone.
    if !*locked && !controls.iter().any(|controls| controls.grab_cursor) {
        return;
    }
    let Ok(mut cursor) = cursors.single_mut() else {
        return;
    };
    let grab_mode = if orbiting {
        CursorGrabMode::Locked
    } else {
        CursorGrabMode::None
    };
    if cursor.grab_mode != grab_mode {
        cursor.grab_mode = grab_mode;
        cursor.visible = !orbiting;
    }
    *locked = orbiting;
}

/// Eases pending turns in, and takes up the orbits that input and the game have
/// settled on.
fn show_orbits(time: Res<Time>, mut cameras: Query<(&mut OrbitCamera, &mut OrbitView)>) {
    let dt = time.delta_secs();
    for (mut camera, mut view) in &mut cameras {
        // Only borrow mutably on a turn, as above.
        if camera.0.pending_turn != 0.0 {
            camera.0.ease_turn(view.turn_rate, dt);
        }
        let orbit = &camera.0;
        let shown = match (view.lag, view.shown) {
            (Some(lag), Some(mut shown)) => {
                shown.ease(orbit.focus, orbit.distance, &lag, dt);
                shown
            }
            _ => Shown {
                focus: orbit.focus,
                distance: orbit.distance,
            },
        };
        view.shown = Some(shown);
        view.focus = shown.focus;
        view.eye = orbit.eye_from(shown.focus, shown.distance);
    }
}

/// Places each camera at its view's eye, kept clear of the floor.
fn place_orbit_cameras(mut cameras: Query<(&OrbitView, &mut Transform), With<OrbitCamera>>) {
    for (view, mut transform) in &mut cameras {
        let mut eye = Vec3::from_array(view.eye);
        if let Some(clearance) = view.clearance {
            eye.y = eye.y.max(view.floor + clearance);
        }
        transform.set_if_neq(
            Transform::from_translation(eye).looking_at(Vec3::from_array(view.focus), Vec3::Y),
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
    use crate::response;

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
            let (mut app, camera) = app_with(OrbitCameraPlugin {
                turn_keys: true,
                ..default()
            });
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
        let (mut app, camera) = app_with(OrbitCameraPlugin {
            turn_keys: true,
            ..default()
        });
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
            drag_pan: DragPan::Screen,
            drag_pan_rate: 0.001,
            pan_rate: 1.0,
            round_pan: false,
            grab_cursor: false,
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
        let (mut app, camera) = app_with(OrbitCameraPlugin {
            turn_keys: true,
            ..default()
        });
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

    /// Roadside's mouse: right drag rotates, middle drag pans the ground.
    fn ground() -> OrbitControls {
        OrbitControls {
            rotate_button: MouseButton::Right,
            drag_pan: DragPan::Ground,
            drag_pan_rate: 0.0016,
            ..default()
        }
    }

    fn grabbing() -> OrbitControls {
        OrbitControls {
            grab_cursor: true,
            ..ground()
        }
    }

    fn release_button(app: &mut App, button: MouseButton) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .release(button);
    }

    /// Ends the press frame: nothing here runs the input systems that do it.
    fn clear_just_pressed(app: &mut App) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
    }

    /// Whether the window's cursor is locked, and whether it shows.
    fn cursor(app: &App, window: Entity) -> (CursorGrabMode, bool) {
        let options = app.world().get::<CursorOptions>(window).unwrap();
        (options.grab_mode, options.visible)
    }

    const LOCKED: (CursorGrabMode, bool) = (CursorGrabMode::Locked, false);
    const FREE: (CursorGrabMode, bool) = (CursorGrabMode::None, true);

    #[test]
    fn ground_drag_pans_level_and_the_ground_follows_the_cursor() {
        let (mut app, camera) = app_controls(ground());
        press_button(&mut app, MouseButton::Middle);
        frame(&mut app, Vec2::new(0.0, 10.0), MouseScrollUnit::Line, 0.0);
        assert_moved(&app, camera, forward(), 0.48);
        assert_eq!(orbit(&app, camera).yaw, Orbit::default().yaw);

        let (mut app, camera) = app_controls(ground());
        press_button(&mut app, MouseButton::Middle);
        frame(&mut app, Vec2::new(10.0, 0.0), MouseScrollUnit::Line, 0.0);
        assert_moved(&app, camera, right(), -0.48);
    }

    #[test]
    fn in_ground_mode_rotate_and_pan_drags_are_independent() {
        let (mut app, camera) = app_controls(ground());
        press_button(&mut app, MouseButton::Right);
        press_button(&mut app, MouseButton::Middle);
        frame(&mut app, Vec2::new(10.0, 10.0), MouseScrollUnit::Line, 0.0);
        let moved = orbit(&app, camera);
        assert_ne!(moved.yaw, Orbit::default().yaw);
        assert_ne!(moved.focus, Orbit::default().focus);
    }

    #[test]
    fn shift_does_not_turn_a_ground_rotate_into_a_pan() {
        let (mut app, camera) = app_controls(ground());
        press_button(&mut app, MouseButton::Right);
        press_key(&mut app, KeyCode::ShiftLeft);
        frame(&mut app, Vec2::new(10.0, 10.0), MouseScrollUnit::Line, 0.0);
        let turned = orbit(&app, camera);
        assert_ne!(turned.yaw, Orbit::default().yaw);
        assert_eq!(turned.focus, Orbit::default().focus);
    }

    #[test]
    fn a_held_pan_button_stops_the_edge_pan_but_not_the_keys() {
        let (mut app, camera) = app_controls(OrbitControls {
            pan_keys: Some(PanKeys::default()),
            edge_pan: Some(10.0),
            ..ground()
        });
        window(&mut app, Some(DVec2::new(2.0, 300.0)));
        press_button(&mut app, MouseButton::Middle);
        press_key(&mut app, KeyCode::KeyW);
        tenth_of_a_second(&mut app);
        assert_moved(&app, camera, forward(), 3.0);
    }

    #[test]
    fn pan_rate_scales_keys_and_edge() {
        let controls = OrbitControls {
            pan_rate: 1.1,
            pan_keys: Some(PanKeys::default()),
            ..edge_controls()
        };
        let (mut app, camera) = app_controls(controls);
        press_key(&mut app, KeyCode::KeyD);
        tenth_of_a_second(&mut app);
        assert_moved(&app, camera, right(), 3.3);

        let (mut app, camera) = app_controls(controls);
        window(&mut app, Some(DVec2::new(2.0, 300.0)));
        tenth_of_a_second(&mut app);
        assert_moved(&app, camera, right(), -3.3);
    }

    #[test]
    fn round_pan_keeps_a_diagonal_to_one_rate() {
        let (mut app, camera) = app_controls(OrbitControls {
            pan_keys: Some(PanKeys::default()),
            round_pan: true,
            ..default()
        });
        press_key(&mut app, KeyCode::KeyW);
        press_key(&mut app, KeyCode::KeyD);
        tenth_of_a_second(&mut app);
        let moved = Vec3::from_array(orbit(&app, camera).focus);
        assert!((moved.length() - 3.0).abs() < 1e-4, "{moved}");
    }

    #[test]
    fn round_pan_caps_the_sum_of_keys_and_edge() {
        let (mut app, camera) = app_controls(OrbitControls {
            pan_keys: Some(PanKeys::default()),
            round_pan: true,
            ..edge_controls()
        });
        window(&mut app, Some(DVec2::new(798.0, 300.0)));
        press_key(&mut app, KeyCode::KeyW);
        press_key(&mut app, KeyCode::KeyD);
        tenth_of_a_second(&mut app);
        let moved = Vec3::from_array(orbit(&app, camera).focus);
        // Keys and edge sum to (2, 1), which the cap scales to length 1.
        let sum = Vec3::from_array(right()) * 2.0 + Vec3::from_array(forward());
        let expected = sum / 5.0_f32.sqrt() * 3.0;
        assert!(moved.abs_diff_eq(expected, 1e-3), "{moved} != {expected}");
    }

    #[test]
    fn holding_orbit_camera_pan_holds_key_edge_and_ground_drag_pans_only() {
        let (mut app, camera) = app_controls(OrbitControls {
            pan_keys: Some(PanKeys::default()),
            edge_pan: Some(10.0),
            ..ground()
        });
        app.configure_sets(PostUpdate, OrbitCameraPan.run_if(|| false));
        window(&mut app, Some(DVec2::new(2.0, 300.0)));
        press_key(&mut app, KeyCode::KeyW);
        // The edge first, as a held pan button would silence it by itself.
        tenth_of_a_second(&mut app);
        press_button(&mut app, MouseButton::Middle);
        press_button(&mut app, MouseButton::Right);
        frame(&mut app, Vec2::new(10.0, 10.0), MouseScrollUnit::Line, 0.0);
        let held = orbit(&app, camera);
        assert_ne!(held.yaw, Orbit::default().yaw);
        assert_eq!(held.focus, Orbit::default().focus);
    }

    #[test]
    fn a_key_pan_follows_this_frames_mouse_turn() {
        let (mut app, camera) = app_controls(OrbitControls {
            pan_keys: Some(PanKeys::default()),
            ..default()
        });
        press_button(&mut app, MouseButton::Left);
        press_key(&mut app, KeyCode::KeyW);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        // The first update has no time to pan in.
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        frame(&mut app, Vec2::new(100.0, 0.0), MouseScrollUnit::Line, 0.0);

        let yaw = orbit(&app, camera).yaw;
        assert!((yaw - (Orbit::default().yaw - 0.4)).abs() < 1e-4);
        assert_moved(&app, camera, [-yaw.sin(), 0.0, -yaw.cos()], 3.0);
    }

    #[test]
    fn the_press_frame_is_skipped_with_grab_cursor() {
        let motion = Vec2::new(10.0, 0.0);
        let (mut app, camera) = app_controls(grabbing());
        press_button(&mut app, MouseButton::Right);
        frame(&mut app, motion, MouseScrollUnit::Line, 0.0);
        assert_eq!(orbit(&app, camera), Orbit::default());
        clear_just_pressed(&mut app);
        frame(&mut app, motion, MouseScrollUnit::Line, 0.0);
        assert_ne!(orbit(&app, camera).yaw, Orbit::default().yaw);

        // Without the grab the press frame rotates.
        let (mut app, camera) = app_controls(ground());
        press_button(&mut app, MouseButton::Right);
        frame(&mut app, motion, MouseScrollUnit::Line, 0.0);
        assert_ne!(orbit(&app, camera).yaw, Orbit::default().yaw);
    }

    #[test]
    fn grab_cursor_locks_and_hides_while_rotating_and_frees_after() {
        let (mut app, _) = app_controls(grabbing());
        let window = window(&mut app, None);
        press_button(&mut app, MouseButton::Right);
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        assert_eq!(cursor(&app, window), LOCKED);

        release_button(&mut app, MouseButton::Right);
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        assert_eq!(cursor(&app, window), FREE);
    }

    #[test]
    fn a_held_rig_frees_the_cursor() {
        #[derive(Resource)]
        struct Live(bool);

        let (mut app, _) = app_controls(grabbing());
        app.insert_resource(Live(true)).configure_sets(
            PostUpdate,
            OrbitCameraSystems.run_if(|live: Res<Live>| live.0),
        );
        let window = window(&mut app, None);
        press_button(&mut app, MouseButton::Right);
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        assert_eq!(cursor(&app, window), LOCKED);

        app.world_mut().resource_mut::<Live>().0 = false;
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        assert_eq!(cursor(&app, window), FREE);
    }

    #[test]
    fn despawning_the_grabbing_camera_frees_the_cursor() {
        let (mut app, camera) = app_controls(grabbing());
        let window = window(&mut app, None);
        press_button(&mut app, MouseButton::Right);
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        assert_eq!(cursor(&app, window), LOCKED);

        app.world_mut().despawn(camera);
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        assert_eq!(cursor(&app, window), FREE);

        // Freed once: from here the cursor is the game's again.
        let mut options = app.world_mut().get_mut::<CursorOptions>(window).unwrap();
        (options.grab_mode, options.visible) = LOCKED;
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
        assert_eq!(cursor(&app, window), LOCKED);
    }

    #[test]
    fn a_game_without_grab_cursor_never_touches_the_cursor() {
        let (mut app, _) = app();
        let window = window(&mut app, None);
        let mut options = app.world_mut().get_mut::<CursorOptions>(window).unwrap();
        (options.grab_mode, options.visible) = LOCKED;
        press_button(&mut app, MouseButton::Left);
        frame(&mut app, Vec2::new(10.0, 10.0), MouseScrollUnit::Line, 0.0);
        assert_eq!(cursor(&app, window), LOCKED);
    }

    #[test]
    fn no_window_means_no_cursor_work() {
        let (mut app, camera) = app_controls(grabbing());
        press_button(&mut app, MouseButton::Right);
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);

        let window = window(&mut app, None);
        app.world_mut().entity_mut(window).remove::<CursorOptions>();
        clear_just_pressed(&mut app);
        frame(&mut app, Vec2::new(10.0, 0.0), MouseScrollUnit::Line, 0.0);
        assert!(app.world().get::<CursorOptions>(window).is_none());
        assert_ne!(orbit(&app, camera).yaw, Orbit::default().yaw);
    }

    #[test]
    fn the_rig_runs_in_the_schedule_it_is_given() {
        #[derive(Resource, Default)]
        struct Seen(Option<Vec3>);

        let (mut app, camera) = app_with(OrbitCameraPlugin {
            schedule: Update.intern(),
            ..default()
        });
        app.init_resource::<Seen>().add_systems(
            Update,
            (|mut seen: ResMut<Seen>, cameras: Query<&Transform, With<OrbitCamera>>| {
                seen.0 = cameras.single().ok().map(|transform| transform.translation);
            })
            .after(OrbitCameraSystems),
        );
        frame(&mut app, Vec2::ZERO, MouseScrollUnit::Line, 1.0);

        let eye = Vec3::from_array(orbit(&app, camera).eye());
        let seen = app.world().resource::<Seen>().0.expect("the probe ran");
        assert!(seen.abs_diff_eq(eye, 1e-4), "{seen} != {eye}");
    }

    /// The default app, with this view on its camera.
    fn app_view(view: OrbitView) -> (App, Entity) {
        let (mut app, camera) = app();
        app.world_mut().entity_mut(camera).insert(view);
        (app, camera)
    }

    fn view(app: &App, camera: Entity) -> &OrbitView {
        app.world().get::<OrbitView>(camera).unwrap()
    }

    fn placed(app: &App, camera: Entity) -> Transform {
        *app.world().get::<Transform>(camera).unwrap()
    }

    /// The transform of a camera on this orbit with no lag and no floor.
    fn on_orbit(orbit: Orbit) -> Transform {
        Transform::from_translation(Vec3::from_array(orbit.eye()))
            .looking_at(Vec3::from_array(orbit.focus), Vec3::Y)
    }

    fn change_orbit(app: &mut App, camera: Entity, change: impl FnOnce(&mut Orbit)) {
        change(&mut app.world_mut().get_mut::<OrbitCamera>(camera).unwrap().0);
    }

    fn still_frame(app: &mut App) {
        frame(app, Vec2::ZERO, MouseScrollUnit::Line, 0.0);
    }

    #[test]
    fn the_default_view_is_todays() {
        let today = OrbitView {
            lag: None,
            clearance: None,
            floor: 0.0,
            turn_rate: 10.0,
            shown: None,
            eye: [0.0; 3],
            focus: [0.0; 3],
        };
        assert_eq!(OrbitView::default(), today);
        let (app, camera) = app();
        assert_eq!(view(&app, camera), &today);
        assert_eq!(Orbit::default().pending_turn, 0.0);
    }

    #[test]
    fn without_lag_the_camera_is_placed_as_today() {
        let (mut app, camera) = app();
        for focus in [[0.0; 3], [4.0, 1.0, -2.0]] {
            change_orbit(&mut app, camera, |orbit| orbit.focus = focus);
            still_frame(&mut app);

            let orbit = orbit(&app, camera);
            assert_eq!(placed(&app, camera), on_orbit(orbit));
            assert_eq!(view(&app, camera).eye(), orbit.eye());
            assert_eq!(view(&app, camera).focus(), orbit.focus);
        }
    }

    #[test]
    fn a_lagging_view_places_the_camera_behind_a_moved_focus() {
        let (mut app, camera) = app_view(OrbitView {
            lag: Some(Lag {
                focus_rate: [22.0; 3],
                max_lag: 1.4,
                distance_rate: 14.0,
            }),
            ..default()
        });
        tenth_of_a_second(&mut app);
        let old = placed(&app, camera).translation;

        change_orbit(&mut app, camera, |orbit| orbit.focus = [10.0, 0.0, 0.0]);
        still_frame(&mut app);
        let behind = placed(&app, camera).translation;
        let new = Vec3::from_array(orbit(&app, camera).eye());
        assert!(old.x < behind.x && behind.x < new.x, "{old} {behind} {new}");

        app.world_mut().get_mut::<OrbitView>(camera).unwrap().snap();
        still_frame(&mut app);
        assert_eq!(placed(&app, camera), on_orbit(orbit(&app, camera)));
    }

    #[test]
    fn the_floor_lifts_the_eye_by_the_clearance() {
        let (mut app, camera) = app_view(OrbitView {
            clearance: Some(0.5),
            ..default()
        });
        app.add_systems(
            PostUpdate,
            (|mut views: Query<&mut OrbitView>| {
                for mut view in &mut views {
                    view.floor = view.eye()[1] + 50.0;
                }
            })
            .in_set(OrbitCameraFloor),
        );
        still_frame(&mut app);

        let eye = orbit(&app, camera).eye();
        assert_eq!(view(&app, camera).eye(), eye);
        let transform = placed(&app, camera);
        assert_eq!(transform.translation.y, eye[1] + 50.0 + 0.5);
        let towards_focus = -transform.translation.normalize(); // focus: origin
        assert!(transform.forward().abs_diff_eq(towards_focus, 1e-4));
    }

    #[test]
    fn no_clearance_ignores_the_floor() {
        let (mut app, camera) = app_view(OrbitView {
            floor: 1e6,
            ..default()
        });
        still_frame(&mut app);
        assert_eq!(placed(&app, camera), on_orbit(orbit(&app, camera)));
    }

    #[test]
    fn a_pending_turn_eases_in_while_placing() {
        let (mut app, camera) = app();
        tenth_of_a_second(&mut app);
        change_orbit(&mut app, camera, |orbit| orbit.add_turn(0.2));
        still_frame(&mut app);

        let turned = orbit(&app, camera);
        let expected = Orbit::default().yaw + 0.2 * response(10.0, 0.1);
        assert!((turned.yaw - expected).abs() < 1e-5, "{turned:?}");
        assert_eq!(placed(&app, camera), on_orbit(turned));
    }

    #[test]
    fn a_held_rotate_button_cancels_a_pending_turn() {
        let (mut app, camera) = app();
        tenth_of_a_second(&mut app);
        change_orbit(&mut app, camera, |orbit| orbit.add_turn(0.2));
        press_button(&mut app, MouseButton::Left);
        still_frame(&mut app);

        let held = orbit(&app, camera);
        assert_eq!(held.pending_turn, 0.0);
        assert_eq!(held.yaw, Orbit::default().yaw);
    }

    #[test]
    fn holding_orbit_camera_place_leaves_the_transform_and_the_turn() {
        #[derive(Resource)]
        struct Live(bool);

        let (mut app, camera) = app();
        app.insert_resource(Live(true)).configure_sets(
            PostUpdate,
            OrbitCameraPlace.run_if(|live: Res<Live>| live.0),
        );
        tenth_of_a_second(&mut app);
        let before = placed(&app, camera);

        app.world_mut().resource_mut::<Live>().0 = false;
        change_orbit(&mut app, camera, |orbit| {
            orbit.focus = [10.0, 0.0, 0.0];
            orbit.add_turn(0.2);
        });
        still_frame(&mut app);
        assert_eq!(placed(&app, camera), before);
        assert_eq!(orbit(&app, camera).yaw, Orbit::default().yaw);
        assert_eq!(orbit(&app, camera).pending_turn, 0.2);
    }
}
