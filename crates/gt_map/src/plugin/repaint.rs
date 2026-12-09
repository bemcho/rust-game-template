//! The dots, painted on a tick, and the camera's outline, painted when it moves.

use bevy::ecs::system::SystemParam;
use bevy::platform::time::Instant;
use bevy::prelude::*;

use super::full::FullMapOpen;
use super::layers::{MapImages, Panel};
use super::{FullMapView, MapConfig, MapStats};
use crate::outline::{Ray, ground_quad};
use crate::paint::{clear, layer_point, paint_dots, paint_quad};
use crate::pointer::MapPanel;
use crate::view::MapView;

/// Shows the entity as a dot on the map, at the (x, z) of its `GlobalTransform`.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MapDot {
    /// The dot's colour.
    pub colour: Color,
}

/// Put on a camera to draw on the map what it sees: where the four corners of
/// its view meet the level plane at `ground`. An inactive camera draws nothing.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MapCamera {
    /// The height of that plane, in world metres.
    pub ground: f32,
}

/// The quads an outline layer was last painted with, in its pixels.
#[derive(Default)]
pub(crate) struct OutlineMemo(Vec<[[i32; 2]; 4]>);

impl OutlineMemo {
    /// Whether `quads` differ from the ones remembered, which they then replace.
    pub fn changed(&mut self, quads: &[[[i32; 2]; 4]]) -> bool {
        let changed = self.0 != quads;
        if changed {
            self.0 = quads.to_vec();
        }
        changed
    }
}

/// What both repaints work on.
#[derive(SystemParam)]
pub(super) struct Canvas<'w, 's> {
    config: Res<'w, MapConfig>,
    full_view: Res<'w, FullMapView>,
    open: Option<Res<'w, FullMapOpen>>,
    layers: Res<'w, MapImages>,
    panels: Query<'w, 's, &'static Panel>,
    images: ResMut<'w, Assets<Image>>,
    stats: ResMut<'w, MapStats>,
}

impl Canvas<'_, '_> {
    /// Whether a view is to be painted: the full map's panel is always there,
    /// so it counts only while open.
    fn shows(&self, view: MapPanel) -> bool {
        match view {
            MapPanel::Full => self.open.is_some(),
            MapPanel::Minimap => self.panels.iter().any(|panel| panel.0 == view),
        }
    }

    /// Clears a layer, paints it afresh and adds the time that took to the
    /// frame's.
    fn repaint(&mut self, layer: AssetId<Image>, paint: impl FnOnce(&mut [u8])) {
        let start = Instant::now();
        if let Some(mut image) = self.images.get_mut(layer)
            && let Some(data) = image.data.as_mut()
        {
            clear(data);
            paint(data);
        }
        self.stats.paint_ms += start.elapsed().as_secs_f32() * 1000.0;
    }

    /// Repaints an outline layer if the quads moved on it since `painted`, or if
    /// `view_changed` and there are quads to move.
    fn outline(
        &mut self,
        layer: AssetId<Image>,
        pixels: u32,
        view: MapView,
        view_changed: bool,
        quads: &[[[f32; 2]; 4]],
        painted: &mut OutlineMemo,
    ) {
        let area = self.config.0.area;
        let corner = |world| layer_point(&area, &view, pixels, world).map(|v| v.round() as i32);
        let on_layer: Vec<_> = quads.iter().map(|quad| quad.map(corner)).collect();
        if painted.changed(&on_layer) || (view_changed && !quads.is_empty()) {
            let colour = rgba(self.config.0.style.outline);
            self.repaint(layer, |data| {
                for &quad in quads {
                    paint_quad(data, pixels, &area, &view, quad, colour);
                }
            });
        }
    }
}

fn rgba(colour: Color) -> [u8; 4] {
    colour.to_srgba().to_u8_array()
}

