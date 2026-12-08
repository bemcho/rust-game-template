//! Bevy integration: the NPCs' components and messages, the index of bodies,
//! and the systems that say where each NPC wants to go.

use std::collections::HashSet;

use bevy::platform::time::Instant;
use bevy::prelude::*;

mod follow;
mod react;
mod route;

pub use follow::{Follow, FollowEnded};
pub use react::{Notice, Noticed, ReactionEnded, Reacts};
pub use route::WalkRoute;

use crate::RouteEnd;
use crate::grid::{BodyGrid, Entry};

/// The largest radius a [`Body`] may have, metres.
const MAX_RADIUS: f32 = 100.0;

/// Steers the game's NPCs: each [`Npc`] with a [`Body`] and a `Transform` gets
/// an [`NpcMove`], which the game's own movement system applies.
#[derive(Clone, Copy, Debug)]
pub struct NpcPlugin {
    /// The body index's cell side, metres.
    pub cell: f32,
    /// Seconds between one NPC's looks around; 0 = every frame.
    pub sense_every: f32,
}

impl NpcPlugin {
    /// Cells of 16 m, a look around every 0.25 s.
    pub fn new() -> Self {
        NpcPlugin {
            cell: 16.0,
            sense_every: 0.25,
        }
    }

    /// Refused, naming the field: a `cell` that is not finite or not above 0,
    /// and a `sense_every` that is not finite or below 0.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.cell.is_finite() && self.cell > 0.0) {
            return Err(format!(
                "NpcPlugin.cell must be finite and above 0, not {}",
                self.cell
            ));
        }
        if !(self.sense_every.is_finite() && self.sense_every >= 0.0) {
            return Err(format!(
                "NpcPlugin.sense_every must be finite and not below 0, not {}",
                self.sense_every
            ));
        }
        Ok(())
    }
}

impl Default for NpcPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for NpcPlugin {
    /// Panics when [`NpcPlugin::validate`] refuses the config.
    fn build(&self, app: &mut App) {
        if let Err(error) = self.validate() {
            panic!("{error}");
        }
        app.insert_resource(BodyIndex(BodyGrid::new(self.cell)))
            .insert_resource(Started(Instant::now()))
            .insert_resource(SenseEvery(self.sense_every))
            .init_resource::<NpcStats>()
            .add_message::<PointReached>()
            .add_message::<RouteEnded>()
            .add_message::<FollowEnded>()
            .add_message::<Notice>()
            .add_message::<Noticed>()
            .add_message::<ReactionEnded>()
            .add_systems(
                Update,
                (
                    start_clock,
                    check_npcs,
                    index_bodies,
                    react::look_around,
                    react::react,
                    count_reacting,
                    // Followers before routes: an NPC whose route ends this
                    // frame stands for it, one behaviour a frame.
                    follow::record_trails,
                    follow::steer_followers,
                    route::steer_routes,
                    report_time,
                )
                    .chain()
                    .in_set(NpcSystems),
            );
    }
}

/// A non-player character: how fast it goes and how long it puts up with
/// getting nowhere. Needs a [`Body`] and a `GlobalTransform`. One with a bad
/// number (see each field) or without those stands, with one warning.
#[derive(Component, Clone, Debug)]
#[require(NpcMove, NpcState)]
pub struct Npc {
    /// Its pace on a route, m/s: finite and above 0.
    pub walk: f32,
    /// Its fastest pace, m/s: finite and at least `walk`.
    pub run: f32,
    /// Free space it keeps ahead of itself on a route, metres: finite and not
    /// below 0. With 0 it never waits.
    pub stop_gap: f32,
    /// The longest unbroken wait for the way to clear before its route ends
    /// [`RouteEnd::Blocked`], seconds: finite and above 0.
    pub wait_s: f32,
    /// The longest time without getting nearer the next point before its route
    /// ends [`RouteEnd::Stuck`], or without reaching another point of a trail
    /// before following ends [`FollowEnd::Stuck`](crate::FollowEnd::Stuck),
    /// seconds: finite and above 0.
    pub stuck_s: f32,
}

impl Npc {
    /// A `stop_gap` of 1.2 m, a `wait_s` of 10 and a `stuck_s` of 15.
    pub fn new(walk: f32, run: f32) -> Self {
        Npc {
            walk,
            run,
            stop_gap: 1.2,
            wait_s: 10.0,
            stuck_s: 15.0,
        }
    }

