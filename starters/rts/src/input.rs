//! Mouse selection, movement orders and building keys.

use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use gt_camera::OrbitCamera;
use gt_collision::SolidIndex;
use gt_cutscene::cutscene_idle;
use gt_hud::{WorldInput, keys_on_world, pointer_on_world};
use gt_path::{MoveOrder, PathSystems};
use gt_settings::{Actions, settings_closed};
use gt_terrain::TerrainHeights;
use gt_vfx::Blast;

use crate::buildings::{
    Building, BuildingLook, blast_from, building_at, placed_building, spawn_building,
};
use crate::cues::CueKind;
use crate::hud::HudNote;
use crate::select::{in_box, is_drag, pick};
use crate::sites::Site;
use crate::sound::Cue;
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
pub(crate) struct DragBox(Option<Vec2>);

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
            .run_if(keys_on_world()),
    );
}

/// The interaction systems can also run with a supplied pointer in headless tests.
///
/// A cut scene or a layer covering the window holds all of them. Orders and buildings also
/// need the pointer on the world; `select` asks about it at the press only, so a
/// drag begun on the world ends wherever it is let go.
fn add_interactions(app: &mut App) {
    app.init_resource::<Pointer>()
        .add_systems(Startup, make_drag_box)
        .add_systems(
            Update,
            (
                (
                    select,
                    (order_selected, build_at_pointer, raze_at_pointer)
                        .chain()
                        .run_if(pointer_on_world()),
                )
                    .chain()
                    .run_if(settings_closed())
                    .run_if(cutscene_idle())
                    .run_if(keys_on_world()),
                // Also after the HUD's buttons change the selection.
                show_selected,
            )
                .chain()
                .before(PathSystems)
                .in_set(BeforePathPlanning)
                .run_if(in_state(AppState::Playing)),
        )
        .add_systems(
            Update,
            cancel_drag
                .before(select)
                .in_set(BeforePathPlanning)
                .run_if(in_state(AppState::Playing))
                .run_if(not(settings_closed()
                    .and_then(cutscene_idle())
                    .and_then(keys_on_world()))),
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
        Pickable::IGNORE,
    ));
}

