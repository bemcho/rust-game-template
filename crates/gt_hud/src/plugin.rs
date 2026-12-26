//! The Bevy side: `WorldInput`, filled in `PreUpdate` from picking and input
//! focus, the notices, and the keep-clear panel.

mod fan;
mod frame_rate;
mod keep_clear;
mod notice;

use bevy::ecs::entity::Entities;
use bevy::input::InputSystems;
use bevy::input_focus::{InputFocus, InputFocusSystems};
use bevy::picking::PickingSystems;
use bevy::picking::events::PointerState;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{PointerButton, PointerId};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::stack::pointer_is_worlds;

pub use fan::{FanArea, FanError, FanLabel, FanRules, Placed, fan, leader_end};
pub use frame_rate::{FrameRateCorner, FrameRatePlugin, FrameRateReadout};
pub use keep_clear::{
    Floating, KeepClear, KeepClearPlugin, KeepClearSystems, clear_of, text_bounds,
};
pub use notice::{Notice, NoticeMotion, NoticeStyle, NoticeSystems};

/// Keeps [`WorldInput`] up to date and times the [`Notice`]s. It needs Bevy's
/// picking, with window picking, for the pointer and input focus for the keys;
/// without them the world has both. With picking's hover switched off at runtime
/// (`PickingSettings`) the pointer answer freezes. The pointer counts as the UI's
/// until the mouse first moves.
pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WorldInput>()
            .init_resource::<NoticeStyle>()
            .add_plugins(notice::plugin)
            .add_systems(
                PreUpdate,
                (
                    read_pointer.after(PickingSystems::Hover),
                    // Before dispatch, so a layer that closes on this frame's key
                    // does not hand the same key to the world.
                    read_keys
                        .after(InputSystems)
                        .before(InputFocusSystems::Dispatch),
                )
                    .in_set(HudSystems::Input),
            );
    }
}

/// Whether the world, below every UI layer, gets the input this frame. For
/// systems that poll `ButtonInput` or the mouse, which every layer sees.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldInput {
    /// No UI area is on top under the mouse pointer, or a held press began on
    /// the world.
    pub pointer: bool,
    /// No layer holds `InputFocus`.
    pub keys: bool,
}

impl Default for WorldInput {
    fn default() -> Self {
        Self {
            pointer: true,
            keys: true,
        }
    }
}

/// Run condition: [`WorldInput::pointer`].
pub fn pointer_on_world() -> impl SystemCondition<()> {
    IntoSystem::into_system(|input: Res<WorldInput>| input.pointer)
}

/// Run condition: [`WorldInput::keys`].
pub fn keys_on_world() -> impl SystemCondition<()> {
    IntoSystem::into_system(|input: Res<WorldInput>| input.keys)
}

/// The plugin's system sets.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HudSystems {
    /// Fills [`WorldInput`], in `PreUpdate`.
    Input,
    /// Times the notices, in `PostUpdate`: a [`Notice`]'s text written before it
    /// shows the same frame.
    Notices,
}

/// What picking hits of the UI: its nodes, and text spans, which have no `Node`.
type IsUi = Or<(With<Node>, With<TextSpan>)>;

/// The world is every hit that is not UI: the primary window, which window
/// picking puts behind every other hit, and the sprites and meshes of other
/// picking backends.
fn read_pointer(
    mut input: ResMut<WorldInput>,
    hover: Option<Res<HoverMap>>,
    presses: Option<Res<PointerState>>,
    windows: Query<(), With<PrimaryWindow>>,
    ui: Query<(), IsUi>,
    entities: &Entities,
    mut warned: Local<bool>,
) {
    let (Some(hover), Some(presses), Ok(())) = (hover, presses, windows.single()) else {
        if !*warned {
            warn!(
                "The world always has the pointer: no `HoverMap` or `PointerState` \
                 (Bevy's `picking` feature), or no primary window."
            );
            *warned = true;
        }
        input.pointer = true;
        return;
    };
    // A despawned press target is not the world's: a layer that closes on a
    // press does not hand that press down.
    let is_world = |entity: &Entity| entities.contains(*entity) && !ui.contains(*entity);
    let held: Vec<bool> = PointerButton::iter()
        .filter_map(|button| presses.get(PointerId::Mouse, button))
        .filter(|state| !state.pressing.is_empty())
        .map(|state| state.pressing.keys().any(is_world))
        .collect();
    let world_hovered = hover
        .get(&PointerId::Mouse)
        .is_some_and(|hits| hits.keys().any(is_world));
    input.pointer = pointer_is_worlds(&held, world_hovered);
}

