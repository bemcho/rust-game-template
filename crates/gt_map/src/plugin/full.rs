//! The full map: spawned hidden over the window at start-up, shown when the game
//! asks and hidden again, so its nodes keep their layout between openings. By
//! default it holds the keys while it is open.

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::layers::{MapImages, Sheet, fill_parent, spawn_panel};
use super::marks::spawn_swatches;
use super::{FullMapKeys, FullMapView, MapConfig, MapHit};
use crate::pen::FRAME_BORDER;
use crate::pointer::MapPanel;

/// Opens the full map; nothing when it is open.
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct OpenFullMap;

/// Closes the full map; nothing when it is closed. It wins over an
/// [`OpenFullMap`] of the same frame.
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct CloseFullMap;

/// Present while the full map is open. The map knows it is open by its root
/// node's `Visibility`, which is the crate's alone: a game that hides its UI
/// leaves it as it is (use `Display`, or send [`CloseFullMap`]).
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

/// The full map's frame, bordered and clipped: a game may add nodes of its own
/// to it, over the map.
#[derive(Component)]
pub struct FullMapFrame;

/// The empty nodes above and below the full map's frame, for the game's own.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullMapChrome {
    /// Above the frame.
    Top,
    /// Below the frame.
    Bottom,
}

pub(super) fn open_and_close(
    mut commands: Commands,
    mut opens: MessageReader<OpenFullMap>,
    mut closes: MessageReader<CloseFullMap>,
    (mut roots, parents): (
        Query<(Entity, &mut FullMapRoot, &mut Visibility)>,
        Query<&ChildOf>,
    ),
    config: Res<MapConfig>,
    mut view: ResMut<FullMapView>,
    mut focus: ResMut<InputFocus>,
) {
    // Bevy numbers each message type apart, so which of the two was sent first
    // is not known. Both are read, so that none waits for the next frame.
    let open = opens.read().count() > 0;
    let close = closes.read().count() > 0;
    let Ok((root, mut map, mut visibility)) = roots.single_mut() else {
        return;
    };
    let mut shown = *visibility != Visibility::Hidden;
    let holds_keys = config.0.full.keys == FullMapKeys::Hold;
    if shown && close {
        *visibility = Visibility::Hidden;
        commands.remove_resource::<FullMapOpen>();
        shown = false;
    } else if !shown && open && !close {
        *visibility = Visibility::Inherited;
        commands.insert_resource(FullMapOpen);
        shown = true;
        // The repaints run after this: the dots show at once, not on the next
        // tick.
        view.set_changed();
        if holds_keys {
            map.previous_focus = focus.get();
            focus.set(root, FocusCause::Navigated);
        }
    }
    // A closed map never keeps the focus, also one that a higher layer, opened
    // over the map, hands back to it later. A focus elsewhere is left alone.
    let in_map = |entity: Entity| {
        entity == root || parents.iter_ancestors(entity).any(|parent| parent == root)
    };
    if !shown && holds_keys && focus.get().is_some_and(in_map) {
        let usable =
            |&previous: &Entity| commands.get_entity(previous).is_ok() && !in_map(previous);
        match map.previous_focus.filter(usable) {
            Some(previous) => focus.set(previous, FocusCause::Navigated),
            None => focus.clear(),
        }
    }
}