/// A map, a settings screen or a cut scene interrupts a gesture; don't finish
/// it on the other side.
pub(crate) fn cancel_drag(mut boxes: Query<(&mut DragBox, &mut Node)>) {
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
    world: Res<WorldInput>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    meshes: Res<Assets<Mesh>>,
    units: Query<(Entity, &UnitKind, &Mesh3d, &GlobalTransform, Has<Selected>)>,
    cameras: Query<(&Camera, &GlobalTransform), With<OrbitCamera>>,
    mut boxes: Query<(&mut DragBox, &mut Node)>,
    mut cues: MessageWriter<Cue>,
) {
    let Ok((mut drag, mut node)) = boxes.single_mut() else {
        return;
    };
    if mouse.just_pressed(MouseButton::Left) {
        drag.0 = pointer.screen.filter(|_| world.pointer);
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
    let Ok((camera, view)) = cameras.single() else {
        return;
    };
    if is_drag(a.to_array(), b.to_array()) {
        for (unit, _, _, transform, _) in &units {
            if let Ok(screen) = camera.world_to_viewport(view, transform.translation())
                && in_box(screen.to_array(), a.to_array(), b.to_array())
            {
                picked.insert(unit);
            }
        }
    } else if let (Some(ground), Some(cursor)) = (pointer.ground, pointer.screen) {
        let hits = units.iter().filter_map(|(unit, _, mesh, transform, _)| {
            let mesh = meshes.get(&mesh.0)?;
            gt_select::plugin::hit_mesh_outline(
                camera,
                view,
                mesh,
                transform,
                cursor.to_array(),
                10.0,
            )
            .then(|| {
                let delta = transform.translation().xz() - ground;
                (unit, delta.length_squared())
            })
        });
        picked.extend(pick(hits));
    }

    let add = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let (mut changed, mut count) = (false, 0);
    for (unit, _, _, _, was) in &units {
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
        cues.write(Cue::flat(CueKind::Select));
    }
}

fn order_selected(
    pointer: Res<Pointer>,
    mouse: Res<ButtonInput<MouseButton>>,
    selected: Query<Entity, (With<UnitKind>, With<Selected>)>,
    mut orders: MessageWriter<MoveOrder>,
    mut notes: MessageWriter<HudNote>,
    mut cues: MessageWriter<Cue>,
) {
    if !mouse.just_pressed(MouseButton::Right) {
        return;
    }
    let Some(to) = pointer.ground else {
        cues.write(Cue::flat(CueKind::Refused));
        return;
    };
    send_order(to, &selected, &mut orders, &mut notes, &mut cues);
}

/// Send, log and cue the same selection order for world and map clicks.
pub(crate) fn send_order(
    to: Vec2,
    selected: &Query<Entity, (With<UnitKind>, With<Selected>)>,
    orders: &mut MessageWriter<MoveOrder>,
    notes: &mut MessageWriter<HudNote>,
    cues: &mut MessageWriter<Cue>,
) {
    let mut units: Vec<_> = selected.iter().collect();
    if units.is_empty() {
        cues.write(Cue::flat(CueKind::Refused));
        return;
    }
    units.sort_unstable();
    let [x, z] = to.to_array();
    info!("Ordered {} units to ({x:.0}, {z:.0})", units.len());
    notes.write(HudNote(format!("Ordered {} units", units.len())));
    orders.write(MoveOrder { units, to });
    cues.write(Cue::flat(CueKind::Order));
}

#[expect(
    clippy::too_many_arguments,
    reason = "the building, its notice and its cue"
)]
fn build_at_pointer(
    actions: Res<Actions<Action>>,
    pointer: Res<Pointer>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    look: Option<Res<BuildingLook>>,
    heights: Res<TerrainHeights>,
    mut notes: MessageWriter<HudNote>,
    mut cues: MessageWriter<Cue>,
) {
    if !actions.just_pressed(Action::Build) {
        return;
    }
    let Some(ground) = pointer.ground else {
        cues.write(Cue::flat(CueKind::Refused));
        return;
    };
    let at = ground.to_array();
    let site = Site {
        at,
        half: BUILD_SIZE.map(|side| side / 2.0),
        yaw: 0.0,
    };
    let building = spawn_building(
        &mut commands,
        &mut meshes,
        look.as_deref(),
        &heights.0,
        site,
    );
    placed_building(&mut commands, building, site);
    let [x, z] = at;
    info!("Placed a building at ({x:.0}, {z:.0})");
    notes.write(HudNote("Placed a building".into()));
    cues.write(Cue::flat(CueKind::Build));
}

