//! The demo's walkers on the ground: the cast put out when the game starts to
//! play, the motor that moves each one as `gt_npc` asks, the bridge that sends
//! the caravan's long legs through `gt_path`, the log the walks read, and a new
//! building's time as news.

use std::fmt::Debug;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use gt_collision::{Separation, SolidIndex, Unit};
use gt_npc::{
    Body, Ends, Follow, FollowEnded, Noticed, Npc, NpcMove, NpcState, NpcSystems, PointReached,
    React, ReactionEnded, Reacts, Route, RouteBlocked, RouteEnded, WalkRoute, WhenBlocked,
};
use gt_path::{Grid, MoveOrder, NavAgent, NavDirection, NavGrid, NavOrder, PathSystems};
use gt_terrain::{Heightfield, TerrainHeights};

use crate::buildings::Building;
use crate::npcs::{self, NpcKind};
use crate::units::{UnitKind, move_body, move_units};
use crate::{AppState, BeforePathPlanning};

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

/// The caravan's leader: its long legs go through `gt_path`.
#[derive(Component)]
pub(crate) struct Pathed;

/// How far a route's next point must be from the one the paths were ordered to
/// before they are ordered there again, metres.
const NEW_POINT: f32 = 0.5;

/// The point the paths were last sent to on a pathed leg, and the `stop_gap`
/// the NPC walked it with: that gap comes back when the leg is done.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct SentLeg {
    /// The point ordered.
    pub to: Vec2,
    /// The `stop_gap` to give back.
    pub stop_gap: f32,
}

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
            no_room(kind, at);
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
    /// its first point; it turns back when its way stays blocked.
    fn walker(
        &self,
        commands: &mut Commands,
        kind: NpcKind,
        route: Route,
        partway: Option<f32>,
    ) -> Option<Entity> {
        let (walk, at) = match partway {
            Some(fraction) => WalkRoute::part_way(route, fraction),
            None => {
                let first = route.points()[0];
                (WalkRoute::new(route), first)
            }
        };
        let npc = self.npc(commands, kind, at)?;
        commands
            .entity(npc)
            .insert(walk.when_blocked(WhenBlocked::TurnBack));
        Some(npc)
    }

    /// `count` deer on small loops round `centre`, each at its loop's first
    /// point; how many found room.
    fn herd(&self, commands: &mut Commands, count: usize, centre: [f32; 2]) -> usize {
        let mut placed = 0;
        for points in npcs::herd_loops(count, centre) {
            // The script's centre may be so far out that two corners of a loop
            // round to the same point, which is no route.
            let first = points[0];
            let Ok(route) = Route::new(points, Ends::Loop) else {
                no_room(NpcKind::Deer, first);
                continue;
            };
            if self.walker(commands, NpcKind::Deer, route, None).is_some() {
                placed += 1;
            }
        }
        placed
    }
}

