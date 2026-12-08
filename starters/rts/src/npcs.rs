//! The demo's cast, in std types: what each kind of walker is, and where the
//! townsfolk, the caravan, the herd and the wolves walk.
//!
//! Positions are `[x, z]` in metres. [`crate::npc`] puts these on the ground.

use gt_npc::{Ends, React, Reaction, Route};

/// What a player unit's body is.
pub const PLAYER: u32 = 1;
/// What a deer's body is.
pub const DEER: u32 = 2;
/// What a wolf's body is.
pub const WOLF: u32 = 4;
/// What a building placed during play is, while it is news.
pub const BUILDING: u32 = 8;

/// The middle of the meadow the herd and the wolves live on, beside the town.
pub const MEADOW: [f32; 2] = [420.0, -110.0];

/// How far from [`MEADOW`] the herd's loops are set, metres.
const DEER_RING: f32 = 20.0;
/// The half-side of a deer's loop, metres: a square of 10 m.
const DEER_HALF: f32 = 5.0;
/// The half-side of the wolves' loop, metres: a square of 80 m.
const WOLF_HALF: f32 = 40.0;
/// The half-side of a herd's loop, metres: a square of 6 m.
const HERD_HALF: f32 = 3.0;
/// How far apart the herd's loops are set, metres: 4 m of grass between them.
const HERD_SPOT: f32 = 10.0;
/// How many deer graze the meadow's ring of loops.
const DEER_LOOPS: usize = 12;

/// One of the demo's walkers: what it looks like, how it goes and what it
/// notices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcKind {
    /// A townsperson on the town's loop or its street.
    Townsperson,
    /// The caravan's leader, which takes the town's wide way round.
    CaravanLeader,
    /// One of the caravan's followers, in a chain behind the leader.
    Caravan,
    /// One of the herd, grazing its own small loop.
    Deer,
    /// One of the wolves circling the meadow.
    Wolf,
}

impl NpcKind {
    /// How much ground it takes, in metres.
    pub const fn radius(self) -> f32 {
        match self {
            Self::CaravanLeader => 2.0,
            Self::Townsperson | Self::Caravan | Self::Deer | Self::Wolf => 0.5,
        }
    }

    /// Its pace on its rounds, in metres a second.
    pub const fn walk(self) -> f32 {
        match self {
            Self::Townsperson => 1.4,
            Self::CaravanLeader | Self::Caravan => 3.0,
            Self::Deer => 1.2,
            Self::Wolf => 1.5,
        }
    }

    /// Its pace when it runs, in metres a second.
    pub const fn run(self) -> f32 {
        match self {
            Self::Townsperson => 5.0,
            Self::CaravanLeader => 6.0,
            Self::Caravan => 5.0,
            Self::Deer => 6.0,
            Self::Wolf => 7.0,
        }
    }

    /// Its colour, on the ground and on the maps, as red, green and blue.
    pub const fn colour(self) -> [f32; 3] {
        match self {
            Self::Townsperson => [0.25, 0.7, 0.3],
            Self::CaravanLeader | Self::Caravan => [0.6, 0.35, 0.85],
            Self::Deer => [0.78, 0.62, 0.38],
            Self::Wolf => [0.55, 0.12, 0.12],
        }
    }

    /// What its body is to whoever notices bodies; 0 for the town's and the
    /// caravan's, which nobody watches.
    pub const fn tags(self) -> u32 {
        match self {
            Self::Deer => DEER,
            Self::Wolf => WOLF,
            Self::Townsperson | Self::CaravanLeader | Self::Caravan => 0,
        }
    }

    /// What it is called in a log line. The two of the caravan share one name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Townsperson => "townsperson",
            Self::CaravanLeader | Self::Caravan => "caravan",
            Self::Deer => "deer",
            Self::Wolf => "wolf",
        }
    }

    /// What it notices and what it does about it: the townsfolk gather at a new
    /// building, the deer flee from player units and wolves, and the wolves
    /// chase deer. The caravan has nothing it watches.
    pub fn reaction(self) -> Option<Reaction> {
        match self {
            Self::Townsperson => Some(Reaction {
                notice: 30.0,
                forget: 40.0,
                max_s: 25.0,
                calm_s: 6.0,
                react: React::Gather { stand: 3.0 },
                ..Reaction::gather(BUILDING)
            }),
            Self::Deer => Some(Reaction {
                notice: 20.0,
                forget: 28.0,
                ..Reaction::flee(PLAYER | WOLF)
            }),
            Self::Wolf => Some(Reaction {
                notice: 23.0,
                forget: 31.0,
                max_s: 8.5,
                calm_s: 20.0,
                react: React::Chase {
                    contact: 0.5,
                    leash: 31.0,
                },
                ..Reaction::chase(DEER)
            }),
            Self::CaravanLeader | Self::Caravan => None,
        }
    }
}

