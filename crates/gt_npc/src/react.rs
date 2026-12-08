//! Noticing a body on the ground plane (world x, z) and reacting to it: which
//! one is noticed, what the NPC then wants, and why the reaction ends.

use crate::route::distance;

/// What an NPC notices and what it then does. The defaults of [`Reaction::flee`],
/// [`Reaction::chase`] and [`Reaction::gather`] may be changed field by field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reaction {
    /// A body is noticed when its tags share a bit with these.
    pub notices: u32,
    /// Metres, edge to edge: a body this near starts the reaction.
    pub notice: f32,
    /// Metres, edge to edge, at least `notice`: farther is out of mind.
    pub forget: f32,
    /// The longest the reaction lasts, seconds.
    pub max_s: f32,
    /// Seconds after it ends in which nothing new is noticed.
    pub calm_s: f32,
    /// What the NPC does about the body.
    pub react: React,
}

/// What an NPC does about the body it noticed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum React {
    /// Runs straight away from it.
    Flee,
    /// Runs at it.
    Chase {
        /// Metres, edge to edge, at which it is caught.
        contact: f32,
        /// Gives up this many metres from where it noticed.
        leash: f32,
    },
    /// Walks up to it and stays.
    Gather {
        /// Metres, edge to edge, it stands at.
        stand: f32,
    },
}

/// Why a reaction ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReactionEnd {
    /// The NPC fled out of reach.
    Safe,
    /// The chase reached it.
    Caught,
    /// What it chased or gathered at got farther than `forget`.
    Lost,
    /// It is no more, a flight or chase found no watched tag left on it, or
    /// the reacting NPC lost the body or position it reacts from.
    Gone,
    /// The chase went too far from where it started.
    Leashed,
    /// The reaction lasted `max_s`.
    Expired,
}

impl Reaction {
    /// Run from whatever has the tags `notices`.
    pub fn flee(notices: u32) -> Self {
        Reaction {
            notices,
            notice: 23.0,
            forget: 31.0,
            max_s: 4.0,
            calm_s: 6.0,
            react: React::Flee,
        }
    }

    /// Chase whatever has the tags `notices`.
    pub fn chase(notices: u32) -> Self {
        Reaction {
            notices,
            notice: 22.0,
            forget: 30.0,
            max_s: 8.0,
            calm_s: 6.0,
            react: React::Chase {
                contact: 0.5,
                leash: 37.0,
            },
        }
    }

    /// Go and look at whatever has the tags `notices`.
    pub fn gather(notices: u32) -> Self {
        Reaction {
            notices,
            notice: 18.0,
            forget: 22.0,
            max_s: 7.5,
            calm_s: 6.0,
            react: React::Gather { stand: 4.2 },
        }
    }

    /// Refused, naming the field: a distance or `calm_s` that is not finite or
    /// below 0, `forget` below `notice`, and `max_s` that is not finite or not
    /// above 0, so that every reaction ends.
    pub fn validate(&self) -> Result<(), String> {
        not_below_zero("Reaction.notice", self.notice)?;
        not_below_zero("Reaction.forget", self.forget)?;
        if self.forget < self.notice {
            return Err(format!(
                "Reaction.forget ({}) is below Reaction.notice ({})",
                self.forget, self.notice
            ));
        }
        if !(self.max_s.is_finite() && self.max_s > 0.0) {
            return Err(format!(
                "Reaction.max_s must be finite and above 0, not {}",
                self.max_s
            ));
        }
        not_below_zero("Reaction.calm_s", self.calm_s)?;
        match self.react {
            React::Flee => Ok(()),
            React::Chase { contact, leash } => {
                not_below_zero("React::Chase.contact", contact)?;
                not_below_zero("React::Chase.leash", leash)
            }
            React::Gather { stand } => not_below_zero("React::Gather.stand", stand),
        }
    }
}

fn not_below_zero(field: &str, value: f32) -> Result<(), String> {
    if value.is_finite() && value >= 0.0 {
        return Ok(());
    }
    Err(format!(
        "{field} must be finite and not below 0, not {value}"
    ))
}

