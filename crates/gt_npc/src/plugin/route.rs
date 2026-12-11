//! Walking a route: the component, and the system that takes each walker one
//! frame along it.

use bevy::ecs::system::ParallelCommands;
use bevy::prelude::*;

use super::{
    Body, BodyIndex, Npc, NpcMove, NpcState, PointReached, Reacts, RouteBlocked, RouteEnded, usable,
};
use crate::grid::BodyGrid;
use crate::progress::{Doing, Leg, Limits};
use crate::route::{Arrival, Cursor};
use crate::way::{Mover, Way, pass_right, way};
use crate::{Route, RouteEnd, WhenBlocked};

/// A walker whose [`Npc::arrival`] is `None` reaches a point within this many
/// metres, or within its radius when that is more.
pub(super) const ARRIVAL: f32 = 0.5;

/// Walk a route. A walker waits for a body in its way, and passes on the right
/// of one it meets head-on; [`WalkRoute::when_blocked`] says what a wait that
/// runs out does. The crate removes this, with a [`RouteEnded`], when the
/// route ends.
#[derive(Component, Clone, Debug)]
pub struct WalkRoute {
    route: Route,
    cursor: Cursor,
    /// The clocks of the way to the cursor's point, from its first frame on it.
    leg: Option<Leg>,
    /// Seconds still to stand.
    rest_left: f32,
    /// What a wait that runs out does.
    blocked: WhenBlocked,
    /// The point it last left, which a walk turns back to.
    left: Option<usize>,
    /// Stands, as the game says.
    held: bool,
}

impl WalkRoute {
    /// A walk that heads for the route's first point.
    pub fn new(route: Route) -> Self {
        WalkRoute {
            route,
            cursor: Cursor::start(),
            leg: None,
            rest_left: 0.0,
            blocked: WhenBlocked::End,
            left: None,
            held: false,
        }
    }

    /// The spot `fraction` (0 to 1, by arc length) of one pass along the route,
    /// as (world x, z), and a walk heading on from there. Put the NPC at that
    /// spot.
    pub fn part_way(route: Route, fraction: f32) -> (Self, [f32; 2]) {
        let (spot, cursor) = route.part_way(fraction);
        // It starts forward on a leg, so it has left the point before the one
        // it heads for. A route of one point has no leg.
        let points = route.points().len();
        let left = (points > 1).then(|| (cursor.next + points - 1) % points);
        let walk = WalkRoute {
            cursor,
            left,
            ..Self::new(route)
        };
        (walk, spot)
    }

    /// The same walk, doing `rule` instead when it has waited too long.
    pub fn when_blocked(self, rule: WhenBlocked) -> Self {
        WalkRoute {
            blocked: rule,
            ..self
        }
    }

    /// What a wait that runs out does.
    pub fn blocked(&self) -> WhenBlocked {
        self.blocked
    }

    /// Stand for `seconds` before walking on, or for the rest already under
    /// way when that is longer. A time that is not finite is ignored: every
    /// pause ends.
    ///
    /// A pause sent in answer to a [`PointReached`](super::PointReached) starts
    /// one step late: the frame that reaches the point walks on past it first,
    /// by up to `walk` times that frame's `dt`.
    pub fn pause(&mut self, seconds: f32) {
        if seconds.is_finite() {
            self.rest_left = self.rest_left.max(seconds);
        }
    }

    /// Stands the walker ([`NpcState::Resting`]) while `held`: no clock runs,
    /// and the leg's clocks start afresh on release. A rest already under way
    /// runs out first. A game says why: a crossing it is not safe to cross.
    pub fn hold(&mut self, held: bool) {
        if self.held && !held {
            self.leg = None;
        }
        self.held = held;
    }

    /// Whether the game holds the walk.
    pub fn is_held(&self) -> bool {
        self.held
    }

    /// Turns the walk round now: it heads for the point it last left and goes
    /// on the other way round from there, as [`WhenBlocked::TurnBack`] does
    /// after a wait. A walk that has left no point does nothing.
    pub fn turn_back(&mut self) {
        if self.turn_to_left() {
            self.leg = None;
        }
    }