    /// The first field that keeps it from being steered, if any.
    fn bad_field(&self) -> Option<&'static str> {
        let above_zero = |value: f32| value.is_finite() && value > 0.0;
        [
            ("Npc.walk", above_zero(self.walk)),
            ("Npc.run", above_zero(self.run) && self.run >= self.walk),
            (
                "Npc.stop_gap",
                self.stop_gap.is_finite() && self.stop_gap >= 0.0,
            ),
            ("Npc.wait_s", above_zero(self.wait_s)),
            ("Npc.stuck_s", above_zero(self.stuck_s)),
        ]
        .into_iter()
        .find_map(|(field, good)| (!good).then_some(field))
    }
}

/// Something NPCs see and wait for: every NPC, and whatever the game wants
/// noticed or kept clear of. Needs a `GlobalTransform`.
#[derive(Component, Clone, Copy, Debug)]
pub struct Body {
    /// Metres, above 0 and at most 100.
    pub radius: f32,
    /// What it is, as bits the game assigns; with 0 nobody notices it, and it
    /// is still in the way.
    pub tags: u32,
}

impl Body {
    /// Its spot on the ground plane, or the field that keeps it out of the
    /// index.
    fn spot(&self, transform: &GlobalTransform) -> Result<Vec2, &'static str> {
        if !(self.radius > 0.0 && self.radius <= MAX_RADIUS) {
            return Err("Body.radius");
        }
        let at = transform.translation().xz();
        if !at.is_finite() {
            return Err("GlobalTransform position");
        }
        Ok(at)
    }
}

/// What an NPC wants this frame; the game moves it. Zero velocity: stand.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct NpcMove {
    /// Metres a second on (world x, z), never longer than [`Npc::run`].
    pub velocity: Vec2,
    /// The point it heads for, also while it waits; `None` when it stands
    /// for any other reason.
    pub toward: Option<Vec2>,
}

/// What an NPC is doing, for animation, sound and debugging.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NpcState {
    /// No behaviour, or its last one ended.
    #[default]
    Idle,
    /// On a route.
    Walking,
    /// On a route, the way ahead taken.
    Waiting,
    /// On a route, paused at a point.
    Resting,
    /// Walking its leader's trail.
    Following,
    /// Within its gap of its leader; stands.
    CaughtUp,
    /// Running from this.
    Fleeing(Entity),
    /// Running at this.
    Chasing(Entity),
    /// Walking to this, or standing by it.
    Gathering(Entity),
}

/// A walker reached a point of its route: once per point and pass.
#[derive(Message, Clone, Copy, Debug)]
pub struct PointReached {
    /// The walker.
    pub npc: Entity,
    /// The point, as its index in [`Route::points`](crate::Route::points).
    pub index: usize,
}

/// A walk is over, and the crate removed the [`WalkRoute`].
#[derive(Message, Clone, Copy, Debug)]
pub struct RouteEnded {
    /// The walker.
    pub npc: Entity,
    /// Why it ended.
    pub end: RouteEnd,
}

/// Every [`Body`] with a good radius and position, as [`NpcSystems`] last
/// filed them.
#[derive(Resource)]
pub struct BodyIndex(BodyGrid);

impl BodyIndex {
    /// The bodies whose disc comes within `reach` metres of `at` (world x, z):
    /// entity, position, radius and tags.
    pub fn near(
        &self,
        at: Vec2,
        reach: f32,
    ) -> impl Iterator<Item = (Entity, Vec2, f32, u32)> + '_ {
        self.0.near(at.to_array(), reach).map(|body| {
            let entity = Entity::from_bits(body.id);
            (entity, Vec2::from_array(body.at), body.radius, body.tags)
        })
    }
}

/// What [`NpcSystems`] did in its last frame.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct NpcStats {
    /// NPCs steered: those with nothing wrong with them.
    pub npcs: u32,
    /// Reactions under way.
    pub reacting: u32,
    /// The set's time, milliseconds.
    pub ms: f32,
}

/// The crate's systems, in `Update`. Order the game's movement after them.
///
/// They read each `GlobalTransform` as the last frame left it. An entity
/// spawned earlier in the same frame has none propagated yet: give it one with
/// its `Transform`, or it is read at the origin.
///
/// All timers use virtual time, so a paused `Time<Virtual>` passes none. A game
/// that stops its movement while time runs must hold this set with it
/// (`configure_sets(Update, NpcSystems.run_if(...))`), or its NPCs give up on
/// routes they never got to walk.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NpcSystems;

/// When this frame's [`NpcSystems`] began.
#[derive(Resource)]
struct Started(Instant);

/// Seconds between one NPC's looks around, for [`react::look_around`].
#[derive(Resource)]
struct SenseEvery(f32);

