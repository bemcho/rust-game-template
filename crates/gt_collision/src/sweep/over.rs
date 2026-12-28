//! What a standing capsule can climb over or onto: a rail, a low wall, a ledge.

use std::f32::consts::FRAC_1_SQRT_2;

use parry3d::math::{Vec2, Vec3};

use super::{
    BodySize, GAP, LEAVING, LIFT_M, SKIN_M, SolidMesh, StepLimits, TOUCH_M, rest_on_slope,
};

/// The body is set down along its way at places this share of its radius apart.
const PLACES_PER_RADIUS: f32 = 4.0;
/// Heights to cross at are tried this share of its radius apart.
const LEVELS_PER_RADIUS: f32 = 3.0;
/// More questions than this are a mistake in the limits.
const MOST_TRIES: f32 = 200.0;

/// What a body climbs over or onto, in the mesh's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverLimits {
    /// The top of the thing lies from `lowest_m` to `highest_m` over the feet.
    pub lowest_m: f32,
    pub highest_m: f32,
    /// The height of the body while it crosses, bent.
    pub bent_m: f32,
    /// What is thicker than this is climbed onto and not over.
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

/// A way over a thing, or onto it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Over {
    /// Where the feet are at the highest point of the way, at rest on the thing.
    pub top: Vec3,
    /// Where the body stands after it: on the ground behind, or up on the thing.
    pub landing: Vec3,
}

/// A place on the way across.
struct Place {
    /// How far the body has come since it touched the thing.
    gone: f32,
    /// Where its feet come to rest. Nothing where that is too deep.
    rest: Option<Vec3>,
}

impl SolidMesh {
    /// The way over the first thing that stops a body on its way `ahead` on (x, z), or onto it. It
    /// leads straight at the thing's face, at most 45 degrees off `ahead`. Nothing where the thing
    /// is too low or too high, where a roof leaves no room, where the body cannot stand after it,
    /// where it can simply walk there, or with numbers that are not finite.
    ///
    /// This only looks. The caller moves the body: up to the height of `top`, across, and down.
    pub fn over(
        &self,
        feet: Vec3,
        ahead: Vec2,
        body: BodySize,
        limits: OverLimits,
    ) -> Option<Over> {
        let is_sound = feet.is_finite() && ahead.is_finite() && body.is_finite();
        if !is_sound || !limits.is_sound() || body.radius_m <= 0.0 {
            return None;
        }
        let (start, across) = self.stopped_by(feet, ahead, body, limits.lowest_m)?;
        let bent = BodySize {
            height_m: limits.bent_m.max(2.0 * body.radius_m),
            ..body
        };
        let (raised, free) = self.lowest_way_across(start, across, bent, limits)?;
        let places = self.places(raised, across, free, bent, feet.y - limits.deepest_m);
        let over = self.come_down(&places, feet.y, body, limits)?;
        (!self.walks_to(over.landing, feet, body, limits.stand)).then_some(over)
    }

    /// Where the body touches what is in its way higher than `lowest`, and the level way straight
    /// at it.
    fn stopped_by(
        &self,
        feet: Vec3,
        ahead: Vec2,
        body: BodySize,
        lowest: f32,
    ) -> Option<(Vec3, Vec3)> {
        let ahead = Vec3::new(ahead.x, 0.0, ahead.y);
        let way = ahead.try_normalize()?;
        let upper = BodySize {
            height_m: (body.height_m - lowest).max(2.0 * body.radius_m),
            ..body
        };
        let from = feet + Vec3::Y * lowest;
        let hit = self.cast(&upper.capsule(), from, ahead, LEAVING)?;
        let across = -hit.normal1.with_y(0.0).try_normalize()?;
        let is_faced = across.dot(way) >= FRAC_1_SQRT_2 - 1e-3;
        is_faced.then(|| (feet + ahead * hit.time_of_impact - across * GAP, across))
    }

    /// The lowest place over `start` from which the bent body gets across far enough to stand on
    /// the thing, and how far it gets.
    fn lowest_way_across(
        &self,
        start: Vec3,
        across: Vec3,
        bent: BodySize,
        limits: OverLimits,
    ) -> Option<(Vec3, f32)> {
        let capsule = bent.capsule();
        // A thing exactly as high as the limit must not hold the body.
        let highest = self.raise(start, &capsule, limits.highest_m + LIFT_M);
        let (low, high) = (limits.lowest_m, highest.y - start.y);
        let levels = ((high - low) / bent.radius_m * LEVELS_PER_RADIUS).ceil();
        if !(0.0..=MOST_TRIES).contains(&levels) {
            return None;
        }
        let farthest = 2.0 * bent.radius_m + limits.thickest_m + bent.radius_m / PLACES_PER_RADIUS;
        (0..=levels as u8).find_map(|level| {
            let up = (low + f32::from(level) * bent.radius_m / LEVELS_PER_RADIUS).min(high);
            let raised = start + Vec3::Y * up;
            let free = self
                .cast(&capsule, raised, across * farthest, LEAVING)
                .map_or(farthest, |hit| farthest * hit.time_of_impact - GAP);
            (free >= 2.0 * bent.radius_m).then_some((raised, free))
        })
    }

    /// Sets the bent body down at places from `raised` on, no deeper than `deepest_y`.
    fn places(
        &self,
        raised: Vec3,
        across: Vec3,
        free: f32,
        bent: BodySize,
        deepest_y: f32,
    ) -> Vec<Place> {
        let apart = bent.radius_m / PLACES_PER_RADIUS;
        let down = Vec3::Y * (deepest_y - raised.y);
        let count = (free / apart).min(MOST_TRIES) as u8;
        (1..=count)
            .map(|place| {
                let gone = f32::from(place) * apart;
                let from = raised + across * gone;
                let rest = self
                    .cast(&bent.capsule(), from, down, LEAVING)
                    .map(|hit| from + down * hit.time_of_impact);
                Place { gone, rest }
            })
            .collect()
    }