/// `route` as a walker takes it to go back to its point `came_from`: the same
/// legs, heading for that point first. A walker turned again on the way comes
/// from the last point of the result.
///
/// A route that does not loop is walked from one of its ends, so this goes back
/// to the point only when that is an end, as on the demo's two-point street.
pub fn turned_back(route: &Route, came_from: usize) -> Route {
    if route.ends() != Ends::Loop {
        return if came_from == 0 {
            route.clone()
        } else {
            route.reversed()
        };
    }
    let mut points = route.points().to_vec();
    points.rotate_left(came_from + 1);
    points.reverse();
    Route::new(points, Ends::Loop).expect("the same legs, walked the other way")
}

/// The loop the town's walkers go round: 6 m outside the houses.
pub fn town_loop() -> Vec<[f32; 2]> {
    vec![
        [236.0, -297.0],
        [304.0, -297.0],
        [304.0, -243.0],
        [236.0, -243.0],
    ]
}

/// The street between the town's rows, walked there and back.
pub fn street() -> Vec<[f32; 2]> {
    vec![[230.0, -270.0], [310.0, -270.0]]
}

/// The caravan's loop: past the town on its +z side, past it on its -z side
/// and past its +x end. Its first leg cuts through the houses, so the leader
/// walks it through `gt_path`.
pub fn caravan_loop() -> Vec<[f32; 2]> {
    vec![[270.0, -225.0], [270.0, -315.0], [360.0, -270.0]]
}

/// The herd's twelve loops: squares of 10 m, each on its own spot of a 20 m
/// circle round [`MEADOW`].
pub fn deer_loops() -> Vec<Vec<[f32; 2]>> {
    (0..DEER_LOOPS)
        .map(|i| {
            let angle = i as f32 * std::f32::consts::TAU / DEER_LOOPS as f32;
            square(
                [
                    MEADOW[0] + DEER_RING * angle.cos(),
                    MEADOW[1] + DEER_RING * angle.sin(),
                ],
                DEER_HALF,
            )
        })
        .collect()
}

/// The wolves' loop: a square of 80 m round [`MEADOW`].
pub fn wolf_loop() -> Vec<[f32; 2]> {
    square(MEADOW, WOLF_HALF)
}

/// `count` loops for a herd at `centre`: squares of 6 m on spots 10 m apart,
/// ring by ring out from the centre, so that no two loops overlap.
pub fn herd_loops(count: usize, centre: [f32; 2]) -> Vec<Vec<[f32; 2]>> {
    crate::spawn::spots(centre, HERD_SPOT)
        .take(count)
        .map(|at| square(at, HERD_HALF))
        .collect()
}