/// The dots of each view shown, on every tick; the full map's also when its view
/// changes. Runs first of the repaints, so it starts the frame's paint time.
pub(super) fn repaint_dots(
    mut canvas: Canvas,
    dots: Query<(&GlobalTransform, &MapDot)>,
    time: Res<Time>,
    mut tick: Local<Option<Timer>>,
) {
    let shows_minimap = canvas.shows(MapPanel::Minimap);
    let idle = MapStats {
        paint_ms: 0.0,
        dots: if shows_minimap { canvas.stats.dots } else { 0 },
    };
    canvas.stats.set_if_neq(idle);
    let config = &canvas.config.0;
    let (area, mini, full) = (config.area, config.minimap, config.full_map);
    let tick = tick.get_or_insert_with(|| Timer::new(config.repaint_every, TimerMode::Repeating));
    let due = tick.tick(time.delta()).just_finished();
    let dots = || {
        dots.iter().map(|(transform, dot)| {
            let at = transform.translation();
            ([at.x, at.z], rgba(dot.colour))
        })
    };
    if due && shows_minimap {
        let mut drawn = 0;
        canvas.repaint(canvas.layers.mini_dots.id(), |data| {
            let view = MapView::default();
            drawn = paint_dots(data, mini.pixels, &area, &view, mini.dot, dots());
        });
        let counted = MapStats {
            dots: drawn,
            ..*canvas.stats
        };
        canvas.stats.set_if_neq(counted);
    }
    if (due || canvas.full_view.is_changed()) && canvas.shows(MapPanel::Full) {
        let view = canvas.full_view.0;
        canvas.repaint(canvas.layers.full_dots.id(), |data| {
            paint_dots(data, full.pixels, &area, &view, full.dot, dots());
        });
    }
}

/// Where the corners of the camera's view meet `y = ground`, as world (x, z).
/// `None` until the camera has a viewport.
fn footprint(
    camera: &Camera,
    transform: &GlobalTransform,
    ground: f32,
    reach: f32,
) -> Option<[[f32; 2]; 4]> {
    // The target's logical pixels, so a viewport away from its corner works.
    let Rect { min, max } = camera.logical_viewport_rect()?;
    let ray = |corner| {
        let ray = camera.viewport_to_world(transform, corner).ok()?;
        Some(Ray {
            origin: ray.origin.to_array(),
            dir: ray.direction.to_array(),
        })
    };
    let rays = [
        ray(min)?,
        ray(Vec2::new(max.x, min.y))?,
        ray(max)?,
        ray(Vec2::new(min.x, max.y))?,
    ];
    ground_quad(rays, ground, reach)
}

