//! The Bevy side: the plugin, which builds the terrain in the background, puts
//! a coarse chunk on every tile and swaps in fine meshes around each focus,
//! and the ground material.

mod chunks;
mod ground;
mod load;
mod open;

#[cfg(test)]
mod glam_order;

use std::sync::Arc;

use bevy::asset::AssetEventSystems;
use bevy::prelude::*;
use bevy::transform::TransformSystems;

pub use ground::{Ground, GroundExtension, GroundMaterial, GroundParams};

use crate::{Heightfield, Layout, Tier};

/// Builds the ground of a big map and keeps fine meshes around its foci.
///
/// At startup `height` is sampled over the whole map on the async compute task
/// pool. When that is done, every tile gets a [`TerrainChunk`] with a coarse
/// mesh and [`TerrainHeights`] appears; `height` is not called after that. The
/// meshes carry positions and normals only.
///
/// With a `ground`, every chunk gets its [`GroundMaterial`], so add the plugin
/// after Bevy's own. Adding it panics if the layout fails [`Layout::validate`],
/// the ground fails [`Ground::validate`] or `fine_uploads_per_frame` is 0.
pub struct TerrainPlugin {
    /// The map's size and how it is cut.
    pub layout: Layout,
    /// The height of the ground at a world `[x, z]`, in metres. It is called
    /// from several threads at once.
    pub height: Arc<dyn Fn([f32; 2]) -> f32 + Send + Sync>,
    /// How the ground is coloured. With `None` the crate adds no material: the
    /// game puts its own on `Added<TerrainChunk>`.
    pub ground: Option<Ground>,
    /// At most this many fine meshes are uploaded in a frame.
    pub fine_uploads_per_frame: usize,
    /// Whether fine tiles cast shadows. Coarse ones never do.
    pub fine_casts_shadows: bool,
}

impl TerrainPlugin {
    /// The default layout and ground, 4 fine uploads a frame and shadows from
    /// fine tiles.
    pub fn new(height: impl Fn([f32; 2]) -> f32 + Send + Sync + 'static) -> Self {
        Self {
            layout: Layout::default(),
            height: Arc::new(height),
            ground: Some(Ground::default()),
            fine_uploads_per_frame: 4,
            fine_casts_shadows: true,
        }
    }
}

impl Plugin for TerrainPlugin {
    fn build(&self, app: &mut App) {
        if let Err(error) = self.layout.validate() {
            panic!("TerrainPlugin: {error}");
        }
        if let Some(Err(error)) = self.ground.as_ref().map(Ground::validate) {
            panic!("TerrainPlugin: {error}");
        }
        assert!(
            self.fine_uploads_per_frame > 0,
            "TerrainPlugin: fine_uploads_per_frame must be at least 1"
        );
        app.insert_resource(load::Source {
            layout: self.layout.snapped(),
            height: self.height.clone(),
        })
        .insert_resource(chunks::UploadConfig {
            per_frame: self.fine_uploads_per_frame,
            casts_shadows: self.fine_casts_shadows,
        })
        .init_resource::<TerrainStats>()
        .configure_sets(
            PostUpdate,
            TerrainSystems
                .after(TransformSystems::Propagate)
                .before(AssetEventSystems),
        )
        .add_systems(Startup, load::start)
        .add_systems(Update, load::finish.run_if(resource_exists::<load::Load>))
        .add_systems(
            PostUpdate,
            (chunks::retarget, chunks::upload)
                .chain()
                .in_set(TerrainSystems)
                .run_if(resource_exists::<TerrainHeights>),
        );
        if let Some(ground) = &self.ground {
            ground::add(app, ground);
        }
    }
}

/// The ground's heights, with the queries of [`Heightfield`].
///
/// It appears once the terrain is built and every coarse chunk is spawned, so
/// its presence says that the terrain is ready.
#[derive(Resource, Clone, Debug, Deref)]
pub struct TerrainHeights(pub Heightfield);

/// Wants fine tiles within `radius` metres of its entity on the ground plane.
///
/// Put it on a marker entity whose `Transform` the game keeps at the point the
/// camera looks at. A radius of 0 wants none. There may be several.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct TerrainFocus {
    /// How far from the entity tiles are fine, in metres.
    pub radius: f32,
}

/// The ground of one tile: one entity per tile for the whole run.
///
/// A change of detail swaps its `Mesh3d` and `tier` in place. The plugin
/// spawns the chunks; despawning one is not supported.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainChunk {
    /// The tile's x and z index, counted from the map's min corner.
    pub tile: [u32; 2],
    /// The detail of the mesh it shows.
    pub tier: Tier,
}