/// Metres between the edges of two discs on the ground plane: that of their
/// centres less both radii, and 0 when they overlap.
pub fn edge_distance(a: [f32; 2], a_radius: f32, b: [f32; 2], b_radius: f32) -> f32 {
    (distance(a, b) - a_radius - b_radius).max(0.0)
}

/// A body as an NPC looking around sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Seen {
    pub id: u64,
    pub at: [f32; 2],
    pub radius: f32,
    pub tags: u32,
}

/// The body `me` notices, and how far off its edge is: the nearest within
/// `rule.notice` that has a watched tag, and of two as near the one with the
/// lower id. Never `me` itself.
pub(crate) fn choose(
    rule: &Reaction,
    me: u64,
    at: [f32; 2],
    radius: f32,
    seen: impl IntoIterator<Item = Seen>,
) -> Option<(u64, f32)> {
    seen.into_iter()
        .filter(|body| body.id != me && body.tags & rule.notices != 0)
        .map(|body| (edge_distance(at, radius, body.at, body.radius), body.id))
        .filter(|&(edge, _)| edge <= rule.notice)
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(edge, id)| (id, edge))
}

/// A reaction under way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Active {
    /// The id of the body it is about.
    pub what: u64,
    /// Where the NPC stood when it noticed, for the leash.
    pub home: [f32; 2],
    /// Metres, edge to edge, past which the reaction ends: the rule's
    /// `forget`, or farther for a body noticed from farther than `notice`.
    pub forget: f32,
    /// Seconds it has lasted.
    pub elapsed: f32,
}

impl Active {
    /// A reaction to `what`, started at `home` with the body `edge` metres off,
    /// edge to edge. A body noticed from beyond `rule.notice` keeps its own
    /// reach: it ends as far past `rule.forget` as it was noticed early, so a
    /// game's notice at any distance still gets a flight or a chase worth the
    /// name. One noticed within `rule.notice` is unchanged.
    pub(crate) fn new(what: u64, home: [f32; 2], rule: &Reaction, edge: f32) -> Self {
        Active {
            what,
            home,
            forget: rule.forget.max(edge + rule.forget - rule.notice),
            elapsed: 0.0,
        }
    }
}

/// Metres past `contact` that still count as caught: a step may round short.
const CONTACT_SLACK: f32 = 0.01;

/// Metres within a gather's `stand` that count as standing there: a step may
/// round short of it.
const STAND_SLACK: f32 = 0.01;

/// Why the reaction `active` of an NPC at `at` ends now, if it does; of several
/// causes, the first of the order below. Its reach is the reaction's own
/// ([`Active::forget`]). `thing`: its position, radius and tags, `None` when it
/// is gone.
pub(crate) fn end(
    rule: &Reaction,
    active: &Active,
    at: [f32; 2],
    radius: f32,
    thing: Option<([f32; 2], f32, u32)>,
) -> Option<ReactionEnd> {
    let Some((thing_at, thing_radius, tags)) = thing else {
        return Some(ReactionEnd::Gone);
    };
    // A gather stays on, so a body may be news for less time than it is looked at.
    let gathering = matches!(rule.react, React::Gather { .. });
    if !gathering && tags & rule.notices == 0 {
        return Some(ReactionEnd::Gone);
    }
    let edge = edge_distance(at, radius, thing_at, thing_radius);
    if let React::Chase { contact, .. } = rule.react
        && edge <= contact + CONTACT_SLACK
    {
        return Some(ReactionEnd::Caught);
    }
    if edge > active.forget {
        return Some(match rule.react {
            React::Flee => ReactionEnd::Safe,
            React::Chase { .. } | React::Gather { .. } => ReactionEnd::Lost,
        });
    }
    if let React::Chase { leash, .. } = rule.react
        && distance(at, active.home) > leash
    {
        return Some(ReactionEnd::Leashed);
    }
    (active.elapsed >= rule.max_s).then_some(ReactionEnd::Expired)
}

