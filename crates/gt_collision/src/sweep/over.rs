//! What a standing capsule can climb over or onto: a rail, a low wall, a ledge.

use std::f32::consts::FRAC_1_SQRT_2;

use parry3d::math::{Vec2, Vec3};

use super::{
    BodySize, GAP, LEAVING, LIFT_M, SKIN_M, SolidMesh, StepLimits, TOUCH_M, rest_on_slope,
};

/// The body is set down along its way at places this share of its radius apart.
const PLACES_PER_RADIUS: f32 = 4.0;
/// Heights to cross at are tried this share of its radius apart. An opening that is higher than the
/// bent body by less than that may be missed.
const LEVELS_PER_RADIUS: f32 = 6.0;
/// An edge between two of those places stands up to 0.008 of the radius higher than the feet rest at
/// either of them. The top is given so much higher.
const EDGE_PER_RADIUS: f32 = 0.01;
/// More levels than this, or more places on one of them, are a mistake in the limits.
const MOST_TRIES: f32 = 200.0;

/// What a body climbs over or onto, in the mesh's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverLimits {
    /// The top of the thing lies from `lowest_m` to `highest_m` over the feet.
    pub lowest_m: f32,
    pub highest_m: f32,
    /// The height of the body while it crosses, bent.
    pub bent_m: f32,
    /// What is thicker than this is climbed onto and not over. The body is set down at places a
    /// quarter of its radius apart, so a thing may be that much thicker before it counts.
    pub thickest_m: f32,
    /// How far below the feet the ground behind it may lie.
    pub deepest_m: f32,
    /// How the body stands where it comes down.
    pub stand: StepLimits,
}

impl OverLimits {
    /// These limits, stated in metres, for a mesh of `units_per_metre`.
    pub fn scaled(self, units_per_metre: f32) -> Self {
        Self {
            lowest_m: self.lowest_m * units_per_metre,
            highest_m: self.highest_m * units_per_metre,
            bent_m: self.bent_m * units_per_metre,
            thickest_m: self.thickest_m * units_per_metre,
            deepest_m: self.deepest_m * units_per_metre,
            stand: self.stand.scaled(units_per_metre),
        }
    }

    fn is_sound(self) -> bool {
        let lengths = [self.bent_m, self.thickest_m, self.deepest_m];
        lengths.iter().all(|m| m.is_finite() && *m >= 0.0)
            && self.lowest_m > 0.0
            && self.highest_m >= self.lowest_m
            && self.highest_m.is_finite()
            && self.stand.is_finite()
    }
}

/// A way over a thing, or onto it. It is free if the body walks to `start`, bends there to
/// [`OverLimits::bent_m`], rises to the height of `top`, goes level over `landing` and comes down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Over {
    /// Where one `step` leads the body on its way to the thing: close before it, or before what keeps
    /// the feet from it, as a leaning face or a ditch does. It may lie lower or higher than the feet
    /// that asked, and many short steps may end elsewhere.
    pub start: Vec3,
    /// Where the feet are at the highest point of the way, just over the thing.
    pub top: Vec3,
    /// Where the body stands after it: on the ground behind, up on the thing or on what stands
    /// behind it.
    pub landing: Vec3,
}

/// The side of a thing that a body meets.
struct Front {
    /// Where the upper body is close before it. The feet may not get there.
    near: Vec3,
    /// The level way straight at it, of length 1.
    across: Vec3,
}

/// A level way of the bent body over a thing.
struct Crossing {
    from: Vec3,
    across: Vec3,
    /// How far it is to the place close before the thing.
    before: f32,
    /// How far it is free.
    free: f32,
}

/// A place on the way across.
struct Place {
    /// How far the body's middle has come beyond the front of the thing.
    beyond: f32,
    /// Where its feet come to rest.
    rest: Vec3,
}

