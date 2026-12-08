//! The demo's walkers on the ground: the cast put out when the game starts to
//! play, the motor that moves each one as `gt_npc` asks, and a new building's
//! time as news.

use bevy::prelude::*;
use gt_collision::{Separation, SolidIndex, Unit};
use gt_npc::{Body, Ends, Follow, Npc, NpcMove, Reacts, Route, WalkRoute};
use gt_path::{Grid, NavAgent, NavDirection, NavGrid, NavOrder, PathSystems};
use gt_terrain::{Heightfield, TerrainHeights};

use crate::AppState;
use crate::npcs::{self, NpcKind};
use crate::units::move_body;

/// How long a street walker stands at each end of its there-and-back, seconds.
const STREET_REST_S: f32 = 3.0;
/// The trail the caravan's followers keep between them, metres.
const FOLLOW_GAP: f32 = 4.0;
/// How many followers trail the caravan's leader.
const FOLLOWERS: usize = 4;
/// Where four townsfolk start, as fractions of a pass the way the loop's
/// points run.
const TOWN_FORWARD: [f32; 4] = [0.0, 0.25, 0.5, 0.75];
/// Where four more start, walking the loop the other way.
const TOWN_BACK: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
/// Where the two street walkers start, as fractions of their there-and-back.
const STREET_STARTS: [f32; 2] = [0.25, 0.75];
/// Where the two wolves start, as fractions of their loop.
const WOLF_STARTS: [f32; 2] = [0.0, 0.5];

/// Which kind of walker an NPC is, for the starter's own hooks.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct Cast(pub NpcKind);

/// The route an NPC was given, for turning it back when its walk is blocked.
///
/// Read where a blocked walk is turned back; until that is wired, only the
/// tests read it.
#[derive(Component, Clone, Debug)]
#[cfg_attr(not(test), expect(dead_code, reason = "read when a walk turns back"))]
pub(crate) struct HomeRoute(pub Route);

/// The caravan's leader: its long legs go through `gt_path`.
#[derive(Component)]
pub(crate) struct Pathed;

/// A building placed during play is news for a while: the townsfolk gather at
/// it until this runs out.
#[derive(Component)]
pub(crate) struct News {
    /// Seconds it is news for.
    pub left_s: f32,
}

/// A kind's colour as a Bevy colour.
pub(crate) fn colour(kind: NpcKind) -> Color {
    let [r, g, b] = kind.colour();
    Color::srgb(r, g, b)
}

/// How each kind of NPC is drawn. Without it, as in headless tests, an NPC has
/// no mesh.
#[derive(Resource)]
pub(crate) struct NpcLook {
    townsperson: KindLook,
    leader: KindLook,
    caravan: KindLook,
    deer: KindLook,
    wolf: KindLook,
}

/// One kind's mesh and material.
struct KindLook {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

impl NpcLook {
    /// The look of one kind.
    fn of(&self, kind: NpcKind) -> &KindLook {
        match kind {
            NpcKind::Townsperson => &self.townsperson,
            NpcKind::CaravanLeader => &self.leader,
            NpcKind::Caravan => &self.caravan,
            NpcKind::Deer => &self.deer,
            NpcKind::Wolf => &self.wolf,
        }
    }
}

/// What putting an NPC out takes, besides what it is and where it goes: its
/// look, when there is one, the walk grid it must fit in and the ground under
/// it.
struct Placement<'a> {
    look: Option<&'a NpcLook>,
    grid: &'a Grid,
    heights: &'a Heightfield,
}

