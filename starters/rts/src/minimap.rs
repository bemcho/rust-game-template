//! The RTS's map colours, markers and interactions.

use std::sync::Arc;

use bevy::color::{ColorToPacked, Mix};
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use gt_camera::{OrbitCamera, OrbitCameraSystems};
use gt_map::{
    CloseFullMap, FullMapOpen, MapArea, MapBackground, MapClicked, MapDot, MapPanel, MapPlugin,
    MapPointer, MapSystems, Minimap, OpenFullMap, SetMapBackground, map_closed, pointer_off_map,
};
use gt_path::{MoveOrder, PathSystems};
use gt_settings::{Actions, settings_closed};
use gt_terrain::{Ground, Layout, TerrainHeights};

use crate::buildings::Building;
use crate::input::{Selected, send_order};
use crate::units::UnitKind;
use crate::{Action, AppState, BeforePathPlanning};

/// The ground material's height and slope colours, without its spatial noise.
pub fn map_colour(height: f32, slope: f32) -> [u8; 4] {
    let ground = Ground::default();
    let smooth = |from: f32, to: f32, value: f32| {
        let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let low = ground.low.to_linear();
    let high = ground.high.to_linear();
    let steep = ground.steep.to_linear();
    let colour = low
        .mix(&high, smooth(ground.low_height, ground.high_height, height))
        .mix(&steep, smooth(ground.steep_from, ground.steep_full, slope));
    Color::from(colour).to_srgba().to_u8_array()
}

/// Remember the modal state before input arrives. Focus dispatch may close a
/// map before raw rebindable actions run; that press must not open settings.
#[derive(Resource, Default)]
pub(crate) struct MapWasOpen(pub bool);

fn remember_map(open: Option<Res<FullMapOpen>>, mut was: ResMut<MapWasOpen>) {
    was.0 = open.is_some();
}

/// The no-map comparison and headless input tests have no map pointer.
pub(crate) fn world_pointer() -> impl SystemCondition<()> {
    map_closed().and_then(not(resource_exists::<MapPointer>).or_else(pointer_off_map()))
}

/// Install the map and its starter wiring unless the comparison flag omits it.
pub(crate) fn add_minimap(app: &mut App, args: &[String]) {
    if args.iter().any(|arg| arg == "--no-map") {
        return;
    }
    app.add_plugins(MapPlugin::new(MapArea::centred(Layout::default().size)))
        .init_resource::<MapWasOpen>()
        .add_systems(First, remember_map)
        .configure_sets(PreUpdate, MapSystems::Input.run_if(settings_closed()))
        .add_systems(OnEnter(AppState::Playing), make_minimap)
        .add_systems(
            Update,
            (map_clicks, toggle_map)
                .before(PathSystems)
                .in_set(BeforePathPlanning)
                .run_if(in_state(AppState::Playing))
                .run_if(settings_closed()),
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
    buildings: Query<Entity, Added<Building>>,
) {
    for (entity, kind) in &units {
        let colour = match kind {
            UnitKind::Small => Color::srgb(0.25, 0.55, 0.95),
            UnitKind::Large => Color::srgb(0.95, 0.45, 0.2),
        };
        commands.entity(entity).insert(MapDot { colour });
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
    was: Res<MapWasOpen>,
    mut opens: MessageWriter<OpenFullMap>,
    mut closes: MessageWriter<CloseFullMap>,
) {
    if actions.just_pressed(Action::Map) {
        if open.is_some() || was.0 {
            closes.write(CloseFullMap);
        } else if !actions.just_pressed(Action::Settings) {
            opens.write(OpenFullMap);
        }
    }
}

fn map_clicks(
    mut clicks: MessageReader<MapClicked>,
    mut cameras: Query<&mut OrbitCamera>,
    selected: Query<Entity, (With<UnitKind>, With<Selected>)>,
    mut orders: MessageWriter<MoveOrder>,
    mut close: MessageWriter<CloseFullMap>,
) {
    for click in clicks.read() {
        let [x, z] = click.at.to_array();
        match click.button {
            MouseButton::Left => {
                for mut camera in &mut cameras {
                    (camera.0.focus[0], camera.0.focus[2]) = (x, z);
                }
                info!("Map click at {x:.0}, {z:.0} ({:?})", click.panel);
                if click.panel == MapPanel::Full {
                    close.write(CloseFullMap);
                }
            }
            MouseButton::Right if !click.drag => send_order(click.at, &selected, &mut orders),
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
    use gt_map::MapStats;
    use gt_settings::SettingsOpen;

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
        .add_systems(
            PreUpdate,
            dispatch_focused_input::<KeyboardInput>.after(bevy::input::InputSystems),
        )
        .add_systems(Update, crate::open_settings.run_if(settings_closed()));
        add_minimap(&mut app, &[]);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.world_mut().spawn(OrbitCamera(crate::start_orbit()));
        app.update();
        app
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
    fn escape_closes_the_full_map_first() {
        let scratch = crate::tests::Scratch::new("map-escape");
        let mut app = app(&scratch);
        let previous_focus = app
            .world()
            .resource::<bevy::input_focus::InputFocus>()
            .get();
        for early_close in [false, true] {
            if early_close {
                // A close applied in PreUpdate must not let the raw Escape
                // action open settings later in the same frame.
                app.add_systems(
                    PreUpdate,
                    (|keys: Res<ButtonInput<KeyCode>>, mut commands: Commands| {
                        if keys.just_pressed(KeyCode::Escape) {
                            commands.remove_resource::<FullMapOpen>();
                        }
                    })
                    .after(bevy::input::InputSystems),
                );
            }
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
        }
        crate::tests::key(&mut app, KeyCode::Escape, bevy::input::ButtonState::Pressed);
        app.update();
        app.update();
        assert!(app.world().contains_resource::<SettingsOpen>());
    }

    #[test]
    fn no_map_leaves_the_plugin_out() {
        let mut app = App::new();
        add_minimap(&mut app, &["--no-map".into()]);
        assert!(!app.is_plugin_added::<MapPlugin>());
        assert!(!app.world().contains_resource::<MapStats>());
    }
}
