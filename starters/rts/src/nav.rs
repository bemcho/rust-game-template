//! Keeps `gt_path`'s walk grid: filled from the ground and the solids while
//! loading, and again wherever a solid changes.

use bevy::platform::time::Instant;
use bevy::prelude::*;
use gt_collision::{CollisionStats, Footprint, SolidIndex, SolidsChanged};
use gt_path::{Grid, NavGrid, PathSystems};
use gt_terrain::{Heightfield, TerrainHeights};

use crate::buildings::SitesBuilt;
use crate::walk::{Rect, cell_cost, merge_meeting, tiles, touches};
use crate::{AppState, BeforePathPlanning};

/// The side of the squares the map is filled in while loading, in metres.
pub(crate) const LOAD_TILE: f32 = 128.0;
/// How long a frame of loading spends on the fill, in milliseconds.
pub(crate) const FILL_BUDGET_MS: f32 = 10.0;

/// Inserted once the whole walk grid is filled.
#[derive(Resource)]
pub(crate) struct GridReady;

/// What this frame's changes to the solids cost the walk grid.
#[derive(Resource, Default)]
pub(crate) struct RefillStats {
    /// The time the refill took, in milliseconds; `None` on a frame without one.
    pub ms: Option<f32>,
    /// How many rectangles it filled.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "only the refill tests read it; the trace has no column for it"
        )
    )]
    pub rects: u32,
}

/// How far the fill of the whole map is.
#[derive(Resource)]
struct LoadFill {
    tiles: Vec<Rect>,
    next: usize,
    started: Instant,
}

/// Solid changes can outlive their messages while Pause holds grid refills.
#[derive(Resource, Default)]
struct PendingRefill(Vec<Rect>);

/// Fills the walk grid while loading, once the sites are in the solid index,
/// and while playing again wherever a solid changed, before paths are planned.
pub(crate) fn add_nav(app: &mut App) {
    app.init_resource::<RefillStats>()
        .init_resource::<PendingRefill>()
        .add_systems(
            Update,
            (
                start_load_fill
                    .run_if(resource_exists::<SitesBuilt>)
                    .run_if(not(resource_exists::<LoadFill>))
                    .run_if(not(resource_exists::<GridReady>)),
                load_fill.run_if(resource_exists::<LoadFill>),
            )
                .chain()
                .run_if(in_state(AppState::Loading)),
        )
        .add_systems(
            Update,
            collect_changes
                .before(BeforePathPlanning)
                .run_if(in_state(AppState::Playing)),
        )
        .add_systems(
            Update,
            refill_changed
                .before(PathSystems)
                .in_set(BeforePathPlanning)
                .run_if(in_state(AppState::Playing)),
        );
}

/// Sets the cost of the grid's cells in `rect` from the ground and the solids.
pub(crate) fn fill_rect(grid: &mut Grid, heights: &Heightfield, solids: &SolidIndex, rect: Rect) {
    let cell = grid.cell_size();
    // A solid that touches one of the cells reaches no farther out than this.
    let around = rect.grown(cell);
    let footprints: Vec<Footprint> = solids
        .in_rect(around.min.into(), around.max.into())
        .map(|(_, footprint)| footprint)
        .collect();
    grid.fill(rect.min, rect.max, |centre| {
        let touched = footprints
            .iter()
            .any(|footprint| touches(footprint, centre, cell));
        cell_cost(heights.slope_at(centre), touched)
    });
}

fn start_load_fill(
    mut commands: Commands,
    sites: Res<SitesBuilt>,
    collision: Res<CollisionStats>,
    grid: Res<NavGrid>,
    mut waited: Local<u32>,
) {
    if (collision.solids as usize) < sites.0 {
        // The index takes a new site by the next frame. One that is still
        // missing then was left out, and loading would wait for it in silence.
        *waited += 1;
        if *waited == 2 {
            warn!(
                "Loading waits: only {} of the {} sites are in the solid index",
                collision.solids, sites.0
            );
        }
        return;
    }
    commands.insert_resource(LoadFill {
        tiles: tiles(grid.low(), grid.size(), LOAD_TILE),
        next: 0,
        started: Instant::now(),
    });
}

/// Fills tile after tile until this frame's time for it is spent.
fn load_fill(
    mut commands: Commands,
    mut fill: ResMut<LoadFill>,
    mut grid: ResMut<NavGrid>,
    heights: Res<TerrainHeights>,
    solids: Res<SolidIndex>,
) {
    let frame = Instant::now();
    while let Some(&tile) = fill.tiles.get(fill.next) {
        fill_rect(&mut grid, &heights, &solids, tile);
        fill.next += 1;
        if millis_since(frame) >= FILL_BUDGET_MS {
            break;
        }
    }
    if fill.next == fill.tiles.len() {
        info!(
            "Walk grid: {} tiles filled in {:.0} ms",
            fill.tiles.len(),
            millis_since(fill.started)
        );
        commands.remove_resource::<LoadFill>();
        commands.insert_resource(GridReady);
    }
}

fn collect_changes(mut changes: MessageReader<SolidsChanged>, mut pending: ResMut<PendingRefill>) {
    pending.0.extend(changes.read().map(|change| Rect {
        min: change.min.to_array(),
        max: change.max.to_array(),
    }));
}