/// The square loop of side twice `half` centred on `at`, in the order it is
/// walked.
fn square(at: [f32; 2], half: f32) -> Vec<[f32; 2]> {
    [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
        .map(|[dx, dz]| [at[0] + dx * half, at[1] + dz * half])
        .to_vec()
}

#[cfg(test)]
mod tests {
    use gt_collision::Footprint;
    use gt_terrain::{Heightfield, Layout};

    use super::*;
    use crate::land;
    use crate::sites::{self, PAD, PAD_LOAD_HALF};

    /// Ground this steep, in radians, is slow going: no route of the demo's
    /// walks it.
    const SLOPE: f32 = 0.45;
    /// A half-side of the building the gather site holds, metres.
    const GATHER_HALF: f32 = 6.0;
    /// Metres between a route and that building's disc.
    const GATHER_CLEAR: f32 = 3.0;
    /// Metres between the building's disc and the town's loop.
    const GATHER_NEAR: f32 = 30.0;

    /// The points every 0.5 m along the legs through `points`, the closing leg
    /// back to the first one included when `closed`.
    fn along(points: &[[f32; 2]], closed: bool) -> Vec<[f32; 2]> {
        let mut legs: Vec<([f32; 2], [f32; 2])> =
            points.windows(2).map(|leg| (leg[0], leg[1])).collect();
        if closed && points.len() > 2 {
            legs.push((points[points.len() - 1], points[0]));
        }
        let mut spots = Vec::new();
        for (from, to) in legs {
            let steps = ((to[0] - from[0]).hypot(to[1] - from[1]) / 0.5).ceil() as u32;
            let steps = steps.max(1);
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                spots.push([
                    from[0] + (to[0] - from[0]) * t,
                    from[1] + (to[1] - from[1]) * t,
                ]);
            }
        }
        spots
    }

    /// The houses of the town, as the discs and rectangles walkers keep off.
    fn houses() -> Vec<Footprint> {
        sites::town().iter().map(sites::Site::footprint).collect()
    }

    /// Metres from `at` to the nearest house, 0 inside one.
    fn from_houses(houses: &[Footprint], at: [f32; 2]) -> f32 {
        houses
            .iter()
            .map(|house| house.distance(at))
            .fold(f32::MAX, f32::min)
    }

    #[test]
    fn the_layout_walks_on_open_ground() {
        let heights = Heightfield::build(Layout::default(), &land::height);
        let houses = houses();
        let caravan = caravan_loop();
        // Each route's legs, sampled every 0.5 m: its own points and whether
        // the leg back to the first one is walked too. The caravan's first leg
        // is the one that needs a path, so its other two are given in order.
        let mut routes: Vec<(String, Vec<[f32; 2]>, f32, bool)> = vec![
            (
                "the town's loop".into(),
                town_loop(),
                NpcKind::Townsperson.radius(),
                true,
            ),
            (
                "the street".into(),
                street(),
                NpcKind::Townsperson.radius(),
                true,
            ),
            (
                "the caravan's other legs".into(),
                vec![caravan[1], caravan[2], caravan[0]],
                NpcKind::CaravanLeader.radius(),
                false,
            ),
            (
                "the wolves' loop".into(),
                wolf_loop(),
                NpcKind::Wolf.radius(),
                true,
            ),
        ];
        for (i, deer) in deer_loops().into_iter().enumerate() {
            routes.push((format!("deer {i}"), deer, NpcKind::Deer.radius(), true));
        }
        for (name, points, radius, closed) in routes {
            for at in along(&points, closed) {
                let gap = from_houses(&houses, at);
                assert!(
                    gap >= radius + 1.0,
                    "{name} passes {gap} m from the houses at {at:?}"
                );
                let slope = heights.slope_at(at);
                assert!(slope < SLOPE, "{name} climbs {slope} rad at {at:?}");
            }
        }
    }

    #[test]
    fn the_caravans_first_leg_needs_a_path() {
        let houses = houses();
        let points = caravan_loop();
        let crossed = along(&points[..2], false)
            .into_iter()
            .filter(|&at| from_houses(&houses, at) <= 0.0)
            .count();
        assert!(crossed > 0, "the caravan's first leg misses the town");
    }

    #[test]
    fn the_gather_site_is_near_the_town_and_off_every_route() {
        let centre = [215.0, -270.0];
        let disc = GATHER_HALF * std::f32::consts::SQRT_2;
        let mut routes = vec![town_loop(), street(), wolf_loop(), caravan_loop()];
        routes.extend(deer_loops());
        for route in &routes {
            for at in along(route, true) {
                let gap = (at[0] - centre[0]).hypot(at[1] - centre[1]) - disc;
                assert!(gap >= GATHER_CLEAR, "a route passes {gap} m from the site");
            }
        }
        let town = town_loop();
        // The leg along the town's -x side.
        let nearest = along(&[town[3], town[0]], false)
            .into_iter()
            .map(|at| (at[0] - centre[0]).hypot(at[1] - centre[1]))
            .fold(f32::MAX, f32::min);
        assert!(
            nearest - disc <= GATHER_NEAR,
            "the site is {} m from the town's loop",
            nearest - disc
        );
    }

    #[test]
    fn herd_loops_are_seeded_squares() {
        let loops = herd_loops(1000, PAD);
        assert_eq!(loops.len(), 1000);
        let mut bounds: Vec<([f32; 2], [f32; 2])> = Vec::new();
        for (i, points) in loops.iter().enumerate() {
            assert_eq!(points.len(), 4, "loop {i}");
            for side in points.windows(2) {
                let length = (side[1][0] - side[0][0]).hypot(side[1][1] - side[0][1]);
                assert!(
                    (length - 2.0 * HERD_HALF).abs() < 1e-4,
                    "loop {i}: {length} m"
                );
            }
            let (mut min, mut max) = (points[0], points[0]);
            for at in points {
                for k in 0..2 {
                    assert!(
                        (at[k] - PAD[k]).abs() <= PAD_LOAD_HALF,
                        "loop {i} reaches {at:?}"
                    );
                    min[k] = min[k].min(at[k]);
                    max[k] = max[k].max(at[k]);
                }
            }
            for (other_min, other_max) in &bounds {
                let overlaps = (0..2).all(|k| min[k] < other_max[k] && other_min[k] < max[k]);
                assert!(!overlaps, "loop {i} overlaps one at {other_min:?}");
            }
            bounds.push((min, max));
        }
    }

    #[test]
    fn turning_back_heads_for_the_point_it_came_from() {
        let [a, b, c, d] = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let square = Route::new(vec![a, b, c, d], Ends::Loop).expect("a loop");
        // From b to c, and so back to b, then on round the other way.
        assert_eq!(turned_back(&square, 1).points(), [b, a, d, c]);
        // On the closing leg and the first: the ends of the points' order.
        assert_eq!(turned_back(&square, 3).points(), [d, c, b, a]);
        assert_eq!(turned_back(&square, 0).points(), [a, d, c, b]);

        let street = Route::new(vec![a, b], Ends::BackAndForth)
            .and_then(|route| route.resting(3.0))
            .expect("a street");
        assert_eq!(turned_back(&street, 0), street);
        assert_eq!(turned_back(&street, 1), street.reversed());
    }

    #[test]
    fn kinds_are_consistent() {
        for kind in [
            NpcKind::Townsperson,
            NpcKind::CaravanLeader,
            NpcKind::Caravan,
            NpcKind::Deer,
            NpcKind::Wolf,
        ] {
            assert!((0.3..=3.0).contains(&kind.radius()), "{kind:?}");
            assert!(kind.walk() < kind.run(), "{kind:?}");
            if let Some(rule) = kind.reaction() {
                assert_eq!(rule.validate(), Ok(()), "{kind:?}");
            }
        }
    }

    #[test]
    fn the_kinds_carry_the_demo_s_numbers() {
        use NpcKind::*;
        for (kind, radius, walk, run, tags) in [
            (Townsperson, 0.5, 1.4, 5.0, 0),
            (CaravanLeader, 2.0, 3.0, 6.0, 0),
            (Caravan, 0.5, 3.0, 5.0, 0),
            (Deer, 0.5, 1.2, 6.0, DEER),
            (Wolf, 0.5, 1.5, 7.0, WOLF),
        ] {
            assert_eq!(
                (kind.radius(), kind.walk(), kind.run(), kind.tags()),
                (radius, walk, run, tags),
                "{kind:?}"
            );
        }

        let gather = Townsperson.reaction().expect("the townsfolk gather");
        assert_eq!(gather.notices, BUILDING);
        assert_eq!((gather.notice, gather.forget), (30.0, 40.0));
        assert_eq!((gather.max_s, gather.calm_s), (25.0, 6.0));
        assert_eq!(gather.react, React::Gather { stand: 3.0 });

        let flee = Deer.reaction().expect("the deer flee");
        assert_eq!(flee.notices, PLAYER | WOLF);
        assert_eq!((flee.notice, flee.forget), (20.0, 28.0));

        let chase = Wolf.reaction().expect("the wolves chase");
        assert_eq!(chase.notices, DEER);
        assert_eq!((chase.notice, chase.forget), (23.0, 31.0));
        assert_eq!((chase.max_s, chase.calm_s), (8.5, 20.0));
        assert_eq!(
            chase.react,
            React::Chase {
                contact: 0.5,
                leash: 31.0
            }
        );

        assert_eq!(CaravanLeader.reaction(), None);
        assert_eq!(Caravan.reaction(), None);
        assert_eq!(
            [Townsperson.name(), CaravanLeader.name(), Caravan.name()],
            ["townsperson", "caravan", "caravan"]
        );
        assert_eq!([Deer.name(), Wolf.name()], ["deer", "wolf"]);
    }
}
