//! The Bevy side of [`Notice`]: shown when its text is written, then faded.

use std::time::Duration;

use bevy::camera::visibility::VisibilitySystems;
use bevy::curve::CubicSegment;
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

/// Optional notice styling. Font and text overrides apply when the notice is
/// added. Chrome updates on existing notices and restores the caller's values
/// as each override is removed.
///
/// When bridging a reduced-motion preference, compare it with `motion.reduce`
/// before assigning. Writing the same value every frame marks `NoticeStyle`
/// changed and clones gradients and shadows for every live notice.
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
    pub motion: NoticeMotion,
}

/// A real-time slide from the right when a notice begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoticeMotion {
    pub duration: Duration,
    pub slide_px: f32,
    pub ease: [Vec2; 2],
    pub reduce: bool,
}

impl Default for NoticeMotion {
    fn default() -> Self {
        Self {
            duration: Duration::ZERO,
            slide_px: 0.0,
            ease: [Vec2::ZERO, Vec2::ONE],
            reduce: false,
        }
    }
}

/// Order systems that set the reduced motion preference before this in Update.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum NoticeSystems {
    Motion,
}

#[derive(Component)]
struct Tween {
    start: f32,
    rest: Val,
    since: Duration,
    duration: Duration,
    ease: CubicSegment<Vec2>,
}

impl Tween {
    fn offset(&self, now: Duration) -> Option<f32> {
        let elapsed = now.saturating_sub(self.since);
        (elapsed < self.duration).then(|| {
            let progress = elapsed.as_secs_f32() / self.duration.as_secs_f32();
            self.start * (1.0 - self.ease.ease(progress))
        })
    }

