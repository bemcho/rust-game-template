//! Noticing and reacting: the component that makes an NPC look around, the
//! messages that start and report reactions, and the systems that sense and
//! act on what was noticed.

use bevy::ecs::system::ParallelCommands;
use bevy::prelude::*;

use super::{
    Body, BodyIndex, Follow, Npc, NpcMove, NpcState, SenseEvery, WalkRoute, restart_routine, usable,
};
use crate::ReactionEnd;
use crate::react::{Active, React, Reaction, Seen, choose, edge_distance, end};

/// Notice bodies whose tags meet the rule, and react to them. Needs an [`Npc`],
/// a [`Body`] and a `GlobalTransform`. The rule is fixed for the component's
/// life: a game that wants another one changes the component.
#[derive(Component, Clone, Debug)]
pub struct Reacts {
    /// What to notice, and what to do about it.
    rule: Reaction,
    /// The reaction under way.
    active: Option<Active>,
    /// Seconds of not noticing left after a reaction ended.
    calm_left: f32,
    /// Seconds of sensing left until its next look around; `None` until its
    /// first frame.
    look_left: Option<f32>,
}

impl Reacts {
    /// An NPC that notices what `rule` says and does what it says.
    pub fn new(rule: Reaction) -> Self {
        Reacts {
            rule,
            active: None,
            calm_left: 0.0,
            look_left: None,
        }
    }

    /// What it notices and what it does about it.
    pub fn rule(&self) -> &Reaction {
        &self.rule
    }

    /// A reaction is under way.
    pub(super) fn reacting(&self) -> bool {
        self.active.is_some()
    }

    /// Starts a reaction to `what`, seen from `home` with its edge `edge`
    /// metres away. A body seen from farther than the rule's `notice` keeps its
    /// own, farther reach; see [`Active::new`].
    fn start(&mut self, what: Entity, home: [f32; 2], edge: f32) {
        self.active = Some(Active::new(what.to_bits(), home, &self.rule, edge));
        self.calm_left = 0.0;
    }

    /// The reaction under way is over for `end`, if any: the calm starts, and
    /// the report for the game is returned.
    pub(super) fn stop(&mut self, end: ReactionEnd, npc: Entity) -> Option<ReactionEnded> {
        let active = self.active.take()?;
        self.calm_left = self.rule.calm_s;
        Some(ReactionEnded {
            npc,
            what: Entity::from_bits(active.what),
            end,
        })
    }
}

/// A game says an NPC noticed `what` now, whatever the distance: a shot heard,
/// a hit taken. The reaction reaches as far past `rule.forget` as it was
/// noticed past `rule.notice`, so one noticed from far off still has a flight
/// or a chase worth the name. Ignored when the NPC has no [`Reacts`], is
/// already reacting, or `what` has no [`Body`] and `GlobalTransform`. The
/// calm-down does not hold it back.
#[derive(Message, Clone, Copy, Debug)]
pub struct Notice {
    /// The NPC that noticed.
    pub npc: Entity,
    /// What it noticed.
    pub what: Entity,
}

/// A reaction started, sensed or by [`Notice`]. It is over when a
/// [`ReactionEnded`] for the two says so.
#[derive(Message, Clone, Copy, Debug)]
pub struct Noticed {
    /// The NPC that reacted.
    pub npc: Entity,
    /// What it reacted to.
    pub what: Entity,
}

/// A reaction is over, and the NPC carries on with its routine.
#[derive(Message, Clone, Copy, Debug)]
pub struct ReactionEnded {
    /// The NPC that reacted.
    pub npc: Entity,
    /// What it reacted to.
    pub what: Entity,
    /// Why it ended.
    pub end: ReactionEnd,
}

/// An NPC that looks around: who it is, where it stands and its rule.
type Reacter<'a> = (
    Entity,
    &'a Npc,
    &'a Body,
    &'a GlobalTransform,
    &'a mut Reacts,
);