impl Placement<'_> {
    /// An NPC of `kind` at `at`, with its cast, body, unit, rule and look;
    /// `None`, with a warning, where there is no room for it at its radius.
    fn npc(&self, commands: &mut Commands, kind: NpcKind, at: [f32; 2]) -> Option<Entity> {
        let radius = kind.radius();
        if !self.grid.passable(at, radius) {
            warn!(
                "No room for a {} at ({:.0}, {:.0})",
                kind.name(),
                at[0],
                at[1]
            );
            return None;
        }
        let transform = Transform::from_xyz(at[0], self.heights.height_at(at), at[1]);
        let mut npc = commands.spawn((
            Cast(kind),
            Npc::new(kind.walk(), kind.run()),
            Body {
                radius,
                tags: kind.tags(),
            },
            Unit::new(radius),
            transform,
            // So that the body index and the paths see the pose in their first
            // frame, not the origin.
            GlobalTransform::from(transform),
        ));
        if let Some(look) = self.look {
            let look = look.of(kind);
            npc.insert((
                Mesh3d(look.mesh.clone()),
                MeshMaterial3d(look.material.clone()),
            ));
        }
        if let Some(rule) = kind.reaction() {
            npc.insert(Reacts::new(rule));
        }
        Some(npc.id())
    }

    /// An NPC walking `route` from `partway` of its first pass along it, or from
    /// its first point; it keeps the route, for turning back.
    fn walker(
        &self,
        commands: &mut Commands,
        kind: NpcKind,
        route: Route,
        partway: Option<f32>,
    ) -> Option<Entity> {
        let (walk, at) = match partway {
            Some(fraction) => WalkRoute::part_way(route.clone(), fraction),
            None => (WalkRoute::new(route.clone()), route.points()[0]),
        };
        let npc = self.npc(commands, kind, at)?;
        commands.entity(npc).insert((walk, HomeRoute(route)));
        Some(npc)
    }

    /// `count` deer on small loops round `centre`, each at its loop's first
    /// point; how many found room.
    fn herd(&self, commands: &mut Commands, count: usize, centre: [f32; 2]) -> usize {
        let mut placed = 0;
        for points in npcs::herd_loops(count, centre) {
            let route = loop_route(points, "a herd loop");
            if self.walker(commands, NpcKind::Deer, route, None).is_some() {
                placed += 1;
            }
        }
        placed
    }
}

/// The loop through `points`, which the demo's own data always makes a route.
fn loop_route(points: Vec<[f32; 2]>, name: &str) -> Route {
    Route::new(points, Ends::Loop).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Puts `count` deer on small loops round `centre`, as the `herd` verb asks;
/// how many found room.
pub(crate) fn spawn_herd(
    commands: &mut Commands,
    look: Option<&NpcLook>,
    grid: &Grid,
    heights: &Heightfield,
    count: usize,
    centre: [f32; 2],
) -> usize {
    Placement {
        look,
        grid,
        heights,
    }
    .herd(commands, count, centre)
}

/// Adds the demo's walkers: their looks, the cast put out on entering play when
/// `spawn_demo`, and the motor that moves them as `gt_npc` asks.
pub(crate) fn add_npcs(app: &mut App, spawn_demo: bool) {
    app.add_systems(
        Startup,
        make_look.run_if(resource_exists::<Assets<StandardMaterial>>),
    )
    .add_systems(
        Update,
        (move_npcs.after(PathSystems), time_news).run_if(in_state(AppState::Playing)),
    );
    if spawn_demo {
        app.add_systems(OnEnter(AppState::Playing), spawn_cast);
    }
}

fn make_look(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let mut look = |kind: NpcKind| {
        let radius = kind.radius();
        // A person's height, however wide, standing on the ground.
        let length = 1.0;
        let mesh: Mesh = Capsule3d::new(radius, length).into();
        KindLook {
            mesh: meshes.add(mesh.translated_by(Vec3::Y * (length / 2.0 + radius))),
            material: materials.add(colour(kind)),
        }
    };
    commands.insert_resource(NpcLook {
        townsperson: look(NpcKind::Townsperson),
        leader: look(NpcKind::CaravanLeader),
        caravan: look(NpcKind::Caravan),
        deer: look(NpcKind::Deer),
        wolf: look(NpcKind::Wolf),
    });
}

/// Puts the demo's cast on the ground, once the walk grid and the heights are
/// there: the town's walkers, the caravan, the herd and the wolves.
fn spawn_cast(
    mut commands: Commands,
    look: Option<Res<NpcLook>>,
    grid: Res<NavGrid>,
    heights: Res<TerrainHeights>,
) {
    let place = Placement {
        look: look.as_deref(),
        grid: &grid,
        heights: &heights.0,
    };

    // Eight townsfolk, four each way round the loop, so that they meet and pass.
    let town = loop_route(npcs::town_loop(), "the town's loop");
    for fraction in TOWN_FORWARD {
        place.walker(
            &mut commands,
            NpcKind::Townsperson,
            town.clone(),
            Some(fraction),
        );
    }
    let back = town.reversed();
    for fraction in TOWN_BACK {
        place.walker(
            &mut commands,
            NpcKind::Townsperson,
            back.clone(),
            Some(fraction),
        );
    }

    // Two more walk the street, resting at its ends.
    let street = Route::new(npcs::street(), Ends::BackAndForth)
        .and_then(|route| route.resting(STREET_REST_S))
        .unwrap_or_else(|error| panic!("the street: {error}"));
    for fraction in STREET_STARTS {
        place.walker(
            &mut commands,
            NpcKind::Townsperson,
            street.clone(),
            Some(fraction),
        );
    }

    // The caravan: its leader takes the town's way round, its followers wind
    // after it on its trail.
    let points = npcs::caravan_loop();
    let route = loop_route(points.clone(), "the caravan's loop");
    if let Some(leader) = place.walker(&mut commands, NpcKind::CaravanLeader, route, None) {
        commands.entity(leader).insert((
            Pathed,
            NavAgent {
                radius: NpcKind::CaravanLeader.radius(),
            },
        ));
        // Behind: back along the loop from its first point.
        let behind =
            (Vec2::from_array(points[0]) - Vec2::from_array(points[1])).normalize_or_zero();
        for step in 1..=FOLLOWERS {
            let at = Vec2::from_array(points[0]) + behind * FOLLOW_GAP * step as f32;
            if let Some(follower) = place.npc(&mut commands, NpcKind::Caravan, at.to_array()) {
                commands
                    .entity(follower)
                    .insert(Follow::new(leader, FOLLOW_GAP));
            }
        }
    }

    // The herd, each on its own small loop, and the wolves round them.
    for points in npcs::deer_loops() {
        let route = loop_route(points, "a deer's loop");
        place.walker(&mut commands, NpcKind::Deer, route, None);
    }
    let wolves = loop_route(npcs::wolf_loop(), "the wolves' loop");
    for fraction in WOLF_STARTS {
        place.walker(&mut commands, NpcKind::Wolf, wolves.clone(), Some(fraction));
    }
}

/// What an NPC is moved from: its body, the move it was given, the order and
/// the field's direction when it has them, its push away from other bodies, and
/// the pose to move.
type Mover<'a> = (
    &'a Body,
    &'a NpcMove,
    Option<&'a NavOrder>,
    Option<&'a NavDirection>,
    &'a Separation,
    &'a mut Transform,
);

