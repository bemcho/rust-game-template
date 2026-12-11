//! The game's actions, read from their bindings each frame, and the marker that
//! holds them while a settings screen is open.

use std::collections::HashMap;
use std::hash::Hash;

use bevy::prelude::*;

use super::{Binding, Bindings};

/// Present while a settings screen is open: the built-in screen inserts and
/// removes it, and a game's own screen does the same. [`Actions`] read as
/// released then: a key held when the screen opens drops to not pressed without
/// a `just_released`.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct SettingsOpen;

/// A run condition for the game's other input readers: no settings screen is
/// open.
pub fn settings_closed() -> impl SystemCondition<()> {
    not(resource_exists::<SettingsOpen>)
}

/// What an action's key or button is doing this frame.
#[derive(Clone, Copy, Default)]
struct State {
    pressed: bool,
    just_pressed: bool,
    just_released: bool,
}

impl State {
    fn of<T: Clone + Eq + Hash + Send + Sync + 'static>(input: &ButtonInput<T>, button: T) -> Self {
        Self {
            pressed: input.pressed(button.clone()),
            just_pressed: input.just_pressed(button.clone()),
            just_released: input.just_released(button),
        }
    }
}

/// The game's actions this frame, read in `PreUpdate` in
/// [`SettingsSystems::Actions`](super::SettingsSystems::Actions).
#[derive(Resource)]
pub struct Actions<A: Send + Sync + 'static> {
    states: HashMap<A, State>,
}

impl<A: Send + Sync + 'static> Default for Actions<A> {
    fn default() -> Self {
        Self {
            states: HashMap::new(),
        }
    }
}

impl<A: Copy + Eq + Hash + Send + Sync + 'static> Actions<A> {
    pub fn pressed(&self, action: A) -> bool {
        self.state(action).pressed
    }

    pub fn just_pressed(&self, action: A) -> bool {
        self.state(action).just_pressed
    }

    pub fn just_released(&self, action: A) -> bool {
        self.state(action).just_released
    }

    /// Hides this frame's press and release of `action` from the readers that
    /// run after: the key is still held, as after
    /// `ButtonInput::clear_just_pressed`. Next frame reads the input afresh. An
    /// action nobody declared is left alone.
    pub fn consume(&mut self, action: A) {
        if let Some(state) = self.states.get_mut(&action) {
            state.just_pressed = false;
            state.just_released = false;
        }
    }

    /// Forgets every action but those `keep` names, press, hold and release
    /// alike: a scene that takes the controls keeps the one it must still
    /// hear (a mute) and drops the rest, before the readers that run after.
    pub fn retain(&mut self, keep: impl Fn(A) -> bool) {
        self.states.retain(|action, _| keep(*action));
    }

    fn state(&self, action: A) -> State {
        self.states.get(&action).copied().unwrap_or_default()
    }
}

