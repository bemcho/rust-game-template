//! The RTS's map colours, markers and interactions.

use std::sync::{Arc, LazyLock};

use bevy::color::{ColorToPacked, Mix};
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use gt_camera::{OrbitCamera, OrbitCameraSystems};
use gt_cutscene::cutscene_idle;
use gt_map::{
    CloseFullMap, FullMapOpen, MapArea, MapBackground, MapClicked, MapDot, MapPanel, MapPlugin,
    MapPointer, MapSystems, Minimap, OpenFullMap, SetMapBackground,
};
use gt_path::{MoveOrder, PathSystems};
use gt_settings::{Actions, settings_closed};
use gt_terrain::{Ground, Layout, TerrainHeights};

use crate::buildings::Building;
use crate::hud::HudNote;
use crate::input::{Selected, send_order};
use crate::npc::{Cast, colour};
use crate::scene::GameUi;
use crate::sound::Cue;
use crate::units::UnitKind;
use crate::{Action, AppState, BeforePathPlanning};

/// The default ground and its low, high and steep colours, built once: the map
/// asks for a colour at every pixel.
static GROUND: LazyLock<(Ground, [LinearRgba; 3])> = LazyLock::new(|| {
    let ground = Ground::default();
    let colours = [ground.low, ground.high, ground.steep].map(|colour| colour.to_linear());
    (ground, colours)
});