/// Fills the cells around every solid that changed. The changes of the loading
/// frames are in the load fill already, which reads the index after them.
fn refill_changed(
    mut pending: ResMut<PendingRefill>,
    mut grid: ResMut<NavGrid>,
    heights: Res<TerrainHeights>,
    solids: Res<SolidIndex>,
    mut stats: ResMut<RefillStats>,
) {
    let started = Instant::now();
    let cell = grid.cell_size();
    let changed = pending.0.drain(..).map(|rect| rect.grown(cell)).collect();
    let rects = merge_meeting(changed);
    for &rect in &rects {
        fill_rect(&mut grid, &heights, &solids, rect);
    }
    *stats = RefillStats {
        ms: (!rects.is_empty()).then(|| millis_since(started)),
        rects: rects.len() as u32,
    };
}

/// The time since `start`, in milliseconds.
pub(crate) fn millis_since(start: Instant) -> f32 {
    start.elapsed().as_secs_f32() * 1000.0
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;
    use gt_collision::{CollisionPlugin, Shape, Solid};
    use gt_path::{BLOCKED, OPEN, PathPlugin};
    use gt_terrain::{Heightfield, Layout};

    use super::*;
    use crate::buildings::{Building, add_buildings};
    use crate::sites::TOWN_CENTRE;
    use crate::{add_loading, land};

    /// A flat map of 128 m with one solid at its middle.
    fn app() -> (App, Entity) {
        let layout = Layout {
            size: 128.0,
            ..Layout::default()
        };
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            StatesPlugin,
            CollisionPlugin::new(),
            PathPlugin::new(layout.min_corner(), layout.size),
        ))
        .init_state::<AppState>()
        .insert_resource(TerrainHeights(Heightfield::build(layout, &|_| 0.0)))
        .insert_resource(SitesBuilt(1));
        add_nav(&mut app);
        add_loading(&mut app);
        let solid = spawn_solid(&mut app, 0.0, 0.0);
        (app, solid)
    }

    fn spawn_solid(app: &mut App, x: f32, z: f32) -> Entity {
        let transform = Transform::from_xyz(x, 0.0, z);
        let shape = Shape::Rect { half: [4.0, 2.0] };
        app.world_mut()
            .spawn((Solid(shape), transform, GlobalTransform::from(transform)))
            .id()
    }

    fn state(app: &App) -> AppState {
        *app.world().resource::<State<AppState>>().get()
    }

    fn cost(app: &App, at: [f32; 2]) -> u8 {
        app.world().resource::<NavGrid>().cost_at(at)
    }

    /// Updates until the app plays.
    fn load(app: &mut App) {
        for _ in 0..100 {
            app.update();
            if state(app) == AppState::Playing {
                return;
            }
        }
        panic!("still loading");
    }

    #[test]
    fn loading_waits_for_the_walk_grid() {
        let (mut app, _) = app();
        // A site that is not in the solid index yet: nothing is filled.
        app.insert_resource(SitesBuilt(2));
        for _ in 0..3 {
            app.update();
            assert_eq!(state(&app), AppState::Loading);
            assert!(!app.world().contains_resource::<GridReady>());
        }
        app.insert_resource(SitesBuilt(1));
        load(&mut app);
        assert!(app.world().contains_resource::<GridReady>());
        assert_eq!(cost(&app, [0.0, 0.0]), BLOCKED);
        assert_eq!(cost(&app, [10.0, 10.0]), OPEN);
    }

    /// From the heights to `Playing`: the sites are built on them, indexed and
    /// filled into the grid, which here covers the town only.
    #[test]
    fn the_loading_chain_ends_in_playing_with_the_sites_built() {
        let low = TOWN_CENTRE.map(|c| c - 64.0);
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            StatesPlugin,
            CollisionPlugin::new(),
            PathPlugin::new(low, 128.0),
        ))
        .init_resource::<Assets<Mesh>>()
        .init_state::<AppState>();
        add_buildings(&mut app);
        add_nav(&mut app);
        add_loading(&mut app);
        app.update();
        assert_eq!(state(&app), AppState::Loading);

        let heights = Heightfield::build(Layout::default(), &land::height);
        app.insert_resource(TerrainHeights(heights));
        load(&mut app);

        let world = app.world_mut();
        assert_eq!(world.query::<&Building>().iter(world).count(), 10);
        // The street is free; a building lines it to the south.
        let [x, z] = TOWN_CENTRE;
        assert_eq!(cost(&app, [x, z]), OPEN);
        assert_eq!(cost(&app, [x, z + 13.0]), BLOCKED);
    }

    #[test]
    fn a_raze_and_a_build_refill_their_rectangles() {
        let (mut app, solid) = app();
        load(&mut app);
        // Takes in what is left of the loading frames' changes.
        app.update();

        app.world_mut().despawn(solid);
        spawn_solid(&mut app, 40.0, 40.0);
        app.update();
        let stats = app.world().resource::<RefillStats>();
        assert_eq!(stats.rects, 2);
        assert!(stats.ms.is_some());
        assert_eq!(cost(&app, [0.0, 0.0]), OPEN);
        assert_eq!(cost(&app, [40.0, 40.0]), BLOCKED);

        app.update();
        let stats = app.world().resource::<RefillStats>();
        assert_eq!((stats.ms, stats.rects), (None, 0));
    }
}