/// Taken from the raw input each frame, so a key still held when a settings
/// screen closes is no new press.
pub(super) fn read_actions<A: Copy + Eq + Hash + Send + Sync + 'static>(
    open: Option<Res<SettingsOpen>>,
    bindings: Res<Bindings<A>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut actions: ResMut<Actions<A>>,
) {
    actions.states.clear();
    if open.is_some() {
        return;
    }
    for (def, binding) in bindings.table.bound() {
        let state = match binding {
            Binding::Key(key) => State::of(&keys, key),
            Binding::Mouse(button) => State::of(&mouse, button),
        };
        actions.states.insert(def.action, state);
    }
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;
    use bevy::input::mouse::MouseButtonInput;

    use super::super::tests::{Scratch, TestAction, app, key, plugin_for_test, seen, send};
    use super::super::{Rebind, Rebound, ResetBindings, SettingsPlugin};
    use super::*;

    use TestAction::*;

    const SPACE: Binding = Binding::Key(KeyCode::Space);

    fn click(app: &mut App, button: MouseButton, state: ButtonState) {
        app.world_mut().write_message(MouseButtonInput {
            button,
            state,
            window: Entity::PLACEHOLDER,
        });
    }

    /// `pressed`, `just_pressed` and `just_released` of an action.
    fn read(app: &App, action: TestAction) -> (bool, bool, bool) {
        let actions = app.world().resource::<Actions<TestAction>>();
        (
            actions.pressed(action),
            actions.just_pressed(action),
            actions.just_released(action),
        )
    }

    #[test]
    fn retain_keeps_only_the_named_actions_press_hold_and_release() {
        let mut actions = Actions::<TestAction>::default();
        actions.states.insert(
            Jump,
            State {
                pressed: true,
                just_pressed: true,
                just_released: false,
            },
        );
        actions.states.insert(
            Crouch,
            State {
                pressed: true,
                just_pressed: true,
                just_released: true,
            },
        );
        actions.retain(|action| action == Jump);
        assert!(actions.pressed(Jump) && actions.just_pressed(Jump));
        assert!(
            !actions.pressed(Crouch)
                && !actions.just_pressed(Crouch)
                && !actions.just_released(Crouch)
        );
    }

    const UP: (bool, bool, bool) = (false, false, false);
    const HIT: (bool, bool, bool) = (true, true, false);
    const HELD: (bool, bool, bool) = (true, false, false);
    const LET_GO: (bool, bool, bool) = (false, false, true);

    fn binding(app: &App, action: TestAction) -> Binding {
        app.world()
            .resource::<Bindings<TestAction>>()
            .binding(action)
    }

    /// Every `Rebound` sent, collected each frame.
    #[derive(Resource, Default)]
    struct Rebounds(Vec<Rebound<TestAction>>);

    fn collect(mut seen: ResMut<Rebounds>, mut rebound: MessageReader<Rebound<TestAction>>) {
        seen.0.extend(rebound.read().copied());
    }

    fn rebinding_app(plugin: SettingsPlugin<TestAction>) -> App {
        let mut app = app(plugin);
        app.init_resource::<Rebounds>().add_systems(Update, collect);
        app
    }

    fn rebounds(app: &App) -> &[Rebound<TestAction>] {
        &app.world().resource::<Rebounds>().0
    }

    fn rebind(app: &mut App, action: TestAction, binding: Binding) {
        send(app, Rebind { action, binding });
    }

    #[test]
    fn actions_follow_their_binding() {
        let scratch = Scratch::new("actions_follow_their_binding");
        let mut app = app(plugin_for_test(&scratch));
        assert_eq!(read(&app, Jump), UP);

        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        app.update();
        assert_eq!(read(&app, Jump), HIT);
        assert_eq!(read(&app, Crouch), UP);

        app.update();
        assert_eq!(read(&app, Jump), HELD);

        key(&mut app, KeyCode::Space, ButtonState::Released);
        app.update();
        assert_eq!(read(&app, Jump), LET_GO);
        app.update();
        assert_eq!(read(&app, Jump), UP);
    }

    #[test]
    fn a_mouse_binding_works() {
        let scratch = Scratch::new("a_mouse_binding_works");
        scratch.put("keys.jump = Mouse:Left\n");
        let mut app = app(plugin_for_test(&scratch));
        click(&mut app, MouseButton::Left, ButtonState::Pressed);
        app.update();
        assert_eq!(read(&app, Jump), HIT);
        click(&mut app, MouseButton::Left, ButtonState::Released);
        app.update();
        assert_eq!(read(&app, Jump), LET_GO);
    }

    #[derive(Resource, Default)]
    struct Ran(usize);

    #[test]
    fn actions_read_released_while_settings_are_open() {
        let scratch = Scratch::new("actions_read_released_while_settings_are_open");
        let mut app = app(plugin_for_test(&scratch));
        app.init_resource::<Ran>().add_systems(
            Update,
            (|mut ran: ResMut<Ran>| ran.0 += 1).run_if(settings_closed()),
        );

        app.insert_resource(SettingsOpen);
        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        app.update();
        assert_eq!(read(&app, Jump), UP);
        app.update();
        assert_eq!(read(&app, Jump), UP);
        assert_eq!(app.world().resource::<Ran>().0, 0);

        // The key still held when the screen closes is no new press.
        app.world_mut().remove_resource::<SettingsOpen>();
        app.update();
        assert_eq!(read(&app, Jump), HELD);
        assert_eq!(app.world().resource::<Ran>().0, 1);
    }

    #[test]
    fn rebind_onto_a_used_key_in_the_group_swaps_and_writes() {
        let scratch = Scratch::new("rebind_onto_a_used_key_in_the_group_swaps_and_writes");
        let mut app = rebinding_app(plugin_for_test(&scratch));
        // The new binding counts in the frame it is applied.
        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        rebind(&mut app, Crouch, SPACE);
        assert_eq!(read(&app, Crouch), HIT);
        assert_eq!(read(&app, Jump), UP);
        assert_eq!(
            rebounds(&app),
            [Rebound {
                action: Crouch,
                swapped_with: Some(Jump),
            }]
        );
        assert_eq!(binding(&app, Jump), Binding::Key(KeyCode::KeyC));
        assert_eq!(binding(&app, Crouch), SPACE);
        let text = scratch.text();
        for line in ["keys.jump = KeyC\n", "keys.crouch = Space\n"] {
            assert!(text.contains(line), "{line} in:\n{text}");
        }
        assert_eq!(seen(&app).changes, 1);
    }

    #[test]
    fn rebind_onto_a_key_used_in_another_group_is_allowed() {
        let scratch = Scratch::new("rebind_onto_a_key_used_in_another_group_is_allowed");
        let mut app = rebinding_app(plugin_for_test(&scratch));
        rebind(&mut app, Jump, Binding::Key(KeyCode::KeyW));
        assert_eq!(
            rebounds(&app),
            [Rebound {
                action: Jump,
                swapped_with: None,
            }]
        );
        assert_eq!(binding(&app, Drive), Binding::Key(KeyCode::KeyW));
        key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
        app.update();
        assert_eq!(read(&app, Jump), HIT);
        assert_eq!(read(&app, Drive), HIT);
    }

    #[test]
    fn f12_can_never_be_bound() {
        let scratch = Scratch::new("f12_can_never_be_bound");
        let mut app = rebinding_app(plugin_for_test(&scratch));
        rebind(&mut app, Jump, Binding::Key(KeyCode::F12));
        assert_eq!(binding(&app, Jump), SPACE);
        assert_eq!(rebounds(&app), []);
        assert_eq!(seen(&app).changes, 0);
        assert!(!scratch.file().exists());
    }

    #[test]
    fn a_rebind_onto_a_reserved_game_key_is_refused_like_f12() {
        let scratch = Scratch::new("a_rebind_onto_a_reserved_game_key_is_refused_like_f12");
        let escape = Binding::Key(KeyCode::Escape);
        let mut app = rebinding_app(plugin_for_test(&scratch).reserve(&[escape]));
        rebind(&mut app, Jump, escape);
        assert_eq!(binding(&app, Jump), SPACE);
        assert_eq!(rebounds(&app), []);
        assert_eq!(seen(&app).changes, 0);
        assert!(!scratch.file().exists());

        // F12 stays reserved, and the reserved keys of several calls add up.
        let enter = Binding::Key(KeyCode::Enter);
        let scratch = Scratch::new("a_rebind_onto_a_reserved_game_key_is_refused_like_f12_2");
        let plugin = plugin_for_test(&scratch)
            .reserve(&[escape])
            .reserve(&[enter]);
        let mut app = rebinding_app(plugin);
        for refused in [escape, enter, Binding::Key(KeyCode::F12)] {
            rebind(&mut app, Jump, refused);
            assert_eq!(binding(&app, Jump), SPACE);
        }
        rebind(&mut app, Jump, Binding::Key(KeyCode::KeyJ));
        assert_eq!(binding(&app, Jump), Binding::Key(KeyCode::KeyJ));
    }

    /// What the reader after a consumer saw each frame.
    #[derive(Resource, Default)]
    struct Later(Vec<(bool, bool, bool)>);

    /// Whether the consumer runs this frame.
    #[derive(Resource, Default)]
    struct Consuming(bool);

    /// Two readers of `Jump` in order: the consumer, then the one that records.
    fn consuming_app(scratch: &Scratch) -> App {
        let mut app = app(plugin_for_test(scratch));
        app.init_resource::<Later>().init_resource::<Consuming>();
        app.add_systems(
            Update,
            (
                (|on: Res<Consuming>, mut actions: ResMut<Actions<TestAction>>| {
                    if on.0 {
                        actions.consume(Jump);
                    }
                }),
                (|actions: Res<Actions<TestAction>>, mut later: ResMut<Later>| {
                    later.0.push((
                        actions.pressed(Jump),
                        actions.just_pressed(Jump),
                        actions.just_released(Jump),
                    ));
                }),
            )
                .chain(),
        );
        app
    }

    fn consuming(app: &mut App, on: bool) {
        app.world_mut().resource_mut::<Consuming>().0 = on;
    }

    fn later(app: &App) -> &[(bool, bool, bool)] {
        &app.world().resource::<Later>().0
    }

    #[test]
    fn consume_hides_a_press_from_later_readers_but_not_the_hold() {
        let scratch = Scratch::new("consume_hides_a_press_from_later_readers_but_not_the_hold");
        let mut app = consuming_app(&scratch);
        let before = later(&app).len();

        consuming(&mut app, true);
        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        app.update();
        // The consumed press: held, but no new press for the reader after.
        assert_eq!(later(&app)[before..], [HELD]);
        // The action itself reads as the input had it when the next frame starts.
        consuming(&mut app, false);
        app.update();
        assert_eq!(later(&app)[before + 1], HELD);

        // A release is consumed as well, and the next press is a new one.
        consuming(&mut app, true);
        key(&mut app, KeyCode::Space, ButtonState::Released);
        app.update();
        assert_eq!(later(&app)[before + 2], UP);
        consuming(&mut app, false);
        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        app.update();
        assert_eq!(later(&app)[before + 3], HIT);
    }

    #[test]
    fn consume_leaves_the_readers_before_it_their_press() {
        let scratch = Scratch::new("consume_leaves_the_readers_before_it_their_press");
        let mut app = app(plugin_for_test(&scratch));
        app.init_resource::<Later>().add_systems(
            Update,
            (
                |actions: Res<Actions<TestAction>>, mut later: ResMut<Later>| {
                    later.0.push((
                        actions.pressed(Jump),
                        actions.just_pressed(Jump),
                        actions.just_released(Jump),
                    ));
                },
                |mut actions: ResMut<Actions<TestAction>>| actions.consume(Jump),
            )
                .chain(),
        );
        let before = later(&app).len();
        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        app.update();
        assert_eq!(later(&app)[before..], [HIT]);
        assert_eq!(read(&app, Jump), HELD);
    }

    #[test]
    fn consuming_an_action_nobody_declared_is_a_no_op() {
        let scratch = Scratch::new("consuming_an_action_nobody_declared_is_a_no_op");
        let only_jump = SettingsPlugin::new("test-game")
            .file(scratch.file())
            .action("jump", Jump, SPACE)
            .no_screen();
        let mut app = app(only_jump);
        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        app.update();
        let mut actions = app.world_mut().resource_mut::<Actions<TestAction>>();
        actions.consume(Crouch);
        assert_eq!(read(&app, Crouch), UP);
        assert_eq!(read(&app, Jump), HIT);
    }

    #[test]
    fn a_binding_the_file_cannot_name_is_refused() {
        let scratch = Scratch::new("a_binding_the_file_cannot_name_is_refused");
        let mut app = rebinding_app(plugin_for_test(&scratch));
        rebind(&mut app, Jump, Binding::Key(KeyCode::NumpadAdd));
        assert_eq!(binding(&app, Jump), SPACE);
        assert_eq!(rebounds(&app), []);
        assert_eq!(seen(&app).changes, 0);
        assert!(!scratch.file().exists());
    }

    #[test]
    fn an_undeclared_action_is_neither_rebound_nor_reset() {
        let scratch = Scratch::new("an_undeclared_action_is_neither_rebound_nor_reset");
        let only_jump = SettingsPlugin::new("test-game")
            .file(scratch.file())
            .action("jump", Jump, SPACE)
            .no_screen();
        let mut app = rebinding_app(only_jump);
        rebind(&mut app, Crouch, Binding::Key(KeyCode::KeyK));
        send(&mut app, ResetBindings(Some(Crouch)));
        assert_eq!(binding(&app, Jump), SPACE);
        assert_eq!(rebounds(&app), []);
        assert_eq!(seen(&app).changes, 0);
        assert!(!scratch.file().exists());
    }

    #[test]
    fn a_reset_of_all_and_a_rebind_in_one_frame_apply_in_that_order() {
        let scratch = Scratch::new("a_reset_of_all_and_a_rebind_in_one_frame_apply_in_that_order");
        scratch.put("keys.jump = KeyJ\n");
        let mut app = rebinding_app(plugin_for_test(&scratch));
        app.world_mut()
            .write_message(ResetBindings::<TestAction>(None));
        rebind(&mut app, Crouch, SPACE);
        // The rebind meets the defaults, so jump takes crouch's.
        assert_eq!(binding(&app, Crouch), SPACE);
        assert_eq!(binding(&app, Jump), Binding::Key(KeyCode::KeyC));
        assert_eq!(
            rebounds(&app),
            [Rebound {
                action: Crouch,
                swapped_with: Some(Jump),
            }]
        );
    }

    #[test]
    fn reset_bindings_restores_defaults() {
        let scratch = Scratch::new("reset_bindings_restores_defaults");
        scratch.put("keys.jump = KeyJ\nkeys.drive.forward = KeyD\n");
        let mut app = rebinding_app(plugin_for_test(&scratch));

        send(&mut app, ResetBindings(Some(Jump)));
        assert_eq!(binding(&app, Jump), SPACE);
        assert_eq!(binding(&app, Drive), Binding::Key(KeyCode::KeyD));
        assert!(scratch.text().contains("keys.jump = Space\n"));

        send(&mut app, ResetBindings::<TestAction>(None));
        assert_eq!(binding(&app, Drive), Binding::Key(KeyCode::KeyW));
        assert!(scratch.text().contains("keys.drive.forward = KeyW\n"));
        assert_eq!(seen(&app).changes, 2);
        assert_eq!(rebounds(&app), []);
    }
}
