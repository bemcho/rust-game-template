use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::prelude::*;

use crate::args::has_flag;
use crate::{DEFAULT_READY_LINE, QUIT_SHORTCUT_LINE};

/// Adds the agent playtest aids: F12 quits while `active_in` is the current
/// state, and `ready_line` is logged on entering it.
pub struct AgentPlaytestPlugin<S: States> {
    pub enabled: bool,
    pub active_in: S,
    pub ready_line: Option<String>,
}

impl<S: States> AgentPlaytestPlugin<S> {
    /// Enabled by `--agent-playtest`; the ready line is always logged.
    pub fn from_args(args: impl IntoIterator<Item = String>, active_in: S) -> Self {
        let args: Vec<String> = args.into_iter().collect();
        Self {
            enabled: has_flag(&args, "--agent-playtest"),
            active_in,
            ready_line: Some(DEFAULT_READY_LINE.into()),
        }
    }
}

impl<S: States> Plugin for AgentPlaytestPlugin<S> {
    fn build(&self, app: &mut App) {
        if self.enabled {
            info!("{QUIT_SHORTCUT_LINE}");
            app.add_systems(Update, agent_quit.run_if(in_state(self.active_in.clone())));
        }
        if let Some(line) = self.ready_line.clone() {
            app.add_systems(OnEnter(self.active_in.clone()), move || info!("{line}"));
        }
    }
}

fn agent_quit(mut keyboard: MessageReader<KeyboardInput>, mut exits: MessageWriter<AppExit>) {
    // Listen to the hardware events so a UI element can still consume normal keys.
    if keyboard
        .read()
        .any(|key| key.key_code == KeyCode::F12 && key.state.is_pressed() && !key.repeat)
    {
        exits.write(AppExit::Success);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::input::ButtonState;
    use bevy::state::app::StatesPlugin;

    #[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
    enum TestState {
        #[default]
        A,
        B,
    }

    fn app(enabled: bool) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .init_state::<TestState>()
            .add_message::<KeyboardInput>()
            .add_plugins(AgentPlaytestPlugin {
                enabled,
                active_in: TestState::B,
                ready_line: None,
            });
        app
    }

    fn press_f12(app: &mut App, repeat: bool) {
        app.world_mut().write_message(KeyboardInput {
            key_code: KeyCode::F12,
            logical_key: bevy::input::keyboard::Key::F12,
            state: ButtonState::Pressed,
            text: None,
            repeat,
            window: Entity::PLACEHOLDER,
        });
    }

    fn exits(app: &App) -> usize {
        app.world().resource::<Messages<AppExit>>().len()
    }

    fn enter_b(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<TestState>>()
            .set(TestState::B);
        app.update();
    }

    #[test]
    fn f12_quits_only_in_the_active_state() {
        let mut app = app(true);
        press_f12(&mut app, false);
        app.update();
        assert_eq!(exits(&app), 0);
        // The headless app does not age messages out; drop the unread press.
        app.world_mut()
            .resource_mut::<Messages<KeyboardInput>>()
            .clear();

        enter_b(&mut app);
        press_f12(&mut app, false);
        app.update();
        assert_eq!(exits(&app), 1);
    }

    #[test]
    fn disabled_plugin_never_quits() {
        let mut app = app(false);
        enter_b(&mut app);
        press_f12(&mut app, false);
        app.update();
        assert_eq!(exits(&app), 0);
    }

    #[test]
    fn repeated_f12_is_ignored() {
        let mut app = app(true);
        enter_b(&mut app);
        press_f12(&mut app, true);
        app.update();
        assert_eq!(exits(&app), 0);
    }

    #[test]
    fn from_args_reads_only_its_flag() {
        let args = ["game", "--agent-playtest", "--other"].map(String::from);
        assert!(AgentPlaytestPlugin::from_args(args, TestState::A).enabled);
        assert!(!AgentPlaytestPlugin::from_args([], TestState::A).enabled);
    }
}