    fn translation(&self, offset: f32) -> Val {
        match self.rest {
            Val::Px(rest) => px(rest + offset),
            _ => px(offset),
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
    app.add_systems(Update, sample_slide.in_set(NoticeSystems::Motion))
        .add_systems(
            PostUpdate,
            (prepare_notices, paint_chrome, restart, run_down)
                .chain()
                .in_set(HudSystems::Notices)
                .before(UiSystems::Prepare)
                .before(VisibilitySystems::VisibilityPropagate),
        );
}

fn prepare_notices(
    mut commands: Commands,
    style: Res<NoticeStyle>,
    mut notices: Query<(Entity, &mut TextFont, &mut TextColor), Added<Notice>>,
) {
    for (entity, mut font, mut color) in &mut notices {
        if let Some(handle) = &style.font {
            font.font = FontSource::Handle(handle.clone());
        }
        if let Some(size) = style.font_size {
            font.font_size = FontSize::Px(size);
        }
        if let Some(ink) = style.text {
            color.set_if_neq(TextColor(ink));
        }
        commands.entity(entity).insert(NoticeState {
            full: color.0.alpha(),
            left: 0.0,
        });
    }
}

/// A missing field is unowned. A saved `None` means the component was absent.
#[derive(Component, Default, PartialEq)]
struct ChromeBase {
    shadow: Option<Option<BoxShadow>>,
    fill: Option<Option<BackgroundGradient>>,
    bevel: Option<Option<BorderGradient>>,
    radius: Option<BorderRadius>,
    border: Option<UiRect>,
}

#[derive(bevy::ecs::query::QueryData)]
#[query_data(mutable)]
struct NoticeChrome {
    entity: Entity,
    node: &'static mut Node,
    shadow: Option<&'static BoxShadow>,
    fill: Option<&'static BackgroundGradient>,
    bevel: Option<&'static BorderGradient>,
    base: Option<&'static mut ChromeBase>,
}

fn paint_chrome(
    mut commands: Commands,
    style: Res<NoticeStyle>,
    mut notices: Query<NoticeChrome, With<Notice>>,
    added: Query<Entity, Added<Notice>>,
) {
    if style.is_changed() {
        for notice in &mut notices {
            notice.paint(&mut commands, &style);
        }
    } else {
        let mut new_notices = notices.iter_many_mut(&added);
        while let Some(notice) = new_notices.fetch_next() {
            if let Ok(notice) = notice {
                notice.paint(&mut commands, &style);
            }
        }
    }
}

impl NoticeChromeItem<'_, '_> {
    fn paint(mut self, commands: &mut Commands, style: &NoticeStyle) {
        let mut new_base = ChromeBase::default();
        let base = self.base.as_deref_mut().unwrap_or(&mut new_base);
        let mut entity = commands.entity(self.entity);
        paint_override(
            &mut entity,
            self.shadow,
            &mut base.shadow,
            (!style.shadows.is_empty()).then(|| BoxShadow(style.shadows.clone())),
        );
        paint_override(
            &mut entity,
            self.fill,
            &mut base.fill,
            style
                .fill
                .as_ref()
                .map(|fill| BackgroundGradient(vec![fill.clone()])),
        );
        let radius = if let Some(radius) = style.radius {
            base.radius.get_or_insert(self.node.border_radius);
            Some(BorderRadius::all(radius))
        } else {
            base.radius.take()
        };
        if let Some(radius) = radius
            && self.node.border_radius != radius
        {
            self.node.border_radius = radius;
        }
        let border = if style.border_px > 0.0 {
            base.border.get_or_insert(self.node.border);
            Some(UiRect::all(px(style.border_px)))
        } else {
            base.border.take()
        };
        if let Some(border) = border
            && self.node.border != border
        {
            self.node.border = border;
        }
        paint_override(
            &mut entity,
            self.bevel,
            &mut base.bevel,
            style
                .border
                .as_ref()
                .filter(|_| style.border_px >= 1.0)
                .map(|gradient| BorderGradient(vec![gradient.clone()])),
        );
        if let Some(base) = self.base {
            if *base == ChromeBase::default() {
                entity.remove::<ChromeBase>();
            }
        } else if new_base != ChromeBase::default() {
            entity.insert(new_base);
        }
    }
}

fn paint_override<T: Component + Clone + PartialEq>(
    entity: &mut EntityCommands,
    current: Option<&T>,
    base: &mut Option<Option<T>>,
    next: Option<T>,
) {
    let value = if let Some(next) = next {
        base.get_or_insert_with(|| current.cloned());
        Some(next)
    } else if let Some(original) = base.take() {
        original
    } else {
        return;
    };
    if current != value.as_ref() {
        if let Some(value) = value {
            entity.insert(value);
        } else {
            entity.remove::<T>();
        }
    }
}

/// The alpha is `run_down`'s, which runs next: full, as the whole time is left.
type RestartNotice = (
    Entity,
    &'static Notice,
    &'static Text,
    &'static mut NoticeState,
    &'static mut Visibility,
    &'static mut UiTransform,
    Option<&'static Tween>,
);

fn restart(
    mut notices: Query<RestartNotice, Changed<Text>>,
    time: Res<Time<Real>>,
    style: Res<NoticeStyle>,
    mut commands: Commands,
) {
    let motion = style.motion;
    let now = time.elapsed();
    for (entity, notice, text, mut state, mut visibility, mut transform, current) in &mut notices {
        if text.is_empty() {
            state.left = 0.0;
            visibility.set_if_neq(Visibility::Hidden);
        } else {
            state.left = (notice.hold + notice.fade).as_secs_f32();
            visibility.set_if_neq(Visibility::Inherited);
        }
        if text.is_empty() || motion.reduce || motion.duration.is_zero() || motion.slide_px == 0.0 {
            if let Some(tween) = current {
                transform.translation.x = tween.rest;
                commands.entity(entity).remove::<Tween>();
            }
            continue;
        }
        let tween = Tween {
            start: current
                .and_then(|tween| tween.offset(now))
                .unwrap_or(motion.slide_px),
            rest: current.map_or(transform.translation.x, |tween| tween.rest),
            since: now,
            duration: motion.duration,
            ease: CubicSegment::new_bezier_easing(motion.ease[0], motion.ease[1]),
        };
        transform.translation.x = tween.translation(tween.start);
        commands.entity(entity).insert(tween);
    }
}

fn sample_slide(
    mut notices: Query<(Entity, &Tween, &Visibility, &mut UiTransform), With<Notice>>,
    time: Res<Time<Real>>,
    style: Res<NoticeStyle>,
    mut commands: Commands,
) {
    for (entity, tween, visibility, mut transform) in &mut notices {
        if !style.motion.reduce
            && !style.motion.duration.is_zero()
            && *visibility != Visibility::Hidden
            && let Some(offset) = tween.offset(time.elapsed())
        {
            let x = tween.translation(offset);
            if transform.translation.x != x {
                transform.translation.x = x;
            }
        } else {
            transform.translation.x = tween.rest;
            commands.entity(entity).remove::<Tween>();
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

    #[derive(Clone, Debug, Default, PartialEq)]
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
    fn elevation_review_notice_swaps_and_restores_live_chrome() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, HudPlugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        let gradient = Gradient::Linear(LinearGradient::to_bottom(vec![
            ColorStop::percent(Color::BLACK, 0.),
            ColorStop::percent(Color::WHITE, 100.),
        ]));
        let original = Node {
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::all(px(3)),
            ..default()
        };
        let notice = app
            .world_mut()
            .spawn((
                Notice::default(),
                Text::new("Ready"),
                original.clone(),
                BoxShadow(vec![ShadowStyle::default()]),
                BackgroundGradient(vec![gradient.clone()]),
                BorderGradient(vec![gradient.clone()]),
            ))
            .id();
        app.update();
        let caller = raised_of(&app, notice);
        let override_fill = Gradient::Linear(LinearGradient::to_bottom(vec![
            ColorStop::percent(Color::WHITE, 0.),
            ColorStop::percent(Color::BLACK, 100.),
        ]));
        let override_shadows = vec![ShadowStyle {
            y_offset: px(7),
            ..default()
        }];
        app.insert_resource(NoticeStyle {
            shadows: override_shadows.clone(),
            fill: Some(override_fill.clone()),
            border: Some(override_fill.clone()),
            radius: Some(px(9)),
            border_px: 4.,
            ..default()
        });
        app.update();
        assert_eq!(
            raised_of(&app, notice),
            RaisedNodes {
                shadows: override_shadows,
                fill: Some(override_fill.clone()),
                border: Some(override_fill),
                radius: BorderRadius::all(px(9)),
            },
        );
        assert_eq!(
            app.world().get::<Node>(notice).unwrap().border,
            UiRect::all(px(4))
        );
        app.insert_resource(NoticeStyle {
            radius: Some(px(11)),
            ..default()
        });
        app.update();
        assert_eq!(
            raised_of(&app, notice),
            RaisedNodes {
                radius: BorderRadius::all(px(11)),
                ..caller.clone()
            }
        );
        app.insert_resource(NoticeStyle::default());
        write(&mut app, notice, "Ready again");
        app.update();
        assert_eq!(app.world().get::<Node>(notice), Some(&original));
        assert_eq!(raised_of(&app, notice), caller);
        assert_eq!(visibility(&app, notice), Visibility::Inherited);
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

    fn motion_fixture(reduce: bool) -> (App, Entity) {
        let (font, ink) = caller_look();
        app_with_style(
            "",
            font,
            ink,
            Some(NoticeStyle {
                motion: NoticeMotion {
                    duration: Duration::from_millis(240),
                    slide_px: 48.,
                    ease: [Vec2::new(0.2, 0.7), Vec2::new(0.3, 1.)],
                    reduce,
                },
                ..default()
            }),
        )
    }

    fn step(app: &mut App, times: usize) {
        let delta = Duration::from_millis(40);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(delta));
        for _ in 0..times {
            app.update();
            assert_eq!(app.world().resource::<Time<Real>>().delta(), delta);
        }
    }

    fn transform(app: &App, entity: Entity) -> UiTransform {
        *app.world().get::<UiTransform>(entity).unwrap()
    }

    #[test]
    fn motion_default_is_instant_and_still() {
        let motion = NoticeMotion::default();
        assert_eq!(motion.duration, Duration::ZERO);
        assert_eq!(motion.slide_px, 0.);
        assert_eq!(motion.ease, [Vec2::ZERO, Vec2::ONE]);
        let (mut app, entity) = app_with("Ready");
        assert_eq!(transform(&app, entity), UiTransform::IDENTITY);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            300,
        )));
        app.update();
        assert_eq!(transform(&app, entity), UiTransform::IDENTITY);
        assert!(app.world().get::<Tween>(entity).is_none());
    }