/// Says that an NPC of `kind` was left out: there is no ground for it at `at`.
fn no_room(kind: NpcKind, at: [f32; 2]) {
    warn!(
        "No room for a {} at ({:.0}, {:.0})",
        kind.name(),
        at[0],
        at[1]
    );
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
///
/// `gt_npc` steers only while playing, as the motor does, and only while there
/// is an `Npc`: without one, the units' bodies are not indexed every frame for
/// nothing. So the crate does not see the last `Npc` taken off a living entity;
/// the starter takes none off. It runs before the starter's own pre-path work,
/// so that its time is not charged to `path_ms`.
pub(crate) fn add_npcs(app: &mut App, spawn_demo: bool) {
    app.configure_sets(
        Update,
        NpcSystems
            .run_if(in_state(AppState::Playing))
            .run_if(any_with_component::<Npc>)
            .before(BeforePathPlanning),
    )
    .add_systems(
        Startup,
        make_look.run_if(resource_exists::<Assets<StandardMaterial>>),
    )
    .add_systems(
        Update,
        (
            // The bridge asks for what the crate wanted this frame, and the
            // paths plan from what it sends; the motor moves by the plan.
            bridge_paths.after(NpcSystems).before(PathSystems),
            log_npcs.after(NpcSystems),
            // Before the units' motor, so that the trace's `sim_ms` holds it.
            move_npcs.after(PathSystems).before(move_units),
            time_news,
        )
            .run_if(in_state(AppState::Playing))
            .run_if(crate::pause::gameplay_running),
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
        // Each follows the one put out before it: a column, not a bunch.
        let mut ahead = leader;
        for step in 1..=FOLLOWERS {
            let at = Vec2::from_array(points[0]) + behind * FOLLOW_GAP * step as f32;
            if let Some(follower) = place.npc(&mut commands, NpcKind::Caravan, at.to_array()) {
                commands
                    .entity(follower)
                    .insert(Follow::new(ahead, FOLLOW_GAP));
                ahead = follower;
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

/// What a pathed NPC is bridged from: what it is doing, the point it wants,
/// its own settings and the leg the paths were last told about.
type Pathing<'a> = (
    Entity,
    &'a NpcState,
    &'a NpcMove,
    &'a mut Npc,
    Option<&'a SentLeg>,
);

/// Sends a pathed NPC's next route point to `gt_path`, and keeps its
/// `NavOrder` only while it walks: a pathed leg never waits for bodies, since
/// the way the field finds round a building may brush ones its corridor would
/// stop for, and separation keeps them apart.
fn bridge_paths(
    mut commands: Commands,
    mut orders: MessageWriter<MoveOrder>,
    mut pathed: Query<Pathing, With<Pathed>>,
) {
    for (entity, state, wanted, mut npc, sent) in &mut pathed {
        let Some(to) = walking_point(state, wanted) else {
            // Off a pathed leg: the field is no guide, and the gap is its own
            // again.
            if let Some(sent) = sent {
                npc.stop_gap = sent.stop_gap;
                commands.entity(entity).try_remove::<(SentLeg, NavOrder)>();
            } else {
                commands.entity(entity).try_remove::<NavOrder>();
            }
            continue;
        };
        if sent.is_some_and(|sent| sent.to.distance(to) <= NEW_POINT) {
            // The same point as last frame: one order a leg, not one a frame.
            continue;
        }
        // The gap from before the leg's first order, which its other points
        // keep.
        let stop_gap = sent.map_or(npc.stop_gap, |sent| sent.stop_gap);
        npc.stop_gap = 0.0;
        commands.entity(entity).try_insert(SentLeg { to, stop_gap });
        orders.write(MoveOrder {
            units: vec![entity],
            to,
        });
    }
}

/// The point a pathed NPC is walking to, while it walks a route.
fn walking_point(state: &NpcState, wanted: &NpcMove) -> Option<Vec2> {
    match (state, wanted.toward) {
        (NpcState::Walking, Some(to)) => Some(to),
        _ => None,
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
    npcs.par_iter_mut().for_each(
        |(body, wanted, order, direction, separation, mut transform)| {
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
        },
    );
}

/// Writes the log lines a walk's evidence is read from: what an NPC noticed
/// and did about it, why its reaction, route or trail ended, a blocked walk,
/// and the caravan's points, which the walk greps for.
fn log_npcs(
    mut noticed: MessageReader<Noticed>,
    mut reactions: MessageReader<ReactionEnded>,
    mut routes: MessageReader<RouteEnded>,
    mut blocked: MessageReader<RouteBlocked>,
    mut follows: MessageReader<FollowEnded>,
    mut reached: MessageReader<PointReached>,
    kinds: Kinds,
) {
    for notice in noticed.read() {
        let Ok(reacts) = kinds.rules.get(notice.npc) else {
            continue;
        };
        let line = noticed_line(&kinds, reacts.rule().react, notice.npc, notice.what);
        info!("{line}");
    }
    for report in reactions.read() {
        let line = ended_line(&kinds, report.npc, "reaction", &report.end);
        info!("{line}");
    }
    for report in routes.read() {
        let line = ended_line(&kinds, report.npc, "route", &report.end);
        info!("{line}");
    }
    for report in blocked.read() {
        let line = blocked_line(&kinds, report.npc, report.then);
        info!("{line}");
    }
    for report in follows.read() {
        let line = ended_line(&kinds, report.npc, "follow", &report.end);
        info!("{line}");
    }
    for point in reached.read() {
        if kinds.leads(point.npc) {
            info!("Caravan reached point {}", point.index);
        }
    }
}

/// Who the log's entities are: an NPC's kind, or what else the demo gives a
/// body to; and each NPC's reaction rule.
#[derive(SystemParam)]
struct Kinds<'w, 's> {
    npcs: Query<'w, 's, (&'static Cast, Has<Pathed>)>,
    units: Query<'w, 's, &'static UnitKind>,
    buildings: Query<'w, 's, (), With<Building>>,
    rules: Query<'w, 's, &'static Reacts>,
}

impl Kinds<'_, '_> {
    /// What the log calls `entity`: its kind, `unit`, `building`, or `unknown`
    /// for an entity the demo gives no name to.
    fn name(&self, entity: Entity) -> &'static str {
        if let Ok((cast, _)) = self.npcs.get(entity) {
            cast.0.name()
        } else if self.units.contains(entity) {
            "unit"
        } else if self.buildings.contains(entity) {
            "building"
        } else {
            "unknown"
        }
    }

    /// Whether `entity` is the caravan's leader, whose points the log names.
    fn leads(&self, entity: Entity) -> bool {
        self.npcs.get(entity).is_ok_and(|(_, pathed)| pathed)
    }
}

/// `NPC 12v0 (deer) flees from 13v0 (unit)`: what an NPC noticed, and what it
/// does about it.
fn noticed_line(kinds: &Kinds, react: React, npc: Entity, what: Entity) -> String {
    let verb = match react {
        React::Flee => "flees from",
        React::Chase { .. } => "chases",
        React::Gather { .. } => "gathers at",
    };
    format!(
        "NPC {npc} ({}) {verb} {what} ({})",
        kinds.name(npc),
        kinds.name(what)
    )
}

/// `NPC 12v0 (deer) reaction ended: Expired`: one end, in the log's words.
fn ended_line(kinds: &Kinds, npc: Entity, what: &str, end: &impl Debug) -> String {
    format!("NPC {npc} ({}) {what} ended: {end:?}", kinds.name(npc))
}

/// A blocked walk that goes on. A turn back reads as a route's end with more to
/// say, which is what the walk greps for.
fn blocked_line(kinds: &Kinds, npc: Entity, then: WhenBlocked) -> String {
    let what = match then {
        WhenBlocked::TurnBack => "route ended: Blocked; turns back",
        // `End` ends the route instead, with a line of its own.
        WhenBlocked::WaitOn | WhenBlocked::End => "route blocked; waits on",
    };
    format!("NPC {npc} ({}) {what}", kinds.name(npc))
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

    use bevy::ecs::system::SystemState;
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use gt_collision::{CollisionPlugin, Footprint, Shape, Solid};
    use gt_npc::{FollowEnd, NpcPlugin, NpcStats, ReactionEnd, RouteEnd};
    use gt_path::{Arrived, MoveOrder, NavStats, PathFailed, PathPlugin};
    use gt_terrain::Layout;

    use super::*;
    use crate::buildings::{Building, add_buildings};
    use crate::land;
    use crate::nav::fill_rect;
    use crate::play;
    use crate::units::{Arrivals, UnitKind, add_units, unit_bundle};
    use crate::walk::Rect;

    const FRAME: Duration = Duration::from_millis(50);
    /// Some 90 times what the plan of a short leg takes.
    const MAX_UPDATES: usize = 500;
    /// The gap `Npc::new` keeps ahead, which a pathed leg gives up and gets
    /// back.
    const GAP: f32 = 1.2;
    /// Two laps of a small loop of three points, and room to spare, frames.
    const LAPS_UPDATES: usize = 1200;
    /// Enough updates for 400 frames and the plans between them.
    const PLANNING_UPDATES: usize = 100_000;
    /// The 120 s the caravan's first leg has, frames.
    const CARAVAN_UPDATES: usize = 2400;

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
        .init_resource::<crate::pause::PauseFrame>()
        .insert_resource(TerrainHeights(Heightfield::build(map, &flat)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        app.configure_sets(Update, BeforePathPlanning.before(PathSystems));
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
        .init_resource::<crate::pause::PauseFrame>()
        .insert_resource(TerrainHeights(Heightfield::build(map, &flat)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        app.configure_sets(Update, BeforePathPlanning.before(PathSystems));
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

        // One pathed leader, with four followers behind it.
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

        // Every walker turns back when blocked: the ten townsfolk, the leader,
        // the twelve deer and the two wolves.
        let turning = world
            .query::<&WalkRoute>()
            .iter(world)
            .filter(|walk| walk.blocked() == WhenBlocked::TurnBack)
            .count();
        assert_eq!(turning, 25);

        let mut app = demo_app(false);
        play_to_playing(&mut app);
        assert!(counts(&mut app).is_empty(), "--no-npcs put a cast out");
    }

    #[test]
    fn the_caravan_is_a_chain() {
        let mut app = demo_app(true);
        play_to_playing(&mut app);
        let world = app.world_mut();
        let mut ahead = world
            .query_filtered::<Entity, With<Pathed>>()
            .single(world)
            .expect("one pathed leader");
        let followers: Vec<(Entity, Entity)> = world
            .query::<(Entity, &Follow)>()
            .iter(world)
            .map(|(follower, follow)| (follow.leader(), follower))
            .collect();
        // Down the column from the leader: one behind each, a gap farther back,
        // give or take the step of the frame that put them out.
        let mut last = Vec2::from_array(at(&app, ahead));
        for place in 1..=FOLLOWERS {
            let behind: Vec<Entity> = followers
                .iter()
                .filter(|(leader, _)| *leader == ahead)
                .map(|&(_, follower)| follower)
                .collect();
            assert_eq!(behind.len(), 1, "place {place}: {followers:?}");
            ahead = behind[0];
            let spot = Vec2::from_array(at(&app, ahead));
            let gap = spot.distance(last);
            assert!((gap - FOLLOW_GAP).abs() < 0.5, "place {place}: {gap} m");
            last = spot;
        }
    }

    #[test]
    fn a_herd_at_an_absurd_spot_is_left_out() {
        let mut app = app(128.0);
        fill_whole_grid(&mut app);
        // At 1e30 corners of a loop fall together; 1e6 is only off the map.
        for centre in [[1e30, 0.0], [0.0, -1e30], [1e6, 0.0]] {
            let placed = app
                .world_mut()
                .run_system_cached_with(
                    |In(centre): In<[f32; 2]>,
                     mut commands: Commands,
                     grid: Res<NavGrid>,
                     heights: Res<TerrainHeights>| {
                        spawn_herd(&mut commands, None, &grid, &heights.0, 3, centre)
                    },
                    centre,
                )
                .expect("the system runs");
            assert_eq!(placed, 0, "{centre:?}");
        }
        assert!(counts(&mut app).is_empty(), "a deer was put out");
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
    fn rts_pause_holds_news_bridge_and_motor_on_the_opening_update() {
        use crate::tests::{Scratch, key};
        use bevy::input::ButtonState;
        let scratch = Scratch::new("pause-npc");
        let mut app = crate::input::tests::app(&scratch);
        app.add_plugins(NpcPlugin::new())
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        add_npcs(&mut app, false);
        fill_whole_grid(&mut app);
        let route = Route::new(vec![[-5.0, 0.0], [25.0, 0.0]], Ends::Loop).unwrap();
        let npc = walker(&mut app, NpcKind::Deer, route, None).unwrap();
        app.update();
        app.update();
        let before = at(&app, npc);
        assert!(app.world().get::<NpcMove>(npc).unwrap().velocity.length() > 0.0);
        app.world_mut().entity_mut(npc).insert((
            Pathed,
            NavAgent {
                radius: NpcKind::Deer.radius(),
            },
        ));
        let building = app.world_mut().spawn(News { left_s: 0.01 }).id();
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        app.update();
        assert!(app.world().get::<News>(building).is_some());
        assert!(app.world().get::<SentLeg>(npc).is_none());
        assert_eq!(at(&app, npc), before);
        key(&mut app, KeyCode::Escape, ButtonState::Released);
        app.update();
        crate::tests::tap(&mut app, KeyCode::Escape);
        assert!(app.world().get::<News>(building).is_none());
        assert!(app.world().get::<SentLeg>(npc).is_some());
        assert_ne!(at(&app, npc), before);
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
        // The field steers by its cells, so not quite along x.
        app.world_mut().get_mut::<Push>(npc).expect("a push").0 = Vec2::new(0.0, 3.0);
        app.update();
        let before = at(&app, npc);
        app.update();
        let moved = Vec2::from_array(at(&app, npc)) - Vec2::from_array(before);
        let wanted = 3.0 * FRAME.as_secs_f32();
        let field = app.world().get::<NavDirection>(npc).expect("a way").0;
        assert!(field.x > 0.9, "the field points {field}");
        assert!(
            moved.distance(field * wanted) < 1e-3,
            "{moved} m, not {wanted} m along {field}"
        );
    }

    /// `play`'s app, which builds by script, with `gt_npc` and the NPCs'
    /// systems, whose messages are the crate's.
    fn script_app(script: &str) -> App {
        let mut app = play::tests::app(script);
        app.add_plugins(NpcPlugin::new());
        add_npcs(&mut app, false);
        app
    }

    #[test]
    fn npcs_are_steered_only_while_there_is_one() {
        let mut app = app(128.0);
        fill_whole_grid(&mut app);
        // A time that no run of the set would leave.
        app.insert_resource(NpcStats {
            ms: -1.0,
            ..default()
        });
        app.update();
        let ms = app.world().resource::<NpcStats>().ms;
        assert_eq!(ms, -1.0, "the set ran with no NPC");

        spawn(&mut app, NpcKind::Deer, [0.0, 0.0]);
        app.update();
        assert_eq!(app.world().resource::<NpcStats>().npcs, 1);
    }

    #[test]
    fn news_runs_out() {
        let mut app = script_app("0 build 10 10 12 12");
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
        let mut app = script_app("0 build 10 10 12 12");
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

    /// One frame of an NPC, as the bridge and the crate left it.
    #[derive(Clone, Debug)]
    struct Leg {
        /// The point the crate asked it to walk to; `None` while it stands.
        toward: Option<Vec2>,
        /// What the crate says it is doing.
        state: NpcState,
        /// The space it keeps ahead of itself.
        stop_gap: f32,
        /// Whether an order still steers it.
        ordered: bool,
        /// The points ordered this frame.
        ordered_to: Vec<Vec2>,
        /// The points it reached this frame.
        reached: usize,
        /// How a walk ended this frame, wherever it was.
        ends: Vec<(Entity, RouteEnd)>,
        /// What a walk blocked this frame does, wherever it was.
        blocked: Vec<(Entity, WhenBlocked)>,
    }

    /// Updates the app one frame and reads what it left on `npc`, with every
    /// order, walk end and blocked walk the frame sent.
    fn step(app: &mut App, npc: Entity) -> Leg {
        app.update();
        let world = app.world_mut();
        let ordered_to: Vec<Vec2> = world
            .resource_mut::<Messages<MoveOrder>>()
            .drain()
            .filter(|order| order.units.contains(&npc))
            .map(|order| order.to)
            .collect();
        let reached = world
            .resource_mut::<Messages<PointReached>>()
            .drain()
            .filter(|point| point.npc == npc)
            .count();
        let ends: Vec<(Entity, RouteEnd)> = world
            .resource_mut::<Messages<RouteEnded>>()
            .drain()
            .map(|ended| (ended.npc, ended.end))
            .collect();
        let blocked: Vec<(Entity, WhenBlocked)> = world
            .resource_mut::<Messages<RouteBlocked>>()
            .drain()
            .map(|blocked| (blocked.npc, blocked.then))
            .collect();
        Leg {
            toward: world.get::<NpcMove>(npc).and_then(|wanted| wanted.toward),
            state: *world.get::<NpcState>(npc).expect("a state"),
            stop_gap: world.get::<Npc>(npc).expect("an npc").stop_gap,
            ordered: world.get::<NavOrder>(npc).is_some(),
            ordered_to,
            reached,
            ends,
            blocked,
        }
    }

    /// Parks a body on the ground: what NPCs wait for, and what nothing drives.
    fn park(app: &mut App, at: [f32; 2], radius: f32) {
        let transform = Transform::from_xyz(at[0], 0.0, at[1]);
        app.world_mut().spawn((
            Body { radius, tags: 0 },
            transform,
            GlobalTransform::from(transform),
        ));
    }

    /// Puts an NPC of `kind` out at `at`, as the demo does, with no route.
    fn spawn(app: &mut App, kind: NpcKind, at: [f32; 2]) -> Entity {
        app.world_mut()
            .run_system_cached_with(
                |In((kind, at)): In<(NpcKind, [f32; 2])>,
                 mut commands: Commands,
                 grid: Res<NavGrid>,
                 heights: Res<TerrainHeights>| {
                    Placement {
                        look: None,
                        grid: &grid,
                        heights: &heights.0,
                    }
                    .npc(&mut commands, kind, at)
                },
                (kind, at),
            )
            .expect("the system runs")
            .expect("room for the npc")
    }

    #[test]
    fn the_bridge_orders_each_new_point_once() {
        let mut app = app(256.0);
        fill_whole_grid(&mut app);
        // A three-point loop, small enough for two laps in a test.
        let points = [[0.0, 0.0], [12.0, 0.0], [6.0, 10.4]];
        let route = Route::new(points.to_vec(), Ends::Loop).expect("a loop");
        let npc =
            walker(&mut app, NpcKind::CaravanLeader, route, None).expect("room for the leader");
        app.world_mut().entity_mut(npc).insert((
            Pathed,
            NavAgent {
                radius: NpcKind::CaravanLeader.radius(),
            },
        ));

        // Two laps: the first point reached at the start, then six more.
        let mut frames = Vec::new();
        let mut reached = 0;
        for _ in 0..LAPS_UPDATES {
            let leg = step(&mut app, npc);
            reached += leg.reached;
            frames.push(leg);
            if reached == 2 * points.len() + 1 {
                break;
            }
        }
        assert_eq!(reached, 2 * points.len() + 1, "not two laps");

        // One order for each point the crate asks for, on the frame it asks:
        // none while the point stands, and none for a point already ordered.
        let mut before: Option<Vec2> = None;
        let mut points_ordered = 0;
        for (index, leg) in frames.iter().enumerate() {
            let changed = match (before, leg.toward) {
                (_, None) => false,
                (None, Some(_)) => true,
                (Some(from), Some(to)) => from.distance(to) > NEW_POINT,
            };
            let expected: Vec<Vec2> = match leg.toward {
                Some(to) if changed => vec![to],
                _ => Vec::new(),
            };
            assert_eq!(leg.ordered_to, expected, "frame {index}: {leg:?}");
            points_ordered += usize::from(changed);
            before = leg.toward;
        }
        assert!(
            points_ordered >= 2 * points.len(),
            "{points_ordered} points in two laps"
        );

        // A rest takes the order away and gives the gap back; walking on
        // orders the point it was on once more, not once a frame.
        let point = frames.last().expect("a frame").toward.expect("a point");
        app.world_mut()
            .get_mut::<WalkRoute>(npc)
            .expect("a walk")
            .pause(0.3);
        let resting = step(&mut app, npc);
        assert_eq!(resting.state, NpcState::Resting, "{resting:?}");
        assert!(!resting.ordered, "an order while resting: {resting:?}");
        assert!(resting.ordered_to.is_empty(), "{resting:?}");
        assert_eq!(resting.stop_gap, GAP, "the gap never came back");

        let mut after = Vec::new();
        for _ in 0..MAX_UPDATES {
            let leg = step(&mut app, npc);
            // The rest stands still, and walking on heads for the same point;
            // a point it reaches instead is the next stretch.
            if leg.toward.is_some_and(|to| to != point) {
                break;
            }
            after.push(leg);
        }
        let ordered: Vec<&Leg> = after
            .iter()
            .filter(|leg| !leg.ordered_to.is_empty())
            .collect();
        assert_eq!(ordered.len(), 1, "the walk on again: {after:?}");
        assert_eq!(ordered[0].ordered_to, [point]);
    }

    #[test]
    fn a_pathed_leg_never_waits_and_restores_its_gap() {
        let mut app = app(256.0);
        fill_whole_grid(&mut app);
        let straight =
            |z: f32| Route::new(vec![[0.0, z], [100.0, z]], Ends::Stop).expect("a route");
        let leader = walker(&mut app, NpcKind::CaravanLeader, straight(0.0), None)
            .expect("room for the leader");
        app.world_mut().entity_mut(leader).insert((
            Pathed,
            NavAgent {
                radius: NpcKind::CaravanLeader.radius(),
            },
        ));
        // A walker on no pathed leg: what the leader's leg would do without the
        // rule.
        let plain = walker(&mut app, NpcKind::Townsperson, straight(40.0), None)
            .expect("room for the plain walker");
        // The leader keeps 1.2 m ahead: a body 5 m ahead is in its corridor by
        // the time it walks there, and one 3 m ahead of the townsperson in its
        // own. They start out of reach, so no frame is decided before the
        // bridge's first order.
        park(&mut app, [5.0, 0.0], 0.5);
        park(&mut app, [3.0, 40.0], 0.5);

        // 12 s: the wait that blocks a walk is 10.
        let mut ends = Vec::new();
        let mut blocked = Vec::new();
        for _ in 0..240 {
            let leg = step(&mut app, leader);
            ends.extend(leg.ends.iter().copied());
            blocked.extend(leg.blocked.iter().copied());
            assert_ne!(leg.state, NpcState::Waiting, "the pathed leg waited");
            if leg.ordered {
                assert_eq!(leg.stop_gap, 0.0, "the gap of a pathed leg");
            }
        }
        assert_eq!(
            blocked,
            [(plain, WhenBlocked::TurnBack)],
            "the plain walker"
        );
        assert!(
            ends.iter().all(|(npc, _)| *npc != leader),
            "the pathed walker ended a walk: {ends:?}"
        );

        // It rests, and the gap comes back with the order gone.
        app.world_mut()
            .get_mut::<WalkRoute>(leader)
            .expect("a walk")
            .pause(0.2);
        let resting = step(&mut app, leader);
        assert_eq!(resting.state, NpcState::Resting, "{resting:?}");
        assert_eq!(resting.stop_gap, GAP, "the gap never came back");
        assert!(!resting.ordered, "an order while resting: {resting:?}");
        assert!(app.world().get::<SentLeg>(leader).is_none(), "a leg kept");
    }

    /// A street of 20 m across the origin, walked there and back.
    fn short_street() -> Route {
        Route::new(vec![[-10.0, 0.0], [10.0, 0.0]], Ends::BackAndForth).expect("a street")
    }

    /// Steps until a walk is blocked, which must be `npc`'s and turn back, then
    /// 3 s more: it must head for `behind`, the end it came from, and get away
    /// from the body at the origin.
    fn assert_turns_back(app: &mut App, npc: Entity, behind: [f32; 2]) {
        let mut blocked = Vec::new();
        for _ in 0..MAX_UPDATES {
            let leg = step(app, npc);
            assert!(leg.ends.is_empty(), "a walk ended: {:?}", leg.ends);
            blocked = leg.blocked;
            if !blocked.is_empty() {
                break;
            }
        }
        assert_eq!(blocked, [(npc, WhenBlocked::TurnBack)]);

        let walk = app.world().get::<WalkRoute>(npc).expect("no walk");
        assert_eq!(walk.route().points()[walk.next_point()], behind);

        let before = Vec2::from_array(at(app, npc)).length();
        for _ in 0..60 {
            step(app, npc);
        }
        let away = Vec2::from_array(at(app, npc)).length() - before;
        assert!(away > 1.0, "not away from the body: {away} m");
    }

    #[test]
    fn a_blocked_walker_turns_back() {
        // On the way out, part-way along its first leg as the demo's street
        // walkers start, so that it has reached no point yet.
        let mut app_out = app(256.0);
        fill_whole_grid(&mut app_out);
        let npc = walker(
            &mut app_out,
            NpcKind::Townsperson,
            short_street(),
            Some(0.25),
        )
        .expect("room for the walker");
        park(&mut app_out, [0.0, 0.0], 0.5);
        assert_turns_back(&mut app_out, npc, [-10.0, 0.0]);

        // On the way home: out to the far end first, then the body is put in
        // its way back.
        let mut app = app(256.0);
        fill_whole_grid(&mut app);
        let npc = walker(&mut app, NpcKind::Townsperson, short_street(), None)
            .expect("room for the walker");
        let mut reached = 0;
        for _ in 0..MAX_UPDATES {
            reached += step(&mut app, npc).reached;
            if reached == 2 {
                break;
            }
        }
        assert_eq!(reached, 2, "it never reached the far end");
        park(&mut app, [0.0, 0.0], 0.5);
        assert_turns_back(&mut app, npc, [10.0, 0.0]);

        let mut state = SystemState::<Kinds>::new(app.world_mut());
        let kinds = state.get_mut(app.world_mut()).expect("the log's queries");
        let line = blocked_line(&kinds, npc, WhenBlocked::TurnBack);
        assert!(line.ends_with("route ended: Blocked; turns back"), "{line}");
        assert!(line.contains("(townsperson)"), "{line}");
        let line = blocked_line(&kinds, npc, WhenBlocked::WaitOn);
        assert!(line.ends_with("route blocked; waits on"), "{line}");
        let line = ended_line(&kinds, npc, "route", &RouteEnd::Stuck);
        assert!(line.ends_with("route ended: Stuck"), "{line}");
    }

    #[test]
    fn the_log_names_the_cause_and_the_kinds() {
        let mut app = app(256.0);
        fill_whole_grid(&mut app);
        // A deer that notices a player unit, and a townsperson that gathers at
        // a building, with the rules their kinds give them.
        let deer = spawn(&mut app, NpcKind::Deer, [0.0, 0.0]);
        let townsperson = spawn(&mut app, NpcKind::Townsperson, [40.0, 0.0]);
        let unit = app
            .world_mut()
            .spawn(unit_bundle(UnitKind::Small, Vec3::new(3.0, 0.0, 0.0)))
            .id();
        let transform = Transform::from_xyz(50.0, 0.0, 0.0);
        let building = app
            .world_mut()
            .spawn((
                Building,
                Body {
                    radius: 6.0,
                    tags: npcs::BUILDING,
                },
                transform,
                GlobalTransform::from(transform),
            ))
            .id();

        let mut noticed = Vec::new();
        for _ in 0..40 {
            app.update();
            noticed.extend(
                app.world_mut()
                    .resource_mut::<Messages<Noticed>>()
                    .drain()
                    .map(|notice| (notice.npc, notice.what)),
            );
            if noticed.len() >= 2 {
                break;
            }
        }
        assert_eq!(noticed.len(), 2, "{noticed:?}");

        let reacts: Vec<React> = noticed
            .iter()
            .map(|(npc, _)| {
                app.world()
                    .get::<Reacts>(*npc)
                    .expect("a rule")
                    .rule()
                    .react
            })
            .collect();
        let mut state = SystemState::<Kinds>::new(app.world_mut());
        let kinds = state.get_mut(app.world_mut()).expect("the log's queries");
        let lines: Vec<String> = noticed
            .iter()
            .zip(reacts)
            .map(|(&(npc, what), react)| noticed_line(&kinds, react, npc, what))
            .collect();
        let flees = format!("NPC {deer} (deer) flees from {unit} (unit)");
        assert!(lines.contains(&flees), "{lines:?}");
        let gathers = format!("NPC {townsperson} (townsperson) gathers at {building} (building)");
        assert!(lines.contains(&gathers), "{lines:?}");
        assert_eq!(
            ended_line(&kinds, deer, "reaction", &ReactionEnd::Expired),
            format!("NPC {deer} (deer) reaction ended: Expired")
        );
        assert_eq!(
            ended_line(&kinds, deer, "follow", &FollowEnd::LeaderGone),
            format!("NPC {deer} (deer) follow ended: LeaderGone")
        );
        assert!(!kinds.leads(townsperson), "a walker is a caravan leader");
    }

    #[test]
    fn the_cast_does_not_hold_back_the_units_arrival_line() {
        let mut app = demo_app(true);
        add_units(&mut app);
        play_to_playing(&mut app);
        let leader = {
            let world = app.world_mut();
            world
                .query_filtered::<Entity, With<Pathed>>()
                .single(world)
                .expect("one pathed leader")
        };
        let unit = app
            .world_mut()
            .spawn(unit_bundle(UnitKind::Small, Vec3::new(0.0, 0.0, -100.0)))
            .id();
        app.world_mut().write_message(MoveOrder {
            units: vec![unit],
            to: Vec2::new(6.0, -100.0),
        });

        // No time passes while paths are being planned, so that nothing here
        // depends on how long that takes.
        let mut frames = 0;
        for _ in 0..PLANNING_UPDATES {
            let stats = app.world().resource::<NavStats>();
            let planning = stats.queued + stats.running > 0;
            let frame = if planning {
                std::thread::yield_now();
                Duration::ZERO
            } else {
                frames += 1;
                FRAME
            };
            app.insert_resource(TimeUpdateStrategy::ManualDuration(frame));
            app.update();
            if app.world().resource::<Arrivals>().announced > 0 || frames == 400 {
                break;
            }
        }
        // The caravan's leader is on its way as the line is said.
        assert!(app.world().get::<NavOrder>(leader).is_some(), "no order");
        let counts = |app: &App| {
            let arrivals = app.world().resource::<Arrivals>();
            (
                arrivals.arrived,
                arrivals.held_back,
                arrivals.failed,
                arrivals.announced,
            )
        };
        assert_eq!(counts(&app), (1, 0, 0, 1));

        // Nor is the end of the leader's own order a unit's.
        app.world_mut().write_message(Arrived {
            unit: leader,
            held_back: false,
        });
        app.world_mut().write_message(PathFailed { unit: leader });
        app.update();
        assert_eq!(counts(&app), (1, 0, 0, 1));
    }

    #[test]
    fn the_caravan_comes_through_its_pathed_leg() {
        let mut app = demo_app(true);
        // The town's houses, as the load puts them out, so that the first leg
        // must go round them.
        for site in crate::sites::town() {
            let [x, z] = site.at;
            let transform = Transform::from_xyz(x, 0.0, z);
            app.world_mut().spawn((
                Solid(Shape::Rect { half: site.half }),
                transform,
                GlobalTransform::from(transform),
            ));
        }
        for _ in 0..2 {
            app.update();
        }
        fill_whole_grid(&mut app);
        play_to_playing(&mut app);

        let leader = {
            let world = app.world_mut();
            world
                .query_filtered::<Entity, With<Pathed>>()
                .single(world)
                .expect("one pathed leader")
        };
        let followers: Vec<Entity> = {
            let world = app.world_mut();
            world
                .query_filtered::<Entity, With<Follow>>()
                .iter(world)
                .collect()
        };
        assert_eq!(followers.len(), 4);

        // Point 1 is the far side of the town: reaching it is walking the leg
        // the field found, and none of the column gives up on the way.
        let mut reached = false;
        let mut route_ends = Vec::new();
        let mut follow_ends = 0;
        for _ in 0..CARAVAN_UPDATES {
            app.update();
            let world = app.world_mut();
            reached |= world
                .resource_mut::<Messages<PointReached>>()
                .drain()
                .any(|point| point.npc == leader && point.index == 1);
            route_ends.extend(
                world
                    .resource_mut::<Messages<RouteEnded>>()
                    .drain()
                    .filter(|ended| ended.npc == leader)
                    .map(|ended| ended.end),
            );
            follow_ends += world
                .resource_mut::<Messages<FollowEnded>>()
                .drain()
                .filter(|ended| followers.contains(&ended.npc))
                .count();
            if reached {
                break;
            }
        }
        assert!(reached, "the leader never reached point 1");
        assert!(route_ends.is_empty(), "its route ended: {route_ends:?}");
        assert_eq!(follow_ends, 0, "a follower lost the trail");
        let following = {
            let world = app.world_mut();
            world
                .query_filtered::<Entity, With<Follow>>()
                .iter(world)
                .count()
        };
        assert_eq!(following, 4, "a follower stopped following");

        // The log names the leader's points and no one else's.
        let mut state = SystemState::<Kinds>::new(app.world_mut());
        let kinds = state.get_mut(app.world_mut()).expect("the log's queries");
        assert!(kinds.leads(leader));
        assert!(!kinds.leads(followers[0]));
    }
}