fn start_clock(mut started: ResMut<Started>) {
    started.0 = Instant::now();
}

fn report_time(started: Res<Started>, mut stats: ResMut<NpcStats>) {
    stats.ms = started.0.elapsed().as_secs_f32() * 1000.0;
}

/// Counts the reactions under way, for a game's trace.
fn count_reacting(reacters: Query<&Reacts>, mut stats: ResMut<NpcStats>) {
    stats.reacting = reacters.iter().filter(|reacts| reacts.reacting()).count() as u32;
}

/// Where the NPC stands, or the field that keeps it from being steered.
fn usable(
    npc: &Npc,
    body: Option<&Body>,
    transform: Option<&GlobalTransform>,
) -> Result<Vec2, &'static str> {
    if let Some(field) = npc.bad_field() {
        return Err(field);
    }
    let body = body.ok_or("Body")?;
    body.spot(transform.ok_or("GlobalTransform")?)
}

fn warn_once(warned: &mut HashSet<Entity>, entity: Entity, field: &str) {
    if warned.insert(entity) {
        warn!("{entity} is left out: bad or missing {field}");
    }
}

type CheckedNpc<'a> = (
    Entity,
    &'a Npc,
    Option<&'a Body>,
    Option<&'a GlobalTransform>,
    Has<WalkRoute>,
    Option<&'a Follow>,
    Option<&'a Reacts>,
    &'a mut NpcMove,
    &'a mut NpcState,
);

/// Warns once about each NPC, follow, reaction rule and body that is left out,
/// stands the NPCs that are unusable or have no behaviour, and counts the
/// usable ones.
fn check_npcs(
    mut npcs: Query<CheckedNpc>,
    bodies: Query<(Entity, &Body, &GlobalTransform), Without<Npc>>,
    mut warned: Local<HashSet<Entity>>,
    mut stats: ResMut<NpcStats>,
) {
    stats.npcs = 0;
    for (entity, npc, body, transform, walks, follow, reacts, mut wanted, mut state) in &mut npcs {
        let checked = usable(npc, body, transform);
        match checked {
            Ok(_) => stats.npcs += 1,
            Err(field) => warn_once(&mut warned, entity, field),
        }
        let bad_follow = follow.and_then(Follow::bad_field);
        if let Some(field) = bad_follow {
            warn_once(&mut warned, entity, field);
        }
        // A rule names its own bad field, so it is warned about as it worded it.
        let bad_rule = reacts.and_then(|reacts| reacts.rule().validate().err());
        if let Some(error) = &bad_rule
            && warned.insert(entity)
        {
            warn!("{entity} is left out: {error}");
        }
        let follows = follow.is_some() && bad_follow.is_none();
        // A rule steers only while its reaction is under way: a `Reacts`
        // waiting for a look has nothing to want.
        let reacting = reacts.is_some_and(Reacts::reacting);
        if checked.is_err() || !(walks || follows || reacting) {
            *wanted = NpcMove::default();
            state.set_if_neq(NpcState::Idle);
        }
    }
    for (entity, body, transform) in &bodies {
        if let Err(field) = body.spot(transform) {
            warn_once(&mut warned, entity, field);
        }
    }
}

type FiledBody<'a> = (
    Entity,
    &'a Body,
    &'a GlobalTransform,
    Option<(&'a Npc, &'a WalkRoute)>,
);