/// What an NPC at `at` reacting to `thing` (position and radius) wants this
/// frame: its velocity (m/s) and the point it heads for. No step carries a
/// chaser into the thing or a gatherer past its stand.
pub(crate) fn wanted(
    rule: &Reaction,
    at: [f32; 2],
    radius: f32,
    thing: ([f32; 2], f32),
    walk: f32,
    run: f32,
    dt: f32,
) -> ([f32; 2], Option<[f32; 2]>) {
    let (thing_at, thing_radius) = thing;
    let edge = edge_distance(at, radius, thing_at, thing_radius);
    // The pace that stops `keep` metres short of the thing, edge to edge.
    let up_to = |pace: f32, keep: f32| pace.min((edge - keep).max(0.0) / dt);
    let (heading, speed, toward) = match rule.react {
        React::Flee => (direction(thing_at, at), run, None),
        // To touching, not to contact: stopping there would trail a retreat.
        React::Chase { .. } => (direction(at, thing_at), up_to(run, 0.0), Some(thing_at)),
        // Within a hair of its stand it stands still, so a step that rounded
        // short of it is no creeping for ever.
        React::Gather { stand } => (
            direction(at, thing_at),
            if edge <= stand + STAND_SLACK {
                0.0
            } else {
                up_to(walk, stand)
            },
            Some(thing_at),
        ),
    };
    // No time passes in a paused frame, so nothing is wanted of it.
    let speed = if dt == 0.0 { 0.0 } else { speed };
    ([heading[0] * speed, heading[1] * speed], toward)
}

/// The unit vector from `from` to `to`; along +x when they coincide.
fn direction(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let length = distance(from, to);
    if length == 0.0 {
        return [1.0, 0.0];
    }
    [(to[0] - from[0]) / length, (to[1] - from[1]) / length]
}

#[cfg(test)]
mod tests {
    use super::*;

    const WATCHED: u32 = 0b01;
    const OTHER: u32 = 0b10;
    const ORIGIN: [f32; 2] = [0.0, 0.0];

    /// A body of radius 0.5 m on the x axis.
    fn seen(id: u64, x: f32, tags: u32) -> Seen {
        Seen {
            id,
            at: [x, 0.0],
            radius: 0.5,
            tags,
        }
    }

    /// How a reaction that started at `home` ends for an NPC of radius 0.5 m at
    /// the origin, with a watched thing of the same size `x` metres along x.
    fn end_at(rule: &Reaction, x: f32, home: f32, elapsed: f32) -> Option<ReactionEnd> {
        end_of(rule, Some(([x, 0.0], 0.5, WATCHED)), home, elapsed)
    }

    fn end_of(
        rule: &Reaction,
        thing: Option<([f32; 2], f32, u32)>,
        home: f32,
        elapsed: f32,
    ) -> Option<ReactionEnd> {
        let active = Active {
            what: 2,
            home: [home, 0.0],
            forget: rule.forget,
            elapsed,
        };
        end(rule, &active, ORIGIN, 0.5, thing)
    }

    /// What an NPC of radius 0.5 m at the origin wants (walking 1.5 m/s, running
    /// 7 m/s) with a thing of the same size at `thing`.
    fn want(rule: &Reaction, thing: [f32; 2], dt: f32) -> ([f32; 2], Option<[f32; 2]>) {
        wanted(rule, ORIGIN, 0.5, (thing, 0.5), 1.5, 7.0, dt)
    }

    fn assert_near(velocity: [f32; 2], expected: [f32; 2]) {
        assert!(
            (velocity[0] - expected[0]).abs() < 1e-4 && (velocity[1] - expected[1]).abs() < 1e-4,
            "{velocity:?}, expected {expected:?}"
        );
    }

