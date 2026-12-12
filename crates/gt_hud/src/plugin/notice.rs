//! The Bevy side of [`Notice`]: shown when its text is written, then faded.

use std::time::Duration;

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use bevy::text::{FontSize, FontSource};
use bevy::ui::{ShadowStyle, UiSystems};

use super::HudSystems;
use crate::notice::{alpha, tick};

/// A line of text that shows when written, stays for `hold`, fades over `fade`
/// and hides. The game spawns it, with the place, font and colour it wants, and
/// writes `text.0`.
///
/// Every write restarts it, the same text included, so write only when there is
/// something to say (`set_if_neq` does not restart it). Empty text hides it at
/// once. It shows at the alpha set by the spawn or by [`NoticeStyle`]; child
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

/// Optional text and chrome overrides applied when a notice is added, before it fades.
#[derive(Resource, Default)]
pub struct NoticeStyle {
    pub font: Option<Handle<Font>>,
    /// Font size in pixels.
    pub font_size: Option<f32>,
    /// Text color, including its initial alpha.
    pub text: Option<Color>,
    pub shadows: Vec<ShadowStyle>,
    pub fill: Option<Gradient>,
    pub border: Option<Gradient>,
    pub radius: Option<Val>,
    pub border_px: f32,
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
        (prepare_notices, restart, run_down)
            .chain()
            .in_set(HudSystems::Notices)
            .before(UiSystems::Prepare)
            .before(VisibilitySystems::VisibilityPropagate),
    );
}

