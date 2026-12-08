//! The full map: spawned over the window when the game asks, and despawned. It
//! covers everything, so while it is open it holds the keys.

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
use bevy::prelude::*;

use super::layers::{MapImages, Sheet, fill_parent, spawn_panel};
use super::repaint::FullView;
use super::{Config, MapStyle};
use crate::pointer::MapPanel;

/// Over the game's UI, and under a settings screen at 1000.
pub(crate) const FULL_MAP_Z: i32 = 900;
/// The side of the framed map, in percent of the window's shorter side.
const FRAME_SIDE: f32 = 90.0;
const FRAME_BORDER: f32 = 2.0;

/// Opens the full map; nothing when it is open.
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct OpenFullMap;

/// Closes the full map; nothing when it is closed. It wins over an
/// [`OpenFullMap`] of the same frame.
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct CloseFullMap;

/// Present while the full map is open.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct FullMapOpen;

/// Runs while no full map is open.
pub fn map_closed() -> impl SystemCondition<()> {
    not(resource_exists::<FullMapOpen>)
}

/// The full map's root, over the whole window.
#[derive(Component)]
pub(crate) struct FullMapRoot {
    /// Who had the keys when it opened.
    previous_focus: Option<Entity>,
}

pub(super) fn open_and_close(
    mut commands: Commands,
    mut opens: MessageReader<OpenFullMap>,
    mut closes: MessageReader<CloseFullMap>,
    (roots, parents): (Query<(Entity, &FullMapRoot)>, Query<&ChildOf>),
    (images, config): (Res<MapImages>, Res<Config>),
    mut view: ResMut<FullView>,
    mut focus: ResMut<InputFocus>,
) {
    // Bevy numbers each message type apart, so which of the two was sent first
    // is not known. Both are read, so that none waits for the next frame.
    let open = opens.read().count() > 0;
    let close = closes.read().count() > 0;
    match roots.single() {
        Ok((root, map)) if close => {
            commands.entity(root).despawn();
            commands.remove_resource::<FullMapOpen>();
            // Do not take focus from a higher layer that opened over the map.
            if focus.get().is_some_and(|entity| {
                entity == root || parents.iter_ancestors(entity).any(|parent| parent == root)
            }) {
                let alive = |&previous: &Entity| commands.get_entity(previous).is_ok();
                match map.previous_focus.filter(alive) {
                    Some(previous) => focus.set(previous, FocusCause::Navigated),
                    None => focus.clear(),
                }
            }
        }
        Err(_) if open && !close => {
            let style = &config.0.style;
            let root = spawn_full_map(&mut commands, &images, style, focus.get());
            commands.insert_resource(FullMapOpen);
            focus.set(root, FocusCause::Navigated);
            // The repaints run after this: the dots show at once, not on the
            // next tick.
            view.set_changed();
        }
        _ => {}
    }
}

/// A backdrop over the window with the square, framed map in its middle.
fn spawn_full_map(
    commands: &mut Commands,
    images: &MapImages,
    style: &MapStyle,
    previous_focus: Option<Entity>,
) -> Entity {
    let backdrop = Node {
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..fill_parent()
    };
    let frame = Node {
        width: Val::VMin(FRAME_SIDE),
        height: Val::VMin(FRAME_SIDE),
        border: UiRect::all(Val::Px(FRAME_BORDER)),
        ..default()
    };
    commands
        .spawn((
            FullMapRoot { previous_focus },
            backdrop,
            BackgroundColor(style.backdrop),
            GlobalZIndex(FULL_MAP_Z),
            // A press on the map asks for focus (`bevy_ui_widgets` does).
            // Without this the request reaches the window, which drops the
            // focus and Escape with it.
            TabIndex(0),
        ))
        .observe(close_on_escape)
        .with_children(|root| {
            root.spawn((frame, BorderColor::all(style.frame)))
                .with_children(|frame| {
                    spawn_panel(frame, MapPanel::Full, images, style);
                });
        })
        .id()
}