    #[test]
    fn the_defaults_are_roadsides() {
        let rule = |notice, forget, max_s, react| Reaction {
            notices: 5,
            notice,
            forget,
            max_s,
            calm_s: 6.0,
            react,
        };
        let chase = React::Chase {
            contact: 0.5,
            leash: 37.0,
        };

        assert_eq!(Reaction::flee(5), rule(23.0, 31.0, 4.0, React::Flee));
        assert_eq!(Reaction::chase(5), rule(22.0, 30.0, 8.0, chase));
        assert_eq!(
            Reaction::gather(5),
            rule(18.0, 22.0, 7.5, React::Gather { stand: 4.2 })
        );
        for rule in [Reaction::flee(5), Reaction::chase(5), Reaction::gather(5)] {
            assert_eq!(rule.validate(), Ok(()));
        }
    }

    #[test]
    fn bad_rules_name_the_field() {
        let names = |rule: Reaction, field: &str| {
            let error = rule.validate().expect_err(field);
            assert!(error.starts_with(field), "{error:?} for {field}");
        };
        let flee = Reaction::flee(WATCHED);
        let chasing = |contact, leash| Reaction {
            react: React::Chase { contact, leash },
            ..Reaction::chase(WATCHED)
        };

        for notice in [-1.0, f32::NAN, f32::INFINITY] {
            names(Reaction { notice, ..flee }, "Reaction.notice");
        }
        for forget in [22.0, f32::NAN, f32::INFINITY] {
            names(Reaction { forget, ..flee }, "Reaction.forget");
        }
        for max_s in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            names(Reaction { max_s, ..flee }, "Reaction.max_s");
        }
        for calm_s in [-1.0, f32::NAN, f32::INFINITY] {
            names(Reaction { calm_s, ..flee }, "Reaction.calm_s");
        }
        names(chasing(-1.0, 37.0), "React::Chase.contact");
        names(chasing(0.5, f32::NAN), "React::Chase.leash");
        names(
            Reaction {
                react: React::Gather { stand: -1.0 },
                ..flee
            },
            "React::Gather.stand",
        );