fn prepare_notices(
    mut commands: Commands,
    style: Res<NoticeStyle>,
    mut notices: Query<(Entity, &mut TextFont, &mut TextColor, &mut Node), Added<Notice>>,
) {
    for (entity, mut font, mut color, mut node) in &mut notices {
        if let Some(handle) = &style.font {
            font.font = FontSource::Handle(handle.clone());
        }
        if let Some(size) = style.font_size {
            font.font_size = FontSize::Px(size);
        }
        if let Some(ink) = style.text {
            color.set_if_neq(TextColor(ink));
        }
        let mut entity = commands.entity(entity);
        if !style.shadows.is_empty() {
            entity.insert(BoxShadow(style.shadows.clone()));
        }
        if let Some(fill) = &style.fill {
            entity.insert(BackgroundGradient(vec![fill.clone()]));
        }
        if let Some(radius) = style.radius {
            node.border_radius = BorderRadius::all(radius);
        }
        if style.border_px > 0.0 {
            node.border = UiRect::all(px(style.border_px));
        }
        if style.border_px >= 1.0
            && let Some(border) = &style.border
        {
            entity.insert(BorderGradient(vec![border.clone()]));
        }
        entity.insert(NoticeState {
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

    use bevy::ui::{ColorStop, ShadowStyle};

    #[derive(Debug, Default, PartialEq)]
    struct RaisedNodes {
        shadows: Vec<ShadowStyle>,
        fill: Option<Gradient>,
        border: Option<Gradient>,
        radius: BorderRadius,
    }

    fn raised_of(app: &App, entity: Entity) -> RaisedNodes {
        let world = app.world();
        RaisedNodes {
            shadows: world
                .get::<BoxShadow>(entity)
                .map_or_else(Vec::new, |s| s.0.clone()),
            fill: world
                .get::<BackgroundGradient>(entity)
                .and_then(|g| g.0.first().cloned()),
            border: world
                .get::<BorderGradient>(entity)
                .and_then(|g| g.0.first().cloned()),
            radius: world
                .get::<Node>(entity)
                .map_or(BorderRadius::ZERO, |n| n.border_radius),
        }
    }

    #[test]
    fn raised_default_keeps_stock_nodes() {
        let (app, notice) = app_with("Ready");
        assert_eq!(raised_of(&app, notice), RaisedNodes::default());
    }

    #[test]
    fn notice_style_raised_reaches_the_notice() {
        let gradient = Gradient::Linear(LinearGradient::to_bottom(vec![
            ColorStop::percent(Color::BLACK, 0.),
            ColorStop::percent(Color::WHITE, 100.),
        ]));
        let style = |border_px| NoticeStyle {
            shadows: vec![
                ShadowStyle {
                    y_offset: px(7),
                    ..default()
                },
                ShadowStyle::default(),
            ],
            fill: Some(gradient.clone()),
            border: Some(gradient.clone()),
            radius: Some(px(9)),
            border_px,
            ..default()
        };
        let wanted = style(1.);
        let expected = RaisedNodes {
            shadows: wanted.shadows.clone(),
            fill: wanted.fill.clone(),
            border: wanted.border.clone(),
            radius: BorderRadius::all(px(9)),
        };
        let (font, ink) = caller_look();
        let (mut app, notice) = app_with_style("Ready", font.clone(), ink, Some(wanted));
        assert_eq!(raised_of(&app, notice), expected);
        assert_eq!(
            app.world().get::<Node>(notice).unwrap().border,
            UiRect::all(px(1))
        );
        run(&mut app, 3.25);
        assert!((shown_alpha(&app, notice) - ink.alpha() / 2.).abs() < 1e-5);
        assert_eq!(raised_of(&app, notice), expected);
        run(&mut app, 0.25);
        assert_eq!(visibility(&app, notice), Visibility::Hidden);
        write(&mut app, notice, "Ready again");
        app.update();
        assert_eq!(visibility(&app, notice), Visibility::Inherited);
        assert_eq!(raised_of(&app, notice), expected);
        let (app, notice) = app_with_style("Ready", font, ink, Some(style(0.)));
        assert_eq!(raised_of(&app, notice).border, None);
    }

    const FRAME: Duration = Duration::from_millis(250);

    fn app_with(text: &str) -> (App, Entity) {
        app_with_style(
            text,
            TextFont::default(),
            Color::srgba(1.0, 1.0, 1.0, 0.8),
            None,
        )
    }

    fn app_with_style(
        text: &str,
        font: TextFont,
        color: Color,
        style: Option<NoticeStyle>,
    ) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, HudPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        if let Some(style) = style {
            app.insert_resource(style);
        }
        let notice = app
            .world_mut()
            .spawn((Notice::default(), Text::new(text), font, TextColor(color)))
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

    fn assert_styled_notice_fade(
        mut app: App,
        notice: Entity,
        expected_font: TextFont,
        expected_ink: Color,
    ) {
        let assert_look = |app: &App, factor: f32| {
            let font = app.world().get::<TextFont>(notice).unwrap();
            let ink = app.world().get::<TextColor>(notice).unwrap().0;
            assert_eq!(font.font, expected_font.font);
            assert_eq!(font.font_size, expected_font.font_size);
            assert_eq!(ink.with_alpha(1.0), expected_ink.with_alpha(1.0));
            assert!((ink.alpha() - expected_ink.alpha() * factor).abs() < 1e-5);
        };
        assert_look(&app, 1.0);
        run(&mut app, 3.25);
        assert_look(&app, 0.5);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        write(&mut app, notice, "Ready again");
        app.update();
        assert_look(&app, 1.0);
    }

    fn caller_look() -> (TextFont, Color) {
        let font = bevy::asset::uuid_handle!("00000000-0000-0000-0000-000000000001");
        (
            TextFont::from_font_size(FontSize::Px(19.0)).with_font(font),
            Color::srgba(0.2, 0.5, 0.9, 0.8),
        )
    }

    #[test]
    fn notice_style_default_preserves_caller_text() {
        let (font, ink) = caller_look();
        let (app, notice) = app_with_style("Ready", font.clone(), ink, None);
        assert_styled_notice_fade(app, notice, font, ink);
    }

    #[test]
    fn notice_style_overrides_text_before_fade() {
        let (caller_font, caller_ink) = caller_look();
        let font = bevy::asset::uuid_handle!("00000000-0000-0000-0000-000000000002");
        let ink = Color::srgba(0.9, 0.7, 0.2, 0.6);
        let style = NoticeStyle {
            font: Some(font.clone()),
            font_size: Some(23.0),
            text: Some(ink),
            ..default()
        };
        let (app, notice) = app_with_style("Ready", caller_font, caller_ink, Some(style));
        assert_styled_notice_fade(
            app,
            notice,
            TextFont::from_font_size(FontSize::Px(23.0)).with_font(font),
            ink,
        );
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