/// Steps each NPC as `gt_npc` and the paths asked: along the field while it has
/// an order, at the speed its behaviour asked for, else by its own velocity;
/// over the ground's cost, out of solids, on the map and at the ground's
/// height, as the units move.
fn move_npcs(
    time: Res<Time>,
    grid: Res<NavGrid>,
    solids: Res<SolidIndex>,
    heights: Res<TerrainHeights>,
    mut npcs: Query<Mover>,
) {
    let dt = time.delta_secs();
    for (body, wanted, order, direction, separation, mut transform) in &mut npcs {
        let at = transform.translation.xz().to_array();
        let velocity = match (order, direction) {
            (Some(_), Some(direction)) => direction.0 * wanted.velocity.length(),
            _ => wanted.velocity,
        };
        let moved = move_body(
            at,
            body.radius,
            velocity.normalize_or_zero().to_array(),
            velocity.length(),
            dt,
            separation.0.to_array(),
            &grid,
            &solids,
            &heights,
        );
        transform.translation = Vec3::new(moved.at[0], moved.ground, moved.at[1]);
    }
}

/// Counts down each building's time as news, and takes its `BUILDING` tag when
/// that runs out, so that nobody gathers at it again.
fn time_news(
    time: Res<Time>,
    mut commands: Commands,
    mut news: Query<(Entity, &mut News, Option<&mut Body>)>,
) {
    let dt = time.delta_secs();
    for (entity, mut news, body) in &mut news {
        news.left_s -= dt;
        if news.left_s > 0.0 {
            continue;
        }
        if let Some(mut body) = body {
            body.tags &= !npcs::BUILDING;
        }
        commands.entity(entity).remove::<News>();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use gt_collision::{CollisionPlugin, Footprint, Shape, Solid};
    use gt_npc::{NpcPlugin, NpcSystems};
    use gt_path::{MoveOrder, PathPlugin};
    use gt_terrain::Layout;

    use super::*;
    use crate::buildings::{Building, add_buildings};
    use crate::nav::fill_rect;
    use crate::play;
    use crate::units::{UnitKind, unit_bundle};
    use crate::walk::Rect;
    use crate::{BeforePathPlanning, land};

    const FRAME: Duration = Duration::from_millis(50);
    /// Some 90 times what the plan of a short leg takes.
    const MAX_UPDATES: usize = 500;

    fn flat(_: [f32; 2]) -> f32 {
        0.0
    }

    /// A playing app on a flat map of `size` m, with the NPCs' systems, the walk
    /// grid and the paths, in frames of 50 ms. The demo's cast is left out:
    /// each test puts out what it needs.
    fn app(size: f32) -> App {
        let map = Layout {
            size,
            ..Layout::default()
        };
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            StatesPlugin,
            CollisionPlugin::new(),
            PathPlugin::new(map.min_corner(), map.size),
            NpcPlugin::new(),
        ))
        .insert_state(AppState::Playing)
        .insert_resource(TerrainHeights(Heightfield::build(map, &flat)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        app.configure_sets(
            Update,
            (
                NpcSystems
                    .run_if(in_state(AppState::Playing))
                    .before(BeforePathPlanning),
                BeforePathPlanning.before(PathSystems),
            ),
        );
        add_npcs(&mut app, false);
        // The first frame of an app takes no time.
        app.update();
        app
    }

    /// An app of the demo's own size, which the cast is put out in on entering
    /// play when `spawn_demo`, still loading.
    fn demo_app(spawn_demo: bool) -> App {
        let map = Layout {
            size: 1024.0,
            ..Layout::default()
        };
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            StatesPlugin,
            CollisionPlugin::new(),
            PathPlugin::new(map.min_corner(), map.size),
            NpcPlugin::new(),
        ))
        .init_state::<AppState>()
        .insert_resource(TerrainHeights(Heightfield::build(map, &flat)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        app.configure_sets(
            Update,
            (
                NpcSystems
                    .run_if(in_state(AppState::Playing))
                    .before(BeforePathPlanning),
                BeforePathPlanning.before(PathSystems),
            ),
        );
        add_npcs(&mut app, spawn_demo);
        play_ground(&mut app);
        app
    }

    /// Fills the walk grid round the town and the meadow, as the load fill does.
    fn play_ground(app: &mut App) {
        fill(app, [-40.0, -350.0], [500.0, 20.0]);
    }

    /// Fills the walk grid from the ground and the solids indexed so far.
    fn fill(app: &mut App, min: [f32; 2], max: [f32; 2]) {
        app.world_mut()
            .run_system_cached_with(
                |In(rect): In<Rect>,
                 mut grid: ResMut<NavGrid>,
                 heights: Res<TerrainHeights>,
                 solids: Res<SolidIndex>| {
                    fill_rect(&mut grid, &heights, &solids, rect);
                },
                Rect { min, max },
            )
            .expect("the system runs");
    }

    /// Fills the whole walk grid.
    fn fill_whole_grid(app: &mut App) {
        let grid = app.world().resource::<NavGrid>();
        let (low, size) = (grid.low(), grid.size());
        fill(app, low, low.map(|c| c + size));
    }

    /// Puts an NPC out as the game does, walking `route` from `partway` of its
    /// first pass along it; `None` where there is no room.
    fn walker(app: &mut App, kind: NpcKind, route: Route, partway: Option<f32>) -> Option<Entity> {
        app.world_mut()
            .run_system_cached_with(
                |In((kind, route, partway)): In<(NpcKind, Route, Option<f32>)>,
                 mut commands: Commands,
                 grid: Res<NavGrid>,
                 heights: Res<TerrainHeights>| {
                    Placement {
                        look: None,
                        grid: &grid,
                        heights: &heights.0,
                    }
                    .walker(&mut commands, kind, route, partway)
                },
                (kind, route, partway),
            )
            .expect("the system runs")
    }

    /// The NPCs there are, by the name of their kind.
    fn counts(app: &mut App) -> BTreeMap<&'static str, usize> {
        let world = app.world_mut();
        let mut counts = BTreeMap::new();
        for (cast, _) in world.query::<(&Cast, &Npc)>().iter(world) {
            *counts.entry(cast.0.name()).or_insert(0) += 1;
        }
        counts
    }

    fn at(app: &App, entity: Entity) -> [f32; 2] {
        app.world()
            .get::<Transform>(entity)
            .expect("a transform")
            .translation
            .xz()
            .to_array()
    }

    fn play_to_playing(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Playing);
        app.update();
    }

    #[test]
    fn the_demo_cast_is_spawned_on_entering_playing() {
        let mut app = demo_app(true);
        for _ in 0..3 {
            app.update();
        }
        assert!(counts(&mut app).is_empty(), "spawned while loading");

        play_to_playing(&mut app);
        let cast = counts(&mut app);
        assert_eq!(cast.get("townsperson"), Some(&10), "{cast:?}");
        assert_eq!(cast.get("caravan"), Some(&5), "{cast:?}");
        assert_eq!(cast.get("deer"), Some(&12), "{cast:?}");
        assert_eq!(cast.get("wolf"), Some(&2), "{cast:?}");

        // One pathed leader, with four followers on its trail.
        let world = app.world_mut();
        let leaders: Vec<NpcKind> = world
            .query::<(&Cast, &Pathed)>()
            .iter(world)
            .map(|(cast, _)| cast.0)
            .collect();
        assert_eq!(leaders, [NpcKind::CaravanLeader]);
        let followers: Vec<NpcKind> = world
            .query::<(&Cast, &Follow)>()
            .iter(world)
            .map(|(cast, _)| cast.0)
            .collect();
        assert_eq!(followers, [NpcKind::Caravan; 4]);

        // Every walker keeps the route it was given, for turning back: the ten
        // townsfolk, the leader, the twelve deer and the two wolves.
        let homes: Vec<usize> = world
            .query::<&HomeRoute>()
            .iter(world)
            .map(|home| home.0.points().len())
            .collect();
        assert_eq!(homes.len(), 25);
        assert!(homes.iter().all(|&points| points >= 2), "{homes:?}");

        let mut app = demo_app(false);
        play_to_playing(&mut app);
        assert!(counts(&mut app).is_empty(), "--no-npcs put a cast out");
    }

    #[test]
    fn npcs_move_by_their_velocity_and_stay_out_of_solids() {
        let mut app = app(128.0);
        // A solid the third walker's way goes through, and a strip of ground
        // that costs twice as much along the second's.
        let transform = Transform::from_xyz(0.0, 0.0, 0.0);
        app.world_mut().spawn((
            Solid(Shape::Rect { half: [2.0, 2.0] }),
            transform,
            GlobalTransform::from(transform),
        ));
        for _ in 0..2 {
            app.update();
        }
        fill_whole_grid(&mut app);
        app.world_mut()
            .resource_mut::<NavGrid>()
            .fill([-64.0, 8.0], [64.0, 12.0], |_| 2);

        let kind = NpcKind::Townsperson;
        let route = |from: [f32; 2], to: [f32; 2]| {
            Route::new(vec![from, to], Ends::BackAndForth).expect("a route")
        };
        let open = walker(&mut app, kind, route([-40.0, -20.0], [40.0, -20.0]), None)
            .expect("room for the walker");
        let slow = walker(&mut app, kind, route([-40.0, 10.0], [40.0, 10.0]), None)
            .expect("room for the slow walker");
        let walled = walker(&mut app, kind, route([-6.0, 0.0], [6.0, 0.0]), None)
            .expect("room for the walled walker");

        let wall = Footprint::new(Shape::Rect { half: [2.0, 2.0] }, [0.0, 0.0], 0.0);
        for _ in 0..60 {
            app.update();
            let gap = wall.distance(at(&app, walled));
            assert!(gap >= kind.radius() - 0.05, "{gap} m from the solid");
        }
        // It walked up to the wall and was held there, not stopped short of it.
        let held = wall.distance(at(&app, walled));
        assert!(held < 2.0, "held {held} m from the solid");
        let dt = FRAME.as_secs_f32();
        for (npc, speed) in [(open, kind.walk()), (slow, kind.walk() / 2.0)] {
            let before = at(&app, npc);
            app.update();
            let after = at(&app, npc);
            let moved = (after[0] - before[0]).hypot(after[1] - before[1]);
            let wanted = speed * dt;
            assert!((moved - wanted).abs() < 1e-3, "{moved} m, not {wanted}");
        }
    }

    /// Asks its NPC for this velocity every frame, as a route or a reaction
    /// would.
    #[derive(Component)]
    struct Push(Vec2);

    fn push(mut pushes: Query<(&Push, &mut NpcMove)>) {
        for (push, mut wanted) in &mut pushes {
            wanted.velocity = push.0;
        }
    }

    #[test]
    fn a_pathed_npc_uses_the_field() {
        let mut app = app(128.0);
        fill_whole_grid(&mut app);
        let route = Route::new(vec![[-5.0, 0.0], [25.0, 0.0]], Ends::Loop).expect("a route");
        let npc = walker(&mut app, NpcKind::Deer, route, None).expect("room for the walker");
        app.world_mut().entity_mut(npc).insert((
            NavAgent {
                radius: NpcKind::Deer.radius(),
            },
            Push(Vec2::ZERO),
        ));
        app.add_systems(Update, push.after(NpcSystems).before(move_npcs));
        app.world_mut().write_message(MoveOrder {
            units: vec![npc],
            to: Vec2::new(30.0, 0.0),
        });
        // Until the plan is in, and with the NPC asking for no step of its own.
        let planned = (0..MAX_UPDATES).any(|_| {
            app.update();
            app.world()
                .get::<NavOrder>(npc)
                .and_then(NavOrder::field)
                .is_some()
        });
        assert!(planned, "no plan at all");
        assert_eq!(at(&app, npc), [-5.0, 0.0], "it walked before the plan");

        // Asking for a step along z, it goes the field's way, at that speed.
        app.world_mut().get_mut::<Push>(npc).expect("a push").0 = Vec2::new(0.0, 3.0);
        app.update();
        let before = at(&app, npc);
        app.update();
        let moved = Vec2::from_array(at(&app, npc)) - Vec2::from_array(before);
        let wanted = 3.0 * FRAME.as_secs_f32();
        assert!((moved.x - wanted).abs() < 1e-3, "{moved} m, not {wanted}");
        assert!(moved.y.abs() < 1e-3, "{moved}");
    }

    #[test]
    fn news_runs_out() {
        let mut app = play::tests::app("0 build 10 10 12 12");
        add_npcs(&mut app, false);
        play::tests::run(&mut app, 1);
        let building = only_building(&mut app);
        let news = app.world().get::<News>(building).expect("news").left_s;
        assert!((19.8..=20.0).contains(&news), "{news} s of news");
        assert_ne!(tags(&app, building) & npcs::BUILDING, 0, "no tag");

        // Still news before its 20 s are up, and not after: frames of 100 ms.
        play::tests::run(&mut app, 194);
        assert!(
            app.world().get::<News>(building).is_some(),
            "the news ran out"
        );
        assert_ne!(
            tags(&app, building) & npcs::BUILDING,
            0,
            "no tag after 19 s"
        );
        play::tests::run(&mut app, 10);
        assert!(app.world().get::<News>(building).is_none(), "still news");
        assert_eq!(tags(&app, building) & npcs::BUILDING, 0, "still a tag");
    }

    /// The tag bits of a building's body.
    fn tags(app: &App, building: Entity) -> u32 {
        app.world().get::<Body>(building).expect("a body").tags
    }

    fn only_building(app: &mut App) -> Entity {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<Building>>()
            .single(world)
            .expect("one building")
    }

    #[test]
    fn player_units_and_placed_buildings_have_bodies() {
        // A player unit's body is what the deer flee from.
        let mut app = App::new();
        let unit = app
            .world_mut()
            .spawn(unit_bundle(UnitKind::Small, Vec3::new(1.0, 0.0, 2.0)))
            .id();
        let body = app.world().get::<Body>(unit).expect("a body");
        assert_eq!(
            (body.radius, body.tags),
            (UnitKind::Small.radius(), npcs::PLAYER)
        );

        // A building placed by the script's `build` is a disc of its
        // half-diagonal, and news.
        let mut app = play::tests::app("0 build 10 10 12 12");
        add_npcs(&mut app, false);
        play::tests::run(&mut app, 1);
        let building = only_building(&mut app);
        let body = app.world().get::<Body>(building).expect("a body");
        assert_eq!(body.tags, npcs::BUILDING);
        assert!((body.radius - 6.0 * std::f32::consts::SQRT_2).abs() < 1e-4);
        assert!(app.world().get::<News>(building).is_some(), "no news");

        // The load's own sites are nobody's business: walkers in their corridor
        // would wait for them.
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            StatesPlugin,
            CollisionPlugin::new(),
        ))
        .init_resource::<Assets<Mesh>>()
        .init_state::<AppState>();
        add_buildings(&mut app);
        app.insert_resource(TerrainHeights(Heightfield::build(
            Layout::default(),
            &land::height,
        )));
        app.update();
        let world = app.world_mut();
        let mut sites = world.query_filtered::<Entity, With<Building>>();
        let sites: Vec<Entity> = sites.iter(world).collect();
        assert_eq!(sites.len(), 10);
        for site in sites {
            assert!(world.get::<Body>(site).is_none(), "a town site has a body");
        }
    }
}