        let limits = Reaction {
            forget: flee.notice,
            calm_s: 0.0,
            ..flee
        };
        assert_eq!(limits.validate(), Ok(()));
    }

    #[test]
    fn edge_distance_is_never_below_zero() {
        assert_eq!(edge_distance(ORIGIN, 0.5, [3.0, 4.0], 1.5), 3.0);
        assert_eq!(edge_distance(ORIGIN, 2.0, [1.0, 0.0], 2.0), 0.0);
    }

    #[test]
    fn the_nearest_matching_body_is_noticed() {
        let rule = Reaction::flee(WATCHED);
        let choice = |seen: &[Seen]| choose(&rule, 1, ORIGIN, 0.5, seen.iter().copied());
        let id = |choice: Option<(u64, f32)>| choice.map(|(id, _)| id);

        // Both are 0.5 m in radius, so a body `x` m along x is `x - 1` m off.
        assert_eq!(
            choice(&[seen(2, 5.0, OTHER), seen(3, 9.0, WATCHED)]),
            Some((3, 8.0))
        );
        assert_eq!(
            choice(&[seen(2, 9.0, WATCHED), seen(3, 5.0, WATCHED | OTHER)]),
            Some((3, 4.0))
        );
        // Itself, filed where it stands.
        assert_eq!(choice(&[seen(1, 0.0, WATCHED)]), None);
        for pair in [[4, 7], [7, 4]] {
            let [first, second] = pair;
            let tied = [seen(first, 5.0, WATCHED), seen(second, -5.0, WATCHED)];
            assert_eq!(choice(&tied), Some((4, 4.0)), "{pair:?}");
        }
        // Notice is 23 m edge to edge, and both radii are 0.5 m.
        assert_eq!(id(choice(&[seen(2, 23.9, WATCHED)])), Some(2));
        assert_eq!(id(choice(&[seen(2, 24.1, WATCHED)])), None);
    }

    #[test]
    fn a_body_noticed_from_far_keeps_its_own_reach() {
        let flee = Reaction::flee(WATCHED);
        // Noticed 200 m off, where `notice` is 23 and `forget` 31: it ends as
        // far past 31 as it was noticed past 23, at 208.
        let far = Active::new(2, ORIGIN, &flee, 200.0);
        assert_eq!(far.forget, 208.0);
        let ends = |active: &Active, x: f32| {
            end(&flee, active, ORIGIN, 0.5, Some(([x, 0.0], 0.5, WATCHED)))
        };
        assert_eq!(ends(&far, 209.0), None);
        assert_eq!(ends(&far, 209.2), Some(ReactionEnd::Safe));

        // Noticed within `notice`, it is the rule's own forget.
        let near = Active::new(2, ORIGIN, &flee, 20.0);
        assert_eq!(near.forget, 31.0);
        assert_eq!(ends(&near, 32.0), None);
        assert_eq!(ends(&near, 32.2), Some(ReactionEnd::Safe));

        // A chase noticed from far off is not `Lost` at once either.
        let chase = Reaction::chase(WATCHED);
        let far = Active::new(2, ORIGIN, &chase, 200.0);
        assert_eq!(far.forget, 208.0);
        let ends = |active: &Active, x: f32| {
            end(&chase, active, ORIGIN, 0.5, Some(([x, 0.0], 0.5, WATCHED)))
        };
        assert_eq!(ends(&far, 209.0), None);
        assert_eq!(ends(&far, 209.2), Some(ReactionEnd::Lost));
    }

    #[test]
    fn ends_follow_their_precedence() {
        use ReactionEnd::*;
        let flee = Reaction::flee(WATCHED);
        let chase = Reaction::chase(WATCHED);
        let gather = Reaction::gather(WATCHED);
        // A thing 1 m along x touches: within the chase's contact.
        let touching = |tags| Some(([1.0, 0.0], 0.5, tags));

        assert_eq!(end_of(&chase, None, 0.0, 0.0), Some(Gone));
        assert_eq!(end_of(&chase, touching(0), 0.0, 0.0), Some(Gone));
        // Caught, with the leash and the time both run out.
        assert_eq!(end_at(&chase, 1.0, -40.0, 8.0), Some(Caught));
        assert_eq!(end_at(&flee, 40.0, 0.0, 4.0), Some(Safe));
        assert_eq!(end_at(&chase, 40.0, -40.0, 8.0), Some(Lost));
        assert_eq!(end_at(&gather, 40.0, 0.0, 7.5), Some(Lost));
        assert_eq!(end_at(&chase, 10.0, -40.0, 8.0), Some(Leashed));
        assert_eq!(end_at(&chase, 10.0, 0.0, 8.0), Some(Expired));
        assert_eq!(end_at(&flee, 10.0, 0.0, 4.0), Some(Expired));
        assert_eq!(end_at(&gather, 10.0, 0.0, 7.5), Some(Expired));
        for rule in [flee, chase, gather] {
            assert_eq!(end_at(&rule, 10.0, 0.0, 3.9), None, "{rule:?}");
        }
        // Only a chase has a leash, from centre to centre.
        assert_eq!(end_at(&chase, 10.0, -37.2, 0.0), Some(Leashed));
        assert_eq!(end_at(&chase, 10.0, -36.8, 0.0), None);
        assert_eq!(end_at(&flee, 10.0, -40.0, 0.0), None);
        assert_eq!(end_at(&gather, 10.0, -40.0, 0.0), None);
    }

    #[test]
    fn a_cleared_tag_ends_flee_and_chase_but_not_gather() {
        let thing = Some(([10.0, 0.0], 0.5, 0));
        let gather = Reaction::gather(WATCHED);

        for rule in [Reaction::flee(WATCHED), Reaction::chase(WATCHED)] {
            assert_eq!(end_of(&rule, thing, 0.0, 0.0), Some(ReactionEnd::Gone));
        }
        assert_eq!(end_of(&gather, thing, 0.0, 0.0), None);
        assert_eq!(end_of(&gather, thing, 0.0, 7.5), Some(ReactionEnd::Expired));
    }

    #[test]
    fn flee_runs_straight_away() {
        let rule = Reaction::flee(WATCHED);

        let (velocity, toward) = want(&rule, [3.0, 4.0], 0.05);
        assert_near(velocity, [-0.6 * 7.0, -0.8 * 7.0]);
        assert_eq!(toward, None);

        assert_eq!(want(&rule, ORIGIN, 0.05), ([7.0, 0.0], None));
    }

    #[test]
    fn chase_and_gather_stop_at_their_distance() {
        let chase = Reaction::chase(WATCHED);
        let gather = Reaction::gather(WATCHED);

        // 0.1 m edge to edge: the step in 0.05 s that makes the two touch.
        let (velocity, toward) = want(&chase, [1.1, 0.0], 0.05);
        assert_near(velocity, [2.0, 0.0]);
        assert_eq!(toward, Some([1.1, 0.0]));
        // Contact does not slow the run, and touching stops it.
        assert_eq!(want(&chase, [1.6, 0.0], 0.05).0, [7.0, 0.0]);
        assert_eq!(want(&chase, [1.0, 0.0], 0.05).0, [0.0, 0.0]);

        // 4.2 m edge to edge, then nearer than that, then 10 m out.
        assert_eq!(want(&gather, [5.2, 0.0], 0.05).0, [0.0, 0.0]);
        assert_eq!(
            want(&gather, [3.0, 0.0], 0.05),
            ([0.0, 0.0], Some([3.0, 0.0]))
        );
        assert_eq!(
            want(&gather, [0.0, 11.0], 0.05),
            ([0.0, 1.5], Some([0.0, 11.0]))
        );
    }

    #[test]
    fn a_gatherer_a_hair_off_its_stand_stands_still() {
        let gather = Reaction::gather(WATCHED);

        // A step rounded short by less than a centimetre: it stands, and the
        // movement is exactly zero, not a creep.
        let (velocity, toward) = want(&gather, [5.20001, 0.0], 0.05);
        assert_eq!(velocity, [0.0, 0.0]);
        assert_eq!(toward, Some([5.20001, 0.0]));
        // Farther than the slack, it walks on at its pace.
        let (velocity, _) = want(&gather, [5.3, 0.0], 0.05);
        assert_near(velocity, [1.5, 0.0]);
    }

    /// How a chase from x = 100 m ends, played at 60 frames a second: both are
    /// 0.4 m in radius, and the thing starts 10 m ahead, moving on at `away` m/s.
    fn chase_to_its_end(away: f32) -> ReactionEnd {
        let rule = Reaction::chase(WATCHED);
        let dt = 1.0 / 60.0;
        let mut active = Active {
            what: 2,
            home: [100.0, 0.0],
            forget: rule.forget,
            elapsed: 0.0,
        };
        let mut at = active.home;
        let mut thing = [110.0, 0.0];
        loop {
            if let Some(ended) = end(&rule, &active, at, 0.4, Some((thing, 0.4, WATCHED))) {
                return ended;
            }
            let (velocity, _) = wanted(&rule, at, 0.4, (thing, 0.4), 1.5, 7.0, dt);
            at[0] += velocity[0] * dt;
            thing[0] += away * dt;
            active.elapsed += dt;
        }
    }

    #[test]
    fn a_chase_catches_a_standing_thing() {
        assert_eq!(chase_to_its_end(0.0), ReactionEnd::Caught);
    }

    #[test]
    fn a_chase_catches_a_slower_thing_that_retreats() {
        assert_eq!(chase_to_its_end(1.5), ReactionEnd::Caught);
    }

    #[test]
    fn a_paused_frame_wants_no_velocity() {
        let thing = [10.0, 0.0];

        assert_eq!(
            want(&Reaction::flee(WATCHED), thing, 0.0),
            ([0.0, 0.0], None)
        );
        for rule in [Reaction::chase(WATCHED), Reaction::gather(WATCHED)] {
            assert_eq!(want(&rule, thing, 0.0), ([0.0, 0.0], Some(thing)));
        }
    }
}
