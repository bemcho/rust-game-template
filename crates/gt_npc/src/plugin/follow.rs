//! Following a leader: the component, and the systems that record each
//! leader's trail and take each follower one frame along it.

use bevy::ecs::system::ParallelCommands;
use bevy::prelude::*;

use super::{Body, Npc, NpcMove, NpcState, Reacts, WalkRoute, Warned, usable, warn_once};
use crate::FollowEnd;
use crate::trail::{FollowLimits, FollowStep, Follower, STEP};

/// The longest trail a follower may lag by unless told otherwise, metres.
const MAX_TRAIL: f32 = 500.0;

/// Follow a leader's trail, keeping a gap of it between them. The follower
/// walks where the leader went, so it needs no pathfinding, and it does not
/// wait for bodies. The crate removes this, with a [`FollowEnded`], when
/// following ends. Removing it is how a game says "wait here"; a new one starts
/// a fresh trail. An NPC that also has a [`WalkRoute`] walks the route; one
/// with a bad `gap` or `max_trail` is left out (its route still walks) with one
/// warning.
#[derive(Component, Clone, Debug)]
pub struct Follow {
    leader: Entity,
    gap: f32,
    max_trail: f32,
    follower: Follower,
}

impl Follow {
    /// Follows `leader` with `gap` metres of its trail in between (finite and
    /// not below 0), until the trail is longer than 500 m.
    pub fn new(leader: Entity, gap: f32) -> Self {
        Follow {
            leader,
            gap,
            max_trail: MAX_TRAIL,
            follower: Follower::default(),
        }
    }

    /// Ends [`FollowEnd::FellBehind`] when the trail is longer than `metres`
    /// (finite and above 0) instead.
    pub fn with_max_trail(self, metres: f32) -> Self {
        Follow {
            max_trail: metres,
            ..self
        }
    }

    /// Who it follows.
    pub fn leader(&self) -> Entity {
        self.leader
    }

    /// The trail still ahead of it, in order, as (world x, z).
    pub fn trail(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        self.follower.trail.points()
    }

    /// Its trail is longer than it may lag by.
    fn fell_behind(&self) -> bool {
        self.follower.trail.length() > self.max_trail
    }

    /// Starts its clock for getting nowhere afresh, keeping the trail.
    pub(super) fn restart_clock(&mut self) {
        self.follower.restart_clock();
    }

    /// The number that keeps it from being followed, if any.
    pub(super) fn bad_field(&self) -> Option<&'static str> {
        if !(self.gap.is_finite() && self.gap >= 0.0) {
            Some("Follow.gap")
        } else if !(self.max_trail.is_finite() && self.max_trail > 0.0) {
            Some("Follow.max_trail")
        } else {
            None
        }
    }
}

/// Following is over, and the crate removed the [`Follow`].
#[derive(Message, Clone, Copy, Debug)]
pub struct FollowEnded {
    /// The follower.
    pub npc: Entity,
    /// Why it ended.
    pub end: FollowEnd,
}

type Recorded<'a> = (
    Entity,
    Option<&'a Npc>,
    Option<&'a Body>,
    Option<&'a GlobalTransform>,
    &'a mut Follow,
    Has<WalkRoute>,
    Option<&'a Reacts>,
    &'a mut NpcMove,
    &'a mut NpcState,
    Has<Warned>,
);

/// Adds where each leader is to its follower's trail, also while a route or a
/// reaction has the follower, ends the follow of a leader that is gone, and
/// holds the trail limit for a follower a route, a reaction or bad data holds
/// off.
pub(super) fn record_trails(
    mut followers: Query<Recorded>,
    leaders: Query<&GlobalTransform>,
    mut commands: Commands,
) {
    for (entity, npc, body, transform, mut follow, walks, reacts, mut wanted, mut state, marked) in
        &mut followers
    {
        // Warned about already, and skipped.
        if follow.bad_field().is_some() {
            continue;
        }
        if walks {
            warn_once(
                &mut commands,
                marked,
                entity,
                format_args!("{entity} has a WalkRoute and a Follow: it walks the route"),
            );
        }
        let Ok(leader) = leaders.get(follow.leader) else {
            commands.write_message(FollowEnded {
                npc: entity,
                end: FollowEnd::LeaderGone,
            });
            commands.entity(entity).try_remove::<Follow>();
            // A walker's move is its route's, and a reacting NPC's is its
            // reaction's: the follow ends without taking the wheel.
            if !walks && !reacts.is_some_and(Reacts::reacting) {
                *wanted = NpcMove::default();
                state.set_if_neq(NpcState::Idle);
            }
            continue;
        };
        let at = leader.translation().xz();
        if at.is_finite() {
            follow.follower.trail.record(at.to_array());
        }
        // A route, a reaction or an NPC that cannot be steered has the
        // follower for this frame: its trail still grows, never past the limit,
        // and the move belongs to the route or to the reaction.
        let steered = npc.is_some_and(|npc| usable(npc, body, transform).is_ok());
        let reacting = reacts.is_some_and(Reacts::reacting);
        if (walks || reacting || !steered) && follow.fell_behind() {
            commands.write_message(FollowEnded {
                npc: entity,
                end: FollowEnd::FellBehind,
            });
            commands.entity(entity).try_remove::<Follow>();
        }
    }
}