/// The ground material's height and slope colours, without its spatial noise.
pub fn map_colour(height: f32, slope: f32) -> [u8; 4] {
    let (ground, [low, high, steep]) = &*GROUND;
    let smooth = |from: f32, to: f32, value: f32| {
        let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let colour = low
        .mix(high, smooth(ground.low_height, ground.high_height, height))
        .mix(steep, smooth(ground.steep_from, ground.steep_full, slope));
    Color::from(colour).to_srgba().to_u8_array()
}

/// Where the latest left click on a map put the focus, until [`crate::whole_map`]
/// takes it.
#[derive(Resource, Default)]
pub(crate) struct ClickedFocus(pub Option<Vec2>);

/// Install the map and its starter wiring unless the comparison flag omits it.
pub(crate) fn add_minimap(app: &mut App, args: &[String]) {
    if args.iter().any(|arg| arg == "--no-map") {
        return;
    }
    app.add_plugins(MapPlugin::new(MapArea::centred(Layout::default().size)))
        .init_resource::<ClickedFocus>()
        .configure_sets(
            PreUpdate,
            MapSystems::Input
                .run_if(settings_closed())
                .run_if(crate::pause::gameplay_running),
        )
        .add_systems(OnEnter(AppState::Playing), make_minimap)
        .add_systems(
            Update,
            (map_clicks, toggle_map)
                .before(PathSystems)
                .in_set(BeforePathPlanning)
                .run_if(in_state(AppState::Playing))
                .run_if(settings_closed())
                .run_if(cutscene_idle()),
        )
        .add_systems(PostUpdate, mark_dots.before(MapSystems::Paint))
        .add_systems(PostUpdate, log_minimap_wheel.after(OrbitCameraSystems));
}

fn make_minimap(
    mut commands: Commands,
    heights: Res<TerrainHeights>,
    mut background: MessageWriter<SetMapBackground>,
) {
    let heights = heights.as_ref().clone();
    background.write(SetMapBackground(MapBackground::Colour(Arc::new(
        move |at| map_colour(heights.height_at(at), heights.slope_at(at)),
    ))));
    commands
        .spawn((
            GameUi,
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(12.0),
                bottom: Val::Px(12.0),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BorderColor::all(Color::srgb(0.6, 0.6, 0.6)),
        ))
        .with_children(|frame| {
            frame.spawn((
                Minimap,
                Node {
                    width: Val::Px(256.0),
                    height: Val::Px(256.0),
                    ..default()
                },
            ));
        });
}

fn mark_dots(
    mut commands: Commands,
    units: Query<(Entity, &UnitKind), Added<UnitKind>>,
    npcs: Query<(Entity, &Cast), Added<Cast>>,
    buildings: Query<Entity, Added<Building>>,
) {
    for (entity, kind) in &units {
        commands.entity(entity).insert(MapDot {
            colour: kind.colour(),
        });
    }
    for (entity, cast) in &npcs {
        commands.entity(entity).insert(MapDot {
            colour: colour(cast.0),
        });
    }
    for entity in &buildings {
        commands.entity(entity).insert(MapDot {
            colour: Color::srgb(0.55, 0.55, 0.6),
        });
    }
}

fn toggle_map(
    actions: Res<Actions<Action>>,
    open: Option<Res<FullMapOpen>>,
    mut opens: MessageWriter<OpenFullMap>,
    mut closes: MessageWriter<CloseFullMap>,
) {
    if actions.just_pressed(Action::Map) {
        if open.is_some() {
            closes.write(CloseFullMap);
        } else {
            opens.write(OpenFullMap);
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the click, what it moves or orders, and the answer"
)]
fn map_clicks(
    mut clicks: MessageReader<MapClicked>,
    mut cameras: Query<&mut OrbitCamera>,
    selected: Query<Entity, (With<UnitKind>, With<Selected>)>,
    mut orders: MessageWriter<MoveOrder>,
    mut notes: MessageWriter<HudNote>,
    mut close: MessageWriter<CloseFullMap>,
    mut clicked: ResMut<ClickedFocus>,
    mut cues: MessageWriter<Cue>,
) {
    for click in clicks.read() {
        let [x, z] = click.at.to_array();
        match click.button {
            MouseButton::Left => {
                for mut camera in &mut cameras {
                    (camera.0.focus[0], camera.0.focus[2]) = (x, z);
                }
                clicked.0 = Some(click.at);
                // A drag sends one message a frame: only a click is logged.
                if !click.drag {
                    info!("Map click at {x:.0}, {z:.0} ({:?})", click.panel);
                }
                if click.panel == MapPanel::Full {
                    close.write(CloseFullMap);
                }
            }
            MouseButton::Right if !click.drag => {
                send_order(click.at, &selected, &mut orders, &mut notes, &mut cues);
            }
            _ => {}
        }
    }
}

/// Report the actual distance after the rig, compared with the previous frame.
fn log_minimap_wheel(
    pointer: Res<MapPointer>,
    scroll: Res<AccumulatedMouseScroll>,
    cameras: Query<&OrbitCamera>,
    mut previous: Local<Option<f32>>,
) {
    let Ok(camera) = cameras.single() else {
        return;
    };
    let distance = camera.0.distance;
    if pointer.panel == Some(MapPanel::Minimap)
        && scroll.delta.y != 0.0
        && let Some(before) = *previous
    {
        if before == distance {
            info!("Minimap wheel: camera distance unchanged ({distance:.2})");
        } else {
            warn!("Minimap wheel: camera distance changed from {before:.2} to {distance:.2}");
        }
    }
    *previous = Some(distance);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::input::InputPlugin;
    use bevy::input::keyboard::KeyboardInput;
    use bevy::input_focus::{InputFocusPlugin, dispatch_focused_input};
    use bevy::picking::hover::HoverMap;
    use bevy::state::app::StatesPlugin;
    use bevy::window::PrimaryWindow;
    use gt_cutscene::CutscenePlaying;
    use gt_map::MapStats;
    use gt_settings::{PauseMenu, SettingsOpen};

    #[test]
    fn map_colour_follows_height_and_slope() {
        let ground = Ground::default();
        assert_eq!(map_colour(0.0, 0.0), ground.low.to_srgba().to_u8_array());
        assert_eq!(map_colour(200.0, 0.0), ground.high.to_srgba().to_u8_array());
        assert_eq!(
            map_colour(100.0, 0.9),
            ground.steep.to_srgba().to_u8_array()
        );
    }

    fn app(scratch: &crate::tests::Scratch) -> App {
        let file = scratch.0.join("settings.txt");
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            StatesPlugin,
            AssetPlugin::default(),
            InputPlugin,
            InputFocusPlugin,
        ))
        .init_asset::<Image>()
        .init_resource::<HoverMap>()
        .insert_state(AppState::Playing)
        .insert_resource(TerrainHeights(gt_terrain::Heightfield::build(
            Layout {
                size: 512.0,
                ..default()
            },
            &|_| 0.0,
        )))
        .add_plugins(crate::settings_plugin(vec![
            "rts".into(),
            "--settings".into(),
            file.to_str().unwrap().into(),
        ]))
        .add_message::<MoveOrder>()
        .add_message::<HudNote>()
        .add_message::<Cue>()
        .add_systems(
            PreUpdate,
            dispatch_focused_input::<KeyboardInput>.after(bevy::input::InputSystems),
        );
        crate::pause::add_pause(&mut app);
        add_minimap(&mut app, &[]);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.world_mut().spawn((
            OrbitCamera(crate::start_orbit()),
            Projection::Perspective(PerspectiveProjection::default()),
        ));
        app.update();
        app
    }

    #[test]
    fn rts_pause_discards_a_minimap_press_even_with_immediate_resume() {
        use crate::input::tests::mouse;
        use crate::tests::{Scratch, key, orbit};
        use bevy::input::ButtonState;
        use bevy::picking::{backend::HitData, pointer::PointerId};
        let scratch = Scratch::new("pause-minimap");
        let mut app = app(&scratch);
        let before = orbit(&mut app).focus;
        let world = app.world_mut();
        let panel = world
            .query_filtered::<&Children, With<Minimap>>()
            .single(world)
            .unwrap()[0];
        let hit = HitData::new(
            Entity::PLACEHOLDER,
            0.0,
            Some(Vec3::new(0.25, 0.0, 0.0)),
            None,
        );
        world
            .resource_mut::<HoverMap>()
            .insert(PointerId::Mouse, [(panel, hit)].into_iter().collect());
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        key(&mut app, KeyCode::Enter, ButtonState::Pressed);
        mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
        app.update();
        assert_eq!(orbit(&mut app).focus, before);
        mouse(&mut app, MouseButton::Left, ButtonState::Released);
        app.update();
        assert_eq!(orbit(&mut app).focus, before);
        mouse(&mut app, MouseButton::Left, ButtonState::Pressed);
        app.update();
        assert_ne!(orbit(&mut app).focus, before);
    }

    #[test]
    fn a_left_minimap_click_moves_the_focus() {
        let scratch = crate::tests::Scratch::new("map-left");
        let mut app = app(&scratch);
        for (drag, at) in [
            (false, Vec2::new(20.0, -30.0)),
            (true, Vec2::new(40.0, -60.0)),
        ] {
            app.world_mut().write_message(MapClicked {
                at,
                button: MouseButton::Left,
                panel: MapPanel::Minimap,
                drag,
            });
            app.update();
            let world = app.world_mut();
            let orbit = world.query::<&OrbitCamera>().single(world).unwrap().0;
            assert_eq!([orbit.focus[0], orbit.focus[2]], at.to_array());
        }
    }

    #[test]
    fn a_full_map_click_moves_the_focus_and_closes_it() {
        let scratch = crate::tests::Scratch::new("map-full");
        let mut app = app(&scratch);
        crate::tests::key(&mut app, KeyCode::KeyM, bevy::input::ButtonState::Pressed);
        app.update();
        assert!(app.world().contains_resource::<FullMapOpen>());
        crate::tests::key(&mut app, KeyCode::KeyM, bevy::input::ButtonState::Released);
        let at = Vec2::new(25.0, -35.0);
        app.world_mut().write_message(MapClicked {
            at,
            button: MouseButton::Left,
            panel: MapPanel::Full,
            drag: false,
        });
        app.update();
        assert!(!app.world().contains_resource::<FullMapOpen>());
        let world = app.world_mut();
        let orbit = world.query::<&OrbitCamera>().single(world).unwrap().0;
        assert_eq!([orbit.focus[0], orbit.focus[2]], at.to_array());
    }

    #[test]
    fn only_a_map_click_made_in_the_overview_survives_leaving_it() {
        use crate::tests::{orbit, tap};

        let scratch = crate::tests::Scratch::new("map-overview");
        let mut app = app(&scratch);
        app.add_systems(PostUpdate, crate::whole_map);
        let click = |app: &mut App, x, z| {
            app.world_mut().write_message(MapClicked {
                at: Vec2::new(x, z),
                button: MouseButton::Left,
                panel: MapPanel::Minimap,
                drag: false,
            });
            app.update();
        };
        // As the keys, edge panning and camera drags do.
        let pan = |app: &mut App, x, z| {
            let world = app.world_mut();
            let mut cameras = world.query::<&mut OrbitCamera>();
            let focus = &mut cameras.single_mut(world).unwrap().0.focus;
            (focus[0], focus[2]) = (x, z);
        };

        // A click before the overview does not count in it.
        click(&mut app, 20.0, -30.0);
        pan(&mut app, 40.0, -60.0);
        let before = orbit(&mut app);
        tap(&mut app, KeyCode::Home);
        pan(&mut app, 1.0, 2.0);
        tap(&mut app, KeyCode::Home);
        assert_eq!(orbit(&mut app), before);

        // A click in it does, whatever pans the camera afterwards.
        tap(&mut app, KeyCode::Home);
        click(&mut app, 25.0, -35.0);
        pan(&mut app, 1.0, 2.0);
        tap(&mut app, KeyCode::Home);
        let mut clicked = before;
        (clicked.focus[0], clicked.focus[2]) = (25.0, -35.0);
        assert_eq!(orbit(&mut app), clicked);
    }

    #[test]
    fn a_right_map_click_orders_the_selection() {
        let scratch = crate::tests::Scratch::new("map-right");
        let mut app = app(&scratch);
        let unit = app.world_mut().spawn((UnitKind::Small, Selected)).id();
        let at = Vec2::new(20.0, -30.0);
        for panel in [MapPanel::Minimap, MapPanel::Full] {
            app.world_mut().write_message(MapClicked {
                at,
                button: MouseButton::Right,
                panel,
                drag: false,
            });
            app.update();
            let orders: Vec<_> = app
                .world_mut()
                .resource_mut::<Messages<MoveOrder>>()
                .drain()
                .collect();
            assert_eq!(orders.len(), 1);
            assert_eq!(orders[0].units, [unit]);
            assert_eq!(orders[0].to, at);
        }
    }

    #[test]
    fn a_cut_scene_holds_the_map_key_and_clicks() {
        let scratch = crate::tests::Scratch::new("map-scene");
        let mut app = app(&scratch);
        app.insert_resource(crate::scene::tests::some_scene());
        app.world_mut().spawn((UnitKind::Small, Selected));
        let before = crate::tests::orbit(&mut app);
        crate::tests::key(&mut app, KeyCode::KeyM, bevy::input::ButtonState::Pressed);
        app.update();
        assert!(!app.world().contains_resource::<FullMapOpen>());
        for button in [MouseButton::Left, MouseButton::Right] {
            app.world_mut().write_message(MapClicked {
                at: Vec2::new(20.0, -30.0),
                button,
                panel: MapPanel::Minimap,
                drag: false,
            });
            app.update();
        }
        assert_eq!(crate::tests::orbit(&mut app), before);
        assert!(app.world().resource::<Messages<MoveOrder>>().is_empty());
        assert!(app.world().resource::<Messages<HudNote>>().is_empty());
        assert!(app.world().resource::<Messages<Cue>>().is_empty());
    }

    #[test]
    fn a_cut_scene_hides_the_minimap() {
        let scratch = crate::tests::Scratch::new("map-scene-hidden");
        let mut app = app(&scratch);
        crate::scene::add_intro(&mut app, &["--no-intro".into()]);
        let world = app.world_mut();
        let frame = world
            .query_filtered::<&ChildOf, With<Minimap>>()
            .single(world)
            .expect("one minimap")
            .parent();
        let shown = |app: &mut App| {
            app.update();
            *app.world()
                .get::<Visibility>(frame)
                .expect("a node's visibility")
        };
        assert_eq!(shown(&mut app), Visibility::Inherited);
        app.insert_resource(crate::scene::tests::some_scene());
        assert_eq!(shown(&mut app), Visibility::Hidden);
        app.world_mut().remove_resource::<CutscenePlaying>();
        assert_eq!(shown(&mut app), Visibility::Inherited);
    }

    #[test]
    fn escape_closes_the_full_map_first() {
        let scratch = crate::tests::Scratch::new("map-escape");
        let mut app = app(&scratch);
        let previous_focus = app
            .world()
            .resource::<bevy::input_focus::InputFocus>()
            .get();
        app.world_mut().write_message(OpenFullMap);
        app.update();
        assert!(app.world().contains_resource::<FullMapOpen>());
        assert!(
            app.world()
                .resource::<bevy::input_focus::InputFocus>()
                .get()
                .is_some()
        );
        crate::tests::key(&mut app, KeyCode::Escape, bevy::input::ButtonState::Pressed);
        app.update();
        assert!(!app.world().contains_resource::<FullMapOpen>());
        assert!(!app.world().contains_resource::<SettingsOpen>());
        assert_eq!(
            app.world()
                .resource::<bevy::input_focus::InputFocus>()
                .get(),
            previous_focus
        );
        crate::tests::key(
            &mut app,
            KeyCode::Escape,
            bevy::input::ButtonState::Released,
        );
        app.update();
        assert!(!app.world().contains_resource::<SettingsOpen>());
        crate::tests::key(&mut app, KeyCode::Escape, bevy::input::ButtonState::Pressed);
        app.update();
        app.update();
        let world = app.world_mut();
        let mut menus = world.query::<&PauseMenu>();
        assert!(menus.iter(world).next().is_some());
    }

    #[test]
    fn no_map_leaves_the_plugin_out() {
        let mut app = App::new();
        add_minimap(&mut app, &["--no-map".into()]);
        assert!(!app.is_plugin_added::<MapPlugin>());
        assert!(!app.world().contains_resource::<MapStats>());
    }
}