    #[test]
    fn notice_motion_slides_in_from_the_right() {
        let (mut app, entity) = motion_fixture(false);
        let (font, ink) = caller_look();
        let (mut stock, control) = app_with_style("", font, ink, None);
        write(&mut app, entity, "Ready");
        write(&mut stock, control, "Ready");
        step(&mut app, 1);
        assert_eq!(transform(&app, entity).translation.x, px(48));
        step(&mut app, 3);
        let Val::Px(x) = transform(&app, entity).translation.x else {
            panic!("expected pixels")
        };
        assert!(x > 0. && x < 24.);
        step(&mut app, 3);
        assert_eq!(transform(&app, entity), UiTransform::IDENTITY);
        assert!(app.world().get::<Tween>(entity).is_none());
        step(&mut stock, 7);
        for _ in 0..85 {
            assert_eq!(shown_alpha(&app, entity), shown_alpha(&stock, control));
            assert_eq!(visibility(&app, entity), visibility(&stock, control));
            step(&mut app, 1);
            step(&mut stock, 1);
        }
        let (mut app, entity) = motion_fixture(true);
        write(&mut app, entity, "Ready");
        step(&mut app, 1);
        assert_eq!(transform(&app, entity), UiTransform::IDENTITY);
    }

    #[test]
    fn reduce_motion_finishes_a_tween_in_progress() {
        let (mut app, entity) = motion_fixture(false);
        write(&mut app, entity, "Ready");
        step(&mut app, 4);
        assert_ne!(transform(&app, entity), UiTransform::IDENTITY);
        app.world_mut().resource_mut::<NoticeStyle>().motion.reduce = true;
        step(&mut app, 1);
        assert_eq!(transform(&app, entity), UiTransform::IDENTITY);
        assert!(app.world().get::<Tween>(entity).is_none());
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