/// The systems that stream the fine tiles, in `PostUpdate` after transform
/// propagation and before asset events publish new meshes for extraction.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct TerrainSystems;

/// How far the streaming is, for a game's frame trace.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerrainStats {
    /// Chunks showing a fine mesh.
    pub fine_tiles: usize,
    /// Fine meshes being built or waiting to be uploaded.
    pub fine_pending: usize,
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::time::Duration;

    use bevy::asset::{AssetPlugin, RenderAssetUsages};
    use bevy::light::NotShadowCaster;
    use bevy::mesh::Indices;
    use bevy::tasks::AsyncComputeTaskPool;
    use bevy::transform::TransformPlugin;

    use super::chunks::Streaming;
    use super::*;
    use crate::testing::plane;

    /// The tiles within 65 m of the centre of tile (1, 1), which is [-64, -64].
    const RING: [[u32; 2]; 5] = [[1, 1], [1, 0], [0, 1], [2, 1], [1, 2]];

    struct Chunk {
        tier: Tier,
        mesh: Handle<Mesh>,
        casts_no_shadow: bool,
        at: Vec3,
    }

    /// A map of four by four tiles.
    fn plugin(uploads: usize) -> TerrainPlugin {
        TerrainPlugin {
            layout: Layout {
                size: 512.0,
                ..Layout::default()
            },
            fine_uploads_per_frame: uploads,
            // The tests here are about the geometry.
            ground: None,
            ..TerrainPlugin::new(plane)
        }
    }

    fn app_with(plugin: TerrainPlugin) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), TransformPlugin));
        app.init_asset::<Mesh>();
        app.add_plugins(plugin);
        app
    }

    fn app(uploads: usize) -> App {
        app_with(plugin(uploads))
    }

    /// Updates until `done`, giving the background tasks a moment each time.
    fn update_until(app: &mut App, done: impl Fn(&mut App) -> bool) {
        for _ in 0..500 {
            app.update();
            if done(app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("not done after 500 updates");
    }

    fn ready(app: &mut App) {
        update_until(app, |app| app.world().contains_resource::<TerrainHeights>());
    }

    fn spawn_focus(app: &mut App, [x, z]: [f32; 2], radius: f32) -> Entity {
        app.world_mut()
            .spawn((Transform::from_xyz(x, 0.0, z), TerrainFocus { radius }))
            .id()
    }

    fn move_focus(app: &mut App, focus: Entity, [x, z]: [f32; 2], radius: f32) {
        app.world_mut()
            .entity_mut(focus)
            .insert((Transform::from_xyz(x, 0.0, z), TerrainFocus { radius }));
    }

    fn chunks(app: &mut App) -> HashMap<[u32; 2], Chunk> {
        let world = app.world_mut();
        let mut query = world.query::<(&TerrainChunk, &Mesh3d, Has<NotShadowCaster>, &Transform)>();
        query
            .iter(world)
            .map(|(chunk, mesh, casts_no_shadow, transform)| {
                let found = Chunk {
                    tier: chunk.tier,
                    mesh: mesh.0.clone(),
                    casts_no_shadow,
                    at: transform.translation,
                };
                (chunk.tile, found)
            })
            .collect()
    }

    fn fine(app: &mut App) -> HashSet<[u32; 2]> {
        chunks(app)
            .into_iter()
            .filter(|(_, chunk)| chunk.tier == Tier::Fine)
            .map(|(tile, _)| tile)
            .collect()
    }

    fn stats(app: &App) -> TerrainStats {
        *app.world().resource::<TerrainStats>()
    }

    fn pending(app: &App) -> HashSet<[u32; 2]> {
        let streaming = app.world().resource::<Streaming>();
        streaming.pending.keys().copied().collect()
    }

    /// Gives `tile` a mesh task that never finishes.
    fn never_finish(app: &mut App, tile: [u32; 2]) {
        let task = AsyncComputeTaskPool::get().spawn(std::future::pending());
        let mut streaming = app.world_mut().resource_mut::<Streaming>();
        streaming.pending.insert(tile, task);
    }

    fn ring_is_loaded(app: &mut App) -> bool {
        let loaded = TerrainStats {
            fine_tiles: RING.len(),
            fine_pending: 0,
        };
        stats(app) == loaded
    }

    fn mesh<'a>(app: &'a App, chunk: &Chunk) -> &'a Mesh {
        let meshes = app.world().resource::<Assets<Mesh>>();
        meshes.get(&chunk.mesh).expect("the chunk's mesh")
    }

    #[test]
    fn streaming_precedes_asset_events() {
        use bevy::ecs::schedule::NodeId;

        let app = app(4);
        let graph = app.get_schedule(PostUpdate).unwrap().graph();
        let terrain = graph.system_sets.get_key(TerrainSystems.intern()).unwrap();
        let events = graph
            .system_sets
            .get_key(AssetEventSystems.intern())
            .unwrap();
        assert!(
            graph
                .dependency()
                .graph()
                .contains_edge(NodeId::Set(terrain), NodeId::Set(events))
        );
    }

    #[test]
    fn terrain_heights_appears_with_one_coarse_chunk_per_tile() {
        let mut app = app(4);
        ready(&mut app);

        let world = app.world_mut();
        assert_eq!(world.query::<&TerrainChunk>().iter(world).count(), 16);
        let chunks = chunks(&mut app);
        let all: HashSet<[u32; 2]> = (0..4).flat_map(|x| (0..4).map(move |z| [x, z])).collect();
        assert_eq!(chunks.keys().copied().collect::<HashSet<_>>(), all);
        for (tile, chunk) in &chunks {
            assert_eq!((chunk.tier, chunk.casts_no_shadow), (Tier::Coarse, true));
            let [x, z] = tile.map(|index| -256.0 + 128.0 * index as f32);
            assert_eq!(chunk.at, Vec3::new(x, 0.0, z));
            let mesh = mesh(&app, chunk);
            assert_eq!(mesh.count_vertices(), 17 * 17);
            assert_eq!(mesh.asset_usage, RenderAssetUsages::RENDER_WORLD);
            assert!(mesh.attribute(Mesh::ATTRIBUTE_NORMAL).is_some());
            assert!(matches!(mesh.indices(), Some(Indices::U16(_))));
        }
        let heights = app.world().resource::<TerrainHeights>();
        let at = [10.0, -20.0];
        assert!((heights.height_at(at) - plane(at)).abs() < 1e-4);
        assert_eq!(stats(&app), TerrainStats::default());
    }

    #[test]
    fn every_chunk_gets_the_one_ground_material() {
        // Without a renderer the material plugin only keeps the assets.
        let mut app = app_with(TerrainPlugin {
            ground: Some(Ground::default()),
            ..plugin(4)
        });
        ready(&mut app);

        let world = app.world_mut();
        let mut painted =
            world.query_filtered::<&MeshMaterial3d<GroundMaterial>, With<TerrainChunk>>();
        let handles: Vec<_> = painted
            .iter(world)
            .map(|material| material.0.id())
            .collect();
        assert_eq!(handles.len(), 16);
        let materials = world.resource::<Assets<GroundMaterial>>();
        assert_eq!(materials.len(), 1);
        let material = materials.get(handles[0]).expect("the shared material");
        assert!(handles.iter().all(|id| *id == handles[0]));
        assert_eq!(material.base.perceptual_roughness, 0.9);
        assert_eq!(
            material.extension.params,
            GroundParams::from(&Ground::default())
        );
    }

    #[test]
    fn a_focus_gets_its_fine_tiles_within_the_cap() {
        let mut app = app(2);
        ready(&mut app);
        spawn_focus(&mut app, [-64.0, -64.0], 65.0);

        let mut before = 0;
        for _ in 0..200 {
            app.update();
            let now = fine(&mut app).len();
            assert!(now <= before + 2, "{before} to {now}");
            before = now;
            if ring_is_loaded(&mut app) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }

        assert_eq!(fine(&mut app), HashSet::from(RING));
        assert!(ring_is_loaded(&mut app), "{:?}", stats(&app));
        for (tile, chunk) in &chunks(&mut app) {
            let is_fine = RING.contains(tile);
            assert_eq!(chunk.casts_no_shadow, !is_fine, "{tile:?}");
            let side = if is_fine { 65 } else { 17 };
            assert_eq!(mesh(&app, chunk).count_vertices(), side * side);
        }
    }

    #[test]
    fn moving_the_focus_away_swaps_back_at_once() {
        let mut app = app(2);
        ready(&mut app);
        let coarse = chunks(&mut app);
        let focus = spawn_focus(&mut app, [-64.0, -64.0], 65.0);
        update_until(&mut app, ring_is_loaded);

        // The centre of tile (3, 3), which is all a radius of 1 m reaches.
        move_focus(&mut app, focus, [192.0, 192.0], 1.0);
        app.update();

        let now = chunks(&mut app);
        for tile in RING {
            let chunk = &now[&tile];
            assert_eq!((chunk.tier, chunk.casts_no_shadow), (Tier::Coarse, true));
            assert_eq!(chunk.mesh, coarse[&tile].mesh, "{tile:?}");
        }
        let held: HashSet<[u32; 2]> = fine(&mut app).union(&pending(&app)).copied().collect();
        assert!(held.is_subset(&HashSet::from([[3, 3]])), "{held:?}");

        // The five fine meshes are freed: 16 coarse ones and the new fine one stay.
        update_until(&mut app, |app| {
            fine(app) == HashSet::from([[3, 3]])
                && app.world().resource::<Assets<Mesh>>().len() == 17
        });
    }

    #[test]
    fn radius_zero_gives_no_fine_tiles() {
        let mut app = app(4);
        spawn_focus(&mut app, [-64.0, -64.0], 0.0);
        ready(&mut app);
        for _ in 0..30 {
            app.update();
            assert!(fine(&mut app).is_empty());
            assert_eq!(stats(&app), TerrainStats::default());
        }
    }

    #[test]
    fn focus_before_ready_waits() {
        let mut app = app(4);
        spawn_focus(&mut app, [-64.0, -64.0], 65.0);
        ready(&mut app);
        update_until(&mut app, ring_is_loaded);
        assert_eq!(fine(&mut app), HashSet::from(RING));
    }

    #[test]
    fn despawned_focus_drops_its_tiles() {
        let mut app = app(1);
        ready(&mut app);
        let focus = spawn_focus(&mut app, [-64.0, -64.0], 65.0);
        update_until(&mut app, |app| stats(app).fine_tiles > 0);
        assert!(stats(&app).fine_pending > 0);

        app.world_mut().despawn(focus);
        app.update();

        assert!(fine(&mut app).is_empty());
        assert!(pending(&app).is_empty());
        assert_eq!(stats(&app), TerrainStats::default());
    }

    #[test]
    fn a_pending_tile_on_the_boundary_is_not_cancelled_by_jitter() {
        let mut app = app(4);
        ready(&mut app);
        // Tile (2, 1) starts at x = 0, so it comes within 65 m at x = -65.
        let focus = spawn_focus(&mut app, [-64.99, -64.0], 65.0);
        never_finish(&mut app, [2, 1]);

        for i in 0..20 {
            let x = if i % 2 == 0 { -64.99 } else { -65.01 };
            move_focus(&mut app, focus, [x, -64.0], 65.0);
            app.update();
            assert!(pending(&app).contains(&[2, 1]), "{i}");
        }
    }

    #[test]
    fn an_unfinished_nearer_tile_does_not_block_the_others() {
        let mut app = app(1);
        ready(&mut app);
        spawn_focus(&mut app, [-64.0, -64.0], 65.0);
        never_finish(&mut app, [1, 1]);

        update_until(&mut app, |app| stats(app).fine_tiles == 4);

        assert!(!fine(&mut app).contains(&[1, 1]));
        assert_eq!(pending(&app), HashSet::from([[1, 1]]));
        assert_eq!(stats(&app).fine_pending, 1);
    }

    #[test]
    fn fine_tiles_cast_no_shadows_when_that_is_off() {
        let mut app = app_with(TerrainPlugin {
            fine_casts_shadows: false,
            ..plugin(4)
        });
        ready(&mut app);
        spawn_focus(&mut app, [-64.0, -64.0], 65.0);
        update_until(&mut app, ring_is_loaded);
        assert!(chunks(&mut app).values().all(|chunk| chunk.casts_no_shadow));
    }

    #[test]
    #[should_panic(expected = "Layout.tile")]
    fn a_bad_layout_panics_in_build() {
        let _ = app_with(TerrainPlugin {
            layout: Layout {
                tile: 100.0,
                ..Layout::default()
            },
            ..plugin(4)
        });
    }

    #[test]
    #[should_panic(expected = "Ground.low_height")]
    fn a_bad_ground_panics_in_build() {
        let _ = app_with(TerrainPlugin {
            ground: Some(Ground {
                low_height: 200.0,
                high_height: 0.0,
                ..Ground::default()
            }),
            ..plugin(4)
        });
    }

    #[test]
    #[should_panic(expected = "fine_uploads_per_frame")]
    fn zero_uploads_panics_in_build() {
        let _ = app(0);
    }
}
