//! The Bevy side of [`Notice`]: shown when its text is written, then faded.

use std::time::Duration;

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use bevy::ui::UiSystems;

use super::HudSystems;
use crate::notice::{alpha, tick};

/// A line of text that shows when written, stays for `hold`, fades over `fade`
/// and hides. The game spawns it, with the place, font and colour it wants, and
/// writes `text.0`.
///
/// Every write restarts it, the same text included, so write only when there is
/// something to say (`set_if_neq` does not restart it). Empty text hides it at
/// once. It shows at the alpha its `TextColor` had when it was spawned; child
/// text spans and shadows do not fade. It runs on `Time`, so a pause holds it.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(Text, Visibility::Hidden, Pickable::IGNORE)]
pub struct Notice {
    /// How long it shows before the fade.
    pub hold: Duration,
    /// How long the fade takes.
    pub fade: Duration,
}

impl Default for Notice {
    fn default() -> Self {
        Self {
            hold: Duration::from_secs(3),
            fade: Duration::from_millis(500),
        }
    }
}

#[derive(Component)]
struct NoticeState {
    /// The alpha of a shown notice.
    full: f32,
    /// Seconds until it hides.
    left: f32,
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        PostUpdate,
        (keep_alpha, restart, run_down)
            .chain()
            .in_set(HudSystems::Notices)
            .before(UiSystems::Prepare)
            .before(VisibilitySystems::VisibilityPropagate),
    );
}

fn keep_alpha(mut commands: Commands, notices: Query<(Entity, &TextColor), Added<Notice>>) {
    for (entity, color) in &notices {
        commands.entity(entity).insert(NoticeState {
            full: color.0.alpha(),
            left: 0.0,
        });
    }
}

/// The alpha is `run_down`'s, which runs next: full, as the whole time is left.
fn restart(mut notices: Query<(&Notice, &Text, &mut NoticeState, &mut Visibility), Changed<Text>>) {
    for (notice, text, mut state, mut visibility) in &mut notices {
        if text.is_empty() {
            state.left = 0.0;
            visibility.set_if_neq(Visibility::Hidden);
        } else {
            state.left = (notice.hold + notice.fade).as_secs_f32();
            visibility.set_if_neq(Visibility::Inherited);
        }
    }
}

fn run_down(
    time: Res<Time>,
    mut notices: Query<(&Notice, &mut NoticeState, &mut Visibility, &mut TextColor)>,
) {
    for (notice, mut state, mut visibility, mut color) in &mut notices {
        if *visibility == Visibility::Hidden {
            continue;
        }
        state.left = tick(state.left, time.delta_secs());
        let faded = alpha(state.full, state.left, notice.fade.as_secs_f32());
        let faded = TextColor(color.0.with_alpha(faded));
        color.set_if_neq(faded);
        if state.left == 0.0 {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::HudPlugin;

    const FRAME: Duration = Duration::from_millis(250);

    fn app_with(text: &str) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, HudPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        let notice = app
            .world_mut()
            .spawn((
                Notice::default(),
                Text::new(text),
                TextColor(Color::srgba(1.0, 1.0, 1.0, 0.8)),
            ))
            .id();
        // The first update's time step is zero; every later one is `FRAME`.
        app.update();
        (app, notice)
    }

    /// A hidden notice with no text yet.
    fn app() -> (App, Entity) {
        app_with("")
    }

    fn write(app: &mut App, notice: Entity, text: &str) {
        app.world_mut().get_mut::<Text>(notice).unwrap().0 = text.to_string();
    }

    fn run(app: &mut App, seconds: f32) {
        for _ in 0..(seconds / FRAME.as_secs_f32()) as u32 {
            app.update();
        }
    }

    fn visibility(app: &App, notice: Entity) -> Visibility {
        *app.world().get::<Visibility>(notice).unwrap()
    }

    fn shown_alpha(app: &App, notice: Entity) -> f32 {
        app.world().get::<TextColor>(notice).unwrap().0.alpha()
    }

    #[test]
    fn a_new_notice_is_hidden_and_lets_the_pointer_through() {
        let (app, notice) = app();
        assert_eq!(visibility(&app, notice), Visibility::Hidden);
        assert_eq!(app.world().get::<Pickable>(notice), Some(&Pickable::IGNORE));
    }

    #[test]
    fn a_notice_spawned_with_text_shows() {
        let (app, notice) = app_with("Ready");
        assert_eq!(visibility(&app, notice), Visibility::Inherited);
        assert_eq!(shown_alpha(&app, notice), 0.8);
    }

    #[test]
    fn written_text_shows_fades_and_hides() {
        let (mut app, notice) = app();
        write(&mut app, notice, "Ordered 12 units");
        app.update();
        assert_eq!(visibility(&app, notice), Visibility::Inherited);
        assert_eq!(shown_alpha(&app, notice), 0.8);

        run(&mut app, 3.0); // 3.25 s since the write: half of the fade left
        assert_eq!(visibility(&app, notice), Visibility::Inherited);
        assert!((shown_alpha(&app, notice) - 0.4).abs() < 1e-3);

        run(&mut app, 0.25);
        assert_eq!(visibility(&app, notice), Visibility::Hidden);
    }

    #[test]
    fn empty_text_hides_at_once() {
        let (mut app, notice) = app();
        write(&mut app, notice, "A");
        app.update();
        assert_eq!(visibility(&app, notice), Visibility::Inherited);
        write(&mut app, notice, "");
        app.update();
        assert_eq!(visibility(&app, notice), Visibility::Hidden);
    }

    #[test]
    fn the_same_text_again_restarts_the_notice() {
        let (mut app, notice) = app();
        write(&mut app, notice, "A");
        run(&mut app, 3.0);
        write(&mut app, notice, "A");
        run(&mut app, 3.0);
        assert_eq!(visibility(&app, notice), Visibility::Inherited);
        assert_eq!(shown_alpha(&app, notice), 0.8);
    }

    #[test]
    fn a_shown_notice_is_at_full_alpha_again() {
        let (mut app, notice) = app();
        write(&mut app, notice, "A");
        run(&mut app, 3.5);
        assert_eq!(visibility(&app, notice), Visibility::Hidden);

        write(&mut app, notice, "B");
        app.update();
        assert_eq!(visibility(&app, notice), Visibility::Inherited);
        assert_eq!(shown_alpha(&app, notice), 0.8);
    }
}
