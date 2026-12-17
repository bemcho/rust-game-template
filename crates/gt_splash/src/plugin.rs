use std::time::Duration;

use bevy::asset::{AssetLoadFailedEvent, LoadState};
use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::message::MessageUpdateSystems;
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
/// Each update multiplies current alphas by this frame's fade alpha divided by
/// the previous frame's (1 before fading). The factors multiply to the fade
/// curve. No colours are copied or restored, so game edits persist and anything
/// added mid-fade fades from its own alpha to zero over the remaining time.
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
    /// Updates the splash in PostUpdate before visibility propagation and UI layout.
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
            .configure_sets(
                PostUpdate,
                SplashSystems::Advance
                    .before(VisibilitySystems::VisibilityPropagate)
                    .before(UiSystems::Prepare)
                    .before(UiSystems::Stack)
                    .before(UiSystems::Layout),
            )
            .add_systems(
                PostUpdate,
                (prepare, resize, advance)
                    .chain()
                    .in_set(SplashSystems::Advance),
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
            commands.entity(root).try_insert((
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
            let picture = (
                Picture,
                Pickable::IGNORE,
                ZIndex(i32::MIN),
                ImageNode::new(splash.picture.clone()),
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
            );
            commands.queue(move |world: &mut World| {
                if let Ok(mut root) = world.get_entity_mut(root) {
                    let child = root.world_scope(|world| world.spawn(picture).id());
                    root.insert_child(0, child);
                }
            });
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
            Frame::Fade(factor) => {
                let tree = std::iter::once(root).chain(children.iter_descendants::<Children>(root));
                let mut nodes = colors.iter_many_mut(tree).matched();
                while let Some(node) = nodes.fetch_next() {
                    fade(node, factor);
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

type Colors = (
    Option<&'static mut ImageNode>,
    Option<&'static mut TextColor>,
    Option<&'static mut BackgroundColor>,
    Option<&'static mut BackgroundGradient>,
);

fn fade(
    (image, text, background, gradient): bevy::ecs::query::QueryItem<'_, '_, Colors>,
    factor: f32,
) {
    let dim = |color: &mut Color| color.set_alpha(color.alpha() * factor);
    if let Some(mut image) = image {
        dim(&mut image.color);
    }
    if let Some(mut text) = text {
        dim(&mut text.0);
    }
    if let Some(mut background) = background {
        dim(&mut background.0);
    }
    if let Some(mut gradient) = gradient {
        for layer in &mut gradient.0 {
            match layer {
                Gradient::Linear(line) => line.stops.iter_mut().for_each(|s| dim(&mut s.color)),
                Gradient::Radial(circle) => circle.stops.iter_mut().for_each(|s| dim(&mut s.color)),
                Gradient::Conic(cone) => cone.stops.iter_mut().for_each(|s| dim(&mut s.color)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::app::Plugins;
    use bevy::asset::AssetLoadError;
    use bevy::input::{ButtonState, keyboard::Key};
    use bevy::time::TimeUpdateStrategy;

    struct Scene {
        app: App,
        root: Entity,
        window: Entity,
        closed: Vec<Duration>,
    }

    impl Scene {
        fn loading(hold: u64, fade: u64) -> Self {
            Self::with_plugins(hold, fade, ())
        }

        fn with_plugins<M>(hold: u64, fade: u64, plugins: impl Plugins<M>) -> Self {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, WindowPlugin::default()))
                .add_plugins(plugins)
                .init_resource::<Assets<Image>>()
                .init_resource::<UiScale>()
                .add_message::<KeyboardInput>()
                .add_message::<MouseButtonInput>()
                .add_message::<AssetLoadFailedEvent<Image>>()
                .add_plugins(SplashPlugin);
            let world = app.world_mut();
            let window = world
                .query_filtered::<Entity, With<PrimaryWindow>>()
                .single(world)
                .unwrap();
            let image = world.resource::<Assets<Image>>().reserve_handle();
            let root = world
                .spawn(Splash {
                    picture: image,
                    background: Color::WHITE.with_alpha(0.8),
                    hold: Duration::from_millis(hold),
                    fade: Duration::from_millis(fade),
                })
                .id();
            Self {
                app,
                root,
                window,
                closed: Vec::new(),
            }
        }

        fn loaded(hold: u64, fade: u64) -> Self {
            let mut scene = Self::loading(hold, fade);
            scene.load();
            scene
        }

        fn load(&mut self) {
            let id = self.get::<Splash>(self.root).picture.id();
            let mut images = self.app.world_mut().resource_mut::<Assets<Image>>();
            images.insert(id, Image::default()).unwrap();
        }

        fn ready(&mut self) {
            self.app
                .world_mut()
                .entity_mut(self.root)
                .insert(SplashReady);
        }

        fn step(&mut self, millis: u64) {
            let delta = Duration::from_millis(millis);
            self.app
                .insert_resource(TimeUpdateStrategy::ManualDuration(delta));
            self.app.update();
            let mut events = self
                .app
                .world_mut()
                .resource_mut::<Messages<SplashClosed>>();
            self.closed
                .extend(events.drain().map(|event| event.visible));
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

        fn send_key(&mut self, state: ButtonState) {
            let key = self.key(state);
            self.app.world_mut().write_message(key);
        }

        fn mouse(&mut self, state: ButtonState) {
            self.app.world_mut().write_message(MouseButtonInput {
                button: MouseButton::Right,
                state,
                window: self.window,
            });
        }
    }

    #[test]
    fn it_stays_for_the_hold_after_the_picture_loaded() {
        let mut s = Scene::loading(2600, 400);
        s.ready();
        s.step(0);
        assert_eq!(s.get::<BackgroundColor>(s.root).0.alpha(), 0.8);
        s.load();
        s.step(900);
        s.step(2500);
        assert_eq!(s.alpha(), 1.);
        s.step(300);
        assert!((s.alpha() - 0.5).abs() < 0.001);
        s.step(300);
        assert!(s.app.world().get_entity(s.root).is_err());
        s.step(100);
        assert_eq!(s.closed, [Duration::from_millis(4000)]);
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
        assert_eq!(s.closed, [Duration::from_millis(5400)]);
    }

    #[test]
    fn a_press_skips_once_ready() {
        use ButtonState::{Pressed, Released};
        for press in [Scene::send_key, Scene::mouse] {
            let mut s = Scene::loaded(5000, 0);
            s.ready();
            s.step(0);
            assert_eq!(s.alpha(), 1.);
            press(&mut s, Pressed);
            s.step(100);
            assert_eq!(s.closed, [Duration::from_millis(100)]);

            for before_ready in [true, false] {
                let mut s = Scene::loaded(5000, 400);
                s.step(0);
                if !before_ready {
                    s.ready();
                }
                press(&mut s, Pressed);
                s.step(100);
                if before_ready {
                    s.step(500);
                    assert_eq!(s.alpha(), 1.);
                    s.ready();
                    s.step(0);
                }
                press(&mut s, Pressed);
                s.step(200);
                assert_eq!(s.alpha(), 0.5);
                s.step(200);
                assert_eq!(
                    s.closed,
                    [Duration::from_millis(if before_ready { 1000 } else { 500 })]
                );
            }
        }
        let mut s = Scene::loaded(5000, 0);
        s.ready();
        let repeat = KeyboardInput {
            repeat: true,
            ..s.key(Pressed)
        };
        s.app.world_mut().write_message(repeat);
        s.send_key(Released);
        s.mouse(Released);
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
        s.send_key(ButtonState::Pressed);
        s.step(0);
        assert_eq!(s.closed, [Duration::ZERO]);
    }

    #[test]
    fn a_failed_picture_never_blocks() {
        let mut s = Scene::loading(5000, 0);
        let path = bevy::asset::AssetPath::from("missing.png");
        let id = s.get::<Splash>(s.root).picture.id();
        s.app
            .world_mut()
            .write_message(AssetLoadFailedEvent::<Image> {
                id,
                path: path.clone(),
                error: AssetLoadError::EmptyPath(path),
            });
        s.step(0);
        s.step(200);
        s.ready();
        s.step(0);
        assert_eq!(s.closed, [Duration::from_millis(200)]);

        let mut s = Scene::loading(5000, 0);
        s.step(0);
        s.step(3000);
        s.ready();
        s.step(0);
        s.step(999);
        assert!(s.closed.is_empty());
        s.step(1);
        assert_eq!(s.closed, [Duration::from_millis(4000)]);
    }

    #[test]
    fn children_fade_with_the_picture() {
        let mut s = Scene::loaded(0, 400);
        let half = Color::WHITE.with_alpha(0.5);
        let gradient = |color: Color, alpha| {
            BackgroundGradient::from(LinearGradient::to_top(vec![
                color.with_alpha(alpha).into(),
                Color::WHITE.with_alpha(alpha).into(),
            ]))
        };
        let world = s.app.world_mut();
        let child = world.spawn((ChildOf(s.root), BackgroundColor(half))).id();
        world.entity_mut(s.root).insert(gradient(Color::WHITE, 0.5));
        let text = world.spawn((ChildOf(child), TextColor(half))).id();
        s.ready();
        s.step(0);
        s.step(100);
        s.step(100);
        assert_eq!(s.alpha(), 0.5);
        assert!((s.get::<BackgroundColor>(s.root).0.alpha() - 0.4).abs() < 0.0001);
        assert_eq!(s.get::<TextColor>(text).0.alpha(), 0.25);
        assert_eq!(s.get::<BackgroundColor>(child).0.alpha(), 0.25);
        assert_eq!(
            *s.get::<BackgroundGradient>(s.root),
            gradient(Color::WHITE, 0.25)
        );
        let world = s.app.world_mut();
        world
            .entity_mut(child)
            .insert(ImageNode::solid_color(Color::WHITE));
        world.entity_mut(s.root).insert(gradient(Color::BLACK, 1.));
        s.step(199);
        let alpha = s.get::<ImageNode>(child).color.alpha();
        assert!((alpha - 0.005).abs() < 0.0001);
        assert_eq!(
            *s.get::<BackgroundGradient>(s.root),
            gradient(Color::BLACK, alpha)
        );
        s.step(1);
        assert!(s.app.world().get_entity(text).is_err());
    }

    #[test]
    fn no_fade_closes_in_the_same_update() {
        let mut s = Scene::loaded(0, 0);
        s.ready();
        s.step(0);
        assert!(s.app.world().get_entity(s.root).is_err());
        assert_eq!(s.closed, [Duration::ZERO]);
    }

    #[test]
    fn the_picture_fills_the_window_after_a_resize() {
        use bevy::camera::{CameraPlugin, RenderTargetInfo};
        use bevy::ui::{ComputedStackIndex, UiPlugin};

        let mut s = Scene::with_plugins(
            5000,
            0,
            (
                bevy::input::InputPlugin,
                AssetPlugin::default(),
                bevy::image::ImagePlugin::default(),
                bevy::image::TextureAtlasPlugin,
                bevy::mesh::MeshPlugin,
                TransformPlugin,
                CameraPlugin,
                bevy::text::TextPlugin,
                UiPlugin,
                bevy::picking::DefaultPickingPlugins,
            ),
        );
        s.app.insert_resource(UiScale(1.5));
        let world = s.app.world_mut();
        let camera = world.spawn(Camera::default()).id();
        let child = world
            .spawn((ChildOf(s.root), Node::default(), ZIndex(-1)))
            .id();
        s.load();
        for size in [UVec2::new(1920, 1080), UVec2::new(900, 1500)] {
            let world = s.app.world_mut();
            let mut window = world.get_mut::<Window>(s.window).unwrap();
            window.resolution.set_scale_factor_override(Some(2.));
            window.resolution.set_physical_resolution(size.x, size.y);
            // Supply the target information normally filled in by the renderer.
            let target = RenderTargetInfo {
                physical_size: size,
                scale_factor: window.scale_factor(),
            };
            let mut camera = world.get_mut::<Camera>(camera).unwrap();
            camera.computed.target_info = Some(target);
            s.step(16);
            let pic = s.picture();
            assert_eq!(*s.get::<Pickable>(pic), Pickable::IGNORE);
            let size = size.as_vec2();
            assert!(s.get::<InheritedVisibility>(pic).get());
            assert_eq!(s.get::<ComputedNode>(s.root).size(), size);
            let clip = s.get::<CalculatedClip>(pic).rects().unwrap();
            assert_eq!(clip[0].rect.size(), size);
            let cover = Vec2::splat(size.max_element());
            assert_eq!(s.get::<ComputedNode>(pic).size(), cover);
            assert_eq!(s.get::<UiGlobalTransform>(pic).translation, size * 0.5);
            assert!(s.get::<ComputedStackIndex>(pic).0 < s.get::<ComputedStackIndex>(child).0);
        }
        // An unordered schedule could pass by chance on a particular executor.
        let graph = s.app.get_schedule(PostUpdate).unwrap().graph();
        let key = |set| graph.system_sets.get_key(set).unwrap().into();
        assert!(graph.dependency().graph().contains_edge(
            key(SplashSystems::Advance.intern()),
            key(VisibilitySystems::VisibilityPropagate.intern()),
        ));
    }

    #[test]
    fn a_splash_the_game_removes_sends_nothing() {
        fn remove_before_advance(s: &mut Scene) {
            let root = s.root;
            s.app.add_systems(
                PostUpdate,
                (move |mut commands: Commands| commands.entity(root).despawn())
                    .before_ignore_deferred(SplashSystems::Advance),
            );
            s.step(100);
            assert!(s.closed.is_empty());
            let world = s.app.world_mut();
            assert!(world.get_entity(root).is_err());
            assert!(world.query::<&Picture>().iter(world).next().is_none());
        }

        let mut attaching = Scene::loaded(0, 400);
        attaching.ready();
        remove_before_advance(&mut attaching);

        let mut fading = Scene::loaded(0, 400);
        fading.ready();
        fading.step(0);
        fading.step(200);
        assert_eq!(fading.alpha(), 0.5);
        remove_before_advance(&mut fading);

        let mut closing = Scene::loaded(0, 400);
        closing.ready();
        closing.step(0);
        let root = closing.root;
        // Queue after prepare's command flush so advance still sees the splash.
        closing.app.add_systems(
            PostUpdate,
            (move |mut commands: Commands| commands.entity(root).despawn())
                .after(resize)
                .before_ignore_deferred(advance),
        );
        closing.step(400);
        assert!(closing.closed.is_empty());
        assert!(closing.app.world().get_entity(root).is_err());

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
        assert!(s.closed.is_empty());
    }
}