    /// The index of the point it last left: `None` for a walk that has left
    /// none yet. A walk made by [`WalkRoute::part_way`] on a route of two or
    /// more points starts on a leg, so it has left the point before the one it
    /// heads for; reaching a point sets it, and a turn back sets it to the
    /// point it was heading for.
    pub fn last_left(&self) -> Option<usize> {
        self.left
    }

    /// The route being walked.
    pub fn route(&self) -> &Route {
        &self.route
    }

    /// The index of the point it heads for.
    pub fn next_point(&self) -> usize {
        self.cursor.next
    }

    /// Starts the clocks of the leg it walks afresh, from where it is now, as
    /// a walk that takes its route back after a reaction does.
    pub(super) fn restart_leg(&mut self) {
        self.leg = None;
    }

    /// The point it heads for.
    pub(super) fn target(&self) -> Vec2 {
        Vec2::from_array(self.route.points()[self.cursor.next])
    }

    /// One frame of `dt` seconds for the walker `me`: it rests, or takes the
    /// next point when it has reached one (at most one a frame), or walks.
    fn step(&mut self, me: &Mover, y: f32, npc: &Npc, bodies: &BodyGrid, dt: f32) -> Step {
        // The frame that outlasts a rest stands out the rest, and walks from
        // the next: the time spent resting is no time on the way.
        if self.rest_left > 0.0 {
            self.rest_left = (self.rest_left - dt).max(0.0);
            return Step::standing(NpcState::Resting);
        }
        // Held: it takes no point and starts no leg, and no clock runs.
        if self.held {
            return Step::standing(NpcState::Resting);
        }
        let mut reached = None;
        let arrival = npc.arrival.unwrap_or(me.radius.max(ARRIVAL));
        // A paused frame takes no point, and starts no leg's clocks.
        if dt > 0.0 && Vec2::from_array(me.at).distance(self.target()) <= arrival {
            self.leg = None;
            match self.cursor.arrive(&self.route) {
                Arrival::Finished { reached } => {
                    return Step {
                        reached: Some(reached),
                        end: Some(RouteEnd::Finished),
                        ..Step::standing(NpcState::Idle)
                    };
                }
                Arrival::Next { reached: index } => {
                    reached = Some(index);
                    self.left = reached;
                    let rest = self.route.rest_at(index);
                    if rest > 0.0 {
                        self.rest_left = rest;
                        return Step {
                            reached,
                            ..Step::standing(NpcState::Resting)
                        };
                    }
                }
            }
        }
        Step {
            reached,
            ..self.walk_on(me, y, npc, bodies, dt)
        }
    }

    /// A frame on the way to the next point: wait, pass or walk on, and give up
    /// or go on another way when the leg's clocks say so.
    fn walk_on(&mut self, me: &Mover, y: f32, npc: &Npc, bodies: &BodyGrid, dt: f32) -> Step {
        let point = self.target();
        let offset = point - Vec2::from_array(me.at);
        let distance = offset.length();
        let heading = offset.normalize_or_zero();

        // A body in the corridor is at most both radii and the gap ahead and
        // both radii beside, so none is farther off than this.
        let reach = 2.0 * me.radius + me.gap + bodies.widest();
        let others = bodies
            .near(me.at, reach)
            .filter(|body| body.tags & npc.ignores == 0)
            .filter(|body| npc.way_height.is_none_or(|band| (body.y - y).abs() < band))
            .map(|body| Mover {
                id: body.id,
                at: body.at,
                radius: body.radius,
                heading: body.heading,
                gap: body.gap,
            });
        let (doing, along) = match way(me, heading.to_array(), others) {
            Way::Clear => (Doing::Walking, heading),
            Way::PassRight => {
                let right = pass_right(heading.to_array());
                (Doing::Walking, Vec2::from_array(right))
            }
            Way::Wait => (Doing::Waiting, Vec2::ZERO),
        };

        let limits = Limits {
            progress: (0.1 * me.radius).max(0.05),
            wait_s: npc.wait_s,
            stuck_s: npc.stuck_s,
        };
        let leg = self.leg.get_or_insert_with(|| Leg::new(distance));
        if let Some(end) = leg.tick(distance, doing, dt, &limits) {
            if end == RouteEnd::Blocked && self.blocked != WhenBlocked::End {
                return self.go_on_blocked();
            }
            return Step {
                end: Some(end),
                ..Step::standing(NpcState::Idle)
            };
        }
        Step {
            wanted: NpcMove {
                // No step carries it past the point, and a paused frame wants
                // no velocity, as following and reacting do.
                velocity: if dt > 0.0 {
                    along * npc.walk.min(distance / dt)
                } else {
                    Vec2::ZERO
                },
                toward: Some(point),
            },
            state: match doing {
                Doing::Walking => NpcState::Walking,
                Doing::Waiting => NpcState::Waiting,
            },
            reached: None,
            end: None,
            blocked: None,
        }
    }

