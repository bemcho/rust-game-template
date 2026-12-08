//! Mouse selection, movement orders and building keys.

use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use bevy::ui::FocusPolicy;
use bevy::window::PrimaryWindow;
use gt_camera::OrbitCamera;
use gt_collision::{SolidIndex, UnitIndex};
use gt_cutscene::cutscene_idle;
use gt_path::{MoveOrder, PathSystems};
use gt_settings::{Actions, settings_closed};
use gt_terrain::TerrainHeights;

use crate::buildings::{Building, BuildingLook, building_at, spawn_building};
use crate::minimap::world_pointer;
use crate::select::{PICK_SLACK, in_box, is_drag, pick};
use crate::sites::Site;
use crate::units::{UnitKind, UnitLook};
use crate::{Action, AppState, BeforePathPlanning, FAR_PLANE};

/// The pointer's position in the window and the ground point it looks at.
#[derive(Resource, Default)]
pub(crate) struct Pointer {
    /// Logical pixels in the primary window.
    pub screen: Option<Vec2>,
    /// The hit on (x, z), if the ray meets the terrain.
    pub ground: Option<Vec2>,
}

/// A unit in the player's selection.
#[derive(Component)]
pub(crate) struct Selected;

/// Size in metres of a building placed by key.
pub const BUILD_SIZE: [f32; 2] = [20.0, 12.0];

/// The screen rectangle and where its drag began.
#[derive(Component, Default)]
struct DragBox(Option<Vec2>);

/// Aims the pointer at the terrain, then applies the player's interactions.
pub(crate) fn add_input(app: &mut App) {
    add_interactions(app);
    app.add_systems(
        Update,
        aim_pointer
            .before(select)
            .before(PathSystems)
            .in_set(BeforePathPlanning)
            .run_if(in_state(AppState::Playing))
            .run_if(settings_closed())
            .run_if(cutscene_idle())
            .run_if(world_pointer()),
    );
}

/// The interaction systems can also run with a supplied pointer in headless tests.
fn add_interactions(app: &mut App) {
    app.init_resource::<Pointer>()
        .add_systems(Startup, make_drag_box)
        .add_systems(
            Update,
            (
                select,
                order_selected,
                build_at_pointer,
                raze_at_pointer,
                show_selected,
            )
                .chain()
                .before(PathSystems)
                .in_set(BeforePathPlanning)
                .run_if(in_state(AppState::Playing))
                .run_if(settings_closed())
                .run_if(cutscene_idle())
                .run_if(world_pointer()),
        )
        .add_systems(
            Update,
            cancel_drag
                .before(select)
                .in_set(BeforePathPlanning)
                .run_if(in_state(AppState::Playing))
                .run_if(not(settings_closed()
                    .and_then(cutscene_idle())
                    .and_then(world_pointer()))),
        );
}

fn aim_pointer(
    mut pointer: ResMut<Pointer>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<OrbitCamera>>,
    heights: Res<TerrainHeights>,
) {
    pointer.screen = windows.single().ok().and_then(Window::cursor_position);
    pointer.ground = pointer.screen.and_then(|screen| {
        let (camera, transform) = cameras.single().ok()?;
        let ray = camera.viewport_to_world(transform, screen).ok()?;
        let hit = heights.raycast(ray.origin.to_array(), ray.direction.to_array(), FAR_PLANE)?;
        Some(Vec2::new(hit[0], hit[2]))
    });
}

fn make_drag_box(mut commands: Commands) {
    commands.spawn((
        DragBox::default(),
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BorderColor::all(Color::srgb(0.9, 0.9, 0.8)),
        FocusPolicy::Pass,
    ));
}