/// A hidden backdrop over the window with the framed map in its middle, between
/// the game's two slots.
pub(super) fn spawn_full_map(
    mut commands: Commands,
    images: Res<MapImages>,
    config: Res<MapConfig>,
) {
    let (full, style) = (&config.0.full, &config.0.style);
    let backdrop = Node {
        flex_direction: FlexDirection::Column,
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        row_gap: Val::Px(full.gap),
        ..fill_parent()
    };
    let frame = Node {
        height: full.height,
        aspect_ratio: Some(full.span[0] / full.span[1]),
        border: UiRect::all(Val::Px(FRAME_BORDER)),
        overflow: Overflow::clip(),
        ..default()
    };
    let mut root = commands.spawn((
        FullMapRoot {
            previous_focus: None,
        },
        backdrop,
        BackgroundColor(style.backdrop),
        GlobalZIndex(full.z),
        Visibility::Hidden,
    ));
    if full.keys == FullMapKeys::Hold {
        // A press on the map asks for focus (`bevy_ui_widgets` does). Without
        // the tab index the request reaches the window, which drops the focus
        // and Escape with it.
        root.insert(TabIndex(0)).observe(close_on_escape);
    }
    root.with_children(|root| {
        let slot = |chrome| (chrome, Node::default(), Pickable::IGNORE);
        root.spawn(slot(FullMapChrome::Top));
        let mut framed = root.spawn((FullMapFrame, frame, BorderColor::all(style.frame)));
        if config.0.hit == MapHit::Bounds {
            framed.insert(RelativeCursorPosition::default());
        }
        framed.with_children(|frame| {
            spawn_panel(frame, MapPanel::Full, &images, &config.0);
            if let Some(marks) = &config.0.marks {
                spawn_swatches(frame, 0, marks);
            }
        });
        root.spawn(slot(FullMapChrome::Bottom));
    });
}