impl SolidMesh {
    /// The way over the first thing that stops a body on its way `ahead` on (x, z), or onto it. It
    /// leads straight at the thing's face, at most 45 degrees off `ahead`. Nothing where the thing
    /// is too low or too high, where a roof leaves no room, where the body cannot stand after it,
    /// where it can simply walk there, or with numbers that are not finite.
    ///
    /// This only looks. The caller moves the body along the way that `Over` describes.
    pub fn over(
        &self,
        feet: Vec3,
        ahead: Vec2,
        body: BodySize,
        limits: OverLimits,
    ) -> Option<Over> {
        let is_finite = feet.is_finite() && ahead.is_finite() && body.is_finite();
        let is_capsule = body.radius_m > 0.0 && body.height_m >= 2.0 * body.radius_m;
        if !(is_finite && is_capsule && limits.is_sound()) {
            return None;
        }
        let front = self.front_of_what_stops(feet, ahead, body, limits.lowest_m)?;
        let to_it = front.near - feet;
        let walked = self.step(feet, Vec2::new(to_it.x, to_it.z), body, limits.stand);
        let start = walked.feet;
        let bent = BodySize {
            height_m: limits.bent_m.max(2.0 * body.radius_m),
            ..body
        };
        let lowest_y = feet.y + limits.lowest_m;
        let over = self
            .crossings(start, &front, lowest_y, bent, limits)?
            .find_map(|crossing| {
                let places = self.places(&crossing, bent, feet.y - limits.deepest_m - LIFT_M);
                let (at, landing) = self
                    .landing_behind(&places, lowest_y, body, limits)
                    .or_else(|| self.landing_on(&places, lowest_y, body, limits))?;
                let way = places[..=at].iter().map(|place| place.rest);
                let highest = way.max_by(|a, b| a.y.total_cmp(&b.y))?;
                let top_y = highest.y + EDGE_PER_RADIUS * body.radius_m;
                Some(Over {
                    start,
                    top: highest.with_y(top_y.min(crossing.from.y)),
                    landing,
                })
            })?;
        (!self.walks_to(over.landing, feet, body, limits.stand)).then_some(over)
    }

    /// The front of what is in the body's way higher than `lowest`. A wall that it only brushes
    /// turns the way aside once.
    fn front_of_what_stops(
        &self,
        feet: Vec3,
        ahead: Vec2,
        body: BodySize,
        lowest: f32,
    ) -> Option<Front> {
        let mut left = Vec3::new(ahead.x, 0.0, ahead.y);
        let way = left.try_normalize()?;
        let upper = BodySize {
            height_m: (body.height_m - lowest).max(2.0 * body.radius_m),
            ..body
        }
        .capsule();
        let mut at = feet + Vec3::Y * lowest;
        for _ in 0..2 {
            let hit = self.cast(&upper, at, left, LEAVING)?;
            at += left * hit.time_of_impact;
            let normal = self
                .way_off(at, hit.witness1.y, &upper)
                .unwrap_or(hit.normal1);
            let out = normal.with_y(0.0).try_normalize()?;
            if -out.dot(way) >= FRAC_1_SQRT_2 - 1e-3 {
                // The round end passes a little over a low edge before it touches it.
                let passed = body.radius_m - (at - hit.witness1).dot(out);
                return Some(Front {
                    near: at + out * (passed + GAP),
                    across: -out,
                });
            }
            left *= 1.0 - hit.time_of_impact;
            left -= out * left.dot(out).min(0.0);
            at += out * GAP;
        }
        None
    }

    /// The ways of the bent body over a thing that get far enough to stand on it, the lowest first.
    /// Each begins over `start`, as high as the body can rise there.
    fn crossings(
        &self,
        start: Vec3,
        front: &Front,
        lowest_y: f32,
        bent: BodySize,
        limits: OverLimits,
    ) -> Option<impl Iterator<Item = Crossing>> {
        let radius = bent.radius_m;
        let across = front.across;
        let before = (front.near - start).with_y(0.0).dot(across);
        let farthest = before + 2.0 * radius + limits.thickest_m + radius / PLACES_PER_RADIUS;
        // A thing exactly as high as the limit must not hold the body.
        let most = limits.highest_m - limits.lowest_m + LIFT_M;
        let levels = (most / radius * LEVELS_PER_RADIUS).ceil();
        if levels > MOST_TRIES || farthest / radius * PLACES_PER_RADIUS > MOST_TRIES {
            return None;
        }
        let capsule = bent.capsule();
        let highest_y = self.raise(start, &capsule, lowest_y + most - start.y).y;
        let crossings = (0..=levels as u8)
            .map(move |level| lowest_y + f32::from(level) * radius / LEVELS_PER_RADIUS)
            // Under a roof the last level is as high as it lets the body.
            .take_while(move |y| y - radius / LEVELS_PER_RADIUS < highest_y)
            .map(move |y| start.with_y(y.min(highest_y)))
            .filter(move |from| from.y >= start.y)
            .filter_map(move |from| {
                let free = self
                    .cast(&capsule, from, across * farthest, LEAVING)
                    .map_or(farthest, |hit| farthest * hit.time_of_impact - GAP);
                (free >= before + 2.0 * radius).then_some(Crossing {
                    from,
                    across,
                    before,
                    free,
                })
            });
        Some(crossings)
    }