/// Starts the reactions a game asked for, then lets each NPC due to look around
/// find the nearest body its rule notices.
pub(super) fn look_around(
    time: Res<Time>,
    sense: Res<SenseEvery>,
    index: Res<BodyIndex>,
    mut notices: MessageReader<Notice>,
    mut noticed: MessageWriter<Noticed>,
    things: Query<(&Body, &GlobalTransform)>,
    mut reacters: Query<Reacter>,
) {
    let dt = time.delta_secs();

    // A game's notice starts a reaction at once, whatever the distance.
    for notice in notices.read() {
        let Ok((entity, npc, body, transform, mut reacts)) = reacters.get_mut(notice.npc) else {
            continue;
        };
        if reacts.reacting() || reacts.rule.validate().is_err() {
            continue;
        }
        let Ok(at) = usable(npc, Some(body), Some(transform)) else {
            continue;
        };
        let Ok((thing, thing_transform)) = things.get(notice.what) else {
            continue;
        };
        let Ok(thing_at) = thing.spot(thing_transform) else {
            continue;
        };
        let edge = edge_distance(
            at.to_array(),
            body.radius,
            thing_at.to_array(),
            thing.radius,
        );
        reacts.start(notice.what, at.to_array(), edge);
        noticed.write(Noticed {
            npc: entity,
            what: notice.what,
        });
    }

    for (entity, npc, body, transform, mut reacts) in &mut reacters {
        // The unusable and the badly configured stand, warned about by
        // `check_npcs`.
        let Ok(at) = usable(npc, Some(body), Some(transform)) else {
            continue;
        };
        let rule = reacts.rule;
        // The sensing clock runs only while the set does, so a held set or a
        // paused clock freezes the wait. It runs on while a reaction does,
        // though a reacting NPC has no time to look.
        let left = match reacts.look_left {
            Some(left) => left - dt,
            // The clock starts on the first frame that passes time, with its
            // whole phase ahead and nothing taken off it: one long first frame
            // cannot bring a whole crowd's first look at once.
            None if dt > 0.0 => sense.0 * spread(entity),
            // A paused frame changes no clock.
            None => continue,
        };
        // The wait never runs negative, so a long reaction or calm leaves no
        // burst of looks behind it.
        reacts.look_left = Some(left.max(0.0));
        if reacts.reacting() || rule.validate().is_err() {
            continue;
        }
        // The calm runs down on its own, so it lasts `calm_s` however rare the
        // looks are.
        if reacts.calm_left > 0.0 {
            reacts.calm_left -= dt;
            if reacts.calm_left > 0.0 {
                continue;
            }
        }
        // A due look waits for a frame that passes time: a paused frame neither
        // looks nor sets the clock back up.
        if left > 0.0 || dt == 0.0 {
            continue;
        }
        // The look takes its interval, and the intervals a long frame was long
        // by stay on the clock: a crowd due together keeps the spread of its
        // looks. No frame takes a second look.
        reacts.look_left = Some(if sense.0 > 0.0 {
            let phase = left.rem_euclid(sense.0);
            if phase > 0.0 { phase } else { sense.0 }
        } else {
            0.0
        });
        // `notice` is edge to edge, so the query reaches the NPC's own radius
        // past it (the index adds each body's own radius).
        let seen = index
            .near(at, rule.notice + body.radius)
            .map(|(entity, at, radius, tags)| Seen {
                id: entity.to_bits(),
                at: at.to_array(),
                radius,
                tags,
            });
        let Some((what, edge)) = choose(&rule, entity.to_bits(), at.to_array(), body.radius, seen)
        else {
            continue;
        };
        let what = Entity::from_bits(what);
        reacts.start(what, at.to_array(), edge);
        noticed.write(Noticed { npc: entity, what });
    }
}

/// Where in its look interval an NPC's first look falls, from its entity index:
/// 0 up to just under 1, so a crowd is looked at evenly and never all at once.
fn spread(entity: Entity) -> f32 {
    (entity.index_u32() as f32 * 0.618034).fract()
}

/// An NPC with a reaction under way, and the routine it may hold.
type Acting<'a> = (
    Entity,
    &'a Npc,
    &'a Body,
    &'a GlobalTransform,
    &'a mut Reacts,
    &'a mut NpcMove,
    &'a mut NpcState,
    Option<&'a mut WalkRoute>,
    Option<&'a mut Follow>,
);