/// Files every good body, a usable NPC on a route with where it heads.
fn index_bodies(mut index: ResMut<BodyIndex>, bodies: Query<FiledBody>) {
    index.0.rebuild(
        bodies
            .iter()
            .filter_map(|(entity, body, transform, walker)| {
                let at = body.spot(transform).ok()?;
                let walker = walker.filter(|(npc, _)| npc.bad_field().is_none());
                let heading = walker.and_then(|(_, walk)| (walk.target() - at).try_normalize());
                Some(Entry {
                    id: entity.to_bits(),
                    at: at.to_array(),
                    radius: body.radius,
                    tags: body.tags,
                    heading: heading.map(|heading| heading.to_array()),
                    gap: walker.map_or(0.0, |(npc, _)| npc.stop_gap),
                })
            }),
    );
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::{Ends, FollowEnd, ReactionEnd, Route, RouteEnd};

    const SQUARE: [[f32; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];

    /// A rectangle on the ground the test motor lets nobody step into.
    #[derive(Component)]
    struct Wall {
        low: Vec2,
        high: Vec2,
    }

    /// Keeps [`NpcSystems`] from running while set.
    #[derive(Resource, Default)]
    struct Held(bool);

    /// The game's side: moves each NPC the way it wants to go.
    fn motor(time: Res<Time>, walls: Query<&Wall>, mut movers: Query<(&NpcMove, &mut Transform)>) {
        for (wanted, mut transform) in &mut movers {
            let to = transform.translation.xz() + wanted.velocity * time.delta_secs();
            let into_a_wall = walls
                .iter()
                .any(|wall| to.cmpge(wall.low).all() && to.cmple(wall.high).all());
            if !into_a_wall {
                transform.translation.x = to.x;
                transform.translation.z = to.y;
            }
        }
    }

    /// Pushes overlapping bodies apart, each by half the overlap.
    fn separate(mut bodies: Query<(&Body, &mut Transform)>) {
        let mut pairs = bodies.iter_combinations_mut();
        while let Some([(a, mut a_at), (b, mut b_at)]) = pairs.fetch_next() {
            let offset = (b_at.translation - a_at.translation).xz();
            let overlap = a.radius + b.radius - offset.length();
            if overlap > 0.0 {
                let push = offset.normalize_or(Vec2::X) * overlap * 0.5;
                a_at.translation -= Vec3::new(push.x, 0.0, push.y);
                b_at.translation += Vec3::new(push.x, 0.0, push.y);
            }
        }
    }

    /// An app stepped in frames of 50 ms, and every route, follow and reaction
    /// message it wrote.
    pub(super) struct Run {
        pub app: App,
        pub reached: Vec<(Entity, usize)>,
        pub ended: Vec<(Entity, RouteEnd)>,
        pub followed: Vec<(Entity, FollowEnd)>,
        pub noticed: Vec<(Entity, Entity)>,
        pub reactions: Vec<(Entity, Entity, ReactionEnd)>,
    }

    impl Run {
        pub fn new() -> Run {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, TransformPlugin, NpcPlugin::new()))
                .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                    50,
                )))
                .init_resource::<Held>()
                .configure_sets(Update, NpcSystems.run_if(|held: Res<Held>| !held.0))
                .add_systems(Update, motor.after(NpcSystems));
            // The first update passes no time.
            app.update();
            Run {
                app,
                reached: Vec::new(),
                ended: Vec::new(),
                followed: Vec::new(),
                noticed: Vec::new(),
                reactions: Vec::new(),
            }
        }

        pub fn frame(&mut self) {
            self.app.update();
            let world = self.app.world_mut();
            let mut reached = world.resource_mut::<Messages<PointReached>>();
            self.reached
                .extend(reached.drain().map(|m| (m.npc, m.index)));
            let mut ended = world.resource_mut::<Messages<RouteEnded>>();
            self.ended.extend(ended.drain().map(|m| (m.npc, m.end)));
            let mut followed = world.resource_mut::<Messages<FollowEnded>>();
            self.followed
                .extend(followed.drain().map(|m| (m.npc, m.end)));
            let mut noticed = world.resource_mut::<Messages<Noticed>>();
            self.noticed
                .extend(noticed.drain().map(|m| (m.npc, m.what)));
            let mut reactions = world.resource_mut::<Messages<ReactionEnded>>();
            self.reactions
                .extend(reactions.drain().map(|m| (m.npc, m.what, m.end)));
        }

        /// A wall around everything: the test motor refuses every step.
        pub fn wall_in(&mut self) {
            self.app.world_mut().spawn(Wall {
                low: Vec2::splat(-1000.0),
                high: Vec2::splat(1000.0),
            });
        }

        pub fn frames(&mut self, count: u32) {
            for _ in 0..count {
                self.frame();
            }
        }

        /// Holds [`NpcSystems`], or lets it run: virtual time goes on either
        /// way.
        pub fn hold(&mut self, held: bool) {
            self.app.world_mut().resource_mut::<Held>().0 = held;
        }

        /// An NPC of radius 0.5 m at `at`, walking `route`.
        pub fn walker(&mut self, npc: Npc, at: Vec2, route: Route) -> Entity {
            let walk = (npc, body(0.5), place(at), WalkRoute::new(route));
            self.app.world_mut().spawn(walk).id()
        }

        /// A body that is not an NPC.
        pub fn parked(&mut self, at: Vec2, radius: f32) -> Entity {
            self.app.world_mut().spawn((body(radius), place(at))).id()
        }

        /// A body of `radius` at `at` that its `tags` say what it is.
        pub fn tagged(&mut self, at: Vec2, radius: f32, tags: u32) -> Entity {
            self.app
                .world_mut()
                .spawn((Body { radius, tags }, place(at)))
                .id()
        }

        /// An NPC of radius 0.5 m at `at` that reacts as `reacts` says.
        pub fn reacter(&mut self, npc: Npc, at: Vec2, reacts: Reacts) -> Entity {
            self.app
                .world_mut()
                .spawn((npc, body(0.5), place(at), reacts))
                .id()
        }

        /// What `npc` noticed, in order.
        pub fn noticed_by(&self, npc: Entity) -> Vec<Entity> {
            self.noticed
                .iter()
                .filter(|(reactor, _)| *reactor == npc)
                .map(|&(_, what)| what)
                .collect()
        }

        /// How `npc`'s reactions ended, in order, and at what.
        pub fn reactions_of(&self, npc: Entity) -> Vec<(Entity, ReactionEnd)> {
            self.reactions
                .iter()
                .filter(|(reactor, ..)| *reactor == npc)
                .map(|&(_, what, end)| (what, end))
                .collect()
        }

        /// Reactions under way, as the crate counted them.
        pub fn reacting(&self) -> u32 {
            self.app.world().resource::<NpcStats>().reacting
        }

        pub fn get<T: Component>(&self, entity: Entity) -> &T {
            self.app.world().get::<T>(entity).unwrap()
        }

        pub fn change<T: Component<Mutability = bevy::ecs::component::Mutable>>(
            &mut self,
            entity: Entity,
            change: impl FnOnce(&mut T),
        ) {
            change(&mut self.app.world_mut().get_mut::<T>(entity).unwrap());
        }

        pub fn state(&self, entity: Entity) -> NpcState {
            *self.get::<NpcState>(entity)
        }

        pub fn velocity(&self, entity: Entity) -> Vec2 {
            self.get::<NpcMove>(entity).velocity
        }

        pub fn at(&self, entity: Entity) -> Vec2 {
            self.get::<Transform>(entity).translation.xz()
        }

        fn walking_a_route(&self, entity: Entity) -> bool {
            self.app.world().get::<WalkRoute>(entity).is_some()
        }

        fn npcs(&self) -> u32 {
            self.app.world().resource::<NpcStats>().npcs
        }

        /// The state after each of `count` frames, as runs: (state, frames).
        fn state_runs(&mut self, entity: Entity, count: u32) -> Vec<(NpcState, u32)> {
            let mut runs: Vec<(NpcState, u32)> = Vec::new();
            for _ in 0..count {
                self.frame();
                let state = self.state(entity);
                match runs.last_mut() {
                    Some((last, frames)) if *last == state => *frames += 1,
                    _ => runs.push((state, 1)),
                }
            }
            runs
        }

        /// Steps until a route ends, at most `limit` frames: the frames it took.
        fn frames_to_an_end(&mut self, limit: u32) -> u32 {
            let before = self.ended.len();
            for frame in 1..=limit {
                self.frame();
                if self.ended.len() > before {
                    return frame;
                }
            }
            panic!("no route ended in {limit} frames");
        }
    }

    pub(super) fn body(radius: f32) -> Body {
        Body { radius, tags: 0 }
    }

    /// Both transforms, so the first frame already sees the entity where it is.
    pub(super) fn place(at: Vec2) -> (Transform, GlobalTransform) {
        let transform = Transform::from_xyz(at.x, 0.0, at.y);
        (transform, GlobalTransform::from(transform))
    }

    fn route(points: &[[f32; 2]], ends: Ends) -> Route {
        Route::new(points.to_vec(), ends).unwrap()
    }

    /// A walk to the spot `x` metres along x.
    pub(super) fn to_x(x: f32) -> Route {
        route(&[[x, 0.0]], Ends::Stop)
    }

    /// Walks at 2 m/s, so 0.1 m a frame.
    pub(super) fn walker() -> Npc {
        Npc::new(2.0, 4.0)
    }

    /// The velocity of a [`walker`] heading along +x.
    fn assert_full_pace_along_x(velocity: Vec2) {
        assert!(
            velocity.abs_diff_eq(Vec2::new(2.0, 0.0), 1e-4),
            "{velocity}"
        );
    }

    #[test]
    fn a_walker_reaches_each_point_in_order() {
        let mut run = Run::new();
        let line = route(&[[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]], Ends::Stop);
        let npc = run.walker(walker(), Vec2::ZERO, line);

        run.frames(2);
        assert_eq!(run.state(npc), NpcState::Walking);
        assert_full_pace_along_x(run.velocity(npc));
        assert_eq!(run.get::<NpcMove>(npc).toward, Some(Vec2::new(10.0, 0.0)));
        assert_eq!(run.get::<WalkRoute>(npc).next_point(), 1);
        run.frames(300);

        assert_eq!(run.reached, [(npc, 0), (npc, 1), (npc, 2)]);
        assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
        assert!(!run.walking_a_route(npc));
        assert_eq!(run.state(npc), NpcState::Idle);
        assert_eq!(run.velocity(npc), Vec2::ZERO);
        assert_eq!(run.get::<NpcMove>(npc).toward, None);
    }

    #[test]
    fn a_loop_walker_keeps_walking() {
        let mut run = Run::new();
        let npc = run.walker(walker(), Vec2::ZERO, route(&SQUARE, Ends::Loop));

        run.frames(1200);

        assert!(run.reached.len() >= 8, "{:?}", run.reached);
        for (i, &reached) in run.reached.iter().enumerate() {
            assert_eq!(reached, (npc, i % 4));
        }
        assert_eq!(run.ended, []);
    }

    #[test]
    fn back_and_forth_rests_at_the_ends() {
        let mut run = Run::new();
        let beat = route(&[[0.0, 0.0], [10.0, 0.0]], Ends::BackAndForth);
        let npc = run.walker(walker(), Vec2::ZERO, beat.resting(3.0).unwrap());

        let runs = run.state_runs(npc, 600);

        // The last run is cut off by the end of the test.
        let whole = &runs[..runs.len() - 1];
        assert!(whole.len() >= 6, "{runs:?}");
        for (i, &(state, frames)) in whole.iter().enumerate() {
            if i % 2 == 0 {
                assert_eq!(state, NpcState::Resting, "{runs:?}");
                // 3 s are 60 frames.
                assert!((59..=61).contains(&frames), "{runs:?}");
            } else {
                assert_eq!(state, NpcState::Walking, "{runs:?}");
            }
        }
        for (i, &reached) in run.reached.iter().enumerate() {
            assert_eq!(reached, (npc, i % 2));
        }
        assert_eq!(run.ended, []);
    }

    #[test]
    fn a_body_parked_ahead_ends_the_route_blocked() {
        let mut run = Run::new();
        let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
        // Both radii and the 1.2 m gap reach it from x = 7.85 on.
        run.parked(Vec2::new(10.05, 0.0), 0.5);

        let mut waited = 0;
        for _ in 0..400 {
            let in_the_corridor = 10.05 - run.at(npc).x <= 2.2;
            run.frame();
            if !run.ended.is_empty() {
                break;
            }
            let expected = if in_the_corridor {
                waited += 1;
                assert_eq!(run.velocity(npc), Vec2::ZERO);
                assert_eq!(run.get::<NpcMove>(npc).toward, Some(Vec2::new(20.0, 0.0)));
                NpcState::Waiting
            } else {
                NpcState::Walking
            };
            assert_eq!(run.state(npc), expected, "at {}", run.at(npc));
        }
        // The frame that ends it waited too: 10 s are 200 frames.
        let waited = waited + 1;
        run.frames(200);

        assert!((199..=201).contains(&waited), "{waited}");
        assert_eq!(run.ended, [(npc, RouteEnd::Blocked)]);
        assert!(!run.walking_a_route(npc));
        assert_eq!(run.state(npc), NpcState::Idle);
    }

    #[test]
    fn a_wide_body_off_the_line_is_waited_for() {
        let mut run = Run::new();
        let npc = run.walker(walker(), Vec2::ZERO, to_x(40.0));
        // 15 m ahead and 18 m beside, yet it covers the way.
        run.parked(Vec2::new(15.0, 18.0), 20.0);

        run.frame();

        assert_eq!(run.state(npc), NpcState::Waiting);
    }

    #[test]
    fn a_wall_ends_the_route_stuck() {
        let mut run = Run::new();
        let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
        run.app.world_mut().spawn(Wall {
            low: Vec2::new(5.05, -5.0),
            high: Vec2::new(6.0, 5.0),
        });

        // The frame that first sees it where it stays: its last progress.
        let mut last_progress = 0;
        let mut end = 0;
        for frame in 1..=600 {
            let before = run.at(npc);
            run.frame();
            if !run.ended.is_empty() {
                end = frame;
                break;
            }
            assert_eq!(run.state(npc), NpcState::Walking);
            if run.at(npc) != before {
                last_progress = frame + 1;
            }
        }
        run.frames(200);

        // 15 s are 300 frames.
        assert!((299..=301).contains(&(end - last_progress)), "{end}");
        assert_eq!(run.ended, [(npc, RouteEnd::Stuck)]);
        assert!(!run.walking_a_route(npc));
        assert_eq!(run.velocity(npc), Vec2::ZERO);
    }

    #[test]
    fn two_walkers_head_on_pass() {
        let mut run = Run::new();
        run.app.add_systems(Update, separate.after(motor));
        let a = run.walker(walker(), Vec2::ZERO, to_x(20.0));
        let b = run.walker(walker(), Vec2::new(20.0, 0.0), to_x(0.0));

        let mut aside: f32 = 0.0;
        for _ in 0..600 {
            run.frame();
            aside = aside.max(run.at(a).y.abs()).max(run.at(b).y.abs());
        }

        // One of them stepped round the other.
        assert!(aside > 0.5, "{aside}");
        assert_eq!(run.ended.len(), 2, "{:?}", run.ended);
        for npc in [a, b] {
            assert!(run.ended.contains(&(npc, RouteEnd::Finished)));
        }
    }

    #[test]
    fn pause_holds_a_walker() {
        let mut run = Run::new();
        let npc = run.walker(walker(), Vec2::ZERO, to_x(40.0));
        run.frames(10);
        let held_at = run.at(npc);

        run.change::<WalkRoute>(npc, |walk| walk.pause(2.0));
        let mut resting = 0;
        for _ in 0..60 {
            run.frame();
            if run.state(npc) != NpcState::Resting {
                break;
            }
            resting += 1;
            assert_eq!(run.velocity(npc), Vec2::ZERO);
            assert_eq!(run.get::<NpcMove>(npc).toward, None);
            assert_eq!(run.at(npc), held_at);
        }

        // 2 s are 40 frames.
        assert!((39..=41).contains(&resting), "{resting}");
        assert_eq!(run.state(npc), NpcState::Walking);

        // A pause that would never end is none.
        for endless in [f32::INFINITY, f32::NAN] {
            run.change::<WalkRoute>(npc, |walk| walk.pause(endless));
            run.frame();
            assert_eq!(run.state(npc), NpcState::Walking);
        }
    }

    #[test]
    fn part_way_starts_on_the_route() {
        let mut run = Run::new();
        let (walk, spot) = WalkRoute::part_way(route(&SQUARE, Ends::Loop), 0.5);
        assert_eq!(spot, [10.0, 10.0]);
        assert_eq!(walk.next_point(), 2);
        assert_eq!(walk.route(), &route(&SQUARE, Ends::Loop));

        let at = Vec2::from_array(spot);
        let npc = run
            .app
            .world_mut()
            .spawn((walker(), body(0.5), place(at), walk))
            .id();
        run.frames(20);

        assert_eq!(run.reached, [(npc, 2)]);
    }

    #[test]
    fn a_paused_clock_and_a_held_set_freeze_every_timer() {
        let mut run = Run::new();
        let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
        run.parked(Vec2::new(1.5, 0.0), 0.5);
        run.frames(100);
        assert_eq!(run.state(npc), NpcState::Waiting);

        run.app.world_mut().resource_mut::<Time<Virtual>>().pause();
        run.frames(600);
        assert_eq!(run.ended, []);
        assert_eq!(run.state(npc), NpcState::Waiting);
        run.app
            .world_mut()
            .resource_mut::<Time<Virtual>>()
            .unpause();

        run.app.world_mut().resource_mut::<Held>().0 = true;
        // A held set leaves what the NPC wants as it is: this mark, which the
        // test motor does not move by, stays.
        let mark = Some(Vec2::new(-1.0, -1.0));
        run.change::<NpcMove>(npc, |wanted| wanted.toward = mark);
        run.frames(600);
        assert_eq!(run.ended, []);
        assert_eq!(run.reached, []);
        assert_eq!(run.get::<NpcMove>(npc).toward, mark);
        assert_eq!(run.velocity(npc), Vec2::ZERO);
        run.hold(false);

        // 10 s of waiting are 200 frames, and 100 have counted.
        let more = run.frames_to_an_end(200);
        assert!((99..=101).contains(&more), "{more}");
        assert_eq!(run.ended, [(npc, RouteEnd::Blocked)]);
    }

    #[test]
    fn bad_npcs_stand_and_warn_once() {
        let mut run = Run::new();
        let bad = [
            Npc::new(f32::NAN, 2.0),
            Npc::new(0.0, 2.0),
            Npc::new(2.0, 1.0),
            Npc::new(2.0, f32::INFINITY),
            Npc {
                wait_s: f32::INFINITY,
                ..walker()
            },
            Npc {
                stuck_s: 0.0,
                ..walker()
            },
            Npc {
                stop_gap: -0.1,
                ..walker()
            },
            Npc {
                stop_gap: f32::NAN,
                ..walker()
            },
        ];
        // Each on a line of its own, well apart from the others.
        let line = |i: usize| {
            let z = 10.0 * i as f32;
            (Vec2::new(0.0, z), route(&[[20.0, z]], Ends::Stop))
        };
        let mut standing: Vec<Entity> = bad
            .into_iter()
            .enumerate()
            .map(|(i, npc)| {
                let (at, route) = line(i);
                run.walker(npc, at, route)
            })
            .collect();
        let (at, to) = line(8);
        let thin = (walker(), body(0.0), place(at), WalkRoute::new(to));
        standing.push(run.app.world_mut().spawn(thin).id());
        let (at, to) = line(9);
        let bodiless = (walker(), place(at), WalkRoute::new(to));
        standing.push(run.app.world_mut().spawn(bodiless).id());
        let (at, to) = line(10);
        let good = run.walker(walker(), at, to);

        run.frames(20);

        for &npc in &standing {
            assert_eq!(run.velocity(npc), Vec2::ZERO, "{npc}");
            assert_eq!(run.state(npc), NpcState::Idle, "{npc}");
            assert!(run.walking_a_route(npc), "{npc}");
        }
        assert_eq!(run.ended, []);
        assert_eq!(run.npcs(), 1);
        assert_full_pace_along_x(run.velocity(good));

        // One that goes bad on its way stops where it is.
        run.change::<Npc>(good, |npc| npc.walk = f32::NAN);
        run.frame();
        assert_eq!(run.velocity(good), Vec2::ZERO);
        assert_eq!(run.state(good), NpcState::Idle);
        assert_eq!(run.npcs(), 0);
    }

    #[test]
    fn a_route_taken_away_leaves_it_standing() {
        let mut run = Run::new();
        let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
        run.frames(5);

        run.app.world_mut().entity_mut(npc).remove::<WalkRoute>();
        run.frame();

        assert_eq!(run.velocity(npc), Vec2::ZERO);
        assert_eq!(run.get::<NpcMove>(npc).toward, None);
        assert_eq!(run.state(npc), NpcState::Idle);
        assert_eq!(run.npcs(), 1);
        assert_eq!(run.ended, []);
    }

    #[test]
    fn a_zero_stop_gap_is_valid_and_never_waits() {
        let mut run = Run::new();
        let pushy = Npc {
            stop_gap: 0.0,
            ..walker()
        };
        let npc = run.walker(pushy, Vec2::ZERO, to_x(20.0));
        run.parked(Vec2::new(5.0, 0.0), 0.5);
        run.frame();
        assert_eq!(run.npcs(), 1);

        let runs = run.state_runs(npc, 400);

        assert!(
            runs.iter().all(|&(state, _)| state != NpcState::Waiting),
            "{runs:?}"
        );
        assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
    }

    #[test]
    fn bad_config_panics() {
        let panic_of = |plugin: NpcPlugin| {
            let payload = std::panic::catch_unwind(|| {
                App::new().add_plugins(plugin);
            })
            .expect_err("the config was taken");
            payload.downcast_ref::<String>().unwrap().clone()
        };
        for cell in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let message = panic_of(NpcPlugin {
                cell,
                ..NpcPlugin::new()
            });
            assert!(message.contains("NpcPlugin.cell"), "{message}");
        }
        for sense_every in [-1.0, f32::NAN, f32::INFINITY] {
            let message = panic_of(NpcPlugin {
                sense_every,
                ..NpcPlugin::new()
            });
            assert!(message.contains("NpcPlugin.sense_every"), "{message}");
        }
        let every_frame = NpcPlugin {
            sense_every: 0.0,
            ..NpcPlugin::new()
        };
        assert_eq!(every_frame.validate(), Ok(()));
    }

    #[test]
    fn the_index_holds_every_valid_body() {
        let mut run = Run::new();
        let tagged = (
            Body {
                radius: 0.5,
                tags: 5,
            },
            place(Vec2::new(3.0, 4.0)),
        );
        let tagged = run.app.world_mut().spawn(tagged).id();
        run.parked(Vec2::new(-50.0, 0.0), 2.0);
        run.parked(Vec2::new(0.0, 900.0), 100.0);
        run.parked(Vec2::ZERO, 200.0);
        run.parked(Vec2::new(f32::NAN, 0.0), 1.0);

        run.frame();
        let index = run.app.world().resource::<BodyIndex>();

        assert_eq!(index.near(Vec2::ZERO, 10_000.0).count(), 3);
        let near: Vec<_> = index.near(Vec2::ZERO, 6.0).collect();
        assert_eq!(near, [(tagged, Vec2::new(3.0, 4.0), 0.5, 5)]);
    }
}