    /// Where the bent body comes to rest when it is set down along the crossing, no deeper than
    /// `deepest_y`.
    fn places(&self, crossing: &Crossing, bent: BodySize, deepest_y: f32) -> Vec<Place> {
        let apart = bent.radius_m / PLACES_PER_RADIUS;
        let down = Vec3::Y * (deepest_y - crossing.from.y);
        let count = (crossing.free / apart) as u8;
        (1..=count)
            .filter_map(|place| {
                let gone = f32::from(place) * apart;
                let from = crossing.from + crossing.across * gone;
                let hit = self.cast(&bent.capsule(), from, down, LEAVING)?;
                Some(Place {
                    beyond: gone - crossing.before - bent.radius_m - GAP,
                    rest: from + down * hit.time_of_impact,
                })
            })
            .collect()
    }

    /// The first place behind the thing where the body stands, and its number.
    fn landing_behind(
        &self,
        places: &[Place],
        lowest_y: f32,
        body: BodySize,
        limits: OverLimits,
    ) -> Option<(usize, Vec3)> {
        let first_up = places.iter().position(|place| place.rest.y >= lowest_y)?;
        let after = places.iter().enumerate().skip(first_up);
        after
            .filter(|(_, place)| place.rest.y < lowest_y)
            .find_map(|(at, place)| Some((at, self.standing_at(place.rest, body, limits.stand)?)))
    }

    /// The first place on top of a thick thing where the body stands, and its number.
    fn landing_on(
        &self,
        places: &[Place],
        lowest_y: f32,
        body: BodySize,
        limits: OverLimits,
    ) -> Option<(usize, Vec3)> {
        if !self.goes_on(places, lowest_y, limits.thickest_m) {
            return None;
        }
        let whole_on_it = |place: &Place| place.beyond + GAP >= body.radius_m;
        let mut on = places.iter().enumerate();
        on.find_map(|(at, place)| {
            let is_on_it = place.rest.y >= lowest_y && whole_on_it(place);
            let landing = is_on_it.then(|| self.standing_at(place.rest, body, limits.stand))??;
            Some((at, landing))
        })
    }

    /// Whether the thing goes on beyond `thickest`, or up to the wall that ends the way before that.
    fn goes_on(&self, places: &[Place], lowest_y: f32, thickest: f32) -> bool {
        // The round foot still rests on the rim of a thing that ends in a drop.
        let is_over_it = |place: &Place| {
            let above = place.rest.y - lowest_y;
            above >= 0.0 && self.floor(place.rest, SKIN_M, above).is_some()
        };
        let is_beyond = |place: &Place| place.beyond > thickest;
        places.last().is_some_and(|last| {
            if is_beyond(last) {
                let mut far = places.iter().filter(|place| is_beyond(place));
                far.any(is_over_it)
            } else {
                is_over_it(last)
            }
        })
    }

    /// Where the whole body stands under or near `rest`, with floor under its middle and free of
    /// every wall.
    fn standing_at(&self, rest: Vec3, body: BodySize, limits: StepLimits) -> Option<Vec3> {
        let stood = self.step(rest, Vec2::ZERO, body, limits);
        // In touch with a wall it could not walk away from there. A step leaves `GAP`.
        let wider = BodySize {
            radius_m: body.radius_m + TOUCH_M + 0.5 * GAP,
            ..body
        };
        let rests = rest_on_slope(stood.ground_normal, body) + SKIN_M;
        let is_down = self.floor(stood.feet, SKIN_M, rests).is_some();
        (!stood.blocked && is_down && self.is_clear(stood.feet, wider)).then_some(stood.feet)
    }