    fn come_down(
        &self,
        places: &[Place],
        feet_y: f32,
        body: BodySize,
        limits: OverLimits,
    ) -> Option<Over> {
        let is_up = |place: &Place| {
            place
                .rest
                .is_some_and(|rest| rest.y - feet_y >= limits.lowest_m)
        };
        let first_up = places.iter().position(is_up)?;
        let standing = |(at, place): (usize, &Place)| {
            let landing = self.standing_at(place.rest?, body, limits.stand)?;
            let way = places[..=at].iter().filter_map(|place| place.rest);
            let top = way.max_by(|a, b| a.y.total_cmp(&b.y))?;
            Some(Over { top, landing })
        };
        let on = places.iter().enumerate().skip(first_up);
        let mut behind = on.clone().filter(|(_, place)| !is_up(place));
        if let Some(over) = behind.find_map(standing) {
            return Some(over);
        }
        // The round foot still rests on the rim of a thing that ends in a drop.
        let lowest_y = feet_y + limits.lowest_m;
        let over_the_thing = 2.0 * GAP..=limits.thickest_m;
        let goes_on = places
            .iter()
            .filter(|place| over_the_thing.contains(&(place.gone - body.radius_m)))
            .filter_map(|place| place.rest)
            .all(|rest| self.floor(rest, SKIN_M, rest.y - lowest_y).is_some());
        if !goes_on {
            return None;
        }
        on.filter(|(_, place)| is_up(place) && place.gone >= 2.0 * body.radius_m)
            .find_map(standing)
    }

    /// Where the whole body stands under or near `rest`, with floor under its middle and free of
    /// every wall.
    fn standing_at(&self, rest: Vec3, body: BodySize, limits: StepLimits) -> Option<Vec3> {
        let stood = self.step(rest, Vec2::ZERO, body, limits);
        // In touch with a wall it could not walk away from there.
        let wider = BodySize {
            radius_m: body.radius_m + TOUCH_M + GAP,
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

    fn ahead(solid: &SolidMesh) -> Option<Over> {
        solid.over(Vec3::ZERO, REACH, BODY, LIMITS)
    }

    fn is_near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn a_thin_wall_is_crossed_from_the_lowest_height_to_the_highest() {
        for top in [0.41, 0.7, 1.1, 1.55] {
            let over = ahead(&yard(0.0, &[wall(top, 0.2)])).expect("over");
            assert!(is_near(over.top.y, top), "{top}: {over:?}");
            assert!(is_near(over.landing.y, 0.0), "{top}: {over:?}");
            assert!((1.0..1.12).contains(&over.landing.x), "{top}: {over:?}");
        }
        for top in [0.3, 0.39, 1.56, 4.0] {
            assert_eq!(ahead(&yard(0.0, &[wall(top, 0.2)])), None, "{top}");
        }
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
        assert_eq!(ahead(&yard(-3.1, &[wall(0.9, 0.5)])), None);
    }

    #[test]
    fn a_roof_must_leave_room_for_the_bent_body_and_for_standing_behind() {
        let roof = |low: f32, from: f32| block([from, low, -3.0], [6.0, low + 0.2, 3.0]);
        let under = |low, from| ahead(&yard(0.0, &[wall(0.9, 0.2), roof(low, from)]));
        assert!(under(1.85, -3.0).is_some());
        assert_eq!(under(1.65, 0.4), None, "no room over the wall");
        assert_eq!(under(1.75, 0.4), None, "no room to stand behind it");
    }

    #[test]
    fn an_opening_over_a_sill_is_climbed_through() {
        let lintel = block([0.5, 1.9, -3.0], [0.7, 4.0, 3.0]);
        let over = ahead(&yard(0.0, &[wall(0.9, 0.2), lintel])).expect("over");
        assert!(is_near(over.top.y, 0.9), "{over:?}");
    }

    #[test]
    fn it_needs_a_free_place_to_stand_behind() {
        let niche = block([1.0, 0.0, -3.0], [1.2, 4.0, 3.0]);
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
        for (top, crosses) in [(0.42, true), (1.54, true), (1.57, false)] {
            let mut faces: Vec<_> = scaled(block([-6.0, -1.0, -6.0], [8.0, 0.0, 6.0])).collect();
            faces.extend(scaled(wall(top, 0.2)));
            let solid = SolidMesh::new(&faces).unwrap();
            let feet = Vec3::new(900.0, 1600.0, 900.0);
            let over = solid.over(feet, REACH * 3.0, BODY.scaled(3.0), LIMITS.scaled(3.0));
            assert_eq!(over.is_some(), crosses, "{top}: {over:?}");
        }
    }

    #[test]
    fn numbers_that_are_not_finite_or_make_no_sense_lead_nowhere() {
        let solid = yard(0.0, &[wall(0.9, 0.2)]);
        let nan = Vec3::new(f32::NAN, 0.0, 0.0);
        assert_eq!(solid.over(nan, REACH, BODY, LIMITS), None);
        assert_eq!(solid.over(Vec3::ZERO, Vec2::ZERO, BODY, LIMITS), None);
        let endless = OverLimits {
            highest_m: f32::INFINITY,
            ..LIMITS
        };
        assert_eq!(solid.over(Vec3::ZERO, REACH, BODY, endless), None);
    }
}