type Following<'a> = (
    Entity,
    &'a Npc,
    &'a Body,
    &'a GlobalTransform,
    &'a mut Follow,
    &'a mut NpcMove,
    &'a mut NpcState,
    Option<&'a Reacts>,
);

pub(super) fn steer_followers(
    time: Res<Time>,
    mut followers: Query<Following, Without<WalkRoute>>,
    commands: ParallelCommands,
) {
    let dt = time.delta_secs();
    followers.par_iter_mut().for_each(
        |(entity, npc, body, transform, mut follow, mut wanted, mut state, reacts)| {
            // A reaction has it: the trail keeps recording, its clocks do not run.
            if reacts.is_some_and(Reacts::reacting) {
                return;
            }
            // The unusable have been warned about and stand already.
            let Ok(at) = usable(npc, Some(body), Some(transform)) else {
                return;
            };
            if follow.bad_field().is_some() {
                return;
            }
            let limits = FollowLimits {
                gap: follow.gap,
                reach: body.radius.max(STEP),
                max_trail: follow.max_trail,
                walk: npc.walk,
                run: npc.run,
                stuck_s: npc.stuck_s,
            };
            match follow.follower.step(at.to_array(), &limits, dt) {
                FollowStep::CaughtUp => {
                    *wanted = NpcMove::default();
                    state.set_if_neq(NpcState::CaughtUp);
                }
                FollowStep::Toward { point, speed } => {
                    let point = Vec2::from_array(point);
                    let offset = point - at;
                    *wanted = NpcMove {
                        // No step carries it past the point. A paused frame
                        // may find it standing on it.
                        velocity: offset.normalize_or_zero() * speed.min(offset.length() / dt),
                        toward: Some(point),
                    };
                    state.set_if_neq(NpcState::Following);
                }
                FollowStep::Ended(end) => {
                    *wanted = NpcMove::default();
                    state.set_if_neq(NpcState::Idle);
                    commands.command_scope(|mut commands| {
                        commands.write_message(FollowEnded { npc: entity, end });
                        commands.entity(entity).try_remove::<Follow>();
                    });
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::tests::{Run, body, place, to_x, walker};
    use crate::plugin::{Notice, Npc, NpcMove, NpcState};
    use crate::route::distance;
    use crate::{Ends, Reaction, ReactionEnd, Route, RouteEnd};

    const GAP: f32 = 4.0;
    /// How far a leader walks in a frame: 1.5 m/s.
    const PACE: f32 = 0.075;
    /// The tag bit the tests watch.
    const THREAT: u32 = 1;

    /// A follower of radius 0.5 m at `at`, which walks at its leader's pace.
    fn follower(run: &mut Run, at: Vec2, follow: Follow) -> Entity {
        let npc = (Npc::new(1.5, 4.0), body(0.5), place(at), follow);
        run.app.world_mut().spawn(npc).id()
    }

    /// A leader at the origin and its follower a gap behind it.
    fn pair(run: &mut Run) -> (Entity, Entity) {
        let leader = run.parked(Vec2::ZERO, 0.5);
        let npc = follower(run, Vec2::new(-GAP, 0.0), Follow::new(leader, GAP));
        (leader, npc)
    }

    /// Moves a leader by `step`, then runs a frame.
    fn lead(run: &mut Run, leader: Entity, step: Vec2) {
        run.change::<Transform>(leader, |transform| {
            transform.translation += Vec3::new(step.x, 0.0, step.y);
        });
        run.frame();
    }

    /// A square loop: (0, 0), (10, 0), (10, 10), (0, 10), for ever.
    fn square_loop() -> Route {
        Route::new(
            vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            Ends::Loop,
        )
        .unwrap()
    }

    /// Metres of trail ahead of a follower.
    fn ahead(run: &Run, npc: Entity) -> f32 {
        let mut last = run.at(npc).to_array();
        let mut sum = 0.0;
        for point in run.get::<Follow>(npc).trail() {
            sum += distance(last, point);
            last = point;
        }
        sum
    }

    fn following(run: &Run, npc: Entity) -> bool {
        run.app.world().get::<Follow>(npc).is_some()
    }

    fn assert_stands(run: &Run, npc: Entity) {
        assert_eq!(run.state(npc), NpcState::Idle);
        assert_eq!(run.velocity(npc), Vec2::ZERO);
        assert_eq!(run.get::<NpcMove>(npc).toward, None);
    }

    #[test]
    fn a_follower_keeps_its_gap() {
        let mut run = Run::new();
        let (leader, npc) = pair(&mut run);
        assert_eq!(run.get::<Follow>(npc).leader(), leader);

        // 20 s.
        for _ in 0..400 {
            lead(&mut run, leader, Vec2::new(PACE, 0.0));
            let apart = run.at(leader).distance(run.at(npc));
            assert!(apart >= 3.5, "{apart}");
        }

        let behind = ahead(&run, npc);
        assert!((4.0..=6.0).contains(&behind), "{behind}");
        assert_eq!(run.followed, []);

        // The leader stands, and it catches up to its gap and stands too.
        run.frames(100);
        assert_eq!(run.state(npc), NpcState::CaughtUp);
        assert_eq!(run.velocity(npc), Vec2::ZERO);
        assert_eq!(run.get::<NpcMove>(npc).toward, None);
    }

    #[test]
    fn a_follower_walks_the_leaders_line() {
        let mut run = Run::new();
        let (leader, npc) = pair(&mut run);
        let corner = Vec2::new(20.0, 0.0);
        let line = [
            (Vec2::new(-GAP, 0.0), corner),
            (corner, Vec2::new(20.0, 20.0)),
        ];
        let off_the_line = |at: Vec2| {
            line.iter()
                .map(|&(a, b)| at.distance(at.clamp(a.min(b), a.max(b))))
                .fold(f32::INFINITY, f32::min)
        };

        // 20 m along x, then 20 m along z.
        let legs = [Vec2::new(0.1, 0.0), Vec2::new(0.0, 0.1)];
        for step in legs.into_iter().flat_map(|step| [step; 200]) {
            lead(&mut run, leader, step);
            let at = run.at(npc);
            assert!(off_the_line(at) <= STEP + 0.1, "{at}");
        }

        // It is well past the corner.
        assert!(run.at(npc).y > 10.0, "{}", run.at(npc));
        assert_eq!(run.followed, []);
    }

    #[test]
    fn a_column_follows_in_a_chain() {
        let mut run = Run::new();
        let leader = run.parked(Vec2::ZERO, 0.5);
        let mut column = vec![leader];
        for i in 1..=3_u8 {
            let at = Vec2::new(-5.0 * f32::from(i), 0.0);
            let follow = Follow::new(*column.last().unwrap(), GAP);
            column.push(follower(&mut run, at, follow));
        }

        for _ in 0..400 {
            lead(&mut run, leader, Vec2::new(PACE, 0.0));
        }

        for pair in column.windows(2) {
            let (front, back) = (pair[0], pair[1]);
            assert!(run.at(back).x < run.at(front).x);
            assert!(run.at(back).y.abs() < 1e-3);
            let behind = ahead(&run, back);
            assert!((4.0..=6.0).contains(&behind), "{behind}");
        }
        assert_eq!(run.followed, []);
    }

    #[test]
    fn a_despawned_leader_ends_the_follow() {
        let mut run = Run::new();
        let (leader, npc) = pair(&mut run);
        for _ in 0..100 {
            lead(&mut run, leader, Vec2::new(PACE, 0.0));
        }
        assert_eq!(run.state(npc), NpcState::Following);

        run.app.world_mut().despawn(leader);
        run.frame();

        assert_eq!(run.followed, [(npc, FollowEnd::LeaderGone)]);
        assert!(!following(&run, npc));
        assert_stands(&run, npc);
        run.frames(5);
        assert_eq!(run.followed.len(), 1);
    }

    #[test]
    fn a_gone_leader_leaves_the_reaction_to_steer() {
        let mut run = Run::new();
        let leader = run.parked(Vec2::new(0.0, -20.0), 0.5);
        let threat = run.tagged(Vec2::new(0.0, 20.0), 0.5, THREAT);
        let npc = run
            .app
            .world_mut()
            .spawn((
                Npc::new(1.5, 7.0),
                body(0.5),
                place(Vec2::ZERO),
                Follow::new(leader, GAP),
                Reacts::new(Reaction::flee(THREAT)),
            ))
            .id();

        // 19 m edge to edge: the first look starts the flight.
        run.frames(6);
        assert_eq!(run.state(npc), NpcState::Fleeing(threat));
        assert!((run.velocity(npc).length() - 7.0).abs() < 1e-3);

        // Its leader goes: the follow ends, and the flight keeps the wheel.
        run.app.world_mut().despawn(leader);
        run.frame();

        assert_eq!(run.followed, [(npc, FollowEnd::LeaderGone)]);
        assert!(!following(&run, npc));
        assert_eq!(run.state(npc), NpcState::Fleeing(threat));
        assert!(
            (run.velocity(npc).length() - 7.0).abs() < 1e-3,
            "{}",
            run.velocity(npc)
        );
    }

    #[test]
    fn a_leader_that_loses_its_place_ends_the_follow() {
        let mut run = Run::new();
        let (leader, npc) = pair(&mut run);
        for _ in 0..100 {
            lead(&mut run, leader, Vec2::new(PACE, 0.0));
        }
        assert_eq!(run.state(npc), NpcState::Following);

        // It still exists, but has no place to be: gone all the same.
        run.app
            .world_mut()
            .entity_mut(leader)
            .remove::<GlobalTransform>();
        run.frame();

        assert_eq!(run.followed, [(npc, FollowEnd::LeaderGone)]);
        assert!(!following(&run, npc));
        assert_stands(&run, npc);
    }

    #[test]
    fn a_walled_follower_ends_stuck() {
        let mut run = Run::new();
        let (leader, npc) = pair(&mut run);
        run.wall_in();

        // The leader walks 30 m away.
        let mut lagging = 0;
        for _ in 0..400 {
            lead(&mut run, leader, Vec2::new(PACE, 0.0));
            if run.state(npc) == NpcState::Following {
                lagging += 1;
                let toward = run.get::<NpcMove>(npc).toward;
                assert_eq!(toward, Some(Vec2::ZERO));
            }
            if !run.followed.is_empty() {
                break;
            }
        }
        // The frame that ends it lagged too: 15 s are 300 frames.
        let lagging = lagging + 1;
        run.frames(100);

        assert!((299..=301).contains(&lagging), "{lagging}");
        assert_eq!(run.followed, [(npc, FollowEnd::Stuck)]);
        assert!(!following(&run, npc));
        assert_stands(&run, npc);
    }

    #[test]
    fn a_teleported_leader_ends_fell_behind() {
        let mut run = Run::new();
        let leader = run.parked(Vec2::ZERO, 0.5);
        let follow = Follow::new(leader, GAP).with_max_trail(50.0);
        let npc = follower(&mut run, Vec2::new(-GAP, 0.0), follow);
        run.wall_in();

        // 60 m in 6 s, well before it could be stuck.
        for _ in 0..120 {
            lead(&mut run, leader, Vec2::new(STEP, 0.0));
        }

        assert_eq!(run.followed, [(npc, FollowEnd::FellBehind)]);
        assert!(!following(&run, npc));
        assert_stands(&run, npc);
    }

    #[test]
    fn removing_follow_stands_it_and_readding_starts_fresh() {
        let mut run = Run::new();
        let (leader, npc) = pair(&mut run);
        for _ in 0..100 {
            lead(&mut run, leader, Vec2::new(PACE, 0.0));
        }
        assert_eq!(run.state(npc), NpcState::Following);

        run.app.world_mut().entity_mut(npc).remove::<Follow>();
        run.frame();
        assert_stands(&run, npc);

        lead(&mut run, leader, Vec2::new(0.0, 30.0));
        let now = run.at(leader).to_array();
        let again = Follow::new(leader, GAP);
        run.app.world_mut().entity_mut(npc).insert(again);
        run.frame();

        let trail: Vec<[f32; 2]> = run.get::<Follow>(npc).trail().collect();
        assert_eq!(trail, [now]);
        assert_eq!(run.followed, []);
    }

    #[test]
    fn a_follower_never_steps_past_a_point() {
        let mut run = Run::new();
        let leader = run.parked(Vec2::new(0.8, 0.0), 0.5);
        let npc = (
            Npc::new(0.001, 0.001),
            body(0.5),
            place(Vec2::ZERO),
            Follow::new(leader, 0.0),
        );
        let npc = run.app.world_mut().spawn(npc).id();
        // 10 m of trail past the first point, while it barely moves.
        for _ in 0..10 {
            lead(&mut run, leader, Vec2::new(1.0, 0.0));
        }

        // Now 2 m a frame, with its first point 0.8 m off.
        run.change::<Npc>(npc, |npc| (npc.walk, npc.run) = (40.0, 40.0));
        run.frame();

        let at = run.at(npc);
        assert!(at.distance(Vec2::new(0.8, 0.0)) < 1e-4, "{at}");
    }

    #[test]
    fn a_paused_frame_on_a_point_wants_no_velocity() {
        let mut run = Run::new();
        let (leader, npc) = pair(&mut run);
        run.wall_in();
        for _ in 0..100 {
            lead(&mut run, leader, Vec2::new(PACE, 0.0));
        }

        // Onto the first point, which a paused frame does not spend.
        run.app.world_mut().resource_mut::<Time<Virtual>>().pause();
        run.change::<Transform>(npc, |transform| transform.translation = Vec3::ZERO);
        run.frames(2);

        assert_eq!(run.state(npc), NpcState::Following);
        assert_eq!(run.velocity(npc), Vec2::ZERO);
    }

    #[test]
    fn an_npc_with_a_route_walks_it() {
        let mut run = Run::new();
        let leader = run.parked(Vec2::new(0.0, 10.0), 0.5);
        let npc = run.walker(walker(), Vec2::ZERO, to_x(2.0));
        let follow = Follow::new(leader, GAP);
        run.app.world_mut().entity_mut(npc).insert(follow);

        run.frames(5);
        assert_eq!(run.state(npc), NpcState::Walking);
        assert_eq!(run.get::<NpcMove>(npc).toward, Some(Vec2::new(2.0, 0.0)));

        // The route's last frame: one behaviour a frame, so it stands, and
        // following does not steer it before the frame after.
        for _ in 0..40 {
            run.frame();
            if !run.ended.is_empty() {
                break;
            }
        }
        assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
        assert!(run.app.world().get::<WalkRoute>(npc).is_none());
        assert_eq!(run.state(npc), NpcState::Idle);
        assert_eq!(run.velocity(npc), Vec2::ZERO);
        assert_eq!(run.get::<NpcMove>(npc).toward, None);

        // And from the frame after, the follow has it.
        run.frame();
        assert_eq!(run.state(npc), NpcState::Following);
        assert_eq!(run.get::<NpcMove>(npc).toward, Some(Vec2::new(0.0, 10.0)));
        assert_eq!(run.followed, []);
    }

    #[test]
    fn a_reaction_holds_the_follow_to_its_trail_limit() {
        let mut run = Run::new();
        let leader = run.parked(Vec2::ZERO, 0.5);
        // It cannot see the threat: only the notice starts the flight, which
        // lasts long enough for the leader's trail to run away.
        let startles = Reaction {
            notice: 0.0,
            max_s: 10.0,
            ..Reaction::flee(THREAT)
        };
        let npc = run
            .app
            .world_mut()
            .spawn((
                Npc::new(1.5, 4.0),
                body(0.5),
                place(Vec2::new(0.0, -GAP)),
                Follow::new(leader, GAP).with_max_trail(10.0),
                Reacts::new(startles),
            ))
            .id();
        let threat = run.tagged(Vec2::new(0.0, 20.0), 0.5, THREAT);
        run.app
            .world_mut()
            .write_message(Notice { npc, what: threat });

        // The leader walks off at 10 m/s while the flight keeps the wheel: the
        // trail passes 10 m at its 22nd point, long before the flight ends.
        for _ in 0..30 {
            lead(&mut run, leader, Vec2::new(STEP, 0.0));
        }

        assert_eq!(run.followed, [(npc, FollowEnd::FellBehind)]);
        assert!(!following(&run, npc));
        // The flight steered it all along, and still does.
        assert_eq!(run.reactions_of(npc), []);
        assert_eq!(run.state(npc), NpcState::Fleeing(threat));
        assert!(run.velocity(npc).length() > 1.0, "{}", run.velocity(npc));
    }

    #[test]
    fn a_route_walker_falls_behind_the_same_limit() {
        let mut run = Run::new();
        let leader = run.parked(Vec2::new(0.0, -10.0), 0.5);
        let npc = run.walker(walker(), Vec2::ZERO, square_loop());
        let follow = Follow::new(leader, GAP).with_max_trail(50.0);
        run.app.world_mut().entity_mut(npc).insert(follow);

        // The leader walks 55 m along z = -10, leaving a point every frame;
        // the 102nd point makes the trail 50.5 m long.
        for _ in 0..110 {
            lead(&mut run, leader, Vec2::new(STEP, 0.0));
        }

        assert_eq!(run.followed, [(npc, FollowEnd::FellBehind)]);
        assert!(!following(&run, npc));
        // Its route is untouched: still walking, with no end and no stand.
        assert!(run.app.world().get::<WalkRoute>(npc).is_some());
        assert_eq!(run.state(npc), NpcState::Walking);
        assert_ne!(run.velocity(npc), Vec2::ZERO);
        assert_eq!(run.ended, []);
    }

    #[test]
    fn bad_data_does_not_keep_a_trail_for_ever() {
        let mut run = Run::new();
        let leader = run.parked(Vec2::ZERO, 0.5);
        // A speed that is not a number: the crate steers it with nothing.
        let npc = run
            .app
            .world_mut()
            .spawn((
                Npc::new(f32::NAN, 4.0),
                body(0.5),
                place(Vec2::new(-GAP, 0.0)),
                Follow::new(leader, GAP).with_max_trail(20.0),
            ))
            .id();

        // 50 m of trail at 0.5 m a frame; 20 m are 41 points.
        for _ in 0..100 {
            lead(&mut run, leader, Vec2::new(STEP, 0.0));
        }

        assert_eq!(run.followed, [(npc, FollowEnd::FellBehind)]);
        assert!(!following(&run, npc));
        assert_stands(&run, npc);
    }

    #[test]
    fn a_reaction_restarts_the_follow_s_clock() {
        let mut run = Run::new();
        let leader = run.parked(Vec2::ZERO, 0.5);
        let startles = Reaction {
            // It cannot see the threat: only the notice starts the flight.
            notice: 0.0,
            max_s: 3.0,
            ..Reaction::flee(THREAT)
        };
        // 1 m/s either way, and 6 s without reaching a point ends it.
        let npc = run
            .app
            .world_mut()
            .spawn((
                Npc {
                    stuck_s: 6.0,
                    ..Npc::new(1.0, 1.0)
                },
                body(0.5),
                place(Vec2::new(0.0, -8.0)),
                Follow::new(leader, 0.0),
                Reacts::new(startles),
            ))
            .id();

        // 5 s on the way to the leader's point: the clock is nearly up.
        run.frames(100);
        assert_eq!(run.followed, []);
        assert_eq!(run.state(npc), NpcState::Following);

        // A threat 8 m off, noticed now: it flees 3 m for 3 s, then walks the
        // 5.5 m back in 5.5 s. Without the fresh clock the follow ends 1 s
        // after it resumes, well short of the point.
        let threat = run.tagged(Vec2::new(0.0, 5.0), 0.5, THREAT);
        run.app
            .world_mut()
            .write_message(Notice { npc, what: threat });
        run.frames(200);

        assert_eq!(run.reactions_of(npc), [(threat, ReactionEnd::Expired)]);
        assert_eq!(run.followed, [], "the follow ended on the way back");
        assert!(following(&run, npc));
        assert_eq!(run.state(npc), NpcState::CaughtUp);
        assert!(
            run.at(npc).distance(Vec2::ZERO) <= 0.5 + 1e-3,
            "{}",
            run.at(npc)
        );
    }

    #[test]
    fn a_bad_follow_stands() {
        let mut run = Run::new();
        let leader = run.parked(Vec2::ZERO, 0.5);
        let bad = [
            Follow::new(leader, f32::NAN),
            Follow::new(leader, -1.0),
            Follow::new(leader, GAP).with_max_trail(0.0),
            Follow::new(leader, GAP).with_max_trail(f32::INFINITY),
        ];
        let standing: Vec<Entity> = bad
            .into_iter()
            .enumerate()
            .map(|(i, follow)| {
                let at = Vec2::new(20.0, 5.0 * i as f32);
                follower(&mut run, at, follow)
            })
            .collect();

        run.frames(5);

        for npc in standing {
            assert_stands(&run, npc);
            assert!(following(&run, npc));
        }
        assert_eq!(run.followed, []);
    }
}