/// One frame of each reaction under way: it ends, or it says where the NPC
/// wants to go. The routine waits while it lasts (`steer_followers` and
/// `steer_routes` skip these NPCs), and takes its state back in the frame the
/// reaction ends, its clocks afresh.
pub(super) fn react(
    time: Res<Time>,
    things: Query<(&Body, &GlobalTransform)>,
    mut reacters: Query<Acting>,
    commands: ParallelCommands,
) {
    let dt = time.delta_secs();
    reacters.par_iter_mut().for_each(
        |(
            entity,
            npc,
            body,
            transform,
            mut reacts,
            mut wanted,
            mut state,
            mut walk,
            mut follow,
        )| {
            let Some(active) = reacts.active else {
                return;
            };
            let Ok(at) = usable(npc, Some(body), Some(transform)) else {
                return;
            };
            let rule = reacts.rule;
            // The thing as it stands this frame, or gone: despawned, or without
            // a `Body` or a good position.
            let thing = things.get(Entity::from_bits(active.what)).ok().and_then(
                |(thing, thing_transform)| {
                    let at = thing.spot(thing_transform).ok()?;
                    Some((at.to_array(), thing.radius, thing.tags))
                },
            );
            if let Some(ended) = end(&rule, &active, at.to_array(), body.radius, thing) {
                // The routine's clocks start afresh, as they do when the
                // reaction is cut short: a walker that fled far from its next
                // point must not be declared stuck on the way back.
                restart_routine(walk.as_deref_mut(), follow.as_deref_mut());
                if let Some(report) = reacts.stop(ended, entity) {
                    commands.command_scope(|mut commands| {
                        commands.write_message(report);
                    });
                }
                *wanted = NpcMove::default();
                state.set_if_neq(NpcState::Idle);
                return;
            }
            // A gone thing ended above, so there is one to head for.
            let (thing_at, thing_radius, _) = thing.expect("a gone thing ended above");
            let (velocity, toward) = crate::react::wanted(
                &rule,
                at.to_array(),
                body.radius,
                (thing_at, thing_radius),
                npc.walk,
                npc.run,
                dt,
            );
            *wanted = NpcMove {
                velocity: Vec2::from_array(velocity),
                toward: toward.map(Vec2::from_array),
            };
            let what = Entity::from_bits(active.what);
            state.set_if_neq(match rule.react {
                React::Flee => NpcState::Fleeing(what),
                React::Chase { .. } => NpcState::Chasing(what),
                React::Gather { .. } => NpcState::Gathering(what),
            });
            if let Some(active) = reacts.active.as_mut() {
                active.elapsed += dt;
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::WalkRoute;
    use crate::plugin::tests::{Run, body, place, to_x};
    use crate::{Ends, ReactionEnd, Route, RouteEnd};

    /// The tag bits the tests use.
    const THREAT: u32 = 1;
    const PREY: u32 = 2;
    const NEWS: u32 = 4;

    /// Metres between the edges of two bodies, from their radii.
    fn edges(run: &Run, a: Entity, b: Entity) -> f32 {
        let radii = run.get::<Body>(a).radius + run.get::<Body>(b).radius;
        (run.at(a).distance(run.at(b)) - radii).max(0.0)
    }

    /// Moves a body by `step`, as a game's motor would.
    fn shift(run: &mut Run, entity: Entity, step: Vec2) {
        run.change::<Transform>(entity, |transform| {
            transform.translation += Vec3::new(step.x, 0.0, step.y);
        });
    }

    /// Runs frames until `done` holds, at most `limit`: how many it took.
    fn frames_until(run: &mut Run, limit: u32, done: impl Fn(&Run) -> bool) -> u32 {
        for frame in 1..=limit {
            run.frame();
            if done(run) {
                return frame;
            }
        }
        panic!("not there in {limit} frames");
    }

    #[test]
    fn a_deer_flees_and_ends_safe() {
        let mut run = Run::new();
        let deer = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::flee(THREAT)),
        );
        let threat = run.tagged(Vec2::new(40.0, 0.0), 0.5, THREAT);
        let closing = Vec2::new(-5.0 * 0.05, 0.0);

        // The threat comes in from 40 m at 5 m/s. The first look that finds it
        // within 23 m starts the flight, however long that look was due; the
        // edge read here is the one the crate sees that frame.
        let mut edge = f32::INFINITY;
        for _ in 0..200 {
            edge = edges(&run, deer, threat);
            run.frame();
            if !run.noticed_by(deer).is_empty() {
                break;
            }
            shift(&mut run, threat, closing);
        }
        // A look waits at most 0.25 s, in which the threat closes 1.25 m.
        assert!((21.5..=23.0).contains(&edge), "noticed at {edge} m");
        assert_eq!(run.noticed_by(deer), [threat]);
        assert_eq!(run.state(deer), NpcState::Fleeing(threat));
        let away = run.velocity(deer);
        assert!((away.length() - 7.0).abs() < 1e-3, "{away}");
        assert!(away.dot(run.at(deer) - run.at(threat)) > 0.0, "{away}");
        assert_eq!(run.reacting(), 1);

        // The threat stops where it is: the deer runs out of reach.
        let flight = frames_until(&mut run, 100, |run| !run.reactions_of(deer).is_empty());
        assert_eq!(run.reactions_of(deer), [(threat, ReactionEnd::Safe)]);
        assert!((20..=40).contains(&flight), "{flight} frames");
        assert_eq!(run.reacting(), 0);
        assert_eq!(run.state(deer), NpcState::Idle);
        assert_eq!(run.velocity(deer), Vec2::ZERO);

        // No news for 6 s, though the threat is back 10 m off, and then some.
        let near = run.at(deer) + Vec2::new(10.5, 0.0);
        run.change::<Transform>(threat, |transform| {
            transform.translation = Vec3::new(near.x, 0.0, near.y);
        });
        run.frames(118);
        assert_eq!(run.noticed_by(deer), [threat], "noticed again in the calm");
        let after = frames_until(&mut run, 10, |run| run.noticed_by(deer).len() == 2);
        assert!(after <= 5, "{after} frames past the 6 s");
        assert_eq!(run.noticed_by(deer), [threat, threat]);
    }

    #[test]
    fn a_bolt_ends_expired_when_it_cannot_outrun() {
        let mut run = Run::new();
        let deer = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::flee(THREAT)),
        );
        let threat = run.tagged(Vec2::new(40.0, 0.0), 0.5, THREAT);

        // The threat keeps on at the deer's pace, so the gap never opens.
        let (mut notice, mut ended) = (0, 0);
        for frame in 1..=400 {
            run.frame();
            if notice == 0 && !run.noticed_by(deer).is_empty() {
                notice = frame;
            }
            if !run.reactions_of(deer).is_empty() {
                ended = frame;
                break;
            }
            let step = (run.at(deer) - run.at(threat)).normalize_or_zero() * (7.0 * 0.05);
            shift(&mut run, threat, step);
        }
        assert_ne!(notice, 0, "it never noticed the threat");
        assert!(
            (80..=82).contains(&(ended - notice)),
            "the bolt lasted {} frames",
            ended - notice
        );
        assert_eq!(run.reactions_of(deer), [(threat, ReactionEnd::Expired)]);
    }

    #[test]
    fn a_chaser_catches_a_standing_target() {
        let mut run = Run::new();
        let wolf = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::chase(PREY)),
        );
        // 15 m off: 14 m edge to edge.
        let deer = run.tagged(Vec2::new(15.0, 0.0), 0.5, PREY);

        frames_until(&mut run, 20, |run| !run.noticed_by(wolf).is_empty());
        assert_eq!(run.state(wolf), NpcState::Chasing(deer));
        let after = run.velocity(wolf);
        assert!(after.x > 0.0 && after.y.abs() < 1e-3, "{after}");

        // 14 m to touching at 7 m/s, less the frame the end is read on.
        let flight = frames_until(&mut run, 100, |run| !run.reactions_of(wolf).is_empty());
        assert!((38..=42).contains(&flight), "{flight} frames");
        assert_eq!(run.reactions_of(wolf), [(deer, ReactionEnd::Caught)]);
        assert_eq!(run.state(wolf), NpcState::Idle);
        assert_eq!(run.velocity(wolf), Vec2::ZERO);
    }

    #[test]
    fn a_chaser_on_a_leash_gives_up() {
        let mut run = Run::new();
        let wolf = run.reacter(
            Npc::new(1.5, 5.0),
            Vec2::ZERO,
            Reacts::new(Reaction::chase(PREY)),
        );
        let deer = run.tagged(Vec2::new(10.0, 0.0), 0.5, PREY);
        let away = Vec2::new(5.0 * 0.05, 0.0);

        // The deer keeps 10 m ahead, so it is never out of mind, and the wolf
        // has to give up 37 m from where it noticed.
        let (mut notice, mut ended) = (0, 0);
        for frame in 1..=300 {
            run.frame();
            if notice == 0 && !run.noticed_by(wolf).is_empty() {
                notice = frame;
            }
            if !run.reactions_of(wolf).is_empty() {
                ended = frame;
                break;
            }
            shift(&mut run, deer, away);
        }
        // 37 m at 5 m/s are 7.4 s, ten frames short of the 8 s.
        assert_ne!(notice, 0, "it never noticed the deer");
        assert!(
            (147..=152).contains(&(ended - notice)),
            "the chase lasted {} frames",
            ended - notice
        );
        assert_eq!(run.reactions_of(wolf), [(deer, ReactionEnd::Leashed)]);
    }

    #[test]
    fn a_gatherer_stands_off_and_expires() {
        let mut run = Run::new();
        // One body of radius 5 m, looked at from three sides.
        let thing = run.tagged(Vec2::new(12.0, 0.0), 5.0, NEWS);
        let sides = [[24.0, 0.0], [6.0, 10.392305], [6.0, -10.392305]];
        let gatherers: Vec<Entity> = sides
            .into_iter()
            .map(|at| {
                let gathers = Reacts::new(Reaction::gather(NEWS));
                run.reacter(Npc::new(1.5, 7.0), Vec2::from_array(at), gathers)
            })
            .collect();

        // Each walks to its stand, 4.2 m from the thing edge to edge, and waits.
        let mut noticed_at: Vec<Option<u32>> = vec![None; gatherers.len()];
        for frame in 1..=80 {
            run.frame();
            for (i, &npc) in gatherers.iter().enumerate() {
                if noticed_at[i].is_none() && !run.noticed_by(npc).is_empty() {
                    noticed_at[i] = Some(frame);
                }
            }
        }
        for (i, &npc) in gatherers.iter().enumerate() {
            assert!(noticed_at[i].is_some(), "{npc} noticed nothing");
            assert_eq!(run.noticed_by(npc), [thing]);
            assert_eq!(run.state(npc), NpcState::Gathering(thing));
            assert_eq!(run.velocity(npc), Vec2::ZERO);
            let edge = edges(&run, npc, thing);
            assert!((4.15..=4.25).contains(&edge), "{edge} m off");
        }
        // Each came from its own side, so they stand 120 degrees apart.
        let bearings: Vec<Vec2> = gatherers
            .iter()
            .map(|&npc| (run.at(npc) - run.at(thing)).normalize())
            .collect();
        for pair in [[0, 1], [1, 2], [2, 0]] {
            let dot = bearings[pair[0]].dot(bearings[pair[1]]);
            assert!((dot + 0.5).abs() < 0.01, "{dot} for {pair:?}");
        }

        // A gather runs on to `max_s`: 7.5 s, 150 frames from its own notice,
        // and not the 7 s it had waited by then.
        let mut ended_at: Vec<Option<u32>> = vec![None; gatherers.len()];
        for frame in 81..=400 {
            run.frame();
            for (i, &npc) in gatherers.iter().enumerate() {
                if ended_at[i].is_none() && !run.reactions_of(npc).is_empty() {
                    ended_at[i] = Some(frame);
                }
            }
            if ended_at.iter().all(Option::is_some) {
                break;
            }
        }
        for (i, &npc) in gatherers.iter().enumerate() {
            assert_eq!(run.reactions_of(npc), [(thing, ReactionEnd::Expired)]);
            assert_eq!(run.state(npc), NpcState::Idle);
            let lasted = ended_at[i].expect("an end") - noticed_at[i].expect("a notice");
            assert!(
                (149..=151).contains(&lasted),
                "the gather lasted {lasted} frames"
            );
        }
    }

    #[test]
    fn a_despawned_thing_ends_gone() {
        let mut run = Run::new();
        let wolf = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::chase(PREY)),
        );
        let deer = run.tagged(Vec2::new(15.0, 0.0), 0.5, PREY);
        run.frames(10);
        assert_eq!(run.state(wolf), NpcState::Chasing(deer));

        run.app.world_mut().despawn(deer);
        run.frame();

        assert_eq!(run.reactions_of(wolf), [(deer, ReactionEnd::Gone)]);
        assert_eq!(run.state(wolf), NpcState::Idle);
        assert_eq!(run.velocity(wolf), Vec2::ZERO);
        assert_eq!(run.reacting(), 0);
    }

    #[test]
    fn the_reaction_count_describes_this_frame() {
        let mut run = Run::new();
        let deer = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::flee(THREAT)),
        );
        let far = run.tagged(Vec2::new(200.0, 0.0), 0.5, THREAT);

        // Started this frame: counted this frame.
        run.app.world_mut().write_message(Notice {
            npc: deer,
            what: far,
        });
        run.frame();
        assert_eq!(run.state(deer), NpcState::Fleeing(far));
        assert_eq!(run.reacting(), 1);

        // Ended this frame: no longer counted this frame.
        run.app.world_mut().despawn(far);
        run.frame();
        assert_eq!(run.reactions_of(deer), [(far, ReactionEnd::Gone)]);
        assert_eq!(run.reacting(), 0);
    }

    #[test]
    fn a_reacting_npc_that_loses_its_body_ends_the_reaction() {
        let mut run = Run::new();
        let wolf = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::chase(PREY)),
        );
        let deer = run.tagged(Vec2::new(15.0, 0.0), 0.5, PREY);
        run.frames(10);
        assert_eq!(run.state(wolf), NpcState::Chasing(deer));
        assert_eq!(run.reacting(), 1);

        // Its body taken away: there is nothing left to react from.
        run.app.world_mut().entity_mut(wolf).remove::<Body>();
        run.frame();

        assert_eq!(run.reactions_of(wolf), [(deer, ReactionEnd::Gone)]);
        assert_eq!(run.state(wolf), NpcState::Idle);
        assert_eq!(run.velocity(wolf), Vec2::ZERO);
        assert_eq!(run.reacting(), 0);
        assert!(!run.get::<Reacts>(wolf).reacting());

        // And a place to stand taken away ends it the same way.
        let hunter = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::new(0.0, 100.0),
            Reacts::new(Reaction::chase(PREY)),
        );
        let prey = run.tagged(Vec2::new(0.0, 110.0), 0.5, PREY);
        frames_until(&mut run, 10, |run| !run.noticed_by(hunter).is_empty());
        assert_eq!(run.state(hunter), NpcState::Chasing(prey));

        run.app
            .world_mut()
            .entity_mut(hunter)
            .remove::<GlobalTransform>();
        run.frame();

        assert_eq!(run.reactions_of(hunter), [(prey, ReactionEnd::Gone)]);
        assert_eq!(run.state(hunter), NpcState::Idle);
        assert_eq!(run.reacting(), 0);
        assert!(!run.get::<Reacts>(hunter).reacting());
    }

    #[test]
    fn notice_starts_a_reaction_at_any_distance() {
        let mut run = Run::new();
        let deer = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::flee(THREAT)),
        );
        let far = run.tagged(Vec2::new(200.0, 0.0), 0.5, THREAT);

        run.app.world_mut().write_message(Notice {
            npc: deer,
            what: far,
        });
        run.frame();

        assert_eq!(run.noticed_by(deer), [far]);
        assert_eq!(run.state(deer), NpcState::Fleeing(far));
        assert!((run.velocity(deer).length() - 7.0).abs() < 1e-3);
        assert_eq!(run.reacting(), 1);

        // One reaction at a time.
        run.app.world_mut().write_message(Notice {
            npc: deer,
            what: far,
        });
        run.frame();
        assert_eq!(run.noticed_by(deer).len(), 1);

        // An NPC without a rule hears nothing.
        let plain = run
            .app
            .world_mut()
            .spawn((Npc::new(1.5, 7.0), body(0.5), place(Vec2::new(0.0, 100.0))))
            .id();
        run.app.world_mut().write_message(Notice {
            npc: plain,
            what: far,
        });
        run.frame();
        assert_eq!(run.velocity(plain), Vec2::ZERO);
        assert_eq!(run.state(plain), NpcState::Idle);

        // And a thing with no body is no news.
        let ghost = run.app.world_mut().spawn(place(Vec2::new(100.0, 0.0))).id();
        let other = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::new(100.0, 100.0),
            Reacts::new(Reaction::flee(THREAT)),
        );
        run.app.world_mut().write_message(Notice {
            npc: other,
            what: ghost,
        });
        run.frame();
        assert_eq!(run.noticed_by(other), []);
        assert_eq!(run.state(other), NpcState::Idle);
    }

    #[test]
    fn a_distant_notice_keeps_its_own_reach() {
        let mut run = Run::new();
        let deer = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::flee(THREAT)),
        );
        // 199 m edge to edge, where the rule notices at 23 and forgets at 31,
        // so its own reach is 199 + 31 - 23 = 207 m.
        let far = run.tagged(Vec2::new(200.0, 0.0), 0.5, THREAT);
        run.app.world_mut().write_message(Notice {
            npc: deer,
            what: far,
        });
        run.frame();
        assert_eq!(run.state(deer), NpcState::Fleeing(far));
        assert!((run.velocity(deer).length() - 7.0).abs() < 1e-3);

        // The 8 m past 199 m take 23 frames at 7 m/s: not the one frame the
        // rule's 31 m would have given it.
        let flight = frames_until(&mut run, 40, |run| !run.reactions_of(deer).is_empty());
        assert!((21..=26).contains(&flight), "{flight} frames");
        assert_eq!(run.reactions_of(deer), [(far, ReactionEnd::Safe)]);
    }

    #[test]
    fn a_big_npc_notices_to_its_own_edge() {
        let mut run = Run::new();
        // 5 m across, so a body 26 m from its centre is 20.5 m off edge to
        // edge, inside the 23 m its rule notices.
        let big = run
            .app
            .world_mut()
            .spawn((
                Npc::new(1.5, 7.0),
                Body {
                    radius: 5.0,
                    tags: 0,
                },
                place(Vec2::ZERO),
                Reacts::new(Reaction::flee(THREAT)),
            ))
            .id();
        let threat = run.tagged(Vec2::new(26.0, 0.0), 0.5, THREAT);

        let frame = frames_until(&mut run, 10, |run| !run.noticed_by(big).is_empty());

        assert!(frame <= 6, "{frame} frames to its first look");
        assert_eq!(run.noticed_by(big), [threat]);
        assert_eq!(run.state(big), NpcState::Fleeing(threat));
    }

    #[test]
    fn a_held_set_freezes_the_sensing_clock() {
        let mut run = Run::new();
        let npc = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::flee(THREAT)),
        );
        let left = |run: &Run| run.get::<Reacts>(npc).look_left.expect("a clock");

        // The first frame starts its sensing clock.
        run.frame();
        let mut before = left(&run);
        assert!(before > 0.0, "{before}");
        let mut looked = false;
        for _ in 0..10 {
            run.frame();
            let now = left(&run);
            if now > before {
                looked = true;
                break;
            }
            before = now;
        }
        assert!(looked, "no look at all");

        // Held just after a look, with the whole interval ahead: 2 s of a held
        // set pass no sensing time, though virtual time runs.
        let part_way = left(&run);
        assert!(part_way > 0.0 && part_way < 0.25, "{part_way}");
        run.hold(true);
        run.frames(40);
        assert_eq!(left(&run), part_way, "the clock ran while held");
        run.hold(false);

        // And the interval it was in is the whole one: five 50 ms frames, as
        // if nothing had passed.
        let mut looked_after = 0;
        let mut before = left(&run);
        for frame in 1..=10 {
            run.frame();
            let now = left(&run);
            if now > before {
                looked_after = frame;
                break;
            }
            before = now;
        }
        assert_eq!(looked_after, 5);
    }

    #[test]
    fn a_paused_frame_does_not_look_around() {
        let mut run = Run::new();
        // A flight with no calm after it, so a paused frame with the look due
        // is the only thing between it and a look.
        let rule = Reaction {
            calm_s: 0.0,
            ..Reaction::flee(THREAT)
        };
        let deer = run.reacter(Npc::new(1.5, 7.0), Vec2::ZERO, Reacts::new(rule));
        let far = run.tagged(Vec2::new(200.0, 0.0), 0.5, THREAT);
        run.app.world_mut().write_message(Notice {
            npc: deer,
            what: far,
        });

        // The clock runs out while the flight keeps the look from happening.
        run.frames(10);
        assert_eq!(run.state(deer), NpcState::Fleeing(far));
        let clock = |run: &Run| run.get::<Reacts>(deer).look_left.expect("a clock");
        assert_eq!(clock(&run), 0.0, "the look is due");

        // A threat by its new side, then a pause: the flight ends on the paused
        // frame, and the due look waits for a frame that passes time.
        let beside = run.at(deer) + Vec2::new(-4.5, 0.0);
        let near = run.tagged(beside, 0.5, THREAT);
        run.app.world_mut().resource_mut::<Time<Virtual>>().pause();
        run.app.world_mut().despawn(far);
        run.frame();
        assert_eq!(run.reactions_of(deer), [(far, ReactionEnd::Gone)]);
        run.frames(5);
        assert_eq!(clock(&run), 0.0, "the clock was set back up while paused");
        assert_eq!(run.noticed_by(deer), [far], "a look while paused");

        // Unpaused, the look it was due happens at once.
        run.app
            .world_mut()
            .resource_mut::<Time<Virtual>>()
            .unpause();
        run.frame();
        assert_eq!(run.noticed_by(deer), [far, near]);
        assert_eq!(run.state(deer), NpcState::Fleeing(near));
    }

    #[test]
    fn with_no_reaction_and_no_routine_it_stands() {
        let mut run = Run::new();
        // A flight a fresh rule drops: nothing else steers it, so the flight's
        // velocity must not outlive it.
        let npc = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::flee(THREAT)),
        );
        let far = run.tagged(Vec2::new(200.0, 0.0), 0.5, THREAT);
        run.app.world_mut().write_message(Notice { npc, what: far });
        run.frames(3);
        assert_eq!(run.state(npc), NpcState::Fleeing(far));
        assert!((run.velocity(npc).length() - 7.0).abs() < 1e-3);

        run.change::<Reacts>(npc, |reacts| *reacts = Reacts::new(Reaction::flee(THREAT)));
        run.frame();

        assert_eq!(run.velocity(npc), Vec2::ZERO);
        assert_eq!(run.get::<NpcMove>(npc).toward, None);
        assert_eq!(run.state(npc), NpcState::Idle);
        assert_eq!(run.reacting(), 0);
        assert_eq!(run.reactions_of(npc), [], "a dropped reaction ended");

        // A route taken away while the rule stays: no behaviour of its own is
        // left, so it stands rather than walking on a stale velocity.
        let line = run
            .app
            .world_mut()
            .spawn((
                Npc::new(2.0, 4.0),
                body(0.5),
                place(Vec2::new(0.0, 100.0)),
                // Its point beside it, so its first step is at its full pace.
                WalkRoute::new(Route::new(vec![[20.0, 100.0]], Ends::Stop).unwrap()),
                Reacts::new(Reaction::flee(THREAT)),
            ))
            .id();
        run.frames(2);
        assert_eq!(run.state(line), NpcState::Walking);
        assert!(run.velocity(line).x > 1.9, "{}", run.velocity(line));

        run.app.world_mut().entity_mut(line).remove::<WalkRoute>();
        run.frame();
        assert_eq!(run.velocity(line), Vec2::ZERO);
        assert_eq!(run.get::<NpcMove>(line).toward, None);
        assert_eq!(run.state(line), NpcState::Idle);
    }

    #[test]
    fn a_reaction_suspends_and_resumes_the_route() {
        let mut run = Run::new();
        // Just past its first point, heading for the second.
        let line = Route::new(vec![[0.0, 0.0], [20.0, 0.0], [25.0, 0.0]], Ends::Stop).unwrap();
        let (walk, at) = WalkRoute::part_way(line, 20.25 / 25.0);
        assert_eq!(walk.next_point(), 2);
        let hurried = Npc {
            wait_s: 1.0,
            stuck_s: 1.0,
            ..Npc::new(2.0, 7.0)
        };
        let walker = run
            .app
            .world_mut()
            .spawn((
                hurried,
                body(0.5),
                place(Vec2::from_array(at)),
                walk,
                Reacts::new(Reaction::flee(THREAT)),
            ))
            .id();
        let threat = run.tagged(Vec2::ZERO, 0.5, THREAT);

        // It flees straight past its point, and the route does nothing: no
        // `PointReached`, no end, though its clocks are 1 s and the flight is
        // longer.
        frames_until(&mut run, 20, |run| !run.noticed_by(walker).is_empty());
        let flight = frames_until(&mut run, 100, |run| !run.reactions_of(walker).is_empty());
        assert!(flight > 22, "{flight} frames of flight, past the clocks");
        assert_eq!(run.reactions_of(walker), [(threat, ReactionEnd::Safe)]);
        assert_eq!(run.reached, [], "a point reached while it fled");
        assert_eq!(run.ended, [], "the route ended while it fled");
        assert!(
            run.at(walker).x > 25.0,
            "{} is not past the point",
            run.at(walker)
        );

        // Then back for the point it still heads for.
        run.frame();
        assert_eq!(run.state(walker), NpcState::Walking);
        assert_eq!(
            run.get::<NpcMove>(walker).toward,
            Some(Vec2::new(25.0, 0.0))
        );
        assert!(run.velocity(walker).x < 0.0, "{}", run.velocity(walker));
        assert_eq!(run.ended, []);
    }

    #[test]
    fn a_reaction_restarts_the_routes_clock() {
        let mut run = Run::new();
        // 2 m/s, and 1 s without getting nearer the point ends the leg.
        let hurried = Npc {
            stuck_s: 1.0,
            ..Npc::new(2.0, 7.0)
        };
        let walker = run.walker(hurried, Vec2::ZERO, to_x(20.0));
        // A walker that may flee: without a `Reacts` it could not react at all.
        run.app
            .world_mut()
            .entity_mut(walker)
            .insert(Reacts::new(Reaction::flee(THREAT)));
        // 0.5 s of walking, so the leg has a best of its own already.
        run.frames(10);
        assert_eq!(run.reached, []);

        // A threat 20 m to its right, noticed now: it flees 12 m the other way
        // and turns back for its point. The way back is 22 m, 11 s at 2 m/s,
        // and the leg's old clock would end the route 1 s into it.
        let threat = run.tagged(Vec2::new(0.0, 20.0), 0.5, THREAT);
        run.app.world_mut().write_message(Notice {
            npc: walker,
            what: threat,
        });
        frames_until(&mut run, 200, |run| !run.reactions_of(walker).is_empty());

        assert_eq!(run.reactions_of(walker), [(threat, ReactionEnd::Safe)]);
        assert!(
            run.at(walker).distance(Vec2::new(20.0, 0.0)) > 21.0,
            "{} is not far past the point",
            run.at(walker)
        );
        assert_eq!(run.ended, [], "the route ended while it fled");

        // Back for its point with the fresh clock: it keeps getting nearer,
        // and the old clock would have ended it `Stuck` on the way.
        assert_eq!(run.state(walker), NpcState::Walking);
        assert_eq!(
            run.get::<NpcMove>(walker).toward,
            Some(Vec2::new(20.0, 0.0))
        );
        assert!(run.velocity(walker).x > 0.0, "{}", run.velocity(walker));
        frames_until(&mut run, 400, |run| !run.ended.is_empty());

        assert_eq!(run.ended, [(walker, RouteEnd::Finished)]);
        assert_eq!(run.reached, [(walker, 0)]);
    }

    #[test]
    fn looks_are_spread_over_the_interval() {
        let mut run = Run::new();
        let crowd: Vec<Entity> = (0..600)
            .map(|i| {
                let at = Vec2::new((i % 25) as f32 * 10.0, (i / 25) as f32 * 10.0);
                run.reacter(Npc::new(1.5, 7.0), at, Reacts::new(Reaction::flee(THREAT)))
            })
            .collect();

        // A frame gives every NPC its first look's wait.
        run.frame();

        // A look is the frame the sensing clock is set back up to
        // `sense_every`; every other frame only takes it down.
        let clock =
            |run: &Run, npc: Entity| run.get::<Reacts>(npc).look_left.expect("a sensing clock");
        let mut last: Vec<f32> = crowd.iter().map(|&npc| clock(&run, npc)).collect();
        let mut looked_at: Vec<Option<f32>> = vec![None; crowd.len()];
        let mut per_frame: Vec<usize> = Vec::new();
        for _ in 0..40 {
            run.frame();
            let now = run.app.world().resource::<Time>().elapsed_secs();
            let mut looks = 0;
            for (i, &npc) in crowd.iter().enumerate() {
                let left = clock(&run, npc);
                let looked = left > last[i];
                last[i] = left;
                if !looked {
                    continue;
                }
                looks += 1;
                if let Some(before) = looked_at[i] {
                    assert!(
                        now - before >= 0.25 - 1e-3,
                        "{npc} looked {now} s and {before} s"
                    );
                }
                looked_at[i] = Some(now);
            }
            per_frame.push(looks);
        }

        // 600 NPCs looking every 0.25 s of 50 ms frames make 120 a frame, and
        // no frame has a third more or fewer than another.
        assert!(per_frame.iter().all(|&looks| looks > 0), "{per_frame:?}");
        let mean = per_frame.iter().sum::<usize>() as f32 / per_frame.len() as f32;
        assert!((mean - 120.0).abs() < 1.0, "{mean} looks a frame");
        let (fewest, most) = per_frame
            .iter()
            .fold((usize::MAX, 0), |(fewest, most), &looks| {
                (fewest.min(looks), most.max(looks))
            });
        assert!(
            (most - fewest) as f32 <= mean / 3.0,
            "{fewest} to {most} looks in a frame of {mean:.0}: {per_frame:?}"
        );
    }

    #[test]
    fn one_long_frame_does_not_look_at_a_whole_crowd() {
        let mut run = Run::new();
        // 100 NPCs, each with a threat of its own a metre off.
        let crowd: Vec<Entity> = (0..100)
            .map(|i| {
                let at = Vec2::new((i % 10) as f32 * 5.0, (i / 10) as f32 * 5.0);
                run.tagged(at + Vec2::new(1.0, 0.0), 0.5, THREAT);
                run.reacter(Npc::new(1.5, 7.0), at, Reacts::new(Reaction::flee(THREAT)))
            })
            .collect();

        // A 250 ms first frame brings on only the look whose phase is 0: the
        // frame that starts a clock takes no time off it.
        run.long_frame(250);
        assert!(
            run.noticed.len() <= 1,
            "{} saw it at once",
            run.noticed.len()
        );

        // Then 50 ms frames, and each of the crowd looks once as its phase
        // comes.
        run.frames(5);
        assert_eq!(run.noticed.len(), crowd.len());
        for &npc in &crowd {
            assert_eq!(run.noticed_by(npc).len(), 1, "{npc} looked twice");
        }
    }

    #[test]
    fn a_long_frame_keeps_the_spread_of_the_looks() {
        let mut run = Run::new();
        // A look every 0.1 s.
        run.app.world_mut().resource_mut::<SenseEvery>().0 = 0.1;
        let crowd: Vec<Entity> = (0..40)
            .map(|i| {
                let at = Vec2::new((i % 10) as f32 * 5.0, (i / 10) as f32 * 5.0);
                run.reacter(Npc::new(1.5, 7.0), at, Reacts::new(Reaction::flee(THREAT)))
            })
            .collect();
        let clock =
            |run: &Run, npc: Entity| run.get::<Reacts>(npc).look_left.expect("a sensing clock");

        // Three 50 ms frames: each looks as its own phase comes.
        run.frames(3);

        // A 250 ms frame, two intervals and a half long: the looks it was late
        // for are done once, and the crowd keeps its phases apart.
        run.long_frame(250);
        let clocks: Vec<f32> = crowd.iter().map(|&npc| clock(&run, npc)).collect();
        let (low, high) = clocks
            .iter()
            .fold((f32::MAX, f32::MIN), |(low, high), &left| {
                (low.min(left), high.max(left))
            });
        assert!(high - low > 0.05, "{low} to {high}: {clocks:?}");

        // And no frame after it brings them all to look at once.
        let mut last = clocks;
        for _ in 0..4 {
            run.frame();
            let mut looks = 0;
            for (i, &npc) in crowd.iter().enumerate() {
                let left = clock(&run, npc);
                if left > last[i] {
                    looks += 1;
                }
                last[i] = left;
            }
            assert!(
                looks < crowd.len(),
                "{looks} of {} looked at once",
                crowd.len()
            );
        }
    }

    #[test]
    fn a_bad_rule_is_left_out() {
        let mut run = Run::new();
        let bad = Reaction {
            max_s: f32::INFINITY,
            ..Reaction::flee(THREAT)
        };
        let npc = run.reacter(Npc::new(1.5, 7.0), Vec2::ZERO, Reacts::new(bad));
        assert_eq!(run.get::<Reacts>(npc).rule(), &bad);
        run.tagged(Vec2::new(10.0, 0.0), 0.5, THREAT);

        run.frames(30);

        assert_eq!(run.noticed_by(npc), [], "a rule that never ends reacted");
        assert_eq!(run.state(npc), NpcState::Idle);
        assert_eq!(run.velocity(npc), Vec2::ZERO);
    }

    #[test]
    fn tags_are_data() {
        let mut run = Run::new();
        let deer = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::ZERO,
            Reacts::new(Reaction::flee(THREAT)),
        );
        let threat = run.tagged(Vec2::new(20.0, 0.0), 0.5, THREAT);
        let blind = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::new(200.0, 0.0),
            Reacts::new(Reaction::flee(THREAT)),
        );
        run.tagged(Vec2::new(220.0, 0.0), 0.5, 0);
        let gatherer = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::new(400.0, 0.0),
            Reacts::new(Reaction::gather(NEWS)),
        );
        let news = run.tagged(Vec2::new(412.0, 0.0), 5.0, NEWS);
        let wolf = run.reacter(
            Npc::new(1.5, 7.0),
            Vec2::new(600.0, 0.0),
            Reacts::new(Reaction::chase(PREY)),
        );
        let prey = run.tagged(Vec2::new(615.0, 0.0), 0.5, PREY);

        run.frames(8);
        assert_eq!(run.noticed_by(deer), [threat]);
        assert_eq!(run.noticed_by(blind), [], "an untagged body was noticed");
        assert_eq!(run.noticed_by(gatherer), [news]);
        assert_eq!(run.noticed_by(wolf), [prey]);

        // Clearing the tag ends a flight and a chase at once, and leaves a
        // gather to its own end.
        for tag in [threat, news, prey] {
            run.change::<Body>(tag, |body| body.tags = 0);
        }
        run.frame();

        assert_eq!(run.reactions_of(deer), [(threat, ReactionEnd::Gone)]);
        assert_eq!(run.reactions_of(wolf), [(prey, ReactionEnd::Gone)]);
        assert_eq!(run.reactions_of(gatherer), [], "a gather stops at its tags");
        assert_eq!(run.state(gatherer), NpcState::Gathering(news));

        // It runs to its 7.5 s, however forgotten it is by then.
        run.frames(170);
        assert_eq!(run.reactions_of(gatherer), [(news, ReactionEnd::Expired)]);

        // And the cleared tag is no news once the calm is over.
        let deer_at = run.at(deer);
        run.change::<Transform>(threat, |transform| {
            let at = deer_at + Vec2::new(10.5, 0.0);
            transform.translation = Vec3::new(at.x, 0.0, at.y);
        });
        run.frames(120);
        assert_eq!(run.noticed_by(deer), [threat], "an untagged body was news");
    }
}