/// A map, a settings screen or a cut scene interrupts a gesture; don't finish
/// it on the other side.
fn cancel_drag(mut boxes: Query<(&mut DragBox, &mut Node)>) {
    for (mut drag, mut node) in &mut boxes {
        if drag.0.is_some() {
            drag.0 = None;
        }
        if node.display != Display::None {
            node.display = Display::None;
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "input, projection, selection and its UI"
)]
fn select(
    mut commands: Commands,
    pointer: Res<Pointer>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    index: Res<UnitIndex>,
    units: Query<(Entity, &GlobalTransform, Has<Selected>), With<UnitKind>>,
    cameras: Query<(&Camera, &GlobalTransform), With<OrbitCamera>>,
    mut boxes: Query<(&mut DragBox, &mut Node)>,
) {
    let Ok((mut drag, mut node)) = boxes.single_mut() else {
        return;
    };
    if mouse.just_pressed(MouseButton::Left) {
        drag.0 = pointer.screen;
    }
    let corners = drag.0.zip(pointer.screen);
    if mouse.pressed(MouseButton::Left)
        && let Some((a, b)) = corners
        && is_drag(a.to_array(), b.to_array())
    {
        node.display = Display::Flex;
        node.left = Val::Px(a.x.min(b.x));
        node.top = Val::Px(a.y.min(b.y));
        node.width = Val::Px((a.x - b.x).abs());
        node.height = Val::Px((a.y - b.y).abs());
    } else if node.display != Display::None {
        node.display = Display::None;
    }
    if !mouse.pressed(MouseButton::Left) {
        drag.0 = None;
    }
    if !mouse.just_released(MouseButton::Left) {
        return;
    }
    let Some((a, b)) = corners else {
        return;
    };
    let mut picked = HashSet::new();
    if is_drag(a.to_array(), b.to_array()) {
        let Ok((camera, view)) = cameras.single() else {
            return;
        };
        for (unit, transform, _) in &units {
            if let Ok(screen) = camera.world_to_viewport(view, transform.translation())
                && in_box(screen.to_array(), a.to_array(), b.to_array())
            {
                picked.insert(unit);
            }
        }
    } else if let Some(ground) = pointer.ground {
        let nearby = index
            .near(ground, 2.0 + PICK_SLACK)
            .filter(|&(unit, _, _)| units.contains(unit))
            .map(|(unit, at, radius)| (unit, at.to_array(), radius));
        picked.extend(pick(ground.to_array(), nearby));
    }

    let add = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let (mut changed, mut count) = (false, 0);
    for (unit, _, was) in &units {
        let selected = picked.contains(&unit) || (add && was);
        count += usize::from(selected);
        if selected != was {
            changed = true;
            if selected {
                commands.entity(unit).insert(Selected);
            } else {
                commands.entity(unit).remove::<Selected>();
            }
        }
    }
    if changed {
        info!("Selected {count} units");
    }
}

fn order_selected(
    pointer: Res<Pointer>,
    mouse: Res<ButtonInput<MouseButton>>,
    selected: Query<Entity, (With<UnitKind>, With<Selected>)>,
    mut orders: MessageWriter<MoveOrder>,
) {
    if !mouse.just_pressed(MouseButton::Right) {
        return;
    }
    let Some(to) = pointer.ground else {
        return;
    };
    send_order(to, &selected, &mut orders);
}

/// Send and log the same selection order for world and map clicks.
pub(crate) fn send_order(
    to: Vec2,
    selected: &Query<Entity, (With<UnitKind>, With<Selected>)>,
    orders: &mut MessageWriter<MoveOrder>,
) {
    let mut units: Vec<_> = selected.iter().collect();
    if units.is_empty() {
        return;
    }
    units.sort_unstable();
    let [x, z] = to.to_array();
    info!("Ordered {} units to ({x:.0}, {z:.0})", units.len());
    orders.write(MoveOrder { units, to });
}

fn build_at_pointer(
    actions: Res<Actions<Action>>,
    pointer: Res<Pointer>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    look: Option<Res<BuildingLook>>,
    heights: Res<TerrainHeights>,
) {
    if !actions.just_pressed(Action::Build) {
        return;
    }
    let Some(ground) = pointer.ground else {
        return;
    };
    let at = ground.to_array();
    spawn_building(
        &mut commands,
        &mut meshes,
        look.as_deref(),
        &heights.0,
        Site {
            at,
            half: BUILD_SIZE.map(|side| side / 2.0),
            yaw: 0.0,
        },
    );
    let [x, z] = at;
    info!("Placed a building at ({x:.0}, {z:.0})");
}

fn raze_at_pointer(
    actions: Res<Actions<Action>>,
    pointer: Res<Pointer>,
    mut commands: Commands,
    solids: Res<SolidIndex>,
    buildings: Query<(), With<Building>>,
) {
    if !actions.just_pressed(Action::Raze) {
        return;
    }
    let Some(ground) = pointer.ground else {
        return;
    };
    let [x, z] = ground.to_array();
    match building_at(ground, &solids, &buildings) {
        Some(building) => {
            commands.entity(building).despawn();
            info!("Removed a building at ({x:.0}, {z:.0})");
        }
        None => warn!("No building at ({x:.0}, {z:.0})"),
    }
}

fn show_selected(
    look: Option<Res<UnitLook>>,
    added: Query<Entity, Added<Selected>>,
    mut removed: RemovedComponents<Selected>,
    mut units: Query<(
        &UnitKind,
        &mut MeshMaterial3d<StandardMaterial>,
        Has<Selected>,
    )>,
) {
    let Some(look) = look else {
        return;
    };
    for unit in added.iter().chain(removed.read()) {
        if let Ok((&kind, mut material, selected)) = units.get_mut(unit) {
            let kind = look.of(kind);
            material.0 = if selected {
                kind.selected.clone()
            } else {
                kind.material.clone()
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::input::mouse::MouseButtonInput;
    use bevy::input::{ButtonState, InputPlugin};
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use gt_collision::{CollisionPlugin, Shape, Solid};
    use gt_path::PathPlugin;
    use gt_terrain::{Heightfield, Layout};

    use super::*;
    use crate::nav::add_nav;
    use crate::settings_plugin;
    use crate::tests::{Scratch, key};
    use crate::units::{add_units, unit_bundle};

    fn app(scratch: &Scratch) -> App {
        let map = Layout {
            size: 128.0,
            ..Layout::default()
        };
        let file = scratch.0.join("settings.txt");
        let args = ["rts", "--settings", file.to_str().expect("UTF-8")];
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            InputPlugin,
            TransformPlugin,
            StatesPlugin,
            CollisionPlugin::new(),
            PathPlugin::new(map.min_corner(), map.size),
        ))
        .add_plugins(settings_plugin(args.map(String::from).to_vec()))
        .insert_state(AppState::Playing)
        .init_resource::<Assets<Mesh>>()
        .insert_resource(TerrainHeights(Heightfield::build(map, &|_| 0.0)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        add_nav(&mut app);
        add_units(&mut app);
        add_interactions(&mut app);
        app
    }

    fn unit(app: &mut App, ground: Vec2) -> Entity {
        app.world_mut()
            .spawn(unit_bundle(
                UnitKind::Small,
                Vec3::new(ground.x, 0.0, ground.y),
            ))
            .id()
    }

    fn point(app: &mut App, ground: Option<Vec2>) {
        *app.world_mut().resource_mut::<Pointer>() = Pointer {
            screen: Some(Vec2::new(100.0, 100.0)),
            ground,
        };
    }

    /// Moves the pointer to another screen position, leaving its ground point.
    fn drag_to(app: &mut App, screen: Vec2) {
        app.world_mut().resource_mut::<Pointer>().screen = Some(screen);
    }

    /// Whether the dragged selection rectangle is on screen.
    fn drag_box_visible(app: &mut App) -> bool {
        let world = app.world_mut();
        world
            .query_filtered::<&Node, With<DragBox>>()
            .single(world)
            .expect("one drag box")
            .display
            != Display::None
    }

    fn mouse(app: &mut App, button: MouseButton, state: ButtonState) {
        app.world_mut().write_message(MouseButtonInput {
            button,
            state,
            window: Entity::PLACEHOLDER,
        });
    }

    fn frame(app: &mut App) -> Vec<MoveOrder> {
        app.update();
        app.world_mut()
            .resource_mut::<Messages<MoveOrder>>()
            .drain()
            .collect()
    }

    fn click(app: &mut App, point_at: Vec2) {
        point(app, Some(point_at));
        mouse(app, MouseButton::Left, ButtonState::Pressed);
        assert!(frame(app).is_empty());
        mouse(app, MouseButton::Left, ButtonState::Released);
        assert!(frame(app).is_empty());
    }

    fn selected(app: &mut App) -> Vec<Entity> {
        let world = app.world_mut();
        let mut selected: Vec<_> = world
            .query_filtered::<Entity, With<Selected>>()
            .iter(world)
            .collect();
        selected.sort_unstable();
        selected
    }

    #[test]
    fn a_click_selects_the_unit_under_the_pointer_and_shift_adds() {
        let scratch = Scratch::new("select-add");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        let b = unit(&mut app, Vec2::new(10.0, 0.0));
        click(&mut app, Vec2::ZERO);
        assert_eq!(selected(&mut app), [a]);
        click(&mut app, Vec2::new(10.0, 0.0));
        assert_eq!(selected(&mut app), [b]);
        key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
        click(&mut app, Vec2::ZERO);
        let mut both = vec![a, b];
        both.sort_unstable();
        assert_eq!(selected(&mut app), both);
        // Adding a unit again does not change the selection.
        click(&mut app, Vec2::ZERO);
        assert_eq!(selected(&mut app), both);
    }

    #[test]
    fn selection_waits_while_the_pointer_is_on_the_map() {
        let scratch = Scratch::new("select-map");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        unit(&mut app, Vec2::new(10.0, 0.0));
        app.world_mut().entity_mut(a).insert(Selected);
        app.insert_resource(gt_map::MapPointer {
            panel: Some(gt_map::MapPanel::Minimap),
            at: Some(Vec2::new(10.0, 0.0)),
        });
        click(&mut app, Vec2::new(10.0, 0.0));
        assert_eq!(selected(&mut app), [a]);
    }

    #[test]
    fn a_click_on_empty_ground_clears_the_selection() {
        let scratch = Scratch::new("select-clear");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        click(&mut app, Vec2::ZERO);
        assert_eq!(selected(&mut app), [a]);
        click(&mut app, Vec2::new(30.0, 30.0));
        assert!(selected(&mut app).is_empty());
    }

    #[test]
    fn a_right_click_orders_the_selected_units_to_the_ground_point() {
        let scratch = Scratch::new("order-selected");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        let b = unit(&mut app, Vec2::new(10.0, 0.0));
        unit(&mut app, Vec2::new(-10.0, 0.0));
        app.world_mut().entity_mut(a).insert(Selected);
        app.world_mut().entity_mut(b).insert(Selected);
        let to = Vec2::new(20.0, 30.0);
        point(&mut app, Some(to));
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        let sent = frame(&mut app);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].units, selected(&mut app));
        assert_eq!(sent[0].to, to);
        assert!(frame(&mut app).is_empty());
    }

    #[test]
    fn a_click_that_misses_the_ground_orders_nothing() {
        let scratch = Scratch::new("order-sky");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        app.world_mut().entity_mut(a).insert(Selected);
        point(&mut app, None);
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        assert!(frame(&mut app).is_empty());
        assert_eq!(selected(&mut app), [a]);
    }

    #[test]
    fn a_right_click_with_nothing_selected_orders_nothing() {
        let scratch = Scratch::new("order-none");
        let mut app = app(&scratch);
        unit(&mut app, Vec2::ZERO);
        point(&mut app, Some(Vec2::new(20.0, 20.0)));
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        assert!(frame(&mut app).is_empty());
    }

    #[test]
    fn settings_interrupt_a_drag_and_hold_pointer_actions() {
        let scratch = Scratch::new("input-settings");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        app.world_mut().entity_mut(a).insert(Selected);
        point(&mut app, Some(Vec2::new(20.0, 20.0)));
        mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
        frame(&mut app);
        assert!(!drag_box_visible(&mut app));
        // Past the drag threshold the rectangle is on screen.
        drag_to(&mut app, Vec2::new(140.0, 80.0));
        frame(&mut app);
        assert!(drag_box_visible(&mut app));

        app.world_mut().insert_resource(gt_settings::SettingsOpen);
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        key(&mut app, KeyCode::KeyB, ButtonState::Pressed);
        assert!(frame(&mut app).is_empty());
        // The interrupted drag takes its rectangle with it.
        assert!(!drag_box_visible(&mut app));
        let world = app.world_mut();
        assert_eq!(world.query::<&Building>().iter(world).count(), 0);
        world.remove_resource::<gt_settings::SettingsOpen>();

        mouse(&mut app, MouseButton::Left, ButtonState::Released);
        assert!(frame(&mut app).is_empty());
        assert!(!drag_box_visible(&mut app));
        assert_eq!(selected(&mut app), [a]);
    }

    #[test]
    fn a_cut_scene_holds_pointer_actions() {
        let scratch = Scratch::new("input-scene");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        app.world_mut().entity_mut(a).insert(Selected);
        app.insert_resource(gt_cutscene::CutscenePlaying {
            name: "scene".into(),
            shot: 0,
            elapsed: 0.0,
            eye: Vec3::Y,
            look: Vec3::ZERO,
        });
        point(&mut app, Some(Vec2::new(20.0, 20.0)));
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        key(&mut app, KeyCode::KeyB, ButtonState::Pressed);
        assert!(frame(&mut app).is_empty());
        click(&mut app, Vec2::new(30.0, 30.0));
        assert_eq!(selected(&mut app), [a]);
        let world = app.world_mut();
        assert_eq!(world.query::<&Building>().iter(world).count(), 0);
    }

    #[test]
    fn b_places_and_x_removes_a_building_at_the_pointer() {
        let scratch = Scratch::new("build-raze");
        let mut app = app(&scratch);
        let at = Vec2::new(20.0, -10.0);
        point(&mut app, Some(at));
        key(&mut app, KeyCode::KeyB, ButtonState::Pressed);
        frame(&mut app);
        {
            let world = app.world_mut();
            let (solid, transform) = world
                .query_filtered::<(&Solid, &Transform), With<Building>>()
                .single(world)
                .unwrap();
            assert!(matches!(solid.0, Shape::Rect { half: [10.0, 6.0] }));
            assert_eq!(transform.translation.xz(), at);
            assert_eq!(transform.rotation, Quat::IDENTITY);
        }
        key(&mut app, KeyCode::KeyB, ButtonState::Released);
        frame(&mut app);
        key(&mut app, KeyCode::KeyX, ButtonState::Pressed);
        frame(&mut app);
        let world = app.world_mut();
        assert_eq!(world.query::<&Building>().iter(world).count(), 0);
    }
}
