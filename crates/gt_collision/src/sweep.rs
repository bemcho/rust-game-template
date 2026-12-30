//! A standing capsule and a camera ball against a static, two-sided triangle mesh. The capsule
//! walks it here, jumps and falls over it in `air` and looks for a way over things in `over`.

mod air;
mod over;
mod prone;
mod room;
mod tiles;

use std::f32::consts::FRAC_1_SQRT_2;
use std::fmt;

use parry3d::math::{Pose, Vec2, Vec3};
use parry3d::query::{self, Ray, RayCast, ShapeCastHit, ShapeCastOptions};
use parry3d::shape::{Ball, Capsule, Shape, TriMesh};

pub use air::{Flown, Support};
pub use over::{Over, OverLimits};
pub use prone::{CrawlRules, CrawlSurface, Prone};
pub use tiles::{TileStatus, TiledMesh};

/// Leave half a millimetre at a wall so a cast along it can start clear.
const GAP: f32 = 0.0005;
/// What a body presses into by less than this only touches it.
const TOUCH_M: f32 = 0.002;
/// A body that does not step up is lifted this far over the floor, so that the floor does not
/// hold it.
const LIFT_M: f32 = 0.0025;
/// A body may come to rest this far over the floor on the foot of a leaning wall.
const SKIN_M: f32 = 2.0 * LIFT_M;
/// A ball of this radius finds the floor over the cracks between triangles, and the edge of a sheet
/// from the nearest of the tread probes.
const CRACK_BALL_RADIUS_M: f32 = 0.005;
/// Where a body rests on an edge, walkable floor lies this far behind the edge: the top of a thin
/// kerb or the tread of a step, and not the face of a wall.
const TREAD_PROBES_M: [f32; 3] = [0.002, 0.02, 0.05];
/// That floor lies no farther above or below the edge than a walkable slope climbs on the way.
const TREAD_RISE_M: f32 = 0.06;
/// The upward part of the normal of the steepest slope a foot is lifted for: 60 degrees.
const STEEPEST_RESTED_ON: f32 = 0.5;
/// The step aside from a leaning wall is tried whole, then shortened by one of this many parts at
/// a time.
const WAYS_ASIDE: u8 = 8;
/// Ignores what is touched already and being moved away from.
const LEAVING: ShapeCastOptions = ShapeCastOptions {
    max_time_of_impact: 1.0,
    target_distance: 0.0,
    stop_at_penetration: false,
    compute_impact_geometry_on_penetration: true,
};

/// Triangles in the game's units, metres unless it scales its rules, indexed once for all the
/// queries.
#[derive(Debug)]
pub struct SolidMesh {
    mesh: TriMesh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolidMeshError {
    Empty,
    NotFinite { triangle: usize },
}

impl fmt::Display for SolidMeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a solid mesh needs at least one triangle"),
            Self::NotFinite { triangle } => {
                write!(f, "triangle {triangle} has a non-finite vertex")
            }
        }
    }
}

impl std::error::Error for SolidMeshError {}

/// An upright capsule in the mesh's units, metres in a mesh made in metres. The height includes
/// both round ends, so it is at least twice the radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodySize {
    pub radius_m: f32,
    pub height_m: f32,
}

impl BodySize {
    /// This body, stated in metres, for a mesh of `units_per_metre`.
    pub fn scaled(self, units_per_metre: f32) -> Self {
        Self {
            radius_m: self.radius_m * units_per_metre,
            height_m: self.height_m * units_per_metre,
        }
    }

    fn is_finite(self) -> bool {
        self.radius_m.is_finite() && self.height_m.is_finite()
    }

    fn is_capsule(self) -> bool {
        self.is_finite() && self.radius_m > 0.0 && self.height_m >= 2.0 * self.radius_m
    }

    fn capsule(self) -> Capsule {
        Capsule::new(
            Vec3::Y * self.radius_m,
            Vec3::Y * (self.height_m - self.radius_m),
            self.radius_m,
        )
    }
}

/// How far to step up or down, and the greatest slope from horizontal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepLimits {
    pub up_m: f32,
    pub down_m: f32,
    pub steepest_rad: f32,
}

impl StepLimits {
    /// These limits, stated in metres, for a mesh of `units_per_metre`. The slope stays.
    pub fn scaled(self, units_per_metre: f32) -> Self {
        Self {
            up_m: self.up_m * units_per_metre,
            down_m: self.down_m * units_per_metre,
            steepest_rad: self.steepest_rad,
        }
    }

    fn is_finite(self) -> bool {
        self.up_m.is_finite() && self.down_m.is_finite() && self.steepest_rad.is_finite()
    }

