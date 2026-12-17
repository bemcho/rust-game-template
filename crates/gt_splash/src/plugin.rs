use std::time::Duration;

use bevy::asset::{AssetLoadFailedEvent, LoadState};
use bevy::ecs::{message::MessageUpdateSystems, query::QueryData};
use bevy::input::{keyboard::KeyboardInput, mouse::MouseButtonInput};
use bevy::prelude::*;
use bevy::time::TimeSystems;
use bevy::ui::UiSystems;
use bevy::window::PrimaryWindow;

use crate::timing::{Clock, Frame, cover_size};

/// Shows each [`Splash`] until the game inserts [`SplashReady`] and the hold ends or is skipped.
pub struct SplashPlugin;

/// A full-window picture. Children draw over it. The root and descendants fade
/// their ImageNode tint, TextColor, BackgroundColor and every BackgroundGradient stop.
#[derive(Component)]
#[require(Playback)]
pub struct Splash {
    pub picture: Handle<Image>,
    /// Behind the picture, and shown alone while it loads or if it fails.
    pub background: Color,
    /// Real time from the first update with a loaded picture.
    pub hold: Duration,
    /// Real time from the end of the wait to despawn.
    pub fade: Duration,
}

/// Insert on a splash when the scene behind it can be shown.
#[derive(Component)]
pub struct SplashReady;

/// Sent once when the plugin despawns a splash. Game-initiated removal is silent.
#[derive(Message)]
pub struct SplashClosed {
    /// Real time from the first update through removal, including loading and fade.
    pub visible: Duration,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SplashSystems {
    /// Reads presses in First. Order input filters after this set.
    Skip,
    /// Updates the splash in PostUpdate before UI layout.
    Advance,
}

#[derive(Component, Default)]
struct Playback(Clock);

#[derive(Component)]
struct Picture;

impl Plugin for SplashPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SplashClosed>()
            .add_systems(
                First,
                skip.in_set(SplashSystems::Skip)
                    .after(MessageUpdateSystems)
                    .after(TimeSystems),
            )
            .add_systems(
                PostUpdate,
                (prepare, resize, advance)
                    .chain()
                    .in_set(SplashSystems::Advance)
                    .before(UiSystems::Prepare)
                    .before(UiSystems::Stack)
                    .before(UiSystems::Layout),
            );
    }
}

fn skip(
    time: Res<Time<Real>>,
    mut keys: MessageReader<KeyboardInput>,
    mut buttons: MessageReader<MouseButtonInput>,
    mut splashes: Query<&mut Playback, With<Splash>>,
) {
    let key = keys.read().any(|key| key.state.is_pressed() && !key.repeat);
    let click = buttons.read().any(|button| button.state.is_pressed());
    // Drain both local cursors even when several presses arrived together.
    keys.clear();
    buttons.clear();
    if key || click {
        for mut playback in &mut splashes {
            playback.0.skip(time.elapsed());
        }
    }
}

fn prepare(
    mut commands: Commands,
    time: Res<Time<Real>>,
    images: Res<Assets<Image>>,
    server: Option<Res<AssetServer>>,
    mut failures: MessageReader<AssetLoadFailedEvent<Image>>,
    mut splashes: Query<(Entity, Ref<Splash>, Has<SplashReady>, &mut Playback)>,
) {
    let now = time.elapsed();
    let failed: Vec<_> = failures.read().collect();
    for (root, splash, ready, mut playback) in &mut splashes {
        if splash.is_added() {
            commands.entity(root).insert((
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    height: percent(100),
                    overflow: Overflow::clip(),
                    ..default()
                },
                BackgroundColor(splash.background),
            ));
        }
        let clock = &mut playback.0;
        if ready {
            clock.ready(now);
        }
        if !clock.loading() {
            continue;
        }
        let id = splash.picture.id();
        if clock.timeout().is_some_and(|end| now > end) {
            continue;
        }
        if images.contains(id) {
            clock.loaded(now);
            let picture = commands
                .spawn((
                    Picture,
                    ImageNode::new(splash.picture.clone()),
                    Node {
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                ))
                .id();
            commands.entity(root).insert_child(0, picture);
            continue;
        }
        // The splash may have been spawned after the failure message expired.
        let error = failed
            .iter()
            .find(|event| event.id == id)
            .map(|event| event.error.to_string())
            .or_else(|| match server.as_ref()?.get_load_state(id)? {
                LoadState::Failed(error) => Some(error.to_string()),
                _ => None,
            });
        if let Some(error) = error
            && clock.fail(now)
        {
            warn!(
                "Splash picture {:?} failed to load: {error}",
                splash.picture
            );
        }
    }
}