#[expect(
    clippy::too_many_arguments,
    reason = "the key and the pointer, what is razed, and the blast, note and cue it gives"
)]
fn raze_at_pointer(
    actions: Res<Actions<Action>>,
    pointer: Res<Pointer>,
    mut commands: Commands,
    solids: Res<SolidIndex>,
    buildings: Query<&Transform, With<Building>>,
    mut blasts: MessageWriter<Blast>,
    mut notes: MessageWriter<HudNote>,
    mut cues: MessageWriter<Cue>,
) {
    if !actions.just_pressed(Action::Raze) {
        return;
    }
    let Some(ground) = pointer.ground else {
        cues.write(Cue::flat(CueKind::Refused));
        return;
    };
    let [x, z] = ground.to_array();
    match building_at(ground, &solids, &buildings) {
        Some(building) => {
            if let Ok(pose) = buildings.get(building) {
                blasts.write(blast_from(pose));
            }
            commands.entity(building).despawn();
            info!("Removed a building at ({x:.0}, {z:.0})");
            notes.write(HudNote("Removed a building".into()));
            cues.write(Cue::flat(CueKind::Raze));
        }
        None => {
            warn!("No building at ({x:.0}, {z:.0})");
            cues.write(Cue::flat(CueKind::Refused));
        }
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
pub(crate) mod tests {
    use std::time::Duration;

    use bevy::camera::RenderTargetInfo;
    use bevy::input::mouse::MouseButtonInput;
    use bevy::input::{ButtonState, InputPlugin};
    use bevy::math::UVec2;
    use bevy::picking::backend::HitData;
    use bevy::picking::events::PointerState;
    use bevy::picking::hover::HoverMap;
    use bevy::picking::pointer::PointerId;
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use gt_camera::{Orbit, OrbitCamera};
    use gt_collision::{CollisionPlugin, Shape, Solid};
    use gt_hud::Notice;
    use gt_path::PathPlugin;
    use gt_settings::{PauseAction, PauseMenu, PauseMenuAction, PausePage};
    use gt_terrain::{Heightfield, Layout};

    use super::*;
    use crate::BeforePathPlanning;
    use crate::buildings::BLAST_SIZE;
    use crate::hud::{Count, HudRoot, add_hud};
    use crate::nav::add_nav;
    use crate::scene::tests::some_scene;
    use crate::settings_plugin;
    use crate::tests::{Scratch, key, tap};
    use crate::units::{add_units, unit_bundle};

    pub(crate) fn app(scratch: &Scratch) -> App {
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
        let mut camera = Camera::default();
        camera.computed.clip_from_view = Mat4::from_cols_array(&[
            1.0 / 64.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0 / 64.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ]);
        camera.computed.target_info = Some(RenderTargetInfo {
            physical_size: UVec2::splat(1000),
            scale_factor: 1.0,
        });
        app.world_mut().spawn((
            camera,
            OrbitCamera(Orbit::default()),
            GlobalTransform::IDENTITY,
        ));
        let unit_mesh = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(Mesh::from(Cylinder::new(0.5, 2.0)));
        app.insert_resource(TestUnitMesh(unit_mesh));
        app.add_message::<Cue>().add_message::<Blast>();
        add_nav(&mut app);
        add_units(&mut app);
        add_hud(&mut app);
        add_interactions(&mut app);
        crate::pause::add_pause(&mut app);
        app
    }

    #[derive(Resource, Default)]
    struct GameplayFrames(usize);

    fn count_gameplay_frame(mut frames: ResMut<GameplayFrames>) {
        frames.0 += 1;
    }

    #[derive(Resource)]
    struct TestUnitMesh(Handle<Mesh>);

    pub(crate) fn unit(app: &mut App, ground: Vec2) -> Entity {
        let mesh = app.world().resource::<TestUnitMesh>().0.clone();
        app.world_mut()
            .spawn(unit_bundle(
                UnitKind::Small,
                Vec3::new(ground.x, 0.0, ground.y),
            ))
            .insert(Mesh3d(mesh))
            .id()
    }

    pub(crate) fn point(app: &mut App, ground: Option<Vec2>) {
        *app.world_mut().resource_mut::<Pointer>() = Pointer {
            screen: ground.map(|ground| {
                Vec2::new(
                    500.0 + ground.x * (1000.0 / 128.0),
                    500.0 - ground.y * (1000.0 / 128.0),
                )
            }),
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

    pub(crate) fn mouse(app: &mut App, button: MouseButton, state: ButtonState) {
        app.world_mut().write_message(MouseButtonInput {
            button,
            state,
            window: Entity::PLACEHOLDER,
        });
    }

    pub(crate) fn frame(app: &mut App) -> Vec<MoveOrder> {
        app.update();
        app.world_mut()
            .resource_mut::<Messages<MoveOrder>>()
            .drain()
            .collect()
    }

    pub(crate) fn click(app: &mut App, point_at: Vec2) {
        point(app, Some(point_at));
        mouse(app, MouseButton::Left, ButtonState::Pressed);
        assert!(frame(app).is_empty());
        mouse(app, MouseButton::Left, ButtonState::Released);
        assert!(frame(app).is_empty());
    }

    fn drag_select(app: &mut App, from: Vec2, to: Vec2) {
        point(app, Some(from));
        mouse(app, MouseButton::Left, ButtonState::Pressed);
        frame(app);
        drag_to(
            app,
            Vec2::new(
                500.0 + to.x * (1000.0 / 128.0),
                500.0 - to.y * (1000.0 / 128.0),
            ),
        );
        frame(app);
        mouse(app, MouseButton::Left, ButtonState::Released);
        frame(app);
    }

    pub(crate) fn selected(app: &mut App) -> Vec<Entity> {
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
    fn click_picking_uses_the_rendered_outline_and_ten_pixel_allowance() {
        let scratch = Scratch::new("select-outline");
        let mut app = app(&scratch);
        let unit = unit(&mut app, Vec2::ZERO);

        point(&mut app, Some(Vec2::ZERO));
        app.world_mut().resource_mut::<Pointer>().screen = Some(Vec2::new(513.8, 500.0));
        mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
        frame(&mut app);
        mouse(&mut app, MouseButton::Left, ButtonState::Released);
        frame(&mut app);
        assert_eq!(selected(&mut app), [unit]);

        point(&mut app, Some(Vec2::ZERO));
        app.world_mut().resource_mut::<Pointer>().screen = Some(Vec2::new(513.92, 500.0));
        mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
        frame(&mut app);
        mouse(&mut app, MouseButton::Left, ButtonState::Released);
        frame(&mut app);
        assert!(selected(&mut app).is_empty());
    }

    #[test]
    fn reverse_box_drag_keeps_projected_center_selection() {
        let scratch = Scratch::new("select-box-reverse");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        let b = unit(&mut app, Vec2::new(10.0, 0.0));

        drag_select(&mut app, Vec2::new(15.0, 5.0), Vec2::new(5.0, -5.0));
        assert_eq!(selected(&mut app), [b]);
        drag_select(&mut app, Vec2::new(5.0, -5.0), Vec2::new(15.0, 5.0));
        assert_eq!(selected(&mut app), [b]);
        assert!(!selected(&mut app).contains(&a));
    }

    /// What picking finds on top under the mouse.
    fn hover(app: &mut App, entity: Entity) {
        let hit = HitData::new(Entity::PLACEHOLDER, 0.0, None, None);
        app.world_mut()
            .resource_mut::<HoverMap>()
            .insert(PointerId::Mouse, [(entity, hit)].into_iter().collect());
    }

    /// Picking's data and a window, which is the world, with a node over a part
    /// of it, as the HUD's panel and the minimap are.
    fn layers(app: &mut App) -> (Entity, Entity) {
        app.init_resource::<HoverMap>()
            .init_resource::<PointerState>();
        let window = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        let panel = app.world_mut().spawn(Node::default()).id();
        (window, panel)
    }

    #[test]
    fn a_click_over_the_hud_selects_nothing() {
        let scratch = Scratch::new("select-hud");
        let mut app = app(&scratch);
        let (window, panel) = layers(&mut app);
        let a = unit(&mut app, Vec2::ZERO);
        let b = unit(&mut app, Vec2::new(10.0, 0.0));
        app.world_mut().entity_mut(a).insert(Selected);
        hover(&mut app, panel);
        click(&mut app, Vec2::new(10.0, 0.0));
        assert_eq!(selected(&mut app), [a]);
        // Nor does it order or build.
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        key(&mut app, KeyCode::KeyB, ButtonState::Pressed);
        assert!(frame(&mut app).is_empty());
        let world = app.world_mut();
        assert_eq!(world.query::<&Building>().iter(world).count(), 0);
        // The same click over the world selects.
        hover(&mut app, window);
        click(&mut app, Vec2::new(10.0, 0.0));
        assert_eq!(selected(&mut app), [b]);
    }

    #[test]
    fn a_press_says_whose_click_it_is_wherever_it_is_let_go() {
        let scratch = Scratch::new("select-release");
        let mut app = app(&scratch);
        let (window, panel) = layers(&mut app);
        let a = unit(&mut app, Vec2::ZERO);
        let b = unit(&mut app, Vec2::new(10.0, 0.0));
        let mut press_and_release = |ground, from, to| {
            point(&mut app, Some(ground));
            hover(&mut app, from);
            mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
            frame(&mut app);
            hover(&mut app, to);
            mouse(&mut app, MouseButton::Left, ButtonState::Released);
            frame(&mut app);
            selected(&mut app)
        };
        assert_eq!(press_and_release(Vec2::ZERO, window, panel), [a]);
        assert_eq!(press_and_release(Vec2::new(10.0, 0.0), panel, window), [a]);
        assert_eq!(press_and_release(Vec2::new(10.0, 0.0), window, window), [b]);
    }

    #[test]
    fn the_hud_root_and_the_box_let_the_pointer_through() {
        let scratch = Scratch::new("hud-pickable");
        let mut app = app(&scratch);
        app.update();
        fn pickable<C: Component>(app: &mut App) -> Pickable {
            let world = app.world_mut();
            let mut query = world.query_filtered::<&Pickable, With<C>>();
            *query.single(world).expect("one, with a Pickable")
        }
        assert_eq!(pickable::<HudRoot>(&mut app), Pickable::IGNORE);
        assert_eq!(pickable::<Notice>(&mut app), Pickable::IGNORE);
        // The corner's count; the panel's line has no `Pickable` of its own.
        assert_eq!(pickable::<Count>(&mut app), Pickable::IGNORE);
        assert_eq!(pickable::<DragBox>(&mut app), Pickable::IGNORE);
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
    fn pause_interrupts_drag_and_blocks_world_input_through_resume() {
        let scratch = Scratch::new("input-pause");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        app.init_resource::<GameplayFrames>()
            .add_systems(Update, count_gameplay_frame.in_set(BeforePathPlanning));
        point(&mut app, Some(Vec2::new(20.0, 20.0)));
        mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
        frame(&mut app);
        drag_to(&mut app, Vec2::new(140.0, 80.0));
        frame(&mut app);
        assert!(drag_box_visible(&mut app));
        let gameplay_frames = app.world().resource::<GameplayFrames>().0;

        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        frame(&mut app);
        assert_eq!(app.world().resource::<GameplayFrames>().0, gameplay_frames);
        assert!(!drag_box_visible(&mut app));
        let menu = {
            let world = app.world_mut();
            let mut menus = world.query::<(Entity, &PauseMenu)>();
            let (menu, _) = menus.single(world).expect("one pause menu");
            menu
        };

        point(&mut app, Some(Vec2::ZERO));
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        key(&mut app, KeyCode::KeyB, ButtonState::Pressed);
        assert!(frame(&mut app).is_empty());
        assert_eq!(app.world().resource::<GameplayFrames>().0, gameplay_frames);
        {
            let world = app.world_mut();
            assert!(world.query::<&Building>().iter(world).next().is_none());
            assert!(world.get::<PauseMenu>(menu).is_some());
        }

        app.world_mut().write_message(PauseMenuAction {
            menu,
            action: PauseAction::Resume,
        });
        mouse(&mut app, MouseButton::Left, ButtonState::Released);
        assert!(frame(&mut app).is_empty());
        assert_eq!(app.world().resource::<GameplayFrames>().0, gameplay_frames);
        assert!(selected(&mut app).is_empty());
        assert!(!drag_box_visible(&mut app));

        click(&mut app, Vec2::ZERO);
        assert_eq!(selected(&mut app), [a]);
        assert!(app.world().resource::<GameplayFrames>().0 > gameplay_frames);
    }

    #[test]
    fn rts_pause_preserves_build_and_raze_on_the_previous_update() {
        let scratch = Scratch::new("pause-grid");
        let mut app = app(&scratch);
        // Messages expire only once fixed updates run, which needs time to pass.
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        let at = Vec2::new(20.0, -10.0);
        point(&mut app, Some(at));
        for (command, cost) in [
            (KeyCode::KeyB, gt_path::BLOCKED),
            (KeyCode::KeyX, gt_path::OPEN),
        ] {
            key(&mut app, command, ButtonState::Pressed);
            app.update();
            key(&mut app, command, ButtonState::Released);
            tap(&mut app, KeyCode::Escape);
            for _ in 0..5 {
                app.update();
            }
            tap(&mut app, KeyCode::Escape);
            assert_eq!(
                app.world()
                    .resource::<gt_path::NavGrid>()
                    .cost_at(at.to_array()),
                cost
            );
        }
    }

    #[test]
    fn rts_pause_blocks_fresh_orders_and_placement_on_both_edges_and_between() {
        let scratch = Scratch::new("pause-edges");
        let mut app = app(&scratch);
        let selected = unit(&mut app, Vec2::ZERO);
        app.world_mut().entity_mut(selected).insert(Selected);
        point(&mut app, Some(Vec2::new(20.0, 20.0)));
        for toggle in [true, false, true] {
            if toggle {
                key(&mut app, KeyCode::Escape, ButtonState::Pressed);
            }
            mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
            key(&mut app, KeyCode::KeyB, ButtonState::Pressed);
            assert!(frame(&mut app).is_empty());
            let world = app.world_mut();
            assert_eq!(world.query::<&Building>().iter(world).count(), 0);
            if toggle {
                key(&mut app, KeyCode::Escape, ButtonState::Released);
            }
            mouse(&mut app, MouseButton::Right, ButtonState::Released);
            key(&mut app, KeyCode::KeyB, ButtonState::Released);
            assert!(frame(&mut app).is_empty());
        }
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        key(&mut app, KeyCode::KeyB, ButtonState::Pressed);
        assert_eq!(frame(&mut app).len(), 1);
        let world = app.world_mut();
        assert_eq!(world.query::<&Building>().iter(world).count(), 1);
    }

    #[test]
    fn pause_blocks_orders_for_a_selected_unit_until_resume() {
        let scratch = Scratch::new("input-pause-order");
        let mut app = app(&scratch);
        let unit = unit(&mut app, Vec2::ZERO);
        app.world_mut().entity_mut(unit).insert(Selected);
        let to = Vec2::new(20.0, 30.0);
        point(&mut app, Some(to));

        tap(&mut app, KeyCode::Escape);
        assert_eq!(selected(&mut app), [unit]);
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        assert!(frame(&mut app).is_empty());
        mouse(&mut app, MouseButton::Right, ButtonState::Released);
        assert!(frame(&mut app).is_empty());

        tap(&mut app, KeyCode::Escape);
        mouse(&mut app, MouseButton::Right, ButtonState::Pressed);
        let sent = frame(&mut app);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].units, [unit]);
        assert_eq!(sent[0].to, to);
    }

    #[test]
    fn pause_settings_returns_to_menu_and_escape_resumes() {
        let scratch = Scratch::new("input-pause-settings");
        let mut app = app(&scratch);
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        frame(&mut app);
        key(&mut app, KeyCode::Escape, ButtonState::Released);
        frame(&mut app);

        key(&mut app, KeyCode::ArrowDown, ButtonState::Pressed);
        frame(&mut app);
        key(&mut app, KeyCode::ArrowDown, ButtonState::Released);
        frame(&mut app);
        // The Settings screen consumes the request on the release frame.
        tap(&mut app, KeyCode::Enter);
        assert!(app.world().contains_resource::<gt_settings::SettingsOpen>());

        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        frame(&mut app);
        assert!(!app.world().contains_resource::<gt_settings::SettingsOpen>());
        let world = app.world_mut();
        let mut menus = world.query::<&PauseMenu>();
        assert_eq!(menus.single(world).unwrap().page(), PausePage::Menu);

        key(&mut app, KeyCode::Escape, ButtonState::Released);
        frame(&mut app);
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        frame(&mut app);
        let world = app.world_mut();
        let mut menus = world.query::<&PauseMenu>();
        assert!(menus.iter(world).next().is_none());
    }

    #[test]
    fn pause_quit_requires_confirmation_with_cancel_focused_first() {
        let scratch = Scratch::new("input-pause-quit");
        let mut app = app(&scratch);
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        frame(&mut app);
        key(&mut app, KeyCode::Escape, ButtonState::Released);
        frame(&mut app);

        for key_code in [KeyCode::ArrowDown, KeyCode::ArrowDown] {
            key(&mut app, key_code, ButtonState::Pressed);
            frame(&mut app);
            key(&mut app, key_code, ButtonState::Released);
            frame(&mut app);
        }
        // The menu applies each page change on the following update.
        tap(&mut app, KeyCode::Enter);
        let menu = {
            let world = app.world_mut();
            let mut menus = world.query::<(Entity, &PauseMenu)>();
            let (menu, pause) = menus.single(world).expect("one pause menu");
            assert_eq!(pause.page(), PausePage::ConfirmQuit);
            menu
        };
        assert!(app.world().resource::<Messages<AppExit>>().is_empty());
        tap(&mut app, KeyCode::Escape);
        {
            let world = app.world_mut();
            assert_eq!(
                world.get::<PauseMenu>(menu).unwrap().page(),
                PausePage::Menu
            );
        }
        assert!(app.world().resource::<Messages<AppExit>>().is_empty());

        key(&mut app, KeyCode::Enter, ButtonState::Pressed);
        frame(&mut app);
        key(&mut app, KeyCode::Enter, ButtonState::Released);
        frame(&mut app);
        key(&mut app, KeyCode::ArrowDown, ButtonState::Pressed);
        frame(&mut app);
        key(&mut app, KeyCode::ArrowDown, ButtonState::Released);
        frame(&mut app);
        key(&mut app, KeyCode::Enter, ButtonState::Pressed);
        frame(&mut app);
        assert_eq!(app.world().resource::<Messages<AppExit>>().len(), 1);
    }

    #[test]
    fn pause_waits_until_intro_and_full_map_release_the_escape_action() {
        let scratch = Scratch::new("input-pause-priority");
        let mut app = app(&scratch);
        app.insert_resource(some_scene());

        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        frame(&mut app);
        {
            let world = app.world_mut();
            let mut menus = world.query::<&PauseMenu>();
            assert!(menus.iter(world).next().is_none());
        }
        key(&mut app, KeyCode::Escape, ButtonState::Released);
        frame(&mut app);

        app.world_mut()
            .remove_resource::<gt_cutscene::CutscenePlaying>();
        app.insert_resource(gt_map::FullMapOpen);
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        frame(&mut app);
        {
            let world = app.world_mut();
            let mut menus = world.query::<&PauseMenu>();
            assert!(menus.iter(world).next().is_none());
        }
        key(&mut app, KeyCode::Escape, ButtonState::Released);
        frame(&mut app);

        app.world_mut().remove_resource::<gt_map::FullMapOpen>();
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        frame(&mut app);
        let world = app.world_mut();
        let mut menus = world.query::<&PauseMenu>();
        assert!(menus.iter(world).next().is_some());
    }

    #[test]
    fn a_cut_scene_holds_pointer_actions() {
        let scratch = Scratch::new("input-scene");
        let mut app = app(&scratch);
        let a = unit(&mut app, Vec2::ZERO);
        app.world_mut().entity_mut(a).insert(Selected);
        app.insert_resource(some_scene());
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

    #[test]
    fn the_raze_key_sets_off_a_blast_where_the_building_stood() {
        let scratch = Scratch::new("raze-blast");
        let mut app = app(&scratch);
        let at = Vec2::new(20.0, -10.0);
        point(&mut app, Some(at));
        key(&mut app, KeyCode::KeyB, ButtonState::Pressed);
        frame(&mut app);
        key(&mut app, KeyCode::KeyB, ButtonState::Released);
        frame(&mut app);
        let blasts = |app: &mut App| -> Vec<Blast> {
            let mut messages = app.world_mut().resource_mut::<Messages<Blast>>();
            messages.drain().collect()
        };
        assert!(blasts(&mut app).is_empty(), "placing is no blast");
        key(&mut app, KeyCode::KeyX, ButtonState::Pressed);
        frame(&mut app);
        let blasts = blasts(&mut app);
        assert_eq!(blasts.len(), 1);
        assert_eq!(blasts[0].at.xz(), at);
        assert_eq!(blasts[0].size, BLAST_SIZE);
    }
}