/// Focused keys stay inside the map; only Escape acts on it.
fn close_on_escape(
    mut event: On<FocusedInput<KeyboardInput>>,
    mut close: MessageWriter<CloseFullMap>,
) {
    event.propagate(false);
    let key = &event.input;
    if key.key_code == KeyCode::Escape && key.state == ButtonState::Pressed && !key.repeat {
        close.write(CloseFullMap);
    }
}

/// Grows and moves the full map's background as its view says.
pub(super) fn place_sheet(view: Res<FullView>, mut sheets: Query<&mut Node, With<Sheet>>) {
    let (low, high) = (view.0.to_frame([0.0; 2]), view.0.to_frame([1.0; 2]));
    let percent = |share: f32| Val::Percent(share * 100.0);
    for mut node in &mut sheets {
        let placed = Node {
            left: percent(low[0]),
            top: percent(low[1]),
            width: percent(high[0] - low[0]),
            height: percent(high[1] - low[1]),
            ..node.clone()
        };
        node.set_if_neq(placed);
    }
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;
    use bevy::input::InputPlugin;
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input_focus::tab_navigation::{TabGroup, TabNavigationPlugin};
    use bevy::input_focus::{AcquireFocus, InputFocusPlugin, dispatch_focused_input};
    use bevy::picking::Pickable;
    use bevy::window::PrimaryWindow;

    use super::super::layers::{Layer, Panel};
    use super::super::{MapPlugin, headless};
    use super::*;
    use crate::area::MapArea;

    /// With Bevy's focus plugin, its keyboard dispatch and a primary window,
    /// which has the focus.
    fn app() -> (App, Entity) {
        let mut app = headless(MapPlugin::new(MapArea::centred(256.0)));
        // Not `InputDispatchPlugin`: it also wants the gamepad's and the
        // wheel's messages, as the build's features have them.
        app.add_plugins((InputPlugin, InputFocusPlugin, TabNavigationPlugin))
            .add_systems(
                PreUpdate,
                dispatch_focused_input::<KeyboardInput>.after(bevy::input::InputSystems),
            );
        // A `Window`, or events that bubble to it would go round for ever.
        let window = app.world_mut().spawn((Window::default(), PrimaryWindow));
        let window = window.id();
        app.update();
        (app, window)
    }

    fn open(app: &mut App) {
        app.world_mut().write_message(OpenFullMap);
        app.update();
    }

    fn close(app: &mut App) {
        app.world_mut().write_message(CloseFullMap);
        app.update();
    }

    fn roots(app: &mut App) -> Vec<Entity> {
        let mut roots = app
            .world_mut()
            .query_filtered::<Entity, With<FullMapRoot>>();
        roots.iter(app.world()).collect()
    }

    fn root(app: &mut App) -> Entity {
        let roots = roots(app);
        assert_eq!(roots.len(), 1);
        roots[0]
    }

    fn is_open(app: &App) -> bool {
        app.world().contains_resource::<FullMapOpen>()
    }

    fn focus(app: &App) -> Option<Entity> {
        app.world().resource::<InputFocus>().get()
    }

    fn set_focus(app: &mut App, entity: Option<Entity>) {
        let mut focus = app.world_mut().resource_mut::<InputFocus>();
        match entity {
            Some(entity) => focus.set(entity, FocusCause::Navigated),
            None => focus.clear(),
        }
    }

    fn key(app: &mut App, window: Entity, key_code: KeyCode, state: ButtonState, repeat: bool) {
        app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key: match key_code {
                KeyCode::Escape => Key::Escape,
                KeyCode::KeyM => Key::Character("m".into()),
                KeyCode::Tab => Key::Tab,
                KeyCode::ShiftLeft => Key::Shift,
                _ => panic!("unexpected test key: {key_code:?}"),
            },
            state,
            text: None,
            repeat,
            window,
        });
        app.update();
    }

    fn escape(app: &mut App, window: Entity) {
        key(app, window, KeyCode::Escape, ButtonState::Pressed, false);
    }

    #[derive(Resource, Default)]
    struct Runs(usize);

    #[test]
    fn open_and_close_the_full_map() {
        let (mut app, _) = app();
        app.init_resource::<Runs>().add_systems(
            Update,
            (|mut runs: ResMut<Runs>| runs.0 += 1).run_if(map_closed()),
        );
        open(&mut app);
        assert!(is_open(&app));
        let root = root(&mut app);
        let world = app.world();
        // No `Pickable`: it blocks what is under it.
        assert!(world.get::<Pickable>(root).is_none());
        assert_eq!(world.get::<GlobalZIndex>(root), Some(&GlobalZIndex(900)));

        let mut panels = app.world_mut().query::<(&Panel, &Children)>();
        let (panel, layers) = panels.single(app.world()).unwrap();
        assert_eq!(panel.0, MapPanel::Full);
        let layers: Vec<_> = layers
            .iter()
            .map(|layer| {
                let layer = app.world().entity(layer);
                assert_eq!(layer.get::<Pickable>(), Some(&Pickable::IGNORE));
                *layer.get::<Layer>().unwrap()
            })
            .collect();
        assert_eq!(layers, [Layer::Background, Layer::Dots, Layer::Outline]);

        let runs = app.world().resource::<Runs>().0;
        app.update();
        assert_eq!(app.world().resource::<Runs>().0, runs);

        close(&mut app);
        assert!(!is_open(&app));
        assert_eq!(roots(&mut app), Vec::<Entity>::new());
        app.update();
        assert!(app.world().resource::<Runs>().0 > runs);
    }

    #[test]
    fn requests_of_one_frame_end_closed() {
        let (mut app, _) = app();
        app.world_mut().write_message(OpenFullMap);
        close(&mut app);
        assert!(!is_open(&app));
        assert_eq!(roots(&mut app), Vec::<Entity>::new());

        open(&mut app);
        open(&mut app);
        root(&mut app);
        app.world_mut().write_message(OpenFullMap);
        close(&mut app);
        assert!(!is_open(&app));
    }

    #[test]
    fn the_open_map_holds_the_focus_and_gives_it_back() {
        let (mut app, window) = app();
        let earlier = app.world_mut().spawn_empty().id();
        for previous in [Some(window), Some(earlier), None] {
            set_focus(&mut app, previous);
            open(&mut app);
            assert_eq!(focus(&app), Some(root(&mut app)));
            close(&mut app);
            assert_eq!(focus(&app), previous);
        }
    }

    #[test]
    fn a_focus_that_has_gone_is_not_given_back() {
        let (mut app, _) = app();
        let earlier = app.world_mut().spawn_empty().id();
        set_focus(&mut app, Some(earlier));
        open(&mut app);
        app.world_mut().despawn(earlier);
        close(&mut app);
        assert_eq!(focus(&app), None);
    }

    #[test]
    fn escape_closes_the_focused_map_and_goes_no_further() {
        #[derive(Resource, Default)]
        struct Reached(Vec<KeyCode>);
        let (mut app, window) = app();
        app.init_resource::<Reached>();
        app.world_mut().entity_mut(window).observe(
            |event: On<FocusedInput<KeyboardInput>>, mut reached: ResMut<Reached>| {
                reached.0.push(event.input.key_code);
            },
        );
        open(&mut app);

        // M, a repeated Escape press and its release stay inside the map.
        key(&mut app, window, KeyCode::KeyM, ButtonState::Pressed, false);
        key(
            &mut app,
            window,
            KeyCode::Escape,
            ButtonState::Pressed,
            true,
        );
        key(
            &mut app,
            window,
            KeyCode::Escape,
            ButtonState::Released,
            false,
        );
        assert!(is_open(&app));
        assert!(app.world().resource::<Reached>().0.is_empty());
        assert!(
            app.world()
                .resource::<ButtonInput<KeyCode>>()
                .pressed(KeyCode::KeyM)
        );

        escape(&mut app, window);
        assert!(!is_open(&app));
        assert!(app.world().resource::<Reached>().0.is_empty());
        assert!(
            app.world()
                .resource::<ButtonInput<KeyCode>>()
                .just_pressed(KeyCode::Escape)
        );
    }

    #[test]
    fn tab_navigation_cannot_leave_the_full_map() {
        let (mut app, window) = app();
        let group = app.world_mut().spawn(TabGroup::default()).id();
        let first = app.world_mut().spawn((TabIndex(0), ChildOf(group))).id();
        let last = app.world_mut().spawn((TabIndex(1), ChildOf(group))).id();
        // Establish that real tab navigation works before opening the map.
        set_focus(&mut app, Some(first));
        key(&mut app, window, KeyCode::Tab, ButtonState::Pressed, false);
        assert_eq!(focus(&app), Some(last));
        key(&mut app, window, KeyCode::Tab, ButtonState::Released, false);

        open(&mut app);
        let map = root(&mut app);
        key(&mut app, window, KeyCode::Tab, ButtonState::Pressed, false);
        assert_eq!(focus(&app), Some(map));
        key(&mut app, window, KeyCode::Tab, ButtonState::Released, false);
        key(
            &mut app,
            window,
            KeyCode::ShiftLeft,
            ButtonState::Pressed,
            false,
        );
        key(&mut app, window, KeyCode::Tab, ButtonState::Pressed, false);
        assert_eq!(focus(&app), Some(map));

        escape(&mut app, window);
        assert!(!is_open(&app));
        assert_eq!(focus(&app), Some(last));
    }

    #[test]
    fn closing_the_map_leaves_a_higher_dialog_the_focus() {
        let (mut app, window) = app();
        set_focus(&mut app, Some(window));
        open(&mut app);
        let above = app.world_mut().spawn_empty().id();
        set_focus(&mut app, Some(above));
        close(&mut app);
        assert!(!is_open(&app));
        assert_eq!(focus(&app), Some(above));
    }

    #[test]
    fn closing_the_map_gives_back_focus_from_a_descendant() {
        let (mut app, window) = app();
        set_focus(&mut app, Some(window));
        open(&mut app);
        let map = root(&mut app);
        let child = app.world_mut().spawn(ChildOf(map)).id();
        let grandchild = app.world_mut().spawn(ChildOf(child)).id();
        set_focus(&mut app, Some(grandchild));
        close(&mut app);
        assert!(!is_open(&app));
        assert_eq!(focus(&app), Some(window));
    }

    #[test]
    fn closing_the_map_leaves_cleared_focus_alone() {
        let (mut app, window) = app();
        set_focus(&mut app, Some(window));
        open(&mut app);
        set_focus(&mut app, None);
        close(&mut app);
        assert_eq!(focus(&app), None);
    }

    #[test]
    fn close_wins_even_when_open_is_sent_last() {
        let (mut app, _) = app();
        open(&mut app);
        app.world_mut().write_message(CloseFullMap);
        app.world_mut().write_message(OpenFullMap);
        app.update();
        assert!(!is_open(&app));
        assert!(roots(&mut app).is_empty());
        app.update();
        assert!(!is_open(&app));
    }

    #[test]
    fn escape_does_nothing_while_another_entity_has_the_focus() {
        let (mut app, window) = app();
        open(&mut app);
        let above = app.world_mut().spawn_empty().id();
        set_focus(&mut app, Some(above));
        escape(&mut app, window);
        assert!(is_open(&app));
    }

    /// A click inside, as `bevy_ui_widgets` handles it: its pointer focus
    /// asks for the pressed entity, and this resolver answers.
    #[test]
    fn a_press_on_the_map_leaves_it_the_focus() {
        let (mut app, window) = app();
        open(&mut app);
        let root = root(&mut app);
        let mut panels = app.world_mut().query_filtered::<Entity, With<Panel>>();
        let panel = panels.single(app.world()).unwrap();
        app.world_mut().trigger(AcquireFocus {
            focused_entity: panel,
            window,
        });
        assert_eq!(focus(&app), Some(root));
    }
}
