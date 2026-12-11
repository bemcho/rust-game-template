//! Bevy integration: the NPCs' components and messages, the index of bodies,
//! and the systems that say where each NPC wants to go.

use bevy::platform::time::Instant;
use bevy::prelude::*;

mod follow;
mod react;
mod route;

pub use follow::{Follow, FollowEnded, StandOff, TrailMark};
pub use react::{Notice, Noticed, ReactionEnded, Reacts};
pub use route::WalkRoute;

use crate::grid::{BodyGrid, Entry};
use crate::{ReactionEnd, RouteEnd, WhenBlocked};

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
            .add_message::<RouteBlocked>()
            .add_message::<FollowEnded>()
            .add_message::<Notice>()
            .add_message::<Noticed>()
            .add_message::<ReactionEnded>()
            .add_systems(
                Update,
                (
                    start_clock,
                    stand_removed,
                    check_npcs,
                    index_bodies,
                    react::look_around,
                    react::react,
                    count_reacting,
                    // Followers before routes: an NPC whose route ends this
                    // frame stands for it, one behaviour a frame.
                    follow::record_trails,
                    follow::steer_followers,
                    follow::steer_stand_offs,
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
///
/// Removing it stops the NPC: the crate zeroes its [`NpcMove`], stands it
/// ([`NpcState::Idle`]) and ends a reaction it had under way with
/// [`ReactionEnd::Gone`]. [`NpcMove`] and [`NpcState`] are the crate's to
/// write, and removing either is unsupported.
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
    /// [`RouteEnd::Blocked`], or goes on as its [`WalkRoute::when_blocked`]
    /// says, seconds: finite and above 0.
    pub wait_s: f32,
    /// The longest time without getting nearer the next point before its route
    /// ends [`RouteEnd::Stuck`], or without reaching another point of a trail
    /// before following ends [`FollowEnd::Stuck`](crate::FollowEnd::Stuck),
    /// seconds: finite and above 0.
    pub stuck_s: f32,
    /// How near a point of its route counts as reached, metres: finite and
    /// above 0. `None` is its [`Body::radius`], or 0.5 m when that is more.
    pub arrival: Option<f32>,
    /// Never waits for, nor passes, a body with any of these tags. 0 ignores
    /// none: a body with no tags is still waited for.
    pub ignores: u32,
    /// A body this far above or below it, or farther, is not in its way,
    /// metres: finite and above 0. `None` puts every body in the way, at any
    /// height.
    pub way_height: Option<f32>,
}

impl Npc {
    /// A `stop_gap` of 1.2 m, a `wait_s` of 10, a `stuck_s` of 15, no
    /// `arrival` of its own, `ignores` nothing and no `way_height`.
    pub fn new(walk: f32, run: f32) -> Self {
        Npc {
            walk,
            run,
            stop_gap: 1.2,
            wait_s: 10.0,
            stuck_s: 15.0,
            arrival: None,
            ignores: 0,
            way_height: None,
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
            ("Npc.arrival", self.arrival.is_none_or(above_zero)),
            ("Npc.way_height", self.way_height.is_none_or(above_zero)),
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
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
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
    /// On a route, paused at a point or held; or a follower that is held.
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
///
/// It has walked on past the point by the time a game reads this, so a
/// [`WalkRoute::pause`] sent in answer starts one step late.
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

/// A walker waited its [`Npc::wait_s`] for the way to clear, and its walk goes
/// on.
#[derive(Message, Clone, Copy, Debug)]
pub struct RouteBlocked {
    /// The walker.
    pub npc: Entity,
    /// The point it was heading for, as its index in
    /// [`Route::points`](crate::Route::points).
    pub index: usize,
    /// What it does: [`WhenBlocked::WaitOn`] or [`WhenBlocked::TurnBack`],
    /// never [`WhenBlocked::End`], which ends the walk with a [`RouteEnded`].
    pub then: WhenBlocked,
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

/// What the crate wrote for an NPC that is gone: its move and state, and the
/// routine and rule that may be left with it.
type Leftover<'a> = (
    Entity,
    &'a mut NpcMove,
    &'a mut NpcState,
    Option<&'a mut Reacts>,
    Option<&'a mut WalkRoute>,
    Option<&'a mut Follow>,
);

/// An [`Npc`] taken away leaves nothing for the crate to steer, but its move
/// and state stay behind: those are zeroed and stood, and a reaction it had
/// under way ends with [`ReactionEnd::Gone`], so nothing the crate wrote
/// outlives the NPC. A zero is only written over a move that is not one, so a
/// stopped leftover is not marked changed every frame.
fn stand_removed(mut npcs: Query<Leftover, Without<Npc>>, mut ended: MessageWriter<ReactionEnded>) {
    for (entity, mut wanted, mut state, reacts, mut walk, mut follow) in &mut npcs {
        if *wanted != NpcMove::default() {
            *wanted = NpcMove::default();
        }
        state.set_if_neq(NpcState::Idle);
        if let Some(report) = reacts.and_then(|mut reacts| reacts.stop(ReactionEnd::Gone, entity)) {
            restart_routine(walk.as_deref_mut(), follow.as_deref_mut());
            ended.write(report);
        }
    }
}

/// Starts the routine's clocks afresh, however its reaction ended: a walker
/// that fled far from its next point must not be declared stuck on the way
/// back.
fn restart_routine(walk: Option<&mut WalkRoute>, follow: Option<&mut Follow>) {
    if let Some(walk) = walk {
        walk.restart_leg();
    }
    if let Some(follow) = follow {
        follow.restart_clock();
    }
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

/// A warning about this entity has been written: one is enough, and the marker
/// goes with the entity, so nothing is kept for the ones that are gone.
#[derive(Component)]
struct Warned;

/// Warns with `message`, which names `entity`, and marks it warned about,
/// unless it was warned about before: whether it warned this time.
fn warn_once(
    commands: &mut Commands,
    warned: bool,
    entity: Entity,
    message: std::fmt::Arguments,
) -> bool {
    if warned {
        return false;
    }
    warn!("{message}");
    commands.entity(entity).insert(Warned);
    true
}

type CheckedNpc<'a> = (
    Entity,
    &'a Npc,
    Option<&'a Body>,
    Option<&'a GlobalTransform>,
    Option<&'a mut WalkRoute>,
    Option<&'a mut Follow>,
    Option<&'a StandOff>,
    Option<&'a mut Reacts>,
    &'a mut NpcMove,
    &'a mut NpcState,
    Has<Warned>,
);

/// Warns once about each NPC, follow, reaction rule and body that is left out,
/// stands the NPCs that are unusable or have no behaviour, ends a reaction one
/// of them can no longer act from, and counts the usable ones.
fn check_npcs(
    mut npcs: Query<CheckedNpc>,
    bodies: Query<(Entity, &Body, &GlobalTransform, Has<Warned>), Without<Npc>>,
    mut commands: Commands,
    mut ended: MessageWriter<ReactionEnded>,
    mut stats: ResMut<NpcStats>,
) {
    stats.npcs = 0;
    for (
        entity,
        npc,
        body,
        transform,
        mut walk,
        mut follow,
        stand_off,
        mut reacts,
        mut wanted,
        mut state,
        marked,
    ) in &mut npcs
    {
        // One warning about an NPC is enough, whichever part of it is wrong.
        let mut warned = marked;
        let checked = usable(npc, body, transform);
        match checked {
            Ok(_) => stats.npcs += 1,
            Err(field) => {
                warned |= warn_once(
                    &mut commands,
                    warned,
                    entity,
                    format_args!("{entity} is left out: bad or missing {field}"),
                );
            }
        }
        let bad_follow = follow.as_deref().and_then(Follow::bad_field);
        if let Some(field) = bad_follow {
            warned |= warn_once(
                &mut commands,
                warned,
                entity,
                format_args!("{entity} is left out: bad or missing {field}"),
            );
        }
        let bad_stand_off = stand_off.and_then(StandOff::bad_field);
        if let Some(field) = bad_stand_off {
            warned |= warn_once(
                &mut commands,
                warned,
                entity,
                format_args!("{entity} is left out: bad or missing {field}"),
            );
        }
        // A route or a follow outranks it, as a route does a follow.
        let outranking = match (walk.is_some(), follow.is_some()) {
            (true, _) => Some(("WalkRoute", "it walks the route")),
            (_, true) => Some(("Follow", "it follows")),
            _ => None,
        };
        if let Some((other, says)) = outranking.filter(|_| stand_off.is_some()) {
            warned |= warn_once(
                &mut commands,
                warned,
                entity,
                format_args!("{entity} has a {other} and a StandOff: {says}"),
            );
        }
        // A rule names its own bad field, so it is warned about as it worded it.
        let bad_rule = reacts
            .as_ref()
            .and_then(|reacts| reacts.rule().validate().err());
        if let Some(error) = &bad_rule {
            warn_once(
                &mut commands,
                warned,
                entity,
                format_args!("{entity} is left out: {error}"),
            );
        }
        // A reaction cannot outlive the body or position it reacts from: left
        // under way, it would never end. It ends as one that ran its course.
        if checked.is_err()
            && let Some(report) = reacts
                .as_mut()
                .and_then(|reacts| reacts.stop(ReactionEnd::Gone, entity))
        {
            restart_routine(walk.as_deref_mut(), follow.as_deref_mut());
            ended.write(report);
        }
        let follows = follow.is_some() && bad_follow.is_none();
        let walks = walk.is_some();
        let stands_off = stand_off.is_some() && bad_stand_off.is_none();
        // A rule steers only while its reaction is under way: a `Reacts`
        // waiting for a look has nothing to want.
        let reacting = reacts.as_ref().is_some_and(|reacts| reacts.reacting());
        if checked.is_err() || !(walks || follows || stands_off || reacting) {
            *wanted = NpcMove::default();
            state.set_if_neq(NpcState::Idle);
        }
    }
    for (entity, body, transform, marked) in &bodies {
        if let Err(field) = body.spot(transform) {
            warn_once(
                &mut commands,
                marked,
                entity,
                format_args!("{entity} is left out: bad or missing {field}"),
            );
        }
    }
}

type FiledBody<'a> = (
    Entity,
    &'a Body,
    &'a GlobalTransform,
    Option<(&'a Npc, &'a WalkRoute)>,
    Option<&'a Reacts>,
    Option<&'a NpcState>,
);

/// Files every good body, a usable NPC with its route with where it heads.
fn index_bodies(mut index: ResMut<BodyIndex>, bodies: Query<FiledBody>) {
    index.0.rebuild(bodies.iter().filter_map(
        |(entity, body, transform, walker, reacts, state)| {
            let at = body.spot(transform).ok()?;
            let walker = walker.filter(|(npc, _)| npc.bad_field().is_none());
            // Only the walker its route steers now heads anywhere: one
            // resting, or with a reaction under way, is no oncoming
            // traffic. Its state is a frame old, which is soon enough.
            let resting = state.is_some_and(|state| *state == NpcState::Resting);
            let steering = !resting && !reacts.is_some_and(Reacts::reacting);
            let heading = walker
                .filter(|_| steering)
                .and_then(|(_, walk)| (walk.target() - at).try_normalize());
            Some(Entry {
                id: entity.to_bits(),
                at: at.to_array(),
                y: transform.translation().y,
                radius: body.radius,
                tags: body.tags,
                heading: heading.map(|heading| heading.to_array()),
                gap: walker.map_or(0.0, |(npc, _)| npc.stop_gap),
            })
        },
    ));
}

#[cfg(test)]
mod tests;