    /// Heads for the point it last left and walks the other way round from
    /// there; whether it had left one.
    fn turn_to_left(&mut self) -> bool {
        let Some(left) = self.left else {
            return false;
        };
        self.left = Some(self.cursor.next);
        self.cursor.turn(left);
        true
    }

    /// The wait ran out and the walk goes on, with the leg's clocks afresh: it
    /// turns back to the point it left, or waits on. It stands this frame.
    fn go_on_blocked(&mut self) -> Step {
        let index = self.cursor.next;
        self.leg = None;
        let then = if self.blocked == WhenBlocked::TurnBack && self.turn_to_left() {
            WhenBlocked::TurnBack
        } else {
            WhenBlocked::WaitOn
        };
        Step {
            wanted: NpcMove {
                velocity: Vec2::ZERO,
                toward: Some(self.target()),
            },
            blocked: Some((index, then)),
            ..Step::standing(NpcState::Waiting)
        }
    }
}

/// What one frame of a walk comes to.
struct Step {
    wanted: NpcMove,
    state: NpcState,
    /// The point it reached.
    reached: Option<usize>,
    /// Why the walk is over.
    end: Option<RouteEnd>,
    /// A wait ran out and the walk goes on: the point it headed for, and what
    /// it does.
    blocked: Option<(usize, WhenBlocked)>,
}

impl Step {
    /// Standing in `state`, with nothing to tell.
    fn standing(state: NpcState) -> Step {
        Step {
            wanted: NpcMove::default(),
            state,
            reached: None,
            end: None,
            blocked: None,
        }
    }
}

type Walker<'a> = (
    Entity,
    &'a Npc,
    &'a Body,
    &'a GlobalTransform,
    &'a mut WalkRoute,
    &'a mut NpcMove,
    &'a mut NpcState,
    Option<&'a Reacts>,
);

pub(super) fn steer_routes(
    time: Res<Time>,
    index: Res<BodyIndex>,
    mut walkers: Query<Walker>,
    commands: ParallelCommands,
) {
    let dt = time.delta_secs();
    walkers.par_iter_mut().for_each(
        |(entity, npc, body, transform, mut walk, mut wanted, mut state, reacts)| {
            // A reaction has it: the route waits where it is, its clocks with it.
            if reacts.is_some_and(Reacts::reacting) {
                return;
            }
            // The unusable have been warned about and stand already.
            let Ok(at) = usable(npc, Some(body), Some(transform)) else {
                return;
            };
            let me = Mover {
                id: entity.to_bits(),
                at: at.to_array(),
                radius: body.radius,
                heading: None,
                gap: npc.stop_gap,
            };
            let step = walk.step(&me, transform.translation().y, npc, &index.0, dt);
            *wanted = step.wanted;
            state.set_if_neq(step.state);
            if step.reached.is_none() && step.end.is_none() && step.blocked.is_none() {
                return;
            }
            commands.command_scope(|mut commands| {
                if let Some(index) = step.reached {
                    commands.write_message(PointReached { npc: entity, index });
                }
                if let Some((index, then)) = step.blocked {
                    commands.write_message(RouteBlocked {
                        npc: entity,
                        index,
                        then,
                    });
                }
                if let Some(end) = step.end {
                    commands.write_message(RouteEnded { npc: entity, end });
                    commands.entity(entity).try_remove::<WalkRoute>();
                }
            });
        },
    );
}