/// The held keys of [`super::FullMap::slide`] move the open map's view.
pub(super) fn slide_full_map(
    config: Res<MapConfig>,
    open: Option<Res<FullMapOpen>>,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut view: ResMut<FullMapView>,
) {
    let (Some(slide), Some(_)) = (config.0.full.slide, open) else {
        return;
    };
    let axis = |back, on| f32::from(keys.pressed(on)) - f32::from(keys.pressed(back));
    let held = [axis(slide.left, slide.right), axis(slide.up, slide.down)];
    let fast = if keys.any_pressed(slide.fast) {
        slide.fast_times
    } else {
        1.0
    };
    let pace = slide.per_second * fast;
    let step = view
        .0
        .slide_step(held, pace, time.delta_secs(), slide.max_step);
    if step == [0.0, 0.0] {
        return;
    }
    // Written only when the view really moves, so a map at its edge repaints
    // nothing.
    let slid = view.0.slid(step);
    view.set_if_neq(FullMapView(slid));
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
pub(super) fn place_sheet(view: Res<FullMapView>, mut sheets: Query<&mut Node, With<Sheet>>) {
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
    use bevy::ecs::schedule::ScheduleLabel;
    use bevy::input::ButtonState;
    use bevy::input::InputPlugin;
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input_focus::tab_navigation::{TabGroup, TabNavigationPlugin};
    use bevy::input_focus::{AcquireFocus, InputFocusPlugin, dispatch_focused_input};
    use bevy::picking::Pickable;
    use bevy::time::TimeUpdateStrategy;
    use bevy::window::PrimaryWindow;

    use super::super::layers::{Layer, Panel};
    use super::super::{FullMap, KeySlide, MapPlugin, MapStyle, MapSystems, headless};
    use super::*;
    use crate::area::MapArea;
    use crate::view::MapView;

    /// With Bevy's focus plugin, its keyboard dispatch and a primary window,
    /// which has the focus.
    fn app() -> (App, Entity) {
        app_with(FullMap::default())
    }

    fn app_with(full: FullMap) -> (App, Entity) {
        app_of(MapPlugin {
            full,
            ..MapPlugin::new(MapArea::centred(256.0))
        })
    }

    fn app_of(plugin: MapPlugin) -> (App, Entity) {
        let mut app = headless(plugin);
        // A frame is 100 ms, for the slide.
        app.insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_millis(100),
        ));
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
                KeyCode::ArrowRight => Key::ArrowRight,
                KeyCode::ArrowDown => Key::ArrowDown,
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

    fn visibility(app: &mut App) -> Visibility {
        let root = root(app);
        *app.world().get::<Visibility>(root).unwrap()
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
        assert_eq!(self::root(&mut app), root);
        assert_eq!(visibility(&mut app), Visibility::Hidden);
        app.update();
        assert!(app.world().resource::<Runs>().0 > runs);
    }

    #[test]
    fn requests_of_one_frame_end_closed() {
        let (mut app, _) = app();
        app.world_mut().write_message(OpenFullMap);
        close(&mut app);
        assert!(!is_open(&app));
        assert_eq!(visibility(&mut app), Visibility::Hidden);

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
        assert_eq!(visibility(&mut app), Visibility::Hidden);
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

    #[test]
    fn the_full_map_waits_hidden_and_opens_in_place() {
        let (mut app, _) = app();
        let waiting = root(&mut app);
        assert!(!is_open(&app));
        assert_eq!(visibility(&mut app), Visibility::Hidden);
        open(&mut app);
        assert!(is_open(&app));
        assert_eq!(root(&mut app), waiting);
        assert_eq!(visibility(&mut app), Visibility::Inherited);
        close(&mut app);
        assert_eq!(root(&mut app), waiting);
        assert_eq!(visibility(&mut app), Visibility::Hidden);
    }

    /// The root, the slot above, the frame and the slot below, as spawned.
    fn layout(app: &mut App) -> (Entity, [Entity; 3]) {
        let root = root(app);
        let children = app.world().get::<Children>(root).unwrap();
        let children = children.to_vec().try_into().unwrap();
        (root, children)
    }

    #[test]
    fn the_layout_puts_chrome_above_and_below_the_frame() {
        let span = [1408.0 / 1440.0, 768.0 / 1440.0];
        let (mut app, _) = app_with(FullMap {
            span,
            height: Val::Percent(78.0),
            gap: 8.0,
            z: 10,
            ..FullMap::default()
        });
        let (root, [top, frame, bottom]) = layout(&mut app);
        let world = app.world();
        let node = world.get::<Node>(root).unwrap();
        assert_eq!(node.flex_direction, FlexDirection::Column);
        assert_eq!(node.row_gap, Val::Px(8.0));
        assert_eq!(world.get::<GlobalZIndex>(root), Some(&GlobalZIndex(10)));
        for (slot, chrome) in [(top, FullMapChrome::Top), (bottom, FullMapChrome::Bottom)] {
            assert_eq!(world.get::<FullMapChrome>(slot), Some(&chrome));
            assert_eq!(world.get::<Pickable>(slot), Some(&Pickable::IGNORE));
        }
        assert!(world.get::<FullMapFrame>(frame).is_some());
        let node = world.get::<Node>(frame).unwrap();
        assert_eq!(node.height, Val::Percent(78.0));
        assert_eq!(node.aspect_ratio, Some(span[0] / span[1]));
        assert_eq!(node.overflow, Overflow::clip());
        assert_eq!(node.border, UiRect::all(Val::Px(2.0)));
        let panels = world.get::<Children>(frame).unwrap();
        assert_eq!(panels.len(), 1);
        assert_eq!(world.get::<Panel>(panels[0]), Some(&Panel(MapPanel::Full)));
    }

    #[test]
    fn the_default_layout_is_todays() {
        let (mut app, _) = app();
        let (root, [_, frame, _]) = layout(&mut app);
        let world = app.world();
        let style = MapStyle::default();
        assert_eq!(world.get::<Node>(root).unwrap().row_gap, Val::Px(0.0));
        assert_eq!(world.get::<GlobalZIndex>(root), Some(&GlobalZIndex(900)));
        assert_eq!(
            world.get::<BackgroundColor>(root),
            Some(&BackgroundColor(style.backdrop))
        );
        let node = world.get::<Node>(frame).unwrap();
        assert_eq!(node.height, Val::VMin(90.0));
        assert_eq!(node.aspect_ratio, Some(1.0));
        assert_eq!(
            world.get::<BorderColor>(frame),
            Some(&BorderColor::all(style.frame))
        );
    }

    #[test]
    fn pass_leaves_focus_tab_and_escape_to_the_game() {
        #[derive(Resource, Default)]
        struct Reached(Vec<KeyCode>);
        let (mut app, window) = app_with(FullMap {
            keys: FullMapKeys::Pass,
            ..FullMap::default()
        });
        app.init_resource::<Reached>();
        app.world_mut().entity_mut(window).observe(
            |event: On<FocusedInput<KeyboardInput>>, mut reached: ResMut<Reached>| {
                reached.0.push(event.input.key_code);
            },
        );
        set_focus(&mut app, Some(window));
        open(&mut app);
        assert!(is_open(&app));
        assert_eq!(focus(&app), Some(window));
        let root = root(&mut app);
        assert!(app.world().get::<TabIndex>(root).is_none());

        escape(&mut app, window);
        assert!(is_open(&app));
        assert_eq!(app.world().resource::<Reached>().0, [KeyCode::Escape]);

        // Nor does closing move a focus the game has put inside the map.
        let own = app.world_mut().spawn(ChildOf(root)).id();
        set_focus(&mut app, Some(own));
        close(&mut app);
        assert_eq!(focus(&app), Some(own));
    }

    /// Gives a node of the map what visibility propagation, which does not run
    /// here, would give it.
    fn inherit_from_map(app: &mut App, node: Entity) {
        let inherited = match visibility(app) {
            Visibility::Hidden => InheritedVisibility::HIDDEN,
            _ => InheritedVisibility::VISIBLE,
        };
        app.world_mut().entity_mut(node).insert(inherited);
    }

    #[test]
    fn a_closed_map_is_not_reached_by_tab() {
        let (mut app, window) = app();
        let group = app.world_mut().spawn(TabGroup::default()).id();
        let first = app.world_mut().spawn((TabIndex(0), ChildOf(group))).id();
        let last = app.world_mut().spawn((TabIndex(1), ChildOf(group))).id();
        // A button of the game's in a slot of the map, next in tab order.
        let (_, [_, _, slot]) = layout(&mut app);
        app.world_mut().entity_mut(slot).insert(TabGroup::new(1));
        let button = (Node::default(), TabIndex(0), ChildOf(slot));
        let button = app.world_mut().spawn(button).id();
        for (shown, next) in [(true, button), (false, first)] {
            if shown {
                open(&mut app);
            } else {
                close(&mut app);
            }
            inherit_from_map(&mut app, button);
            set_focus(&mut app, Some(last));
            key(&mut app, window, KeyCode::Tab, ButtonState::Pressed, false);
            assert_eq!(focus(&app), Some(next), "shown: {shown}");
            key(&mut app, window, KeyCode::Tab, ButtonState::Released, false);
        }
    }

    #[test]
    fn a_focus_handed_back_to_the_closed_map_goes_on_to_the_earlier_one() {
        let (mut app, window) = app();
        set_focus(&mut app, Some(window));
        open(&mut app);
        let map = root(&mut app);
        let child = app.world_mut().spawn(ChildOf(map)).id();
        let above = app.world_mut().spawn_empty().id();
        set_focus(&mut app, Some(above));
        close(&mut app);
        for handed_back in [map, child] {
            // The higher layer closes and returns the focus it found.
            set_focus(&mut app, Some(handed_back));
            app.update();
            assert_eq!(focus(&app), Some(window));
        }
    }

    #[test]
    fn closing_never_returns_the_focus_into_the_map() {
        let (mut app, _) = app();
        let map = root(&mut app);
        let child = app.world_mut().spawn(ChildOf(map)).id();
        app.world_mut().write_message(OpenFullMap);
        set_focus(&mut app, Some(child));
        app.update();
        close(&mut app);
        assert_eq!(focus(&app), None);
    }

    #[test]
    fn the_open_set_runs_in_the_schedule_it_is_given() {
        #[derive(Resource, Default)]
        struct Seen(bool);
        let (mut app, _) = app_of(MapPlugin {
            open_schedule: Update.intern(),
            ..MapPlugin::new(MapArea::centred(256.0))
        });
        app.init_resource::<Seen>().add_systems(
            Update,
            (|open: Option<Res<FullMapOpen>>, mut seen: ResMut<Seen>| seen.0 = open.is_some())
                .after(MapSystems::Open),
        );
        open(&mut app);
        assert!(app.world().resource::<Seen>().0);
    }

    #[test]
    fn a_close_goes_through_while_the_slide_is_held() {
        let (mut app, _) = app_with(sliding().full);
        app.configure_sets(PostUpdate, MapSystems::Slide.run_if(|| false));
        open(&mut app);
        close(&mut app);
        assert!(!is_open(&app));
        assert_eq!(visibility(&mut app), Visibility::Hidden);
    }

    fn sliding() -> MapPlugin {
        MapPlugin {
            full: FullMap {
                slide: Some(KeySlide::arrows()),
                ..FullMap::default()
            },
            ..MapPlugin::new(MapArea::centred(256.0))
        }
    }

    fn set_view(app: &mut App, zoom: f32) {
        app.world_mut().resource_mut::<FullMapView>().0 =
            MapView::new([1.0, 1.0], zoom, [0.5, 0.5]);
    }

    fn centre(app: &App) -> [f32; 2] {
        app.world().resource::<FullMapView>().0.centre
    }

    fn press(app: &mut App, window: Entity, key_code: KeyCode) {
        key(app, window, key_code, ButtonState::Pressed, false);
    }

    fn assert_centre(app: &App, expected: [f32; 2]) {
        let got = centre(app);
        let close = (0..2).all(|i| (got[i] - expected[i]).abs() < 1e-5);
        assert!(close, "the centre is {got:?}, not {expected:?}");
    }

    #[test]
    fn the_arrows_slide_the_open_map_half_a_visible_frame_a_second() {
        let (mut app, window) = app_of(sliding());
        open(&mut app);
        set_view(&mut app, 2.0);
        press(&mut app, window, KeyCode::ArrowRight);
        for _ in 0..3 {
            app.update();
        }
        assert_centre(&app, [0.6, 0.5]);
    }

    #[test]
    fn shift_slides_three_times_as_fast() {
        let (mut app, window) = app_of(sliding());
        // Shift first, while the map is closed: nothing slides until the arrow.
        press(&mut app, window, KeyCode::ShiftLeft);
        open(&mut app);
        set_view(&mut app, 4.0);
        press(&mut app, window, KeyCode::ArrowDown);
        app.update();
        assert_centre(&app, [0.5, 0.575]);
    }

    #[test]
    fn a_closed_map_does_not_slide() {
        #[derive(Resource, Default)]
        struct Changes(usize);
        let (mut app, window) = app_of(sliding());
        set_view(&mut app, 2.0);
        app.update();
        app.init_resource::<Changes>().add_systems(
            Last,
            (|mut changes: ResMut<Changes>| changes.0 += 1).run_if(resource_changed::<FullMapView>),
        );
        app.update();
        let seen = app.world().resource::<Changes>().0;
        press(&mut app, window, KeyCode::ArrowRight);
        app.update();
        assert_eq!(centre(&app), [0.5, 0.5]);
        assert_eq!(app.world().resource::<Changes>().0, seen);
    }

    #[test]
    fn the_frame_the_map_opens_slides() {
        let (mut app, window) = app_of(MapPlugin {
            open_schedule: Update.intern(),
            ..sliding()
        });
        set_view(&mut app, 2.0);
        app.world_mut().write_message(OpenFullMap);
        press(&mut app, window, KeyCode::ArrowRight);
        assert_centre(&app, [0.525, 0.5]);
    }

    #[test]
    fn without_slide_settings_the_arrows_do_nothing() {
        let (mut app, window) = app();
        open(&mut app);
        set_view(&mut app, 2.0);
        press(&mut app, window, KeyCode::ArrowRight);
        app.update();
        assert_eq!(centre(&app), [0.5, 0.5]);
    }
}