/// A despawned focus counts as none, as Bevy's dispatch treats it.
fn read_keys(
    mut input: ResMut<WorldInput>,
    focus: Option<Res<InputFocus>>,
    windows: Query<(), With<PrimaryWindow>>,
    entities: &Entities,
) {
    input.keys = focus
        .and_then(|focus| focus.get())
        .is_none_or(|entity| windows.contains(entity) || !entities.contains(entity));
}

#[cfg(test)]
mod tests {
    use bevy::camera::NormalizedRenderTarget;
    use bevy::picking::backend::HitData;
    use bevy::picking::pointer::Location;
    use bevy::platform::time::Instant;
    use bevy::window::WindowRef;

    use super::*;

    #[derive(Resource, Default)]
    struct PointerRuns(u32);

    #[derive(Resource, Default)]
    struct KeysRuns(u32);

    /// The two counting systems.
    #[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
    struct Counting;

    /// The plugin with a primary window, and counters on the two conditions.
    fn bare_app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, HudPlugin))
            .init_resource::<PointerRuns>()
            .init_resource::<KeysRuns>()
            .add_systems(
                Update,
                (
                    (|mut runs: ResMut<PointerRuns>| runs.0 += 1).run_if(pointer_on_world()),
                    (|mut runs: ResMut<KeysRuns>| runs.0 += 1).run_if(keys_on_world()),
                )
                    .in_set(Counting),
            );
        let window = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        (app, window)
    }

    /// As `bare_app`, with picking's and focus' data, and a UI node.
    fn app() -> (App, Entity, Entity) {
        let (mut app, window) = bare_app();
        app.init_resource::<HoverMap>()
            .init_resource::<PointerState>()
            .init_resource::<InputFocus>();
        let panel = app.world_mut().spawn(Node::default()).id();
        (app, window, panel)
    }

    fn hit() -> HitData {
        HitData::new(Entity::PLACEHOLDER, 0.0, None, None)
    }

    fn hover(app: &mut App, entities: &[Entity]) {
        let hits = entities.iter().map(|&entity| (entity, hit())).collect();
        app.world_mut()
            .resource_mut::<HoverMap>()
            .insert(PointerId::Mouse, hits);
    }

    fn press(app: &mut App, button: PointerButton, entity: Entity) {
        let window = app
            .world_mut()
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(app.world())
            .unwrap();
        let location = Location {
            target: NormalizedRenderTarget::Window(
                WindowRef::Entity(window).normalize(None).unwrap(),
            ),
            position: Vec2::ZERO,
        };
        app.world_mut()
            .resource_mut::<PointerState>()
            .get_mut(PointerId::Mouse, button)
            .pressing
            .insert(entity, (location, Instant::now(), hit()));
    }

    fn release(app: &mut App, button: PointerButton) {
        app.world_mut()
            .resource_mut::<PointerState>()
            .get_mut(PointerId::Mouse, button)
            .pressing
            .clear();
    }

    /// One frame: did the `pointer_on_world()` system run?
    fn pointer_ran(app: &mut App) -> bool {
        let before = app.world().resource::<PointerRuns>().0;
        app.update();
        app.world().resource::<PointerRuns>().0 > before
    }

    /// One frame: did the `keys_on_world()` system run?
    fn keys_ran(app: &mut App) -> bool {
        let before = app.world().resource::<KeysRuns>().0;
        app.update();
        app.world().resource::<KeysRuns>().0 > before
    }

    #[test]
    fn the_world_has_the_pointer_only_when_the_window_is_on_top() {
        let (mut app, window, panel) = app();
        hover(&mut app, &[window]);
        assert!(pointer_ran(&mut app));
        hover(&mut app, &[panel]);
        assert!(!pointer_ran(&mut app));
        hover(&mut app, &[]); // the cursor is outside the window
        assert!(!pointer_ran(&mut app));
    }

    /// A sprite or a mesh that a picking backend hit.
    #[test]
    fn a_hovered_world_entity_is_the_worlds() {
        let (mut app, _, panel) = app();
        let unit = app.world_mut().spawn_empty().id();
        hover(&mut app, &[unit]);
        assert!(pointer_ran(&mut app));

        press(&mut app, PointerButton::Primary, unit);
        hover(&mut app, &[panel]);
        assert!(pointer_ran(&mut app));
    }

    #[test]
    fn a_hovered_node_covers_a_world_entity() {
        let (mut app, _, panel) = app();
        let unit = app.world_mut().spawn_empty().id();
        hover(&mut app, &[panel]);
        assert!(!pointer_ran(&mut app));

        press(&mut app, PointerButton::Primary, panel);
        hover(&mut app, &[unit]);
        assert!(!pointer_ran(&mut app));
    }

    /// UI picking reports the span under the pointer, not the span's node.
    #[test]
    fn a_hovered_text_span_covers_the_world() {
        let (mut app, _, _) = app();
        let span = app.world_mut().spawn(TextSpan::default()).id();
        hover(&mut app, &[span]);
        assert!(!pointer_ran(&mut app));
    }

    #[test]
    fn a_press_on_a_despawned_node_stays_off_the_world() {
        let (mut app, window, panel) = app();
        press(&mut app, PointerButton::Primary, panel);
        app.world_mut().despawn(panel);
        hover(&mut app, &[window]);
        assert!(!pointer_ran(&mut app));
    }

    #[test]
    fn a_press_keeps_the_pointer_where_it_began() {
        let (mut app, window, panel) = app();
        press(&mut app, PointerButton::Primary, window);
        hover(&mut app, &[panel]);
        assert!(pointer_ran(&mut app));
        release(&mut app, PointerButton::Primary);
        hover(&mut app, &[panel]);
        assert!(!pointer_ran(&mut app));

        press(&mut app, PointerButton::Primary, panel);
        hover(&mut app, &[window]);
        assert!(!pointer_ran(&mut app));
        release(&mut app, PointerButton::Primary);
        hover(&mut app, &[window]);
        assert!(pointer_ran(&mut app));
    }

    #[test]
    fn a_press_and_release_in_one_frame_follows_the_hover() {
        let (mut app, window, panel) = app();
        press(&mut app, PointerButton::Primary, window);
        release(&mut app, PointerButton::Primary);
        hover(&mut app, &[panel]);
        assert!(!pointer_ran(&mut app));

        press(&mut app, PointerButton::Primary, panel);
        release(&mut app, PointerButton::Primary);
        hover(&mut app, &[window]);
        assert!(pointer_ran(&mut app));
    }

    #[test]
    fn without_picking_the_world_has_the_pointer() {
        let (mut app, _) = bare_app();
        for _ in 0..3 {
            assert!(pointer_ran(&mut app));
        }
        // Without input focus nothing holds the keys either.
        assert!(keys_ran(&mut app));
    }

    #[test]
    fn a_focused_entity_holds_the_keys() {
        let (mut app, window, panel) = app();
        app.insert_resource(InputFocus::from_entity(panel));
        assert!(!keys_ran(&mut app));
        app.insert_resource(InputFocus::from_entity(window));
        assert!(keys_ran(&mut app));
        app.world_mut().resource_mut::<InputFocus>().clear();
        assert!(keys_ran(&mut app));
    }

    #[test]
    fn a_focus_change_this_frame_does_not_change_the_keys() {
        let (mut app, _, panel) = app();
        app.add_systems(
            Update,
            (move |mut focus: ResMut<InputFocus>, mut done: Local<bool>| {
                if !*done {
                    *focus = InputFocus::from_entity(panel);
                    *done = true;
                }
            })
            .before(Counting),
        );
        assert!(keys_ran(&mut app));
        assert!(!keys_ran(&mut app));
    }

    #[test]
    fn a_layer_closing_on_a_dispatched_key_keeps_the_keys_for_that_frame() {
        let (mut app, _, panel) = app();
        app.insert_resource(InputFocus::from_entity(panel));
        // Where a covering layer's `FocusedInput` observer runs.
        app.add_systems(
            PreUpdate,
            (|mut focus: ResMut<InputFocus>| focus.clear()).in_set(InputFocusSystems::Dispatch),
        );
        assert!(!keys_ran(&mut app));
        assert!(keys_ran(&mut app));
    }

    #[test]
    fn a_despawned_focus_gives_the_keys_back() {
        let (mut app, _, panel) = app();
        app.insert_resource(InputFocus::from_entity(panel));
        assert!(!keys_ran(&mut app));
        app.world_mut().despawn(panel);
        assert!(keys_ran(&mut app));
    }
}