/// Each view's outline layer, when what the cameras see has moved on it.
pub(super) fn repaint_outline(
    mut canvas: Canvas,
    cameras: Query<(&Camera, &GlobalTransform, &MapCamera)>,
    mut mini_painted: Local<OutlineMemo>,
    mut full_painted: Local<OutlineMemo>,
) {
    let config = &canvas.config.0;
    let (mini, full) = (config.minimap.pixels, config.full_map.pixels);
    let reach = 2.0 * config.area.size;
    let quads: Vec<_> = cameras
        .iter()
        .filter(|(camera, ..)| camera.is_active)
        .filter_map(|(camera, transform, map)| footprint(camera, transform, map.ground, reach))
        .collect();
    if canvas.shows(MapPanel::Minimap) {
        let layer = canvas.layers.mini_outline.id();
        let view = MapView::default();
        canvas.outline(layer, mini, view, false, &quads, &mut mini_painted);
    }
    if canvas.shows(MapPanel::Full) {
        let layer = canvas.layers.full_outline.id();
        let (view, view_changed) = (canvas.full_view.0, canvas.full_view.is_changed());
        canvas.outline(layer, full, view, view_changed, &quads, &mut full_painted);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::camera::{
        CameraProjection, CameraUpdateSystems, ComputedCameraValues, RenderTargetInfo, Viewport,
    };
    use bevy::time::TimeUpdateStrategy;

    use super::super::full::OpenFullMap;
    use super::super::{MapPlugin, Minimap, headless};
    use super::*;
    use crate::area::MapArea;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const WHITE: [u8; 4] = [255; 4];
    const CLEAR: [u8; 4] = [0; 4];

    /// One metre a minimap pixel; a frame is 40 ms, the dots' tick 100 ms.
    fn app() -> App {
        let mut app = headless(MapPlugin::new(MapArea::centred(256.0)));
        app.add_plugins(TransformPlugin)
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                40,
            )));
        app.update();
        app
    }

    fn red_dot(app: &mut App) -> Entity {
        let dot = MapDot {
            colour: Color::srgb_u8(255, 0, 0),
        };
        app.world_mut()
            .spawn((dot, Transform::from_xyz(0.0, 5.0, 0.0)))
            .id()
    }

    fn move_to_x(app: &mut App, entity: Entity, x: f32) {
        let mut transform = app.world_mut().get_mut::<Transform>(entity).unwrap();
        transform.translation.x = x;
    }

    fn images(app: &App) -> &MapImages {
        app.world().resource::<MapImages>()
    }

    fn data<'a>(app: &'a App, handle: &Handle<Image>) -> &'a [u8] {
        let image = app.world().resource::<Assets<Image>>().get(handle);
        image.unwrap().data.as_ref().unwrap()
    }

    fn pixel(app: &App, handle: &Handle<Image>, x: u32, y: u32) -> [u8; 4] {
        let image = app.world().resource::<Assets<Image>>().get(handle);
        let at = ((y * image.unwrap().width() + x) * 4) as usize;
        data(app, handle)[at..at + 4].try_into().unwrap()
    }

    fn is_clear(app: &App, handle: &Handle<Image>) -> bool {
        data(app, handle).iter().all(|&byte| byte == 0)
    }

    fn stats(app: &App) -> MapStats {
        *app.world().resource::<MapStats>()
    }

    fn update_until_painted(app: &mut App) {
        for _ in 0..10 {
            app.update();
            if stats(app).paint_ms > 0.0 {
                return;
            }
        }
        panic!("nothing painted in 10 updates");
    }

    #[test]
    fn dots_are_painted_on_the_tick_and_not_between() {
        let mut app = app();
        app.world_mut().spawn((Minimap, Node::default()));
        let dot = red_dot(&mut app);
        update_until_painted(&mut app);
        let dots = images(&app).mini_dots.clone();
        assert_eq!(pixel(&app, &dots, 127, 127), RED);
        assert_eq!(stats(&app).dots, 1);

        move_to_x(&mut app, dot, 50.0);
        app.update();
        assert_eq!(pixel(&app, &dots, 127, 127), RED);
        update_until_painted(&mut app);
        assert_eq!(pixel(&app, &dots, 177, 127), RED);
        assert_eq!(pixel(&app, &dots, 127, 127), CLEAR);
    }

    #[test]
    fn without_a_map_nothing_is_painted() {
        let mut app = app();
        red_dot(&mut app);
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(stats(&app), MapStats::default());
        assert!(is_clear(&app, &images(&app).mini_dots));
        assert!(is_clear(&app, &images(&app).full_dots));
    }

    #[test]
    fn removing_the_last_minimap_clears_the_dot_count() {
        #[derive(Resource, Default)]
        struct Changes(usize);
        let mut app = app();
        app.init_resource::<Changes>().add_systems(
            Last,
            (|mut changes: ResMut<Changes>| changes.0 += 1).run_if(resource_changed::<MapStats>),
        );
        let minimap = app.world_mut().spawn((Minimap, Node::default())).id();
        red_dot(&mut app);
        // Manual time: ten frames include several dot ticks.
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(stats(&app).dots, 1);
        app.world_mut().despawn(minimap);
        app.update();
        assert_eq!(stats(&app), MapStats::default());
        let seen = app.world().resource::<Changes>().0;
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(app.world().resource::<Changes>().0, seen);
    }

    #[test]
    fn paint_time_is_reported_only_in_frames_that_paint() {
        let mut app = app();
        app.world_mut().spawn((Minimap, Node::default()));
        red_dot(&mut app);
        update_until_painted(&mut app);
        app.update();
        assert_eq!(stats(&app).paint_ms, 0.0);
    }

    #[test]
    fn the_full_map_repaints_when_its_view_changes() {
        let mut app = app();
        app.world_mut().write_message(OpenFullMap);
        let dot = red_dot(&mut app);
        move_to_x(&mut app, dot, 50.0);
        update_until_painted(&mut app);
        let dots = images(&app).full_dots.clone();
        assert_eq!(pixel(&app, &dots, 711, 511), RED);

        // No tick is due on the next frame, so only the view can ask for this
        // paint.
        app.world_mut().resource_mut::<FullMapView>().0 = MapView {
            zoom: 2.0,
            centre: [0.5, 0.5],
            ..MapView::default()
        };
        app.update();
        assert_eq!(pixel(&app, &dots, 911, 511), RED);
        assert_eq!(pixel(&app, &dots, 711, 511), CLEAR);
        // No minimap: its layer and its count are left alone.
        assert!(is_clear(&app, &images(&app).mini_dots));
        assert_eq!(stats(&app).dots, 0);
    }

    #[test]
    fn a_camera_without_a_viewport_draws_no_outline() {
        let mut app = app();
        app.world_mut().spawn((Minimap, Node::default()));
        app.world_mut().spawn((
            Camera3d::default(),
            MapCamera { ground: 0.0 },
            Transform::from_xyz(0.0, 100.0, 0.0),
        ));
        for _ in 0..10 {
            app.update();
        }
        assert!(is_clear(&app, &images(&app).mini_outline));
    }

    /// A camera 100 m up looking straight down, seeing 101 m square. Its
    /// viewport is what a window would give it, set by hand: 101 pixels square,
    /// not in the window's corner.
    fn camera_overhead(app: &mut App) -> Entity {
        let mut projection = OrthographicProjection::default_3d();
        projection.update(101.0, 101.0);
        let camera = Camera {
            viewport: Some(Viewport {
                physical_position: UVec2::new(200, 0),
                physical_size: UVec2::new(101, 101),
                ..default()
            }),
            computed: ComputedCameraValues {
                clip_from_view: projection.get_clip_from_view(),
                target_info: Some(RenderTargetInfo {
                    physical_size: UVec2::new(301, 101),
                    scale_factor: 1.0,
                }),
                ..default()
            },
            ..default()
        };
        let overhead = Transform::from_xyz(0.0, 100.0, 0.0).looking_at(Vec3::ZERO, Vec3::NEG_Z);
        app.world_mut()
            .spawn((
                Camera3d::default(),
                camera,
                MapCamera { ground: 0.0 },
                overhead,
            ))
            .id()
    }

    #[test]
    fn the_outline_is_painted_when_the_camera_moves() {
        let mut app = app();
        app.world_mut().spawn((Minimap, Node::default()));
        let camera = camera_overhead(&mut app);
        app.update();
        let outline = images(&app).mini_outline.clone();
        // The top and right sides, 50.5 m from the middle.
        assert_eq!(pixel(&app, &outline, 128, 77), WHITE);
        assert_eq!(pixel(&app, &outline, 178, 128), WHITE);
        assert_eq!(pixel(&app, &outline, 128, 128), CLEAR);

        // Wiped by hand: a camera that stays put does not paint it again.
        let mut assets = app.world_mut().resource_mut::<Assets<Image>>();
        let mut image = assets.get_mut(&outline).unwrap();
        image.data.as_mut().unwrap().fill(0);
        drop(image);
        app.update();
        assert!(is_clear(&app, &outline));

        move_to_x(&mut app, camera, 50.0);
        app.update();
        assert_eq!(pixel(&app, &outline, 228, 128), WHITE);
        assert_eq!(pixel(&app, &outline, 77, 128), CLEAR);

        app.world_mut().despawn(camera);
        app.update();
        assert!(is_clear(&app, &outline));
    }

    #[test]
    fn the_full_maps_outline_follows_its_view() {
        let mut app = app();
        app.world_mut().write_message(OpenFullMap);
        camera_overhead(&mut app);
        app.update();
        let outline = images(&app).full_outline.clone();
        // The top side, at four pixels a metre.
        assert_eq!(pixel(&app, &outline, 512, 310), WHITE);

        app.world_mut().resource_mut::<FullMapView>().0 = MapView {
            zoom: 2.0,
            centre: [0.5, 0.5],
            ..MapView::default()
        };
        app.update();
        assert_eq!(pixel(&app, &outline, 512, 107), WHITE);
        assert_eq!(pixel(&app, &outline, 512, 310), CLEAR);
    }

    #[test]
    fn the_stats_are_marked_changed_only_when_a_value_changes() {
        #[derive(Resource, Default)]
        struct Changes(usize);
        let mut app = app();
        app.init_resource::<Changes>().add_systems(
            Last,
            (|mut changes: ResMut<Changes>| changes.0 += 1).run_if(resource_changed::<MapStats>),
        );
        app.update();
        app.update();
        // No map: nothing to paint, so nothing to tell.
        let seen = app.world().resource::<Changes>().0;
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(app.world().resource::<Changes>().0, seen);
    }

    #[test]
    fn an_inactive_camera_has_no_outline() {
        let mut app = app();
        app.world_mut().spawn((Minimap, Node::default()));
        let camera = camera_overhead(&mut app);
        app.update();
        let outline = images(&app).mini_outline.clone();
        assert!(!is_clear(&app, &outline));

        app.world_mut().get_mut::<Camera>(camera).unwrap().is_active = false;
        app.update();
        assert!(is_clear(&app, &outline));
    }

    #[test]
    fn the_outline_reads_this_frames_camera_and_its_upload_is_not_late() {
        /// Stands for `camera_system`, as a window resize would run it: the
        /// view doubles in width.
        fn widen(mut cameras: Query<&mut Camera>) {
            for mut camera in &mut cameras {
                let mut projection = OrthographicProjection::default_3d();
                projection.update(202.0, 101.0);
                camera.computed.clip_from_view = projection.get_clip_from_view();
            }
        }
        let mut app = app();
        app.world_mut().spawn((Minimap, Node::default()));
        camera_overhead(&mut app);
        app.update();
        let outline = images(&app).mini_outline.clone();

        app.add_systems(PostUpdate, widen.in_set(CameraUpdateSystems));
        app.world_mut()
            .resource_mut::<Messages<AssetEvent<Image>>>()
            .clear();
        app.update();
        // The right side, now 101 m from the middle.
        assert_eq!(pixel(&app, &outline, 229, 128), WHITE);
        let events = app
            .world_mut()
            .resource_mut::<Messages<AssetEvent<Image>>>();
        let uploaded = |event: &AssetEvent<Image>| event.is_modified(&outline);
        assert!(events.iter_current_update_messages().any(uploaded));
    }

    #[test]
    fn an_opened_full_map_has_its_dots_at_once() {
        let mut app = app();
        app.world_mut().spawn((Minimap, Node::default()));
        red_dot(&mut app);
        // The frame after a tick, so no tick can ask for this paint.
        update_until_painted(&mut app);
        app.world_mut().write_message(OpenFullMap);
        app.update();
        assert_eq!(pixel(&app, &images(&app).full_dots, 511, 511), RED);
    }

    #[test]
    fn a_closed_full_map_paints_nothing_and_opens_painted() {
        let mut app = app();
        red_dot(&mut app);
        camera_overhead(&mut app);
        // Ten frames include several dot ticks.
        for _ in 0..10 {
            app.update();
        }
        assert!(is_clear(&app, &images(&app).full_dots));
        assert!(is_clear(&app, &images(&app).full_outline));
        app.world_mut().write_message(OpenFullMap);
        app.update();
        assert_eq!(pixel(&app, &images(&app).full_dots, 511, 511), RED);
        assert!(!is_clear(&app, &images(&app).full_outline));
    }

    #[test]
    fn the_outline_memo_reports_only_changes() {
        let q = [[0, 0], [10, 0], [10, 10], [0, 10]];
        let mut m = OutlineMemo::default();
        assert!(!m.changed(&[])); // nothing before, nothing now
        assert!(m.changed(&[q]) && !m.changed(&[q]));
        assert!(m.changed(&[[[1, 0], [10, 0], [10, 10], [0, 10]]]));
        assert!(m.changed(&[]) && !m.changed(&[])); // the camera went: cleared once
    }
}