    fn walks_to(&self, to: Vec3, from: Vec3, body: BodySize, limits: StepLimits) -> bool {
        let way = to - from;
        let walked = self.step(from, Vec2::new(way.x, way.z), body, limits);
        walked.feet.distance(to) < 0.5 * body.radius_m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: BodySize = BodySize {
        radius_m: 0.3,
        height_m: 1.8,
    };
    const LIMITS: OverLimits = OverLimits {
        lowest_m: 0.4,
        highest_m: 1.55,
        bent_m: 0.8,
        thickest_m: 0.7,
        deepest_m: 3.0,
        stand: StepLimits {
            up_m: 0.35,
            down_m: 0.35,
            steepest_rad: 0.8,
        },
    };
    const REACH: Vec2 = Vec2::new(0.8, 0.0);

    fn quad([a, b, c, d]: [Vec3; 4]) -> [[Vec3; 3]; 2] {
        [[a, b, c], [a, c, d]]
    }

    /// A closed box from `low` to `high`.
    fn block(low: [f32; 3], high: [f32; 3]) -> Vec<[Vec3; 3]> {
        let at = |corner: u8| {
            let of = |axis: usize| {
                if corner >> axis & 1 == 1 {
                    high[axis]
                } else {
                    low[axis]
                }
            };
            Vec3::new(of(0), of(1), of(2))
        };
        [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ]
        .into_iter()
        .flat_map(|side| quad(side.map(at)))
        .collect()
    }

    /// Ground at 0 around the feet and at `behind` from x = 1 on, and `things` on it.
    fn yard(behind: f32, things: &[Vec<[Vec3; 3]>]) -> SolidMesh {
        let mut faces = block([-6.0, -9.0, -6.0], [1.0, 0.0, 6.0]);
        faces.extend(block([1.0, -9.0, -6.0], [8.0, behind, 6.0]));
        faces.extend(things.iter().flatten());
        SolidMesh::new(&faces).unwrap()
    }

    /// A wall across the way whose front is 0.5 before the feet.
    fn wall(top: f32, thick: f32) -> Vec<[Vec3; 3]> {
        block([0.5, -0.1, -3.0], [0.5 + thick, top, 3.0])
    }

    fn moved_ahead(faces: Vec<[Vec3; 3]>, by: f32) -> Vec<[Vec3; 3]> {
        faces
            .into_iter()
            .map(|face| face.map(|at| at + Vec3::X * by))
            .collect()
    }

    fn ahead(solid: &SolidMesh) -> Option<Over> {
        solid.over(Vec3::ZERO, REACH, BODY, LIMITS)
    }

    fn is_near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn a_thin_wall_is_crossed_from_the_lowest_height_to_the_highest() {
        for top in (41_u8..=155).map(|cm| f32::from(cm) * 0.01) {
            let over = ahead(&yard(0.0, &[wall(top, 0.2)])).unwrap_or_else(|| panic!("{top}"));
            assert!(is_near(over.start.x, 0.2), "{top}: {over:?}");
            assert_eq!(over.start.y, 0.0, "{top}");
            assert!((top..top + 0.01).contains(&over.top.y), "{top}: {over:?}");
            assert!(is_near(over.landing.y, 0.0), "{top}: {over:?}");
            assert!((1.0..1.12).contains(&over.landing.x), "{top}: {over:?}");
        }
        for top in [0.3, 0.39, 1.56, 4.0] {
            assert_eq!(ahead(&yard(0.0, &[wall(top, 0.2)])), None, "{top}");
        }
    }

    #[test]
    fn what_is_low_is_as_thick_as_what_is_high() {
        for top in [0.41, 0.55, 1.4] {
            let landing = |thick| ahead(&yard(0.0, &[wall(top, thick)])).unwrap().landing.y;
            assert!(is_near(landing(0.7), 0.0), "{top}");
            assert!(is_near(landing(0.8), top), "{top}");
        }
    }

    #[test]
    fn posts_and_ground_that_is_higher_or_lower_behind_do_not_matter() {
        let posts: Vec<_> = (-10_i8..=10)
            .map(|post| {
                let z = f32::from(post) * 0.15;
                block([0.8, 0.0, z], [0.84, 1.0, z + 0.04])
            })
            .collect();
        for behind in [-0.5, 0.0, 0.3] {
            let solid = yard(behind, &posts);
            let over = solid.over(Vec3::ZERO, Vec2::X * 1.2, BODY, LIMITS);
            let over = over.expect("over");
            assert!(is_near(over.landing.y, behind), "{over:?}");
        }
    }

    #[test]
    fn a_body_that_touches_the_thing_already_gets_over() {
        let solid = yard(0.0, &[wall(0.9, 0.2)]);
        for x in [0.1995, 0.2] {
            let over = solid.over(Vec3::X * x, REACH, BODY, LIMITS);
            assert!(over.is_some(), "{x}");
        }
    }

    #[test]
    fn a_wall_beside_the_way_does_not_hide_the_thing() {
        let beside = block([-6.0, -0.1, -3.0], [6.0, 4.0, -0.3005]);
        let solid = yard(0.0, &[wall(0.9, 0.2), beside]);
        for degrees in [0.0_f32, -1.0, -20.0] {
            let way = Vec2::from_angle(degrees.to_radians()) * 0.8;
            let over = solid.over(Vec3::ZERO, way, BODY, LIMITS).expect("over");
            assert!(is_near(over.landing.y, 0.0), "{degrees}: {over:?}");
        }
    }

    #[test]
    fn a_thick_thing_may_have_a_gutter() {
        let far = block([1.1, -0.1, -3.0], [3.0, 0.9, 3.0]);
        let over = ahead(&yard(0.0, &[wall(0.9, 0.2), far])).expect("over");
        assert!(is_near(over.landing.y, 0.9), "{over:?}");
        assert!(over.landing.x >= 1.1 - 2.0 * GAP, "{over:?}");
    }

    /// Asks for the way over `solid` and walks it: to `start`, up and across, each time with the body
    /// that `Over` names.
    fn walked_over(solid: &SolidMesh) -> Over {
        let over = solid
            .over(Vec3::ZERO, Vec2::X * 1.2, BODY, LIMITS)
            .expect("over");
        assert!(solid.is_clear(over.start, BODY), "in stone: {over:?}");
        let way = Vec2::new(over.start.x, over.start.z);
        let walked = solid.step(Vec3::ZERO, way, BODY, LIMITS.stand).feet;
        assert!(walked.distance(over.start) < 0.002, "{walked}: {over:?}");
        let bent = BodySize {
            height_m: LIMITS.bent_m,
            ..BODY
        }
        .capsule();
        let up = over.top.y + LIFT_M - over.start.y;
        let raised = solid.raise(over.start, &bent, up);
        assert!(raised.y >= over.top.y, "held at {raised}: {over:?}");
        let level = (over.landing - over.start).with_y(0.0);
        assert!(
            solid.cast(&bent, raised, level, LEAVING).is_none(),
            "{over:?}"
        );
        over
    }

    /// A face that leans back from (0.5, 0) to (`back`, 1), level to 0.2 behind that, then a drop.
    fn leaning(back: f32) -> Vec<[Vec3; 3]> {
        let line = |x: f32, y: f32| [Vec3::new(x, y, -3.0), Vec3::new(x, y, 3.0)];
        let edges = [
            (0.5, 0.0),
            (back, 1.0),
            (back + 0.2, 1.0),
            (back + 0.2, 0.0),
        ];
        edges
            .windows(2)
            .flat_map(|two| {
                let ([a, b], [d, c]) = (line(two[0].0, two[0].1), line(two[1].0, two[1].1));
                quad([a, b, c, d])
            })
            .collect()
    }

    #[test]
    fn before_a_leaning_face_the_body_starts_where_its_feet_have_room() {
        for degrees in [1.0_f32, 10.0, 27.0] {
            let back = 0.5 + degrees.to_radians().tan();
            let solid = yard(0.0, &[leaning(back)]);
            let over = walked_over(&solid);
            // Where the round foot touches the face.
            let (sin, cos) = degrees.to_radians().sin_cos();
            let touches = 0.5 - 0.3 * (1.0 - sin) / cos;
            assert!(is_near(over.start.x, touches), "{degrees}: {over:?}");
            assert!(is_near(over.landing.y, 0.0), "{degrees}: {over:?}");
        }
    }

    #[test]
    fn a_plinth_a_kerb_or_a_ditch_before_the_thing_does_not_hold_the_body_in_stone() {
        let plinth = block([0.5, -0.1, -3.0], [0.8, 0.3, 3.0]);
        let kerb = block([0.4, -0.1, -3.0], [0.8, 0.38, 3.0]);
        for (low, height) in [(plinth, 0.3), (kerb, 0.0)] {
            let rail = block([0.8, -0.1, -3.0], [0.84, 0.9, 3.0]);
            let over = walked_over(&yard(0.0, &[low, rail]));
            assert!(is_near(over.start.y, height), "{over:?}");
            assert!(is_near(over.landing.y, 0.0), "{over:?}");
        }
        let mut faces = block([-6.0, -9.0, -6.0], [0.1, 0.0, 6.0]);
        faces.extend(block([0.1, -9.0, -6.0], [0.6, -2.0, 6.0]));
        faces.extend(block([0.6, -9.0, -6.0], [8.0, 0.0, 6.0]));
        faces.extend(block([0.6, -0.1, -3.0], [0.7, 0.9, 3.0]));
        let over = walked_over(&SolidMesh::new(&faces).unwrap());
        assert!(over.start.x < 0.15, "it stays before the ditch: {over:?}");
        assert!(is_near(over.landing.y, 0.0), "{over:?}");
    }

    #[test]
    fn a_planter_with_a_higher_rim_behind_is_crossed_over_that_rim() {
        let planter = [
            block([0.5, -0.1, -3.0], [0.7, 0.9, 3.0]),
            block([0.7, -0.1, -3.0], [1.1, 0.5, 3.0]),
            block([1.1, -0.1, -3.0], [1.15, 1.0, 3.0]),
        ];
        let over = walked_over(&yard(0.0, &planter));
        assert!(is_near(over.top.y, 1.0), "{over:?}");
        assert!(is_near(over.landing.y, 0.0), "{over:?}");
    }

    #[test]
    fn a_rail_of_2_cm_is_crossed_as_a_wall_is() {
        let rail = |top: f32| block([0.5, top - 0.02, -3.0], [0.52, top, 3.0]);
        let over = ahead(&yard(0.0, &[rail(1.0), rail(0.5)])).expect("over");
        assert!(is_near(over.top.y, 1.0), "{over:?}");
        assert!(is_near(over.landing.y, 0.0), "{over:?}");
    }

    #[test]
    fn what_is_thick_is_climbed_onto() {
        for (thick, height) in [(0.7, 0.0), (0.8, 0.9), (3.0, 0.9)] {
            let over = ahead(&yard(0.0, &[wall(0.9, thick)])).expect("over");
            assert!(is_near(over.top.y, 0.9), "{thick}: {over:?}");
            assert!(is_near(over.landing.y, height), "{thick}: {over:?}");
        }
    }

    #[test]
    fn a_drop_behind_is_taken_down_to_the_deepest() {
        let over = ahead(&yard(-2.9, &[wall(0.9, 0.5)])).expect("over");
        assert!(is_near(over.landing.y, -2.9), "{over:?}");
        assert!(ahead(&yard(-3.0, &[wall(0.9, 0.5)])).is_some(), "the limit");
        assert_eq!(ahead(&yard(-3.1, &[wall(0.9, 0.5)])), None);
    }

    #[test]
    fn a_roof_must_leave_room_for_the_bent_body_and_for_standing_behind() {
        let roof = |low: f32, from: f32| block([from, low, -3.0], [6.0, low + 0.2, 3.0]);
        let under = |low, from| ahead(&yard(0.0, &[wall(0.9, 0.2), roof(low, from)]));
        assert!(under(1.85, -3.0).is_some());
        assert_eq!(under(1.75, 0.4), None, "no room to stand behind it");
    }

    #[test]
    fn a_roof_over_the_thing_alone_must_leave_room_for_the_bent_body() {
        let under = |low: f32| {
            let roof = block([0.5, low, -3.0], [0.7, low + 0.2, 3.0]);
            ahead(&yard(0.0, &[wall(0.9, 0.2), roof]))
        };
        assert_eq!(under(1.65), None);
        assert!(under(1.8).is_some());
    }

    #[test]
    fn the_body_rises_before_the_thing_and_not_under_the_roof_behind_it() {
        let roof = block([-0.5, 1.9, -3.0], [0.3, 2.1, 3.0]);
        let solid = yard(0.0, &[moved_ahead(wall(1.2, 0.2), 0.5), roof]);
        let over = solid
            .over(Vec3::ZERO, Vec2::X * 1.2, BODY, LIMITS)
            .expect("over");
        assert!(is_near(over.start.x, 0.7), "{over:?}");
    }

    #[test]
    fn an_opening_over_a_sill_is_climbed_through() {
        let lintel = block([0.5, 1.9, -3.0], [0.7, 4.0, 3.0]);
        let over = ahead(&yard(0.0, &[wall(0.9, 0.2), lintel])).expect("over");
        assert!(is_near(over.top.y, 0.9), "{over:?}");
    }

    #[test]
    fn it_needs_room_between_the_thing_and_a_wall_behind_it() {
        let niche = block([1.25, 0.0, -3.0], [1.4, 4.0, 3.0]);
        assert_eq!(ahead(&yard(0.0, &[wall(0.9, 0.2), niche])), None);
    }

    #[test]
    fn the_way_leads_straight_over_from_up_to_45_degrees() {
        let solid = yard(0.0, &[wall(0.9, 0.2)]);
        for degrees in [-44.0_f32, -30.0, 15.0, 30.0, 44.0] {
            let way = Vec2::from_angle(degrees.to_radians()) * 0.8;
            let over = solid.over(Vec3::ZERO, way, BODY, LIMITS).expect("over");
            let stopped_z = 0.2 * degrees.to_radians().tan();
            assert!(is_near(over.landing.z, stopped_z), "{degrees}: {over:?}");
        }
        let along = Vec2::from_angle(1.0) * 0.8;
        assert_eq!(solid.over(Vec3::ZERO, along, BODY, LIMITS), None);
    }

    #[test]
    fn what_can_be_walked_is_not_climbed() {
        assert_eq!(ahead(&yard(0.0, &[])), None, "level");
        let ramp = quad([
            Vec3::new(0.0, 0.0, -3.0),
            Vec3::new(0.0, 0.0, 3.0),
            Vec3::new(4.0, 3.2, 3.0),
            Vec3::new(4.0, 3.2, -3.0),
        ]);
        assert_eq!(ahead(&yard(0.0, &[ramp.to_vec()])), None, "a slope");
        let stairs: Vec<_> = (1_u8..12)
            .map(|step| {
                let of = |share: f32| f32::from(step) * share;
                block([of(0.3), -0.1, -3.0], [6.0, of(0.17), 3.0])
            })
            .collect();
        assert_eq!(ahead(&yard(0.0, &stairs)), None, "stairs");
    }

    #[test]
    fn it_answers_the_same_in_a_mesh_of_3_units_to_the_metre() {
        let scaled = |faces: Vec<[Vec3; 3]>| {
            let far = Vec3::new(900.0, 1600.0, 900.0);
            faces
                .into_iter()
                .map(move |face| face.map(|at| at * 3.0 + far))
        };
        for top in (41_u8..=157).map(|cm| f32::from(cm) * 0.01) {
            let mut faces: Vec<_> = scaled(block([-6.0, -1.0, -6.0], [8.0, 0.0, 6.0])).collect();
            faces.extend(scaled(wall(top, 0.2)));
            let solid = SolidMesh::new(&faces).unwrap();
            let feet = Vec3::new(900.0, 1600.0, 900.0);
            let over = solid.over(feet, REACH * 3.0, BODY.scaled(3.0), LIMITS.scaled(3.0));
            let Some(over) = over else {
                assert!(top > 1.55, "{top}");
                continue;
            };
            assert!(top < 1.56, "{top}: {over:?}");
            assert!(
                is_near((over.landing.y - feet.y) / 3.0, 0.0),
                "{top}: {over:?}"
            );
            let gone = (over.landing.x - feet.x) / 3.0;
            assert!((1.0..1.12).contains(&gone), "{top}: {over:?}");
        }
    }

    #[test]
    fn numbers_that_are_not_finite_or_make_no_sense_lead_nowhere() {
        let solid = yard(0.0, &[wall(0.9, 0.2)]);
        let nan = Vec3::new(f32::NAN, 0.0, 0.0);
        assert_eq!(solid.over(nan, REACH, BODY, LIMITS), None);
        assert_eq!(solid.over(Vec3::ZERO, Vec2::ZERO, BODY, LIMITS), None);
        for wrong in [f32::NAN, f32::INFINITY, 1e6, 0.0, -1.0] {
            let limits = OverLimits {
                highest_m: wrong,
                ..LIMITS
            };
            assert_eq!(solid.over(Vec3::ZERO, REACH, BODY, limits), None, "{wrong}");
        }
        let flat = BodySize {
            radius_m: 0.0,
            ..BODY
        };
        assert_eq!(solid.over(Vec3::ZERO, REACH, flat, LIMITS), None);
    }
}