    fn is_walkable(self, normal: Vec3) -> bool {
        normal.y >= self.steepest_rad.cos()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stepped {
    pub feet: Vec3,
    pub ground_normal: Vec3,
    /// A wall took away some of the motion or a piece had no walkable landing.
    pub blocked: bool,
}

/// Follow the accepted path around corners. A tiled sweep checks each turn
/// against the available meshes. A single mesh needs no bookkeeping.
trait Route: Copy {
    fn visit(&mut self, at: Vec3);
}

impl Route for () {
    fn visit(&mut self, _: Vec3) {}
}

/// Why a body cannot come down where it is.
enum Refusal {
    NoFooting,
    HeldByWall { feet: Vec3, way_out: Vec3 },
}

/// Where a body comes down, and the slope of the floor there.
#[derive(Clone, Copy)]
struct Landing {
    feet: Vec3,
    ground_normal: Vec3,
}

impl SolidMesh {
    pub fn new(triangles: &[[Vec3; 3]]) -> Result<Self, SolidMeshError> {
        let mut indices = Vec::with_capacity(triangles.len());
        for (triangle, vertices) in triangles.iter().enumerate() {
            if vertices.iter().any(|v| !v.is_finite()) {
                return Err(SolidMeshError::NotFinite { triangle });
            }
            let i = (3 * triangle) as u32;
            indices.push([i, i + 1, i + 2]);
        }
        let mesh = TriMesh::new(triangles.as_flattened().to_vec(), indices)
            .map_err(|_| SolidMeshError::Empty)?;
        Ok(Self { mesh })
    }

    /// The highest floor under `at` from `up_m` above to `down_m` below, with its upward normal.
    /// A crack of a few millimetres between triangles is floor.
    pub fn floor(&self, at: Vec3, up_m: f32, down_m: f32) -> Option<(f32, Vec3)> {
        // Parry excludes the far end of a ray. Start just above the near end too,
        // so a triangle facing down is hit from above even at the upper limit.
        const EPS: f32 = 1e-5;
        let ray = Ray::new(at + Vec3::Y * (up_m + EPS), Vec3::NEG_Y);
        let reach = up_m + down_m + 2.0 * EPS;
        if !(ray.origin.is_finite() && reach.is_finite()) {
            return None;
        }
        self.mesh
            .cast_local_ray_and_get_normal(&ray, reach, false)
            .map(|hit| (ray.origin.y - hit.time_of_impact, hit.normal))
            .or_else(|| self.floor_over_a_crack(ray.origin, reach))
    }

    fn floor_over_a_crack(&self, from: Vec3, reach: f32) -> Option<(f32, Vec3)> {
        let ball = Ball::new(CRACK_BALL_RADIUS_M);
        let hit = self.cast(&ball, from, Vec3::NEG_Y * reach, LEAVING)?;
        Some((hit.witness1.y, hit.normal1))
    }

    /// How far a ball goes from `from` toward `to` before it touches, as a share of the way.
    /// One that touches at `from` goes nowhere, unless it has no way to go. No way is found
    /// through numbers that are not finite.
    pub fn ball_way(&self, from: Vec3, to: Vec3, radius_m: f32) -> f32 {
        if !(from.is_finite() && to.is_finite() && radius_m.is_finite()) {
            return 0.0;
        }
        let options = ShapeCastOptions {
            stop_at_penetration: true,
            ..LEAVING
        };
        self.cast(&Ball::new(radius_m), from, to - from, options)
            .map_or(1.0, |hit| hit.time_of_impact)
    }

    /// Whether the body fits here. Touching the floor, level or sloping, is fine.
    pub fn is_clear(&self, feet: Vec3, body: BodySize) -> bool {
        if !(feet.is_finite() && body.is_finite()) {
            return false;
        }
        let rest = self
            .floor(feet, SKIN_M, SKIN_M)
            .map_or(0.0, |(_, normal)| rest_on_slope(normal, body));
        // Where a lintel leaves no room for the rest, the body can still stand at `feet` itself.
        [0.0, rest]
            .into_iter()
            .any(|lift| self.has_room(feet + Vec3::Y * lift, body))
    }

    fn cast(
        &self,
        shape: &dyn Shape,
        from: Vec3,
        delta: Vec3,
        options: ShapeCastOptions,
    ) -> Option<ShapeCastHit> {
        query::cast_shapes(
            &Pose::IDENTITY,
            Vec3::ZERO,
            &self.mesh,
            &Pose::from_translation(from),
            delta,
            shape,
            options,
        )
        .expect("Parry supports balls and capsules against TriMesh")
    }

    /// Moves a standing body level by `along` on (x, z) and sets its feet on the floor it reaches.
    /// Numbers that are not finite leave it where it is, `blocked`.
    pub fn step(&self, feet: Vec3, along: Vec2, body: BodySize, limits: StepLimits) -> Stepped {
        self.walk(feet, along, body, limits, &mut ())
    }

    fn walk(
        &self,
        feet: Vec3,
        along: Vec2,
        body: BodySize,
        limits: StepLimits,
        route: &mut impl Route,
    ) -> Stepped {
        let mut result = Stepped {
            feet,
            ground_normal: self
                .floor(feet, limits.up_m, limits.down_m)
                .map_or(Vec3::Y, |(_, normal)| normal),
            blocked: false,
        };
        let pieces = (along.length() / (body.radius_m * 0.5)).ceil();
        let sound = feet.is_finite() && body.is_finite() && limits.is_finite();
        if !sound || !pieces.is_finite() || body.radius_m <= 0.0 {
            result.blocked = true;
            return result;
        }
        let pieces = (pieces as u32).max(1);
        let motion = Vec3::new(along.x, 0.0, along.y) / pieces as f32;
        for _ in 0..pieces {
            let Some(piece) = self.piece(result.feet, motion, body, limits, route) else {
                result.blocked = true;
                break;
            };
            result.blocked |= piece.blocked;
            result.ground_normal = piece.ground_normal;
            if piece.blocked && piece.feet == result.feet {
                break;
            }
            result.feet = piece.feet;
        }
        result
    }

    /// One short piece of a step: over what can be stepped on, or lower where the head has no
    /// room for that, or along the floor. The way that leads farthest is taken.
    fn piece<R: Route>(
        &self,
        feet: Vec3,
        motion: Vec3,
        body: BodySize,
        limits: StepLimits,
        route: &mut R,
    ) -> Option<Stepped> {
        let off_the_floor = self.rise_off_the_floor(feet, body, limits);
        let mut farthest: Option<(f32, Stepped, R)> = None;
        for up in [limits.up_m, 0.5 * limits.up_m, off_the_floor] {
            // A discarded attempt must not reject the winning route.
            let mut trial = *route;
            let Some(tried) = self.piece_raised_by(up, feet, motion, body, limits, &mut trial)
            else {
                continue;
            };
            let gained = (tried.feet - feet).dot(motion);
            if farthest.is_none_or(|(most, ..)| gained > most) {
                farthest = Some((gained, tried, trial));
            }
            if !tried.blocked {
                break;
            }
        }
        let (_, stepped, trial) = farthest.filter(|(gained, ..)| *gained >= 0.0)?;
        *route = trial;
        route.visit(stepped.feet);
        Some(stepped)
    }

    fn piece_raised_by(
        &self,
        up: f32,
        feet: Vec3,
        motion: Vec3,
        body: BodySize,
        limits: StepLimits,
        route: &mut impl Route,
    ) -> Option<Stepped> {
        let capsule = body.capsule();
        let raised = self.raise(feet, &capsule, up);
        let (across, blocked) = self.slide(raised, motion, &capsule, route);
        let (landing, pushed) = match self.land(across, feet.y, &capsule, limits) {
            Ok(landing) => (landing, false),
            Err(Refusal::NoFooting) => return None,
            Err(Refusal::HeldByWall {
                feet: held,
                way_out,
            }) => {
                route.visit(across);
                let landing = self.land_beside_the_wall(
                    across,
                    (held, way_out),
                    feet.y,
                    &capsule,
                    limits,
                    route,
                )?;
                (landing, true)
            }
        };
        Some(Stepped {
            feet: landing.feet,
            ground_normal: landing.ground_normal,
            blocked: blocked || pushed,
        })
    }

    /// A wall that leans away is met again on the way down: stands beside its foot, or nearer where
    /// a step or a kerb carries the body before that. Aside only as far as it leads down: what
    /// stands beside the wall may be higher.
    fn land_beside_the_wall(
        &self,
        raised: Vec3,
        (held, way_out): (Vec3, Vec3),
        start_y: f32,
        capsule: &Capsule,
        limits: StepLimits,
        route: &mut impl Route,
    ) -> Option<Landing> {
        (1..=WAYS_ASIDE).rev().find_map(|part| {
            let aside = way_out * (f32::from(part) / f32::from(WAYS_ASIDE));
            let mut trial = *route;
            let (beside, _) = self.slide(raised, aside, capsule, &mut trial);
            let landing = self.land(beside, start_y, capsule, limits).ok()?;
            let came_down = held.y - landing.feet.y;
            (aside.length() <= came_down + SKIN_M).then(|| {
                *route = trial;
                landing
            })
        })
    }

    /// How far to raise the feet so that they are just off the floor. Measured from the floor, so
    /// that the pieces of a step do not add up.
    fn rise_off_the_floor(&self, feet: Vec3, body: BodySize, limits: StepLimits) -> f32 {
        self.floor(feet, SKIN_M, limits.down_m)
            .map_or(LIFT_M, |(floor, normal)| {
                floor + rest_on_slope(normal, body) + LIFT_M - feet.y
            })
            .max(GAP)
    }

    fn raise(&self, feet: Vec3, capsule: &Capsule, up: f32) -> Vec3 {
        // Only the top cap enters new space on the way up.
        let head = feet + capsule.segment.b;
        let hit = self.cast(&Ball::new(capsule.radius), head, Vec3::Y * up, LEAVING);
        let rise = hit.map_or(up, |hit| (up * hit.time_of_impact - GAP).max(0.0));
        feet + Vec3::Y * rise
    }

    /// Moves a raised body level by `motion`, along the walls it meets and half a millimetre
    /// off them.
    fn slide(
        &self,
        mut at: Vec3,
        mut motion: Vec3,
        capsule: &Capsule,
        route: &mut impl Route,
    ) -> (Vec3, bool) {
        let mut blocked = false;
        for _ in 0..4 {
            let Some(way) = motion.try_normalize() else {
                break;
            };
            // Looks past the end, so that the body never ends in exact touch with a wall: from
            // there the side of the wall it stands on is not known.
            let ahead = motion + way * 2.0 * GAP;
            let Some(hit) = self.cast(capsule, at, ahead, LEAVING) else {
                return (at + motion, blocked);
            };
            blocked = true;
            // What faces down more than aside is a lintel: it leads down and under. A wall only
            // leads aside.
            let lintel = hit.normal1.y < -FRAC_1_SQRT_2;
            let face = if lintel {
                hit.normal1
            } else {
                hit.normal1.with_y(0.0)
            };
            let Some(out) = face.try_normalize() else {
                break;
            };
            let covered = (ahead * hit.time_of_impact).clamp_length_max(motion.length());
            at += covered + out * GAP;
            route.visit(at);
            motion -= covered;
            motion -= out * motion.dot(out);
            if motion.length_squared() < GAP * GAP {
                break;
            }
        }
        (at, blocked)
    }

    /// Lowers a body from `at` onto walkable floor. Where the face of a wall holds it up, the
    /// error is the level way out from that wall to where the body can come down beside it.
    fn land(
        &self,
        at: Vec3,
        start_y: f32,
        capsule: &Capsule,
        limits: StepLimits,
    ) -> Result<Landing, Refusal> {
        // The rim of the capsule can still touch a ledge when its centre is over empty air.
        let (floor, ground_normal) = self
            .floor(at, 0.0, at.y - start_y + limits.down_m)
            .ok_or(Refusal::NoFooting)?;
        let on_a_slope_to_walk_on = limits.is_walkable(ground_normal);
        let down = Vec3::Y * (floor - at.y);
        let Some(hit) = self.cast(capsule, at, down, LEAVING) else {
            return on_a_slope_to_walk_on
                .then_some(Landing {
                    feet: at.with_y(floor),
                    ground_normal,
                })
                .ok_or(Refusal::NoFooting);
        };
        let feet = at + down * hit.time_of_impact;
        let over_floor = feet.y - floor;
        let on_an_edge = limits.is_walkable(hit.normal1);
        // Under its middle there may be the steep face of what carries it: a sheet that leans.
        if !on_a_slope_to_walk_on && !on_an_edge {
            return Err(Refusal::NoFooting);
        }
        let carried = on_an_edge || self.is_tread(hit.witness1, feet, limits);
        if over_floor > SKIN_M && !carried {
            return Err(way_out_from(hit.normal1, over_floor).map_or(
                Refusal::NoFooting,
                |way_out| Refusal::HeldByWall { feet, way_out },
            ));
        }
        // From higher up the next step would not find this floor again.
        let returns = over_floor <= limits.down_m;
        // A rounded toe must not ratchet up the edge of a step higher than the limit.
        let in_reach = hit.witness1.y <= start_y + limits.up_m + GAP;
        if returns && in_reach {
            Ok(Landing {
                feet,
                ground_normal: if on_a_slope_to_walk_on {
                    ground_normal
                } else {
                    hit.normal1
                },
            })
        } else {
            Err(Refusal::NoFooting)
        }
    }

    /// Whether what a body at `at` touches at `contact` is the edge of something to stand on.
    fn is_tread(&self, contact: Vec3, at: Vec3, limits: StepLimits) -> bool {
        let Some(inward) = (contact - at).with_y(0.0).try_normalize() else {
            return true;
        };
        TREAD_PROBES_M.into_iter().any(|behind| {
            self.floor(contact + inward * behind, TREAD_RISE_M, TREAD_RISE_M)
                .is_some_and(|(_, normal)| limits.is_walkable(normal))
        })
    }
}

/// How far over the floor under its middle a round foot rests on a slope.
fn rest_on_slope(normal: Vec3, body: BodySize) -> f32 {
    body.radius_m * (1.0 / normal.y.max(STEEPEST_RESTED_ON) - 1.0)
}

/// The level way that a body leaves the face of a leaning wall by, to come down by `drop` beside
/// it. The face is too steep to walk on, which bounds the way: at 45 degrees it is `drop`.
fn way_out_from(wall_normal: Vec3, drop: f32) -> Option<Vec3> {
    let level = wall_normal.with_y(0.0);
    let steepness = level.length();
    let out = level.try_normalize()?;
    (wall_normal.y > 0.0).then(|| out * (drop * wall_normal.y / steepness + GAP))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walker::{KeyState, RollClock, WalkerRules};
    use std::f32::consts::FRAC_PI_4;

    pub(super) const BODY: BodySize = BodySize {
        radius_m: 0.3,
        height_m: 1.74,
    };
    pub(super) const LIMITS: StepLimits = StepLimits {
        up_m: 0.35,
        down_m: 0.40,
        steepest_rad: FRAC_PI_4,
    };

    pub(super) fn quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> [[Vec3; 3]; 2] {
        [[a, b, c], [a, c, d]]
    }

    // Extrude an (x, y) profile from z = -5 to z = 5.
    pub(super) fn strip(x: f32, y: f32, end_x: f32, end_y: f32) -> [[Vec3; 3]; 2] {
        quad(
            Vec3::new(x, y, -5.0),
            Vec3::new(end_x, end_y, -5.0),
            Vec3::new(end_x, end_y, 5.0),
            Vec3::new(x, y, 5.0),
        )
    }

    pub(super) fn level() -> [[Vec3; 3]; 2] {
        strip(-5.0, 0.0, 5.0, 0.0)
    }

    pub(super) fn wall() -> SolidMesh {
        SolidMesh::new(&[level(), strip(1.0, 0.0, 1.0, 3.0)].concat()).unwrap()
    }

    fn stair(height: f32) -> SolidMesh {
        SolidMesh::new(
            &[
                strip(-5.0, 0.0, 1.0, 0.0),
                strip(1.0, 0.0, 1.0, height),
                strip(1.0, height, 5.0, height),
            ]
            .concat(),
        )
        .unwrap()
    }

    #[test]
    fn refuses_empty_and_non_finite_triangles() {
        assert_eq!(SolidMesh::new(&[]).unwrap_err(), SolidMeshError::Empty);
        for bad in [f32::NAN, f32::INFINITY] {
            let mut triangles = level();
            triangles[1][2].z = bad;
            assert_eq!(
                SolidMesh::new(&triangles).unwrap_err(),
                SolidMeshError::NotFinite { triangle: 1 }
            );
        }
    }

    #[test]
    fn a_level_floor_is_walked_in_full() {
        let mesh = SolidMesh::new(&level()).unwrap();
        let moved = mesh.step(Vec3::ZERO, Vec2::X * 0.07, BODY, LIMITS);
        assert!(moved.feet.distance(Vec3::X * 0.07) < 0.001, "{moved:?}");
        assert_eq!(moved.ground_normal, Vec3::Y);
        assert!(!moved.blocked);
    }

    #[test]
    fn a_wall_stops_the_body_at_its_radius_even_in_one_long_step() {
        let moved = wall().step(Vec3::ZERO, Vec2::X * 5.0, BODY, LIMITS);
        assert!((moved.feet.x - 0.70).abs() < 0.01, "{moved:?}");
        assert!(moved.blocked);
    }

    #[test]
    fn a_slanting_way_slides_along_the_wall() {
        let moved = wall().step(Vec3::ZERO, Vec2::ONE, BODY, LIMITS);
        assert!((0.69..=0.71).contains(&moved.feet.x), "{moved:?}");
        assert!(moved.feet.z >= 0.95, "{moved:?}");
    }

    #[test]
    fn steps_of_18_and_32_cm_are_climbed_and_descended() {
        for height in [0.18, 0.32] {
            let mesh = stair(height);
            let up = mesh.step(Vec3::ZERO, Vec2::X * 2.0, BODY, LIMITS);
            assert!(
                up.feet.distance(Vec3::new(2.0, height, 0.0)) < 0.001,
                "{up:?}"
            );
            assert!(!up.blocked);
            let down = mesh.step(up.feet, -Vec2::X * 2.0, BODY, LIMITS);
            assert!(down.feet.length() < 0.001, "{down:?}");
            assert!(!down.blocked);
        }
    }

    #[test]
    fn a_step_of_40_cm_is_a_wall() {
        let moved = stair(0.40).step(Vec3::ZERO, Vec2::X * 2.0, BODY, LIMITS);
        assert!(moved.blocked && moved.feet.x < 1.0, "{moved:?}");
        assert!(moved.feet.y.abs() < 0.001);
    }

    #[test]
    fn an_edge_without_floor_is_not_left() {
        let mesh = SolidMesh::new(&level()).unwrap();
        let moved = mesh.step(Vec3::ZERO, Vec2::X * 7.0, BODY, LIMITS);
        assert!((4.85..=5.0).contains(&moved.feet.x), "{moved:?}");
        assert!(moved.blocked);
    }

    #[test]
    fn under_a_low_arch_the_body_stops() {
        let mesh = SolidMesh::new(&[level(), strip(1.0, 1.6, 4.0, 1.6)].concat()).unwrap();
        let moved = mesh.step(Vec3::ZERO, Vec2::X * 2.0, BODY, LIMITS);
        assert!(moved.blocked && moved.feet.x < 1.0, "{moved:?}");
        assert!(mesh.is_clear(moved.feet, BODY));
        assert!(!mesh.is_clear(Vec3::X * 2.0, BODY));
    }

    #[test]
    fn a_floor_above_is_not_taken() {
        let mesh = SolidMesh::new(&[level(), strip(-5.0, 3.0, 5.0, 3.0)].concat()).unwrap();
        let moved = mesh.step(Vec3::ZERO, Vec2::X, BODY, LIMITS);
        assert!(moved.feet.distance(Vec3::X) < 0.001, "{moved:?}");
        assert!(!moved.blocked);
    }

    #[test]
    fn floor_respects_both_limits_and_either_winding() {
        for triangles in [level(), strip(5.0, 0.0, -5.0, 0.0)] {
            let mesh = SolidMesh::new(&triangles).unwrap();
            for y in [-0.25, 0.0, 0.25] {
                let (height, normal) = mesh.floor(Vec3::Y * y, 0.25, 0.25).unwrap();
                assert!(height.abs() < 0.001);
                assert_eq!(normal, Vec3::Y);
            }
            assert!(mesh.floor(Vec3::Y * 0.26, 0.25, 0.25).is_none());
            assert!(mesh.floor(Vec3::Y * -0.26, 0.25, 0.25).is_none());
        }
    }

    #[test]
    fn a_drop_beyond_the_limit_is_refused() {
        let moved = stair(0.41).step(Vec3::new(2.0, 0.41, 0.0), -Vec2::X * 2.0, BODY, LIMITS);
        assert!(
            moved.blocked && moved.feet.x >= 1.0 - CRACK_BALL_RADIUS_M,
            "{moved:?}"
        );
        assert!((moved.feet.y - 0.41).abs() < 0.001);
    }

    #[test]
    fn the_slope_limit_uses_the_ground_normal() {
        for (rise, passable) in [(0.5, true), (1.5, false)] {
            let ramp = strip(1.0, 0.0, 3.0, 2.0 * rise);
            let mesh = SolidMesh::new(&[strip(-5.0, 0.0, 1.0, 0.0), ramp].concat()).unwrap();
            let moved = mesh.step(Vec3::ZERO, Vec2::X * 2.0, BODY, LIMITS);
            if passable {
                assert!(
                    !moved.blocked && (moved.feet.x - 2.0).abs() < 0.001,
                    "{moved:?}"
                );
                let normal = Vec3::new(-0.5, 1.0, 0.0).normalize();
                assert!(moved.ground_normal.distance(normal) < 0.001);
            } else {
                assert!(moved.blocked && moved.feet.x <= 1.0, "{moved:?}");
            }
        }
    }

    /// Walks `metres` at 1.4 m/s, 60 pictures a second.
    fn walk(mesh: &SolidMesh, mut feet: Vec3, way: Vec2, metres: f32) -> Stepped {
        let along = way.normalize() * (1.4 / 60.0);
        let mut last = mesh.step(feet, Vec2::ZERO, BODY, LIMITS);
        for _ in 0..(metres / along.length()) as u32 {
            last = mesh.step(feet, along, BODY, LIMITS);
            feet = last.feet;
        }
        last
    }

    /// Twelve steps up along +x from x = 0, 4 m wide, with a landing behind them.
    pub(super) fn flight(riser: f32, tread: f32) -> Vec<[Vec3; 3]> {
        let mut triangles = strip(-5.0, 0.0, 0.0, 0.0).to_vec();
        for i in 0..12 {
            let (x, y) = (i as f32 * tread, i as f32 * riser);
            triangles.extend(strip(x, y, x, y + riser));
            let end = if i == 11 { x + 5.0 } else { x + tread };
            triangles.extend(strip(x, y + riser, end, y + riser));
        }
        triangles
    }

    pub(super) fn moved_by(triangles: &[[Vec3; 3]], offset: Vec3) -> Vec<[Vec3; 3]> {
        triangles.iter().map(|t| t.map(|v| v + offset)).collect()
    }

    #[test]
    fn a_steep_face_is_not_climbed_in_small_steps_and_can_be_left() {
        for lean_deg in [5.0f32, 10.0, 15.0, 30.0, 40.0] {
            let foot = strip(1.0, 0.0, 1.0 + 3.0 * lean_deg.to_radians().tan(), 3.0);
            let mesh = SolidMesh::new(&[level(), foot].concat()).unwrap();
            for way in [Vec2::X, Vec2::new(1.0, 5.0), Vec2::new(5.0, 1.0)] {
                let at_wall = walk(&mesh, Vec3::new(0.5, 0.0, -3.0), way, 3.0);
                assert!(at_wall.blocked, "{lean_deg} {way} {at_wall:?}");
                assert!(at_wall.feet.y <= SKIN_M, "{lean_deg} {way} {at_wall:?}");
                let back = walk(&mesh, at_wall.feet, -Vec2::X, 0.5);
                let left = at_wall.feet.x - back.feet.x;
                assert!(left > 0.45, "{lean_deg} {way} {at_wall:?} {back:?}");
            }
        }
    }

    #[test]
    fn a_leaning_wall_is_slid_along() {
        let foot = strip(1.0, 0.0, 1.26, 3.0);
        let mesh = SolidMesh::new(&[level(), foot].concat()).unwrap();
        let moved = mesh.step(Vec3::ZERO, Vec2::ONE, BODY, LIMITS);
        assert!(moved.feet.z >= 0.95 && moved.feet.x < 0.8, "{moved:?}");
        let walked = walk(&mesh, Vec3::Z * -3.0, Vec2::ONE, 5.0);
        assert!(walked.feet.z > 0.4, "{walked:?}");
    }

    #[test]
    fn a_doorway_a_little_higher_than_the_body_is_entered() {
        for (sill, lintel) in [(0.0, 1.76), (0.0, 1.9), (0.0, 2.05), (0.12, 2.0)] {
            let mut triangles = [level(), strip(1.0, lintel, 1.3, lintel)].concat();
            triangles.extend(strip(1.0, lintel, 1.0, 3.0));
            triangles.extend(strip(1.0, 0.0, 1.0, sill));
            triangles.extend(strip(1.0, sill, 1.3, sill));
            triangles.extend(strip(1.3, 0.0, 1.3, sill));
            let mesh = SolidMesh::new(&triangles).unwrap();
            for (from, way) in [(0.0, Vec2::X), (2.5, -Vec2::X)] {
                let through = walk(&mesh, Vec3::X * from, way, 2.5);
                let gone = (through.feet.x - from).abs();
                assert!(gone > 2.4, "{sill} {lintel} {way} {through:?}");
                assert!(through.feet.y.abs() < 0.001, "{through:?}");
            }
        }
    }

    #[test]
    fn stairs_are_climbed_along_a_leaning_side_wall() {
        for lean_deg in [2.0f32, 5.0, 10.0, 16.7] {
            let lean = 6.0 * lean_deg.to_radians().tan();
            let side = quad(
                Vec3::new(-3.0, 0.0, 1.0),
                Vec3::new(9.0, 0.0, 1.0),
                Vec3::new(9.0, 6.0, 1.0 + lean),
                Vec3::new(-3.0, 6.0, 1.0 + lean),
            );
            let mesh = SolidMesh::new(&[flight(0.17, 0.28), side.to_vec()].concat()).unwrap();
            for way in [Vec2::new(1.0, 0.1), Vec2::new(1.0, 0.5)] {
                let up = walk(&mesh, Vec3::X * -1.0, way, 7.0);
                assert!((up.feet.y - 2.04).abs() < SKIN_M, "{lean_deg} {way} {up:?}");
            }
        }
    }

    #[test]
    fn a_stair_carries_the_body_before_the_foot_of_the_wall_beside_it() {
        let side = quad(
            Vec3::new(-3.0, 0.0, 1.0),
            Vec3::new(9.0, 0.0, 1.0),
            Vec3::new(9.0, 6.0, 2.8),
            Vec3::new(-3.0, 6.0, 2.8),
        );
        let mesh = SolidMesh::new(&[flight(0.17, 0.28), side.to_vec()].concat()).unwrap();
        let mut feet = Vec3::new(-0.24, 0.05, 0.7917);
        for _ in 0..60 {
            feet = mesh.step(feet, Vec2::new(0.02, 0.009), BODY, LIMITS).feet;
        }
        assert!(feet.x > 0.9 && feet.y > 0.5, "{feet}");
    }

    #[test]
    fn a_low_sheet_before_a_kerb_does_not_hold_the_body() {
        let mesh = SolidMesh::new(
            &[
                level(),
                strip(0.98, 0.0, 1.0, 0.20),
                strip(1.42, 0.0, 1.42, 0.12),
                strip(1.42, 0.12, 5.0, 0.12),
            ]
            .concat(),
        )
        .unwrap();
        let mut feet = Vec3::new(1.20, 0.123_607, 0.0);
        for _ in 0..40 {
            feet = mesh.step(feet, Vec2::X * 0.02, BODY, LIMITS).feet;
        }
        assert!(feet.x > 1.9 && (feet.y - 0.12).abs() < SKIN_M, "{feet}");
    }

    #[test]
    fn a_thin_kerb_is_stepped_over() {
        for thick in [0.0, 0.004, 0.01, 0.03] {
            let mut triangles = [level(), strip(1.0, 0.0, 1.0, 0.2)].concat();
            triangles.extend(strip(1.0 + thick, 0.0, 1.0 + thick, 0.2));
            triangles.extend(strip(1.0, 0.2, 1.0 + thick, 0.2));
            let mesh = SolidMesh::new(&triangles).unwrap();
            let over = walk(&mesh, Vec3::ZERO, Vec2::X, 2.5);
            assert!(over.feet.distance(Vec3::X * 2.5) < 0.03, "{thick} {over:?}");
        }
    }

    /// Walks, and checks that no step goes farther than asked for and than it leads down.
    fn walk_measured(
        mesh: &SolidMesh,
        mut feet: Vec3,
        along: Vec2,
        body: BodySize,
        limits: StepLimits,
    ) -> Vec3 {
        for _ in 0..(3.5 / along.length()) as usize {
            let next = mesh.step(feet, along, body, limits).feet;
            let covered = (next - feet).with_y(0.0).length();
            let down = (feet.y - next.y).max(0.0);
            assert!(
                covered <= along.length() + down + 0.01,
                "{along} {feet} {next}"
            );
            feet = next;
        }
        feet
    }

    #[test]
    fn a_thin_leaning_sheet_neither_throws_the_body_on_nor_holds_it() {
        for size in [1.0, 3.0] {
            let body = BodySize {
                radius_m: BODY.radius_m * size,
                height_m: BODY.height_m * size,
            };
            let limits = StepLimits {
                up_m: LIMITS.up_m * size,
                down_m: LIMITS.down_m * size,
                ..LIMITS
            };
            for high in [0.05, 0.1, 0.2, 0.3] {
                for lean in [0.0, 0.002, 0.008, 0.02, 0.05, 0.1] {
                    // todo-issues.md: a leaning sheet nearly as high as a step.
                    if high > 0.2 && lean > 0.05 {
                        continue;
                    }
                    let sheet = strip(1.0 - lean, 0.0, 1.0, high);
                    let mesh = SolidMesh::new(&[level(), sheet].concat()).unwrap();
                    for along in [0.0233 * size, 0.07 * size] {
                        for start in 0..5 {
                            let from = Vec3::X * (0.021 * start as f32 - 0.5);
                            let over = walk_measured(&mesh, from, Vec2::X * along, body, limits);
                            assert!(over.x > 2.0, "{size} {high} {lean} {along} {from} {over}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_row_of_sharp_kerbs_lends_no_speed() {
        let mut triangles = level().to_vec();
        for kerb in 0..5 {
            let x = 0.72 * kerb as f32;
            triangles.extend(strip(x - 0.08, 0.32, x, 0.32));
            triangles.extend(strip(x, 0.32, x + 0.10, 0.21));
        }
        let mesh = SolidMesh::new(&triangles).unwrap();
        let from = Vec3::new(-0.005, 0.32, 0.0);
        let over = mesh.step(from, Vec2::X * 2.32, BODY, LIMITS).feet;
        assert!(over.x - from.x < 2.35, "{over}");
    }

    #[test]
    fn a_wall_walked_along_lends_no_speed() {
        let from = Vec3::new(0.699, 0.0, -2.0);
        let along = Vec2::new(0.09, 4.5);
        let end = wall().step(from, along, BODY, LIMITS).feet;
        assert!((end - from).length() <= along.length() + GAP, "{end}");
    }

    #[test]
    fn a_crack_of_a_millimetre_is_floor() {
        let cracked = [strip(-5.0, 0.0, 0.0695, 0.0), strip(0.0705, 0.0, 5.0, 0.0)];
        let mesh = SolidMesh::new(&cracked.concat()).unwrap();
        assert!(mesh.floor(Vec3::X * 0.07, 0.1, 0.1).is_some());
        let moved = mesh.step(Vec3::ZERO, Vec2::X * 0.07, BODY, LIMITS);
        assert!(!moved.blocked, "{moved:?}");
        assert!(moved.feet.distance(Vec3::X * 0.07) < 0.002, "{moved:?}");
    }

    #[test]
    fn a_slope_one_can_walk_is_clear_to_stand_on() {
        for degrees in [0.0f32, 5.0, 20.0, 44.0] {
            let rise = 5.0 * degrees.to_radians().tan();
            let mesh = SolidMesh::new(&strip(-5.0, -rise, 5.0, rise)).unwrap();
            let (y, _) = mesh.floor(Vec3::ZERO, 0.1, 0.1).unwrap();
            assert!(mesh.is_clear(Vec3::Y * y, BODY), "{degrees}");
        }
    }

    #[test]
    fn a_blocked_step_knows_the_slope_it_stands_on() {
        let mesh = SolidMesh::new(&strip(-5.0, -2.5, 0.05, 0.025)).unwrap();
        let stood = mesh.step(Vec3::ZERO, Vec2::X, BODY, LIMITS);
        assert!(stood.blocked, "{stood:?}");
        assert!((stood.ground_normal.y - 0.894).abs() < 0.001, "{stood:?}");
    }

    #[test]
    fn numbers_that_are_not_finite_move_nothing() {
        let mesh = wall();
        let nan = f32::NAN;
        let steep = StepLimits {
            steepest_rad: nan,
            ..LIMITS
        };
        let high = StepLimits {
            up_m: f32::INFINITY,
            ..LIMITS
        };
        for limits in [steep, high] {
            let moved = mesh.step(Vec3::ZERO, Vec2::X, BODY, limits);
            assert!(moved.blocked && moved.feet == Vec3::ZERO, "{moved:?}");
        }
        assert!(mesh.step(Vec3::X * nan, Vec2::X, BODY, LIMITS).blocked);
        assert!(mesh.step(Vec3::ZERO, Vec2::X * nan, BODY, LIMITS).blocked);
        assert!(!mesh.is_clear(Vec3::X * nan, BODY));
        assert_eq!(mesh.ball_way(Vec3::Y, Vec3::X * nan, 0.1), 0.0);
        assert_eq!(mesh.floor(Vec3::Y * nan, 0.1, 0.1), None);
    }

    #[test]
    fn a_flight_of_stairs_is_walked_up_down_aslant_and_along_an_edge() {
        let side = |x: f32| [-2.0, 2.0].map(|z| (x, z));
        for (riser, tread) in [(0.15, 0.35), (0.17, 0.28), (0.20, 0.25)] {
            let railings = side(0.0).map(|(_, z)| {
                quad(
                    Vec3::new(-1.0, 0.0, z),
                    Vec3::new(6.0, 0.0, z),
                    Vec3::new(6.0, 6.0, z),
                    Vec3::new(-1.0, 6.0, z),
                )
            });
            let mesh = SolidMesh::new(&[flight(riser, tread), railings.concat()].concat()).unwrap();
            let run = 12.0 * tread + 2.0;
            for way in [Vec2::X, Vec2::new(1.0, 0.3), Vec2::new(1.0, -0.6)] {
                let up = walk(&mesh, Vec3::X * -1.0, way, 2.0 * run);
                assert!((up.feet.y - 12.0 * riser).abs() < 0.001, "{way} {up:?}");
                let down = walk(&mesh, up.feet, -way, 3.0 * run);
                assert!(down.feet.y.abs() < 0.001, "{way} {down:?}");
            }
            let half_way_up = walk(&mesh, Vec3::new(-1.0, 0.0, 3.5), Vec2::X, 0.5 * run);
            let edge = walk(&mesh, half_way_up.feet, Vec2::new(0.1, 1.0), 8.0);
            assert!((4.9..=5.005).contains(&edge.feet.z), "{edge:?}");
        }
    }

    #[test]
    fn a_corner_holds_the_body_still_and_lets_it_go() {
        let turned = [
            level(),
            quad(
                Vec3::new(-1.0, 0.0, 3.0),
                Vec3::new(3.0, 0.0, -1.0),
                Vec3::new(3.0, 3.0, -1.0),
                Vec3::new(-1.0, 3.0, 3.0),
            ),
            quad(
                Vec3::new(0.0, 0.0, 4.0),
                Vec3::new(2.5, 0.0, -2.0),
                Vec3::new(2.5, 3.0, -2.0),
                Vec3::new(0.0, 3.0, 4.0),
            ),
        ]
        .concat();
        let mesh = SolidMesh::new(&turned).unwrap();
        let into_the_corner = Vec2::new(1.0, 0.6);
        let held = walk(&mesh, Vec3::ZERO, into_the_corner, 6.0);
        let still = walk(&mesh, held.feet, into_the_corner, 1.0);
        assert!(held.feet.distance(still.feet) < 0.02, "{held:?} {still:?}");
        assert!(mesh.is_clear(still.feet, BODY), "{still:?}");
        let back = walk(&mesh, still.feet, -Vec2::ONE, 1.0);
        assert!(back.feet.distance(still.feet) > 0.9, "{still:?} {back:?}");
    }

    #[test]
    fn far_from_the_origin_walls_and_stairs_hold_as_well() {
        let far = Vec3::new(60.0, 40.0, 140.0);
        let wall = [level(), strip(1.0, 0.0, 1.0, 3.0)].concat();
        let mesh = SolidMesh::new(&moved_by(&wall, far)).unwrap();
        for way in [Vec2::X, Vec2::ONE, Vec2::new(1.0, -4.0)] {
            let held = walk(&mesh, far, way, 4.0);
            assert!(held.feet.x - far.x < 0.71, "{way} {held:?}");
            assert!((held.feet.y - far.y).abs() < 0.001, "{way} {held:?}");
        }
        let mesh = SolidMesh::new(&moved_by(&flight(0.17, 0.28), far)).unwrap();
        let up = walk(&mesh, far - Vec3::X, Vec2::X, 6.0);
        assert!((up.feet.y - far.y - 2.04).abs() < 0.001, "{up:?}");
    }

    #[test]
    fn ball_way_stops_before_a_wall_seen_from_behind_too() {
        let mesh = wall();
        let a = Vec3::Y;
        let b = Vec3::new(2.0, 1.0, 0.0);
        for (from, to) in [(a, b), (b, a)] {
            let fraction = mesh.ball_way(from, to, 0.1);
            assert!((fraction - 0.45).abs() < 0.001, "{fraction}");
        }
        assert_eq!(mesh.ball_way(a, a + Vec3::Z, 0.1), 1.0);
    }

    const CROUCHED: BodySize = BodySize {
        radius_m: 0.3,
        height_m: 1.15,
    };

    #[test]
    fn under_a_low_flat_roof_a_crouched_body_may_not_stand_up() {
        let mesh = SolidMesh::new(&[level(), strip(-5.0, 1.5, 5.0, 1.5)].concat()).unwrap();
        assert!(mesh.is_clear(Vec3::ZERO, CROUCHED));
        assert!(!mesh.is_clear(Vec3::ZERO, BODY));
    }

    #[test]
    fn under_a_leaning_roof_a_body_stands_up_only_where_it_is_high_enough() {
        // The roof is 2.0 over x = 0 and half as much higher as far along x.
        let mesh = SolidMesh::new(&[level(), strip(-2.0, 1.0, 2.0, 3.0)].concat()).unwrap();
        assert!(mesh.is_clear(Vec3::ZERO, BODY));
        assert!(mesh.is_clear(Vec3::X * -0.5, CROUCHED));
        assert!(!mesh.is_clear(Vec3::X * -0.5, BODY));
    }

    #[test]
    fn at_the_edge_of_a_roof_a_body_stands_up_once_its_side_is_past() {
        let mesh = SolidMesh::new(&[level(), strip(-5.0, 1.5, 0.0, 1.5)].concat()).unwrap();
        assert!(mesh.is_clear(Vec3::X * 0.2, CROUCHED));
        assert!(!mesh.is_clear(Vec3::X * 0.2, BODY));
        assert!(mesh.is_clear(Vec3::X * 0.35, BODY));
    }

    /// The pillar rules' rolling body is wider than it is high, which no capsule can be.
    const ROLLING: BodySize = BodySize {
        radius_m: 0.45,
        height_m: 1.15,
    };

    /// A held roll as a game runs one over a mesh: the clock gives the way, `step` the ground,
    /// and the first thing in the way ends it.
    fn roll(mesh: &SolidMesh, mut feet: Vec3, way: Vec2) -> (Stepped, RollClock) {
        let rules = WalkerRules::default();
        let held = KeyState {
            held: true,
            released: false,
        };
        let mut clock = RollClock::default();
        for _ in 0..240 {
            clock.read_key(held);
            let metres = clock.advance(&rules.roll, 1.0 / 60.0).metres;
            let stepped = mesh.step(feet, way * metres, ROLLING, LIMITS);
            feet = stepped.feet;
            if stepped.blocked || clock.finished(&rules.roll) {
                return (stepped, clock);
            }
        }
        panic!("the roll did not end at {feet}");
    }

    #[test]
    fn a_roll_goes_up_and_down_stairs_of_18_cm() {
        let mesh = SolidMesh::new(&flight(0.18, 0.28)).unwrap();
        let rules = WalkerRules::default().roll;
        let bottom = Vec3::X * -1.5;
        let (up, clock) = roll(&mesh, bottom, Vec2::X);
        assert!(!up.blocked, "{up:?}");
        assert_eq!(clock.clip_share(&rules), 1.0);
        let top = Vec3::new(4.5, 12.0 * 0.18, 0.0);
        assert!(up.feet.distance(top) < 0.05, "{up:?}");
        let (down, _) = roll(&mesh, up.feet, -Vec2::X);
        assert!(!down.blocked, "{down:?}");
        assert!(down.feet.distance(bottom) < 0.05, "{down:?}");
    }

    #[test]
    fn a_wall_ends_a_roll() {
        let rules = WalkerRules::default();
        let (stopped, clock) = roll(&wall(), Vec3::ZERO, Vec2::X);
        assert!(stopped.blocked, "{stopped:?}");
        assert!(!clock.finished(&rules.roll));
        let at = 1.0 - ROLLING.radius_m;
        assert!((stopped.feet.x - at).abs() < 0.01, "{stopped:?}");
    }

    #[test]
    #[ignore = "times step and ball_way over a million triangles"]
    fn timings_on_a_bumpy_floor() {
        use std::{hint::black_box, time::Instant};

        fn point(i: usize, j: usize) -> Vec3 {
            let (x, z) = (i as f32 * 0.2, j as f32 * 0.2);
            Vec3::new(x, 0.05 * (2.0 * x).sin() * (3.0 * z).cos(), z)
        }

        let mut triangles = Vec::with_capacity(1_000_000);
        for j in 0..500 {
            for i in 0..1000 {
                triangles.extend(quad(
                    point(i, j),
                    point(i + 1, j),
                    point(i + 1, j + 1),
                    point(i, j + 1),
                ));
            }
        }
        let mesh = SolidMesh::new(&triangles).unwrap();
        drop(triangles);
        let mut path = Vec::with_capacity(20_000);
        let start = Instant::now();
        for row in 1..=10 {
            let mut feet = point(50, row * 45) + Vec3::Z * 0.07;
            for _ in 0..2000 {
                let moved = mesh.step(feet, Vec2::X * 0.07, BODY, LIMITS);
                assert!(!moved.blocked, "{moved:?}");
                feet = moved.feet;
                path.push(feet);
            }
            assert!((feet.x - 150.0).abs() < 0.01, "{feet:?}");
        }
        let step_us = start.elapsed().as_secs_f64() * 1e6 / path.len() as f64;
        let start = Instant::now();
        for &feet in &path {
            let eye = feet + Vec3::Y * 1.6;
            black_box(mesh.ball_way(eye, eye + Vec3::new(-3.0, -2.0, 0.0), 0.1));
        }
        let ball_us = start.elapsed().as_secs_f64() * 1e6 / path.len() as f64;
        println!(
            "1,000,000 triangles, 20,000 calls each: {step_us:.2} µs/step, {ball_us:.2} µs/ball_way"
        );
    }
}