fn resize(
    windows: Query<&Window, With<PrimaryWindow>>,
    scale: Res<UiScale>,
    images: Res<Assets<Image>>,
    mut pictures: Query<(&ImageNode, &mut Node), With<Picture>>,
) {
    if pictures.is_empty() {
        return;
    }
    let Ok(window) = windows.single() else {
        warn_once!("A splash needs one primary window to size its picture");
        return;
    };
    let size = window.size() / scale.0;
    for (picture, mut node) in &mut pictures {
        let Some(image) = images.get(&picture.image) else {
            warn_once!("A loaded splash image disappeared: {:?}", picture.image);
            continue;
        };
        let (width, height) = cover_size(image.size_f32().into(), size.into());
        node.width = px(width);
        node.height = px(height);
        node.left = px((size.x - width) * 0.5);
        node.top = px((size.y - height) * 0.5);
    }
}

fn advance(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut splashes: Query<(Entity, &Splash, &mut Playback)>,
    children: Query<&Children>,
    mut colors: Query<Colors>,
) {
    let now = time.elapsed();
    for (root, splash, mut playback) in &mut splashes {
        let clock = &mut playback.0;

        if clock.loading() && clock.timeout().is_some_and(|end| now >= end) {
            warn!(
                "Splash picture {:?} still loading one second after ready",
                splash.picture.id()
            );
        }
        match clock.advance(now, splash.hold, splash.fade) {
            Frame::Waiting => {}
            Frame::Fade(alpha) => {
                let tree = std::iter::once(root).chain(children.iter_descendants::<Children>(root));
                let mut nodes = colors.iter_many_mut(tree).matched();
                while let Some(mut node) = nodes.fetch_next() {
                    node.fade(&mut commands, alpha);
                }
            }
            Frame::Close(visible) => commands.queue(move |world: &mut World| {
                if let Ok(entity) = world.get_entity_mut(root) {
                    entity.despawn();
                    world.write_message(SplashClosed { visible });
                }
            }),
        }
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct Colors {
    entity: Entity,
    image: Option<&'static mut ImageNode>,
    text: Option<&'static mut TextColor>,
    background: Option<&'static mut BackgroundColor>,
    gradient: Option<&'static mut BackgroundGradient>,
    original: Option<&'static Original>,
}

#[derive(Component)]
struct Original {
    image: Option<f32>,
    text: Option<f32>,
    background: Option<f32>,
    gradient: Option<BackgroundGradient>,
}

impl ColorsItem<'_, '_> {
    fn fade(&mut self, commands: &mut Commands, alpha: f32) {
        if let Some(original) = self.original {
            self.apply(original, alpha);
        } else {
            let original = Original {
                image: self.image.as_ref().map(|img| img.color.alpha()),
                text: self.text.as_ref().map(|text| text.0.alpha()),
                background: self.background.as_ref().map(|bg| bg.0.alpha()),
                gradient: self.gradient.as_deref().cloned(),
            };
            self.apply(&original, alpha);
            commands.entity(self.entity).try_insert(original);
        }
    }

    fn apply(&mut self, base: &Original, alpha: f32) {
        if let (Some(img), Some(a)) = (&mut self.image, base.image) {
            img.color.set_alpha(a * alpha);
        }
        if let (Some(text), Some(a)) = (&mut self.text, base.text) {
            text.0.set_alpha(a * alpha);
        }
        if let (Some(bg), Some(a)) = (&mut self.background, base.background) {
            bg.0.set_alpha(a * alpha);
        }
        if let (Some(gradient), Some(original)) = (&mut self.gradient, &base.gradient) {
            gradient.0.clone_from(&original.0);
            for layer in &mut gradient.0 {
                match layer {
                    Gradient::Linear(line) => fade_stops(&mut line.stops, alpha),
                    Gradient::Radial(circle) => fade_stops(&mut circle.stops, alpha),
                    Gradient::Conic(cone) => {
                        for stop in &mut cone.stops {
                            stop.color.set_alpha(stop.color.alpha() * alpha);
                        }
                    }
                }
            }
        }
    }
}

fn fade_stops(stops: &mut [ColorStop], alpha: f32) {
    for stop in stops {
        stop.color.set_alpha(stop.color.alpha() * alpha);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::AssetLoadError;
    use bevy::input::{ButtonState, keyboard::Key};
    use bevy::time::TimeUpdateStrategy;
    use bevy::window::WindowResolution;

    #[derive(Resource, Default)]
    struct Closed(Vec<Duration>);

    struct Scene {
        app: App,
        root: Entity,
        window: Entity,
        image: Handle<Image>,
    }

    impl Scene {
        fn loading(hold: u64, fade: u64) -> Self {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins)
                .init_resource::<Assets<Image>>()
                .init_resource::<UiScale>()
                .init_resource::<Closed>()
                .add_message::<KeyboardInput>()
                .add_message::<MouseButtonInput>()
                .add_message::<AssetLoadFailedEvent<Image>>()
                .add_plugins(SplashPlugin)
                .add_systems(
                    Last,
                    |mut closed: ResMut<Closed>, mut events: MessageReader<SplashClosed>| {
                        closed.0.extend(events.read().map(|event| event.visible));
                    },
                );
            let world = app.world_mut();
            let window = world
                .spawn((
                    Window {
                        resolution: WindowResolution::new(1920, 1080)
                            .with_scale_factor_override(2.),
                        ..default()
                    },
                    PrimaryWindow,
                ))
                .id();
            let image = world.resource::<Assets<Image>>().reserve_handle();
            let root = world
                .spawn(Splash {
                    picture: image.clone(),
                    background: Color::WHITE.with_alpha(0.8),
                    hold: Duration::from_millis(hold),
                    fade: Duration::from_millis(fade),
                })
                .id();
            Self {
                app,
                root,
                window,
                image,
            }
        }

        fn loaded(hold: u64, fade: u64) -> Self {
            let mut scene = Self::loading(hold, fade);
            scene.load();
            scene
        }

        fn load(&mut self) {
            self.app
                .world_mut()
                .resource_mut::<Assets<Image>>()
                .insert(self.image.id(), Image::default())
                .unwrap();
        }

        fn ready(&mut self) {
            self.app
                .world_mut()
                .entity_mut(self.root)
                .insert(SplashReady);
        }

        fn step(&mut self, millis: u64) {
            self.app
                .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                    millis,
                )));
            self.app.update();
        }

        fn closed(&self) -> &[Duration] {
            &self.app.world().resource::<Closed>().0
        }

        fn get<T: Component>(&self, id: Entity) -> &T {
            self.app.world().get::<T>(id).unwrap()
        }

        fn picture(&self) -> Entity {
            self.get::<Children>(self.root)[0]
        }

        fn alpha(&self) -> f32 {
            self.get::<ImageNode>(self.picture()).color.alpha()
        }

        fn key(&self, state: ButtonState) -> KeyboardInput {
            KeyboardInput {
                key_code: KeyCode::Escape,
                logical_key: Key::Escape,
                text: None,
                state,
                repeat: false,
                window: self.window,
            }
        }

        fn mouse(&self, state: ButtonState) -> MouseButtonInput {
            MouseButtonInput {
                button: MouseButton::Right,
                state,
                window: self.window,
            }
        }
    }

    #[test]
    fn it_stays_for_the_hold_after_the_picture_loaded() {
        let mut s = Scene::loaded(2600, 400);
        s.ready();
        s.step(0);
        s.step(2500);
        assert_eq!(s.alpha(), 1.);
        s.step(300);
        assert!((s.alpha() - 0.5).abs() < 0.001);
        s.step(300);
        assert!(s.app.world().get_entity(s.root).is_err());
        s.step(100);
        assert_eq!(s.closed(), &[Duration::from_millis(3100)]);
    }

    #[test]
    fn a_picture_arriving_within_a_second_gets_its_whole_hold() {
        let mut s = Scene::loading(2600, 0);
        s.ready();
        s.step(0);
        assert_eq!(s.get::<BackgroundColor>(s.root).0.alpha(), 0.8);
        s.load();
        s.step(900);
        s.step(2599);
        assert_eq!(s.alpha(), 1.);
        s.step(1);
        assert_eq!(s.closed(), &[Duration::from_millis(3500)]);
    }

    #[test]
    fn it_waits_for_ready_after_the_hold() {
        let mut s = Scene::loaded(2600, 400);
        s.step(0);
        s.step(5000);
        assert_eq!(s.alpha(), 1.);
        s.ready();
        s.step(0);
        s.step(200);
        assert_eq!(s.alpha(), 0.5);
        s.step(200);
        assert_eq!(s.closed(), &[Duration::from_millis(5400)]);
    }

    #[test]
    fn a_press_skips_once_ready() {
        use ButtonState::{Pressed, Released};
        let presses: [fn(&mut Scene); 2] = [
            |s: &mut Scene| {
                let key = s.key(Pressed);
                s.app.world_mut().write_message(key);
            },
            |s: &mut Scene| {
                let mouse = s.mouse(Pressed);
                s.app.world_mut().write_message(mouse);
            },
        ];
        for press in presses {
            for before_ready in [true, false] {
                let mut s = Scene::loaded(5000, 400);
                s.step(0);
                if !before_ready {
                    s.ready();
                }
                press(&mut s);
                s.step(100);
                if before_ready {
                    s.step(500);
                    assert_eq!(s.alpha(), 1.);
                    s.ready();
                    s.step(0);
                }
                press(&mut s);
                s.step(200);
                assert_eq!(s.alpha(), 0.5);
                s.step(200);
                assert_eq!(
                    s.closed(),
                    &[Duration::from_millis(if before_ready { 1000 } else { 500 })]
                );
            }
        }
        let mut s = Scene::loaded(5000, 0);
        s.ready();
        let repeat = KeyboardInput {
            repeat: true,
            ..s.key(Pressed)
        };
        let key = s.key(Released);
        let mouse = s.mouse(Released);
        s.app.world_mut().write_message(repeat);
        s.app.world_mut().write_message(key);
        s.app.world_mut().write_message(mouse);
        s.step(0);
        assert_eq!(s.alpha(), 1.);
    }

    #[test]
    fn a_game_filter_can_take_the_press_after_skip() {
        fn filter(mut keys: ResMut<Messages<KeyboardInput>>) {
            assert_eq!(keys.len(), 1);
            keys.clear();
        }
        let mut s = Scene::loaded(5000, 0);
        s.app.add_systems(First, filter.after(SplashSystems::Skip));
        s.ready();
        let press = s.key(ButtonState::Pressed);
        s.app.world_mut().write_message(press);
        s.step(0);
        assert_eq!(s.closed(), &[Duration::ZERO]);
    }

    #[test]
    fn a_failed_picture_never_blocks() {
        let mut s = Scene::loading(5000, 0);
        let path = bevy::asset::AssetPath::from("missing.png");
        s.app
            .world_mut()
            .write_message(AssetLoadFailedEvent::<Image> {
                id: s.image.id(),
                path: path.clone(),
                error: AssetLoadError::EmptyPath(path),
            });
        s.step(0);
        s.step(200);
        s.ready();
        s.step(0);
        assert_eq!(s.closed(), &[Duration::from_millis(200)]);

        let mut s = Scene::loading(5000, 0);
        s.step(0);
        s.step(3000);
        s.ready();
        s.step(0);
        s.step(999);
        assert!(s.closed().is_empty());
        s.step(1);
        assert_eq!(s.closed(), &[Duration::from_millis(4000)]);
    }

    #[test]
    fn children_fade_with_the_picture() {
        let mut s = Scene::loaded(0, 400);
        let half = Color::WHITE.with_alpha(0.5);
        let child = s
            .app
            .world_mut()
            .spawn((
                ChildOf(s.root),
                BackgroundColor(half),
                BackgroundGradient::from(LinearGradient::to_top(vec![
                    ColorStop::new(half, percent(0)),
                    ColorStop::new(Color::WHITE, percent(100)),
                ])),
            ))
            .id();
        let text = s
            .app
            .world_mut()
            .spawn((ChildOf(child), TextColor(half)))
            .id();
        s.ready();
        s.step(0);
        s.step(100);
        s.step(100);
        assert_eq!(s.alpha(), 0.5);
        assert_eq!(s.get::<BackgroundColor>(s.root).0.alpha(), 0.4);
        assert_eq!(s.get::<TextColor>(text).0.alpha(), 0.25);
        assert_eq!(s.get::<BackgroundColor>(child).0.alpha(), 0.25);
        let Gradient::Linear(line) = &s.get::<BackgroundGradient>(child).0[0] else {
            panic!()
        };
        assert_eq!(line.stops[0].color.alpha(), 0.25);
        assert_eq!(line.stops[1].color.alpha(), 0.5);
        s.step(200);
        assert!(s.app.world().get_entity(text).is_err());
    }

    #[test]
    fn no_fade_closes_in_the_same_update() {
        let mut s = Scene::loaded(0, 0);
        s.ready();
        s.step(0);
        assert!(s.app.world().get_entity(s.root).is_err());
        assert_eq!(s.closed(), &[Duration::ZERO]);
    }

    #[test]
    fn the_picture_fills_the_window_after_a_resize() {
        let mut s = Scene::loaded(5000, 0);
        fn at_layout(
            pictures: Query<&Node, With<Picture>>,
            windows: Query<&Window, With<PrimaryWindow>>,
        ) {
            let node = pictures.single().unwrap();
            let size = windows.single().unwrap().size() / 1.5;
            assert_eq!(node.width, px(size.max_element()));
        }
        s.app
            .insert_resource(UiScale(1.5))
            .add_systems(PostUpdate, at_layout.in_set(UiSystems::Layout));
        s.step(0);
        assert_eq!(s.get::<Node>(s.root).overflow, Overflow::clip());
        let pic = s.picture();
        let node = s.get::<Node>(pic);
        assert_eq!(node.position_type, PositionType::Absolute);
        assert_eq!(
            (node.width, node.height, node.left, node.top),
            (px(640), px(640), px(0), px(-140))
        );
        s.app
            .world_mut()
            .get_mut::<Window>(s.window)
            .unwrap()
            .resolution
            .set_physical_resolution(900, 1500);
        s.step(16);
        let node = s.get::<Node>(pic);
        assert_eq!(
            (node.width, node.height, node.left, node.top),
            (px(500), px(500), px(-100), px(0))
        );
    }

    #[test]
    fn a_splash_the_game_removes_sends_nothing() {
        let mut s = Scene::loaded(0, 400);
        s.app
            .world_mut()
            .entity_mut(s.root)
            .insert(GlobalZIndex(123));
        s.ready();
        s.step(0);
        assert_eq!(s.get::<GlobalZIndex>(s.root).0, 123);
        s.app.world_mut().despawn(s.root);
        s.step(500);
        assert!(s.closed().is_empty());
    }
}
