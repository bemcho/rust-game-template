//! A standing capsule in the air over a [`SolidMesh`]: jumping and falling.

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_4};

use parry3d::math::Vec3;
use parry3d::query::PointQuery;
use parry3d::shape::Capsule;

use super::{BodySize, GAP, LEAVING, Route, SKIN_M, SolidMesh, StepLimits};

/// The longest a piece of a step in the air lasts, so that the arc is followed closely however
/// long the caller's step is.
const PIECE_S: f32 = 1.0 / 60.0;
/// A longer step moves nothing: it is a mistake, and its pieces would take for ever.
const LONGEST_STEP_S: f32 = 1.0;
/// How many faces one piece is turned along before the rest of its way is dropped.
const TURNS: usize = 4;
/// The least share of a way that is counted as going into a face, for one that only grazes it.
const LEAST_CLOSING: f32 = 0.05;
/// A way of which less than this share leads into a face only runs along it.
const GRAZING: f32 = 1e-4;
/// The least upright share of a line, or of a roof's normal, of 45 degrees or more.
const STEEP_SHARE: f32 = FRAC_1_SQRT_2;
/// The largest upright share of a line that counts as level: about one degree.
const LEVEL_LINE_SHARE: f32 = 0.02;
/// The gentlest limit a step in the air takes: 45 degrees, less what rounding may cost.
const GENTLEST_LIMIT_RAD: f32 = FRAC_PI_4 - 1e-3;
/// How far down a body is tried to see whether faces hold it.
const PROBE_M: f32 = 0.01;
/// A try that goes down by no more than this share of itself has no way down.
const LEVEL_SHARE: f32 = 1e-4;
/// How far over floor a body that used all its turns counts as down on it. It hangs
/// up to `GAP / LEAST_CLOSING`, 0.01, from floor that it takes for the slope it glides on.
const HANG_M: f32 = 0.012;

/// What holds a body up after a step in the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Support {
    /// Nothing: it goes on through the air.
    Air,
    /// Floor no steeper than the limit, with its upward normal: walk it with
    /// [`SolidMesh::step`] from here.
    Floor { normal: Vec3 },
    /// Faces it cannot stand on lean against each other and leave it no way down. It is at
    /// rest, its level speed gone too. `step` may find no floor here: a take-off, or a level speed
    /// along the faces, gets it out. One face alone never holds a body.
    Wedged,
}

/// A body after a step in the air, in the mesh's units and units a second. Feed `feet` and
/// `velocity` to the next step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flown {
    pub feet: Vec3,
    pub velocity: Vec3,
    pub support: Support,
    /// A wall, or a face too steep to stand on, turned it.
    pub met_wall: bool,
    /// A face over its head turned it.
    pub met_roof: bool,
    /// What was left of the step's seconds when it came down on floor: walk them with
    /// [`SolidMesh::step`]. 0 while it is not on floor.
    pub seconds_left: f32,
}

impl Flown {
    pub(super) fn in_the_air(feet: Vec3, velocity: Vec3) -> Self {
        Self {
            feet,
            velocity,
            support: Support::Air,
            met_wall: false,
            met_roof: false,
            seconds_left: 0.0,
        }
    }
}

/// What a body in the air runs into.
enum Contact {
    /// Floor to come down on, with the normal of what is under the body's middle.
    Floor(Vec3),
    /// What it goes on along.
    Face(Face),
}

/// A face that turns a body in the air.
#[derive(Clone, Copy, PartialEq)]
enum Face {
    /// No steeper than the limit and yet not to stand on: the body rises past it, or it is the
    /// lip of a drop.
    Gentle,
    /// A wall or a slope beyond the limit.
    Steep,
    Roof,
}

impl Face {
    /// What of `motion` can go on from this face at all: a roof ends the rise.
    fn entering(self, motion: Vec3) -> Vec3 {
        match self {
            Self::Roof => motion.with_y(motion.y.min(0.0)),
            Self::Gentle | Self::Steep => motion,
        }
    }

    /// `motion` after meeting this face alone.
    fn turn(self, motion: Vec3, normal: Vec3) -> Vec3 {
        match self {
            Self::Gentle | Self::Roof => along(motion, normal),
            Self::Steep => aside(motion, normal),
        }
    }
}

fn along(motion: Vec3, normal: Vec3) -> Vec3 {
    motion - normal * motion.dot(normal).min(0.0)
}

/// `motion` pushed level out of a steep face. It rises or falls as fast as before: a game that
/// steers into the face anew every step would otherwise brake the fall every step.
fn aside(motion: Vec3, normal: Vec3) -> Vec3 {
    let out = normal.with_y(0.0);
    motion - out * (motion.dot(normal).min(0.0) / out.length_squared())
}

fn goes_into(motion: Vec3, normal: Vec3) -> bool {
    motion.dot(normal) < -GRAZING * motion.length()
}

/// `motion` along the line where two faces meet. A steep line leads it on as fast as it rises or
/// falls. A gentler one leads it uphill only while it rises, unless the line is as good as level.
fn along_the_crease(motion: Vec3, normal: Vec3, other: Vec3) -> Vec3 {
    let line = normal.cross(other).normalize_or_zero();
    if line.y.abs() >= STEEP_SHARE {
        return line * (motion.y / line.y);
    }
    let whole = line * motion.dot(line);
    if line.y.abs() > LEVEL_LINE_SHARE && whole.y > motion.y.max(0.0) {
        line * (motion.y * line.y)
    } else {
        whole
    }
}

/// A face never adds to the upward speed: what a body rises is what its take-off gave. Its way
/// may still lead up over a lip, as high as its round end allows.
fn rising_no_faster(turned: Vec3, before: Vec3) -> Vec3 {
    turned.with_y(turned.y.min(before.y.max(0.0)))
}

/// The faces one piece of a way has been turned along.
#[derive(Default)]
struct Faces {
    normals: [Vec3; TURNS],
    count: usize,
}

impl Faces {
    fn met(&self) -> &[Vec3] {
        &self.normals[..self.count]
    }

    fn remember(&mut self, normal: Vec3) {
        self.normals[self.count] = normal;
        self.count += 1;
    }

    /// `motion` after meeting `face`. Where that leads into a face met before, it goes along the
    /// line where the two meet, and nowhere when a third is in the way of that.
    fn turn(&self, face: Face, motion: Vec3, normal: Vec3) -> Vec3 {
        let motion = face.entering(motion);
        let turned = face.turn(motion, normal);
        let Some(&earlier) = self.met().iter().find(|&&met| goes_into(turned, met)) else {
            return turned;
        };
        let crease = along_the_crease(motion, normal, earlier);
        if self.met().iter().any(|&met| goes_into(crease, met)) {
            Vec3::ZERO
        } else {
            crease
        }
    }

    fn oppose_each_other(&self) -> bool {
        let level = |normal: &Vec3| normal.with_y(0.0);
        self.met()
            .iter()
            .any(|a| self.met().iter().any(|b| level(a).dot(level(b)) < 0.0))
    }
}

/// What became of a way that was carried over the mesh.
struct Glide {
    faces: Faces,
    /// The way as the last face left it.
    way: Vec3,
    /// The share of the way's time not flown, for a body that came down.
    unflown: f32,
}

impl Glide {
    /// Whether it met so many faces that the rest of the way was dropped.
    fn used_all_turns(&self) -> bool {
        self.faces.count == TURNS
    }
}

/// The first face on a capsule's way.
struct Met {
    /// Where the feet are when it touches.
    touching: Vec3,
    /// Where they stop, `GAP` off the face.
    short: Vec3,
    /// What is left of the way from `short`.
    left: Vec3,
    normal: Vec3,
}

/// Validate before splitting a flight. Even a piece over empty space
/// must obey the same limits as one over a mesh.
pub(super) fn valid_flight(
    feet: Vec3,
    velocity: Vec3,
    gravity: f32,
    seconds: f32,
    body: BodySize,
    limits: StepLimits,
) -> bool {
    feet.is_finite()
        && velocity.is_finite()
        && gravity.is_finite()
        && body.is_capsule()
        && limits.is_finite()
        && limits.steepest_rad >= GENTLEST_LIMIT_RAD
        && (0.0..=LONGEST_STEP_S).contains(&seconds)
}

impl SolidMesh {
    /// Moves a standing body through `seconds` in the air: `velocity` carries it and `gravity`,
    /// downward, pulls it. It moves along walls and loses only the speed into them, a roof ends
    /// its rise, and it comes down on floor within `limits.steepest_rad`. Where two faces close in
    /// on it, it goes along the line where they meet. No face adds to its upward speed. A take-off
    /// is an upward `velocity`; a body that stands on floor and is not rising is on that floor at
    /// once. One that got stuck between faces just over such floor counts as down on it, and its
    /// feet stay there until a `step` that leads off the faces draws them down.
    ///
    /// What is steeper than the limit pushes the body aside and bears none of its weight: along a
    /// slope it falls as fast as beside it, whether or not the player steers into it. That push
    /// is level speed the body did not have, up to its falling speed on a slope of 45 degrees.
    /// All other level speed is kept unless a face takes it, so a game that steers in the air
    /// sets it before each call.
    ///
    /// Everything is in the mesh's units. 0 seconds change nothing and answer `Air`, so leave the
    /// call out while the game is paused. `None`, and nothing has moved, for numbers that are not
    /// finite, a body with no radius or lower than it is wide, `limits.steepest_rad` below 45
    /// degrees, and `seconds` below 0 or above 1.
    pub fn step_in_air(
        &self,
        feet: Vec3,
        velocity: Vec3,
        gravity: f32,
        seconds: f32,
        body: BodySize,
        limits: StepLimits,
    ) -> Option<Flown> {
        if !valid_flight(feet, velocity, gravity, seconds, body, limits) {
            return None;
        }
        let start = Flown::in_the_air(feet, velocity);
        Some(self.fly(start, gravity, seconds, body, limits, &mut ()))
    }

    /// Integrate one validated flight, preserving the turns made along faces.
    pub(super) fn fly(
        &self,
        mut flown: Flown,
        gravity: f32,
        seconds: f32,
        body: BodySize,
        limits: StepLimits,
        route: &mut impl Route,
    ) -> Flown {
        if seconds == 0.0 {
            return flown;
        }
        let pieces = (seconds / PIECE_S).ceil() as u32;
        let piece_s = seconds / pieces as f32;
        let capsule = body.capsule();
        for piece in 0..pieces {
            self.fly_piece(&mut flown, gravity, piece_s, &capsule, limits, route);
            route.visit(flown.feet);
            if matches!(flown.support, Support::Floor { .. }) {
                flown.seconds_left += piece_s * (pieces - 1 - piece) as f32;
                break;
            }
        }
        flown
    }

    fn fly_piece(
        &self,
        flown: &mut Flown,
        gravity: f32,
        seconds: f32,
        capsule: &Capsule,
        limits: StepLimits,
        route: &mut impl Route,
    ) {
        let pull = Vec3::NEG_Y * gravity;
        // The exact arc under gravity, so that its height does not depend on the step.
        let way = (flown.velocity + pull * (0.5 * seconds)) * seconds;
        flown.velocity += pull * seconds;
        flown.support = Support::Air;
        let glide = self.glide(flown, way, capsule, limits, route);
        if glide.used_all_turns()
            && flown.velocity.y <= 0.0
            && let Some(normal) = self.floor_to_hang_over(flown.feet, limits)
        {
            flown.support = Support::Floor { normal };
        }
        if matches!(flown.support, Support::Floor { .. }) {
            flown.velocity.y = 0.0;
            flown.seconds_left = seconds * glide.unflown;
        } else if flown.velocity.y <= 0.0 && self.is_held(flown.feet, capsule, limits) {
            flown.velocity = Vec3::ZERO;
            flown.support = Support::Wedged;
        }
    }

    /// Carries a body along `way`, turned along the faces it meets, until it comes down.
    fn glide(
        &self,
        flown: &mut Flown,
        way: Vec3,
        capsule: &Capsule,
        limits: StepLimits,
        route: &mut impl Route,
    ) -> Glide {
        let mut glide = Glide {
            faces: Faces::default(),
            way,
            unflown: 1.0,
        };
        for _ in 0..TURNS {
            let Some(met) = self.run_into(flown.feet, glide.way, capsule) else {
                flown.feet += glide.way;
                break;
            };
            let length = glide.way.length();
            match self.contact(&met, glide.way, limits) {
                Contact::Floor(normal) => {
                    let flown_share = flown.feet.distance(met.touching) / length;
                    // Far from the origin the rounded distance can be the longer one.
                    glide.unflown *= (1.0 - flown_share).max(0.0);
                    flown.feet = met.touching;
                    flown.support = Support::Floor { normal };
                    break;
                }
                Contact::Face(face) => {
                    flown.met_wall |= face == Face::Steep;
                    flown.met_roof |= face == Face::Roof;
                    flown.feet = met.short;
                    route.visit(met.short);
                    glide.unflown *= met.left.length() / length;
                    glide.way = glide.faces.turn(face, met.left, met.normal);
                    let turned = glide.faces.turn(face, flown.velocity, met.normal);
                    flown.velocity = rising_no_faster(turned, flown.velocity);
                    glide.faces.remember(met.normal);
                }
            }
        }
        glide
    }

    fn run_into(&self, from: Vec3, way: Vec3, capsule: &Capsule) -> Option<Met> {
        let forward = way.try_normalize()?;
        let length = way.length();
        // Looks past the end, so that the body never ends in exact touch with a face.
        let ahead = way + forward * 2.0 * GAP;
        let hit = self.cast(capsule, from, ahead, LEAVING)?;
        let reach = ahead.length() * hit.time_of_impact;
        let normal = self
            .way_off(from + forward * reach, hit.witness1.y, capsule)
            .unwrap_or(hit.normal1);
        let closing = (-forward.dot(normal)).max(LEAST_CLOSING);
        let covered = (reach - GAP / closing).clamp(0.0, length);
        let off_the_face = (reach - covered) * closing;
        Some(Met {
            touching: from + forward * reach.min(length),
            short: from + forward * covered + normal * (GAP - off_the_face).max(0.0),
            left: way - forward * covered,
            normal,
        })
    }

    /// The way off the mesh for a capsule that touches it at `height`. The cast's own normal is
    /// up to 10 degrees wrong on a seam between two triangles of one flat face.
    pub(super) fn way_off(&self, feet: Vec3, height: f32, capsule: &Capsule) -> Option<Vec3> {
        let [low, high] = [capsule.segment.a, capsule.segment.b].map(|end| feet.y + end.y);
        let inside = feet.with_y(height.clamp(low, high));
        let nearest = self.mesh.project_local_point(inside, false).point;
        (inside - nearest).try_normalize()
    }

    fn contact(&self, met: &Met, way: Vec3, limits: StepLimits) -> Contact {
        if limits.is_walkable(met.normal) {
            match self.floor_to_come_down_on(met.touching, limits) {
                Some(under) if way.y <= 0.0 => Contact::Floor(under),
                _ => Contact::Face(Face::Gentle),
            }
        } else if met.normal.y < -STEEP_SHARE {
            Contact::Face(Face::Roof)
        } else {
            Contact::Face(Face::Steep)
        }
    }

    /// The normal of walkable floor under the body's middle, near enough below the feet for
    /// `step` to find it again. The rim alone on a ledge is not enough.
    fn floor_to_come_down_on(&self, feet: Vec3, limits: StepLimits) -> Option<Vec3> {
        self.floor(feet, SKIN_M, limits.down_m)
            .map(|(_, normal)| normal)
            .filter(|&normal| limits.is_walkable(normal))
    }

    /// The same for a body that got stuck: no more than `HANG_M` below the feet.
    fn floor_to_hang_over(&self, feet: Vec3, limits: StepLimits) -> Option<Vec3> {
        let down_m = limits.down_m.min(HANG_M);
        self.floor_to_come_down_on(feet, StepLimits { down_m, ..limits })
    }

    /// Whether faces that lean against each other leave a body no way down.
    fn is_held(&self, feet: Vec3, capsule: &Capsule, limits: StepLimits) -> bool {
        let mut tried = Flown::in_the_air(feet, Vec3::ZERO);
        let probe = self.glide(&mut tried, Vec3::NEG_Y * PROBE_M, capsule, limits, &mut ());
        tried.support == Support::Air
            && probe.faces.oppose_each_other()
            && probe.way.y >= -LEVEL_SHARE * PROBE_M
    }
}

#[cfg(test)]
mod tests {
    use parry3d::math::Vec2;

    use super::super::TOUCH_M;
    use super::super::tests::{BODY, LIMITS, flight, level, moved_by, quad, strip, wall};
    use super::*;
    use crate::pillar::Upright;
    use crate::walker::WalkerRules;

    const GRAVITY: f32 = 9.81;
    const JUMP: f32 = 3.65;
    const DT: f32 = 1.0 / 60.0;
    /// What a jump of `JUMP` rises under `GRAVITY`, and how long it lasts on level floor.
    const RISE: f32 = 0.679;
    const AIR_S: f32 = 0.744;
    /// A frame, and a long one.
    const STEPS: [f32; 2] = [DT, 0.1];
    /// Steps a second. Below 60 a step is flown in pieces of the same length as at 60.
    const RATES: [f32; 3] = [60.0, 144.0, 240.0];

    fn mesh(parts: &[[[Vec3; 3]; 2]]) -> SolidMesh {
        SolidMesh::new(&parts.concat()).unwrap()
    }

    /// Takes steps of `dt` until something holds the body, for 10 s at most.
    fn steps_until_held(
        mut feet: Vec3,
        mut velocity: Vec3,
        dt: f32,
        step: impl Fn(Vec3, Vec3) -> Flown,
    ) -> Vec<Flown> {
        let mut steps = Vec::new();
        while (steps.len() as f32) * dt < 10.0 {
            let flown = step(feet, velocity);
            (feet, velocity) = (flown.feet, flown.velocity);
            steps.push(flown);
            if flown.support != Support::Air {
                break;
            }
        }
        steps
    }

    fn fly_with(
        mesh: &SolidMesh,
        feet: Vec3,
        velocity: Vec3,
        gravity: f32,
        dt: f32,
        body: BodySize,
        limits: StepLimits,
    ) -> Vec<Flown> {
        steps_until_held(feet, velocity, dt, |feet, velocity| {
            mesh.step_in_air(feet, velocity, gravity, dt, body, limits)
                .unwrap()
        })
    }

    /// Flies a body whose player holds forward: the level part of `velocity` is set anew for
    /// every step, whatever a face took of it.
    fn fly_forward(
        mesh: &SolidMesh,
        feet: Vec3,
        velocity: Vec3,
        dt: f32,
        limits: StepLimits,
    ) -> Vec<Flown> {
        steps_until_held(feet, velocity, dt, |feet, left| {
            let steered = velocity.with_y(left.y);
            mesh.step_in_air(feet, steered, GRAVITY, dt, BODY, limits)
                .unwrap()
        })
    }

    fn fly(mesh: &SolidMesh, feet: Vec3, velocity: Vec3, dt: f32) -> Vec<Flown> {
        fly_with(mesh, feet, velocity, GRAVITY, dt, BODY, LIMITS)
    }

    fn last(steps: &[Flown]) -> Flown {
        *steps.last().unwrap()
    }

    fn peak(steps: &[Flown]) -> f32 {
        steps.iter().map(|s| s.feet.y).fold(f32::MIN, f32::max)
    }

    /// The end of a flight that came down on floor at height `y`.
    fn landed_at(steps: &[Flown], y: f32) -> Flown {
        let end = last(steps);
        assert!(matches!(end.support, Support::Floor { .. }), "{end:?}");
        assert!((end.feet.y - y).abs() < 0.002, "{end:?}");
        assert_eq!(end.velocity.y, 0.0, "{end:?}");
        end
    }

    #[test]
    fn a_jump_rises_and_lasts_the_same_at_any_step_rate() {
        let mesh = mesh(&[level()]);
        for rate in [30.0, 60.0, 144.0] {
            let steps = fly(&mesh, Vec3::ZERO, Vec3::Y * JUMP, 1.0 / rate);
            landed_at(&steps, 0.0);
            assert!(
                (peak(&steps) - RISE).abs() < 0.003,
                "{rate} {}",
                peak(&steps)
            );
            let seconds = steps.len() as f32 / rate;
            assert!(
                (seconds - AIR_S).abs() < 1.0 / rate + 0.001,
                "{rate} {seconds}"
            );
        }
    }

    #[test]
    fn a_roof_ends_the_rise_and_the_body_comes_down() {
        let mesh = mesh(&[level(), strip(-5.0, 2.0, 5.0, 2.0)]);
        let room = 2.0 - BODY.height_m;
        for dt in STEPS {
            let steps = fly(&mesh, Vec3::ZERO, Vec3::Y * JUMP, dt);
            assert!(steps.iter().any(|s| s.met_roof), "{dt}");
            let hangs = |s: &Flown| s.met_roof && s.velocity.y > 0.0;
            assert!(!steps.iter().any(hangs), "{dt}");
            assert!(steps.iter().all(|s| s.feet.y <= room + 0.001), "{dt}");
            landed_at(&steps, 0.0);
        }
        let steps = fly(&mesh, Vec3::ZERO, Vec3::Y * JUMP, DT);
        assert!(peak(&steps) > room - 0.01, "{}", peak(&steps));
    }

    /// Level floor with a block from x = `from_x`, its top at `height`.
    fn block(from_x: f32, height: f32) -> Vec<[Vec3; 3]> {
        [
            strip(-5.0, 0.0, from_x, 0.0),
            strip(from_x, 0.0, from_x, height),
            strip(from_x, height, 5.0, height),
        ]
        .concat()
    }

    /// A block 0.5 high from x = 0.9.
    fn kerb() -> Vec<[Vec3; 3]> {
        block(0.9, 0.5)
    }

    #[test]
    fn a_jump_gets_onto_a_kerb_of_half_a_metre() {
        let mesh = SolidMesh::new(&kerb()).unwrap();
        let steps = fly(&mesh, Vec3::ZERO, Vec3::new(1.8, JUMP, 0.0), DT);
        let end = landed_at(&steps, 0.5);
        assert!(end.feet.x > 0.9, "{end:?}");
    }

    #[test]
    fn a_rail_of_a_metre_and_a_half_is_not_got_onto() {
        let mesh = mesh(&[level(), strip(0.9, 0.0, 0.9, 1.5)]);
        for speed in [1.8, 4.5] {
            let steps = fly(&mesh, Vec3::ZERO, Vec3::new(speed, JUMP, 0.0), DT);
            assert!(steps.iter().any(|s| s.met_wall), "{speed}");
            assert!(steps.iter().all(|s| s.feet.x <= 0.601), "{speed}");
            landed_at(&steps, 0.0);
        }
    }

    #[test]
    fn a_wall_takes_only_the_speed_into_it() {
        let steps = fly(&wall(), Vec3::ZERO, Vec3::new(3.0, JUMP, 2.0), DT);
        assert!(steps.iter().all(|s| s.feet.x <= 0.701));
        assert!((peak(&steps) - RISE).abs() < 0.003, "{}", peak(&steps));
        let end = landed_at(&steps, 0.0);
        assert!(end.velocity.x.abs() < 0.001, "{end:?}");
        assert!((end.velocity.z - 2.0).abs() < 0.001, "{end:?}");
        assert!((end.feet.z - 2.0 * AIR_S).abs() < 0.07, "{end:?}");
    }

    #[test]
    fn a_corner_takes_both_level_speeds_and_not_the_jump() {
        let across = quad(
            Vec3::new(-5.0, 0.0, 1.0),
            Vec3::new(5.0, 0.0, 1.0),
            Vec3::new(5.0, 3.0, 1.0),
            Vec3::new(-5.0, 3.0, 1.0),
        );
        let mesh = SolidMesh::new(&[wall_triangles(), across.to_vec()].concat()).unwrap();
        let steps = fly(&mesh, Vec3::ZERO, Vec3::new(3.0, JUMP, 3.0), DT);
        assert!(steps.iter().all(|s| s.feet.x <= 0.701 && s.feet.z <= 0.701));
        assert!((peak(&steps) - RISE).abs() < 0.003, "{}", peak(&steps));
        let end = landed_at(&steps, 0.0);
        assert!(end.feet.x > 0.68 && end.feet.z > 0.68, "{end:?}");
    }

    fn wall_triangles() -> Vec<[Vec3; 3]> {
        [level(), strip(1.0, 0.0, 1.0, 3.0)].concat()
    }

    /// Two faces of 60 degrees that meet at the origin and lean apart.
    fn narrowing_gap() -> SolidMesh {
        mesh(&[strip(0.0, 0.0, 2.0, 3.464), strip(0.0, 0.0, -2.0, 3.464)])
    }

    #[test]
    fn walls_too_close_for_the_body_hold_it_and_let_it_jump() {
        let mesh = narrowing_gap();
        for dt in STEPS {
            let steps = fly(&mesh, Vec3::Y * 2.0, Vec3::ZERO, dt);
            let held = last(&steps);
            assert_eq!(held.support, Support::Wedged, "{dt} {held:?}");
            assert_eq!(held.velocity, Vec3::ZERO);
            // A ball of 0.3 touches both faces with its lowest point 0.3 over where they meet.
            assert!((held.feet.y - 0.3).abs() < 0.01, "{dt} {held:?}");

            let jumped = fly(&mesh, held.feet, Vec3::Y * JUMP, dt);
            assert!(peak(&jumped) > held.feet.y + 0.6, "{dt} {}", peak(&jumped));
            assert_eq!(last(&jumped).support, Support::Wedged);
        }
    }

    #[test]
    fn walls_that_lean_together_end_the_rise_and_do_not_hold_the_body() {
        let mesh = mesh(&[
            level(),
            strip(0.6, 0.0, 0.0, 3.0),
            strip(-0.6, 0.0, 0.0, 3.0),
        ]);
        let steps = fly(&mesh, Vec3::ZERO, Vec3::Y * JUMP, DT);
        assert!(steps.iter().any(|s| s.met_wall));
        assert!(peak(&steps) < 0.2, "{}", peak(&steps));
        landed_at(&steps, 0.0);
    }

    /// A face that rises along +x through the origin.
    fn ramp(degrees: f32, from_x: f32, to_x: f32) -> [[Vec3; 3]; 2] {
        let rise = degrees.to_radians().tan();
        strip(from_x, from_x * rise, to_x, to_x * rise)
    }

    #[test]
    fn a_slope_of_40_degrees_is_landed_on() {
        let mesh = mesh(&[ramp(40.0, -3.0, 3.0)]);
        for dt in STEPS {
            let end = last(&fly(&mesh, Vec3::Y * 2.0, Vec3::ZERO, dt));
            let Support::Floor { normal } = end.support else {
                panic!("{dt} {end:?}");
            };
            let up = 40f32.to_radians();
            assert!(normal.distance(Vec3::new(-up.sin(), up.cos(), 0.0)) < 0.001);
            assert!(end.feet.x.abs() < 0.01, "{dt} {end:?}");
            let resting = BODY.radius_m * (1.0 / up.cos() - 1.0);
            assert!((end.feet.y - resting).abs() < 0.005, "{dt} {end:?}");
        }
    }

    #[test]
    fn a_slope_of_50_degrees_is_slid_down_to_the_floor() {
        let mesh = mesh(&[strip(-5.0, 0.0, 0.0, 0.0), ramp(50.0, 0.0, 3.0)]);
        for dt in STEPS {
            let steps = fly(&mesh, Vec3::new(1.0, 3.0, 0.0), Vec3::ZERO, dt);
            assert!(steps.iter().any(|s| s.met_wall), "{dt}");
            let end = landed_at(&steps, 0.0);
            assert_eq!(end.support, Support::Floor { normal: Vec3::Y });
            assert!((-0.2..0.0).contains(&end.feet.x), "{dt} {end:?}");
        }
    }

    #[test]
    fn a_running_jump_at_a_slope_too_steep_is_not_carried_up_it() {
        let mesh = mesh(&[strip(-5.0, 0.0, 1.0, 0.0), strip(1.0, 0.0, 3.0, 3.464)]);
        let steps = fly(&mesh, Vec3::ZERO, Vec3::new(4.5, JUMP, 0.0), DT);
        assert!(peak(&steps) <= RISE + 0.003, "{}", peak(&steps));
        landed_at(&steps, 0.0);
    }

    #[test]
    fn a_jump_down_a_stair_comes_down_on_a_step_and_walks_on() {
        let mesh = SolidMesh::new(&flight(0.18, 0.28)).unwrap();
        let top = Vec3::new(3.5, 12.0 * 0.18, 0.0);
        let end = last(&fly(&mesh, top, Vec3::new(-1.8, JUMP, 0.0), DT));
        assert!(matches!(end.support, Support::Floor { .. }), "{end:?}");
        assert!((1.0..2.5).contains(&end.feet.x), "{end:?}");
        assert!((0.5..1.9).contains(&end.feet.y), "{end:?}");
        assert!(mesh.is_clear(end.feet, BODY), "{end:?}");
        let on = mesh.step(end.feet, -parry3d::math::Vec2::X * 0.5, BODY, LIMITS);
        assert!(!on.blocked && on.feet.y < end.feet.y, "{end:?} {on:?}");
    }

    /// A floor at 0 with a platform 2 high over it up to x = 0.
    fn platform_triangles() -> Vec<[Vec3; 3]> {
        [
            level(),
            strip(-5.0, 2.0, 0.0, 2.0),
            strip(0.0, 0.0, 0.0, 2.0),
        ]
        .concat()
    }

    fn platform() -> SolidMesh {
        SolidMesh::new(&platform_triangles()).unwrap()
    }

    fn three_times_larger(triangles: &[[Vec3; 3]]) -> SolidMesh {
        let larger: Vec<_> = triangles.iter().map(|t| t.map(|v| v * 3.0)).collect();
        SolidMesh::new(&larger).unwrap()
    }

    #[test]
    fn a_jump_off_an_edge_comes_down_below_it() {
        let from = Vec3::new(-0.5, 2.0, 0.0);
        let steps = fly(&platform(), from, Vec3::new(1.8, JUMP, 0.0), DT);
        let end = landed_at(&steps, 0.0);
        assert!(end.feet.x > 0.3, "{end:?}");
    }

    #[test]
    fn a_body_with_only_its_rim_on_a_ledge_slides_off() {
        let steps = fly(&platform(), Vec3::new(0.2, 2.0, 0.0), Vec3::ZERO, DT);
        let end = landed_at(&steps, 0.0);
        assert!(end.feet.x > 0.29, "{end:?}");
    }

    #[test]
    fn a_body_that_stands_on_floor_is_on_it_at_once() {
        let mesh = mesh(&[level()]);
        let flown = mesh
            .step_in_air(Vec3::ZERO, Vec3::X, GRAVITY, DT, BODY, LIMITS)
            .unwrap();
        assert_eq!(flown.support, Support::Floor { normal: Vec3::Y });
        assert!(flown.feet.length() < 0.001, "{flown:?}");
    }

    #[test]
    fn a_thin_upright_sheet_is_not_passed_at_7_5_metres_a_second() {
        let mesh = mesh(&[level(), strip(1.0, 0.0, 1.0, 3.0)]);
        for dt in STEPS {
            let steps = fly(&mesh, Vec3::Y * 0.5, Vec3::X * 7.5, dt);
            assert!(steps.iter().all(|s| s.feet.x <= 0.701), "{dt}");
            landed_at(&steps, 0.0);
        }
    }

    #[test]
    fn a_fall_of_30_metres_ends_on_a_thin_sheet() {
        let mesh = mesh(&[level()]);
        for dt in STEPS {
            let steps = fly(&mesh, Vec3::Y * 30.0, Vec3::ZERO, dt);
            assert!(steps.iter().all(|s| s.feet.y > -0.002), "{dt}");
            landed_at(&steps, 0.0);
        }
    }

    #[test]
    fn far_from_the_origin_a_jump_holds_as_well() {
        let far = Vec3::new(900.0, 1600.0, 900.0);
        let mesh = SolidMesh::new(&moved_by(&wall_triangles(), far)).unwrap();
        let steps = fly(&mesh, far, Vec3::new(3.0, JUMP, 0.0), DT);
        assert!(steps.iter().all(|s| s.feet.x - far.x <= 0.702));
        assert!(
            (peak(&steps) - far.y - RISE).abs() < 0.005,
            "{}",
            peak(&steps)
        );
        landed_at(&steps, far.y);
    }

    #[test]
    fn numbers_that_make_no_body_or_step_move_nothing_in_the_air() {
        let mesh = wall();
        let nan = f32::NAN;
        let no_radius = BodySize {
            radius_m: 0.0,
            ..BODY
        };
        let squat = BodySize {
            radius_m: 0.82,
            height_m: 1.15,
        };
        let endless = StepLimits {
            down_m: f32::INFINITY,
            ..LIMITS
        };
        let (zero, up) = (Vec3::ZERO, Vec3::Y);
        for refused in [
            mesh.step_in_air(Vec3::X * nan, up, GRAVITY, DT, BODY, LIMITS),
            mesh.step_in_air(zero, Vec3::X * nan, GRAVITY, DT, BODY, LIMITS),
            mesh.step_in_air(zero, up, nan, DT, BODY, LIMITS),
            mesh.step_in_air(zero, up, GRAVITY, nan, BODY, LIMITS),
            mesh.step_in_air(zero, up, GRAVITY, -DT, BODY, LIMITS),
            mesh.step_in_air(zero, up, GRAVITY, 2.0, BODY, LIMITS),
            mesh.step_in_air(zero, up, GRAVITY, DT, no_radius, LIMITS),
            mesh.step_in_air(zero, up, GRAVITY, DT, squat, LIMITS),
            mesh.step_in_air(zero, up, GRAVITY, DT, BODY, endless),
        ] {
            assert_eq!(refused, None);
        }
    }

    fn capsule_of(body: Upright) -> BodySize {
        BodySize {
            radius_m: body.radius,
            height_m: body.height,
        }
    }

    #[test]
    fn on_a_mesh_three_times_larger_a_jump_lasts_as_long_and_rises_three_times_as_high() {
        let jump = |mesh: &SolidMesh, rules: WalkerRules, limits: StepLimits| {
            let velocity = Vec3::new(rules.walk, rules.jump, 0.0);
            let body = capsule_of(rules.standing);
            fly_with(mesh, Vec3::ZERO, velocity, rules.gravity, DT, body, limits)
        };
        let small = SolidMesh::new(&kerb()).unwrap();
        let large = three_times_larger(&kerb());
        let rules = WalkerRules::default();
        let once = jump(&small, rules, LIMITS);
        let thrice = jump(&large, rules.scaled(3.0), LIMITS.scaled(3.0));
        assert!(once.len().abs_diff(thrice.len()) <= 1);
        assert!((peak(&thrice) - 3.0 * peak(&once)).abs() < 0.01);
        landed_at(&once, 0.5);
        landed_at(&thrice, 1.5);
    }

    #[test]
    fn a_body_is_scaled_in_both_its_lengths() {
        let larger = BODY.scaled(3.0);
        assert_eq!(larger.radius_m, BODY.radius_m * 3.0);
        assert_eq!(larger.height_m, BODY.height_m * 3.0);
    }

    #[test]
    fn limits_are_scaled_in_their_lengths_and_keep_the_slope() {
        let larger = StepLimits {
            up_m: LIMITS.up_m * 3.0,
            down_m: LIMITS.down_m * 3.0,
            steepest_rad: LIMITS.steepest_rad,
        };
        assert_eq!(LIMITS.scaled(3.0), larger);
    }

    #[test]
    fn a_body_just_past_an_edge_slides_off_it() {
        for rate in [60.0, 144.0] {
            for past in [0.01, 0.05, 0.09] {
                let from = Vec3::new(past, 2.0, 0.0);
                let steps = fly(&platform(), from, Vec3::ZERO, 1.0 / rate);
                let end = landed_at(&steps, 0.0);
                assert!(end.feet.x > 0.29, "{rate} {past} {end:?}");
                let seconds = steps.len() as f32 / rate;
                assert!(seconds < 2.0, "{rate} {past} {seconds}");
                let soon = steps[(0.1 * rate) as usize];
                let leaving = soon.velocity.x > 0.0 && soon.velocity.y < 0.0;
                assert!(leaving, "{rate} {past} {soon:?}");
            }
        }
    }

    /// The floor under a body's middle is felt a few thousandths of a unit past an edge, whatever
    /// the unit. In a larger mesh that ends where the edge still looks level enough to hold it.
    #[test]
    fn a_body_at_the_very_edge_in_a_larger_mesh_slides_off_it() {
        let mesh = three_times_larger(&platform_triangles());
        let from = Vec3::new(0.006, 6.0, 0.0);
        let (body, limits) = (BODY.scaled(3.0), LIMITS.scaled(3.0));
        let steps = fly_with(&mesh, from, Vec3::ZERO, 3.0 * GRAVITY, DT, body, limits);
        landed_at(&steps, 0.0);
    }

    #[test]
    fn a_body_that_falls_short_of_a_kerb_slides_back_off_its_edge() {
        let mesh = SolidMesh::new(&kerb()).unwrap();
        for rate in [60.0, 144.0] {
            let from = Vec3::new(0.85, 0.6, 0.0);
            let end = landed_at(&fly(&mesh, from, Vec3::ZERO, 1.0 / rate), 0.0);
            assert!(end.feet.x < 0.61, "{rate} {end:?}");
        }
    }

    /// A body that glides along a wall meets the face ahead and gets that face's normal, and not
    /// the wall's, which is only half a millimetre farther off.
    #[test]
    fn a_body_that_glides_along_a_wall_gets_the_normal_of_the_face_it_meets_next() {
        let up = Vec3::Y * 3.0;
        let side = quad(
            Vec3::new(-3.0, 0.0, -0.3),
            Vec3::new(3.0, 0.0, -0.3),
            Vec3::new(3.0, 3.0, -0.3),
            Vec3::new(-3.0, 3.0, -0.3),
        );
        // From z on, so that the body meets its upright end.
        let across = |z: f32| {
            let [near, far] = [Vec3::new(1.0, 0.0, z), Vec3::new(1.0, 0.0, 3.0)];
            quad(near, far, far + up, near + up)
        };
        let steep = 50f32.to_radians();
        let slope = Vec3::new(-steep.sin(), steep.cos(), 0.0);
        let end = Vec3::new(-0.75f32.sqrt(), 0.0, -0.5);
        // Each with the x at which a body half a metre up touches it.
        let ahead = [
            (ramp(50.0, 0.0, 3.0), slope, 0.279),
            (across(-0.3), Vec3::NEG_X, 0.7),
            (across(0.15), end, 0.74),
        ];
        for origin in [Vec3::ZERO, Vec3::new(900.0, 1600.0, 900.0)] {
            for (face, normal, x) in ahead {
                let placed: Vec<[Vec3; 3]> = [side, face]
                    .concat()
                    .iter()
                    .map(|triangle| triangle.map(|v| v + origin))
                    .collect();
                let mesh = SolidMesh::new(&placed).unwrap();
                for rate in RATES {
                    meets_ahead(&mesh, origin + Vec3::new(x, 0.5, 0.01), rate, normal);
                }
            }
        }
    }

    /// Presses a body against the wall at its side, then runs it into the face ahead from 40
    /// places in the last 8 cm before `touching`.
    fn meets_ahead(mesh: &SolidMesh, touching: Vec3, rate: f32, normal: Vec3) {
        let capsule = BODY.capsule();
        let mut meetings = 0;
        for place in 1..=40 {
            let start = touching - Vec3::X * (place as f32 * 0.002);
            let beside = mesh.run_into(start, Vec3::Z * -0.05, &capsule).unwrap();
            assert!(
                beside.normal.distance(Vec3::Z) < 0.01,
                "{:?}",
                beside.normal
            );
            for run in [Vec3::X * 4.5, Vec3::new(4.5, -3.0, 0.0)] {
                let Some(met) = mesh.run_into(beside.short, run / rate, &capsule) else {
                    continue;
                };
                meetings += 1;
                let wrong = met.normal.distance(normal);
                assert!(wrong < 0.01, "{touching} {rate} {place} {:?}", met.normal);
            }
        }
        assert!(meetings > 10, "{touching} {rate} {meetings}");
    }

    /// How late a single landing may come: two pictures at 60 a second, too short to be seen. A body
    /// that used all its turns well over the floor still loses the rest of that piece.
    const LATEST_LANDING_S: f32 = 0.030;
    /// How early: a body that hangs just over the floor counts as down before it touches.
    const EARLIEST_LANDING_S: f32 = -0.002;

    /// A mesh in units of a third of a metre, at the origin and as far from it as a city reaches,
    /// where a step of `f32` is a fifth of the gap that is kept to a face.
    #[test]
    fn a_body_lands_in_the_time_of_a_fall_beside_a_face_and_walks_on_where_it_was_stuck() {
        const UNITS: f32 = 3.0;
        let side = quad(
            Vec3::new(-5.0, 0.0, -0.3),
            Vec3::new(5.0, 0.0, -0.3),
            Vec3::new(5.0, 4.0, -0.3),
            Vec3::new(-5.0, 4.0, -0.3),
        );
        let bank = ramp(50.0, 0.0, 3.0);
        let on_the_bank = Vec3::new(0.2, 0.5, 0.0);
        let at_the_side = Vec3::new(0.0, 0.5, 0.01);
        // Each with where the body starts, half a metre up, how it is steered, and the way off
        // the face.
        let beside = [
            (bank, on_the_bank, Vec3::ZERO, Vec2::NEG_X),
            (bank, on_the_bank, Vec3::X * 4.5, Vec2::NEG_X),
            (side, at_the_side, Vec3::new(4.5, 0.0, -0.02), Vec2::Y),
            (side, at_the_side, Vec3::new(1.4, 0.0, -1.0), Vec2::Y),
        ];
        let (body, limits) = (BODY.scaled(UNITS), LIMITS.scaled(UNITS));
        let mut stuck = [0; 4];
        for origin in [Vec3::new(900.0, 1600.0, 900.0), Vec3::ZERO] {
            for (case, (face, start, steered, off)) in beside.into_iter().enumerate() {
                let placed: Vec<[Vec3; 3]> = [level(), face]
                    .concat()
                    .iter()
                    .map(|triangle| triangle.map(|v| origin + v * UNITS))
                    .collect();
                let mesh = SolidMesh::new(&placed).unwrap();
                for (rate, place) in [30.0, 60.0, 144.0]
                    .into_iter()
                    .flat_map(|rate| (0..100).map(move |place| (rate, place)))
                {
                    let landing = format!("{origin} {case} {rate} {place}");
                    let dt = 1.0 / rate;
                    let from = start + Vec3::new(-0.0013, 0.0031, 0.0) * place as f32;
                    let steps =
                        steps_until_held(origin + from * UNITS, Vec3::ZERO, dt, |feet, left| {
                            let velocity = (steered * UNITS).with_y(left.y);
                            mesh.step_in_air(feet, velocity, GRAVITY * UNITS, dt, body, limits)
                                .unwrap()
                        });
                    let end = last(&steps);
                    let on_floor = matches!(end.support, Support::Floor { .. });
                    assert!(on_floor, "{landing} {end:?}");
                    let seconds = steps.len() as f32 * dt - end.seconds_left;
                    let late = seconds - (2.0 * from.y / GRAVITY).sqrt();
                    let in_time = (EARLIEST_LANDING_S..LATEST_LANDING_S).contains(&late);
                    assert!(in_time, "{landing} {late}");

                    if end.feet.y - origin.y > TOUCH_M {
                        stuck[case] += 1;
                        assert_walks_on(&mesh, end.feet, off * 0.1 * UNITS, origin.y, body, limits);
                    }
                }
            }
        }
        assert!(stuck.iter().all(|&landings| landings > 0), "{stuck:?}");
    }

    /// Walks the whole of `along` from `feet` and is then on the floor at height `floor_y`.
    fn assert_walks_on(
        mesh: &SolidMesh,
        feet: Vec3,
        along: Vec2,
        floor_y: f32,
        body: BodySize,
        limits: StepLimits,
    ) {
        let walked = mesh.step(feet, along, body, limits);
        assert!(!walked.blocked, "{feet} {walked:?}");
        let there = Vec3::new(feet.x + along.x, floor_y, feet.z + along.y);
        assert!(walked.feet.distance(there) < 0.002, "{feet} {walked:?}");
    }

    /// `feet` and `velocity` for one step that meets so many sides of a round wall that it uses
    /// all its turns, and the mesh of that wall and `ground`. The middle stays within 0.15 of the
    /// wall's axis.
    fn along_a_round_wall(ground: &[[Vec3; 3]], height: f32, rise: f32) -> (SolidMesh, Vec3, Vec3) {
        let half_side = 2.5f32.to_radians();
        let corner = |number: i32| {
            let (sin, cos) = (half_side * (2 * number - 1) as f32).sin_cos();
            Vec3::new(cos, 0.0, sin) * ((0.15 + BODY.radius_m) / half_side.cos())
        };
        let (down, up) = (Vec3::NEG_Y, Vec3::Y * 3.0);
        let sides = (0..72).flat_map(|number| {
            let (from, to) = (corner(number), corner(number + 1));
            quad(from + down, to + down, to + up, from + up)
        });
        let mesh =
            SolidMesh::new(&ground.iter().copied().chain(sides).collect::<Vec<_>>()).unwrap();
        let (feet, velocity) = (Vec3::new(0.1495, height, 0.0), Vec3::new(0.0, rise, 4.5));
        assert_uses_all_turns(&mesh, feet, velocity * DT, BODY);
        (mesh, feet, velocity)
    }

    fn assert_uses_all_turns(mesh: &SolidMesh, feet: Vec3, way: Vec3, body: BodySize) {
        let mut flown = Flown::in_the_air(feet, way / DT);
        let glide = mesh.glide(&mut flown, way, &body.capsule(), LIMITS, &mut ());
        assert_eq!(glide.faces.count, TURNS, "{flown:?}");
    }

    fn one_step((mesh, feet, velocity): &(SolidMesh, Vec3, Vec3)) -> Flown {
        mesh.step_in_air(*feet, *velocity, GRAVITY, DT, BODY, LIMITS)
            .unwrap()
    }

    #[test]
    fn a_body_stuck_just_over_floor_has_landed_and_walks_on() {
        let stuck = along_a_round_wall(&level(), 0.01, 0.0);
        let end = one_step(&stuck);
        assert_eq!(end.support, Support::Floor { normal: Vec3::Y });
        assert_eq!(end.velocity.y, 0.0, "{end:?}");
        assert!((0.008..0.01).contains(&end.feet.y), "{end:?}");
        assert!((0.001..DT).contains(&end.seconds_left), "{end:?}");

        assert_walks_on(&stuck.0, end.feet, Vec2::NEG_X * 0.1, 0.0, BODY, LIMITS);
    }

    #[test]
    fn a_body_stuck_well_over_floor_is_still_in_the_air() {
        let flown = one_step(&along_a_round_wall(&level(), 0.02, 0.0));
        assert_eq!(flown.support, Support::Air, "{flown:?}");
    }

    #[test]
    fn a_body_just_over_floor_with_turns_to_spare_flies_on() {
        let falling = (mesh(&[level()]), Vec3::Y * 0.01, Vec3::ZERO);
        let flown = one_step(&falling);
        assert_eq!(flown.support, Support::Air, "{flown:?}");
    }

    #[test]
    fn a_body_that_rises_beside_a_wall_is_not_held_on_the_floor() {
        let flown = one_step(&along_a_round_wall(&level(), 0.001, 0.5));
        assert!(flown.feet.y < HANG_M, "{flown:?}");
        assert_eq!(flown.support, Support::Air, "{flown:?}");
        assert!(flown.velocity.y > 0.3, "{flown:?}");
    }

    #[test]
    fn a_body_that_slides_past_an_edge_is_not_caught_on_the_floor_beside_its_middle() {
        let ledge = strip(0.2, 0.0, 1.0, 0.0);
        let flown = one_step(&along_a_round_wall(&ledge, 0.01, 0.0));
        assert!(flown.feet.x + BODY.radius_m > 0.3, "{flown:?}");
        assert_eq!(flown.support, Support::Air, "{flown:?}");
    }

    /// Faces that a body of `radius` slides down one after another toward -x, each so many degrees
    /// steep and so long for the middle of its round end, which passes from the first to the
    /// second at the origin.
    fn hollow_slope(radius: f32, faces: &[(f32, f32)]) -> Vec<[Vec3; 3]> {
        let way_down = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            Vec3::new(-cos, -sin, 0.0)
        };
        let normal = |degrees: f32| way_down(degrees).cross(Vec3::Z);
        let mut middle = -way_down(faces[0].0) * faces[0].1;
        let mut above = middle - normal(faces[0].0) * radius;
        let mut triangles = Vec::new();
        for (number, &(degrees, length)) in faces.iter().enumerate() {
            middle += way_down(degrees) * length;
            let next = faces.get(number + 1).map_or(degrees, |&(next, _)| next);
            let (here, there) = (normal(degrees), normal(next));
            let below = middle - (here + there) * (radius / (1.0 + here.dot(there)));
            triangles.extend(strip(above.x, above.y, below.x, below.y));
            above = below;
        }
        triangles
    }

    #[test]
    fn a_body_that_slides_down_a_steep_slope_is_not_caught_on_it() {
        // So thin that the slope under its middle is within `HANG_M` of its feet.
        let thin = BodySize {
            radius_m: 0.005,
            ..BODY
        };
        let faces = [
            (75.0, 0.5),
            (70.0, 0.02),
            (65.0, 0.02),
            (60.0, 0.02),
            (55.0, 1.0),
        ];
        let mesh = SolidMesh::new(&hollow_slope(thin.radius_m, &faces)).unwrap();
        let feet = Vec3::new(0.0021, 0.0098 - thin.radius_m, 0.0);
        let falling = Vec3::Y * -6.0;
        assert_uses_all_turns(&mesh, feet, falling * DT, thin);
        let flown = mesh
            .step_in_air(feet, falling, GRAVITY, DT, thin, LIMITS)
            .unwrap();
        let (slope, normal) = mesh.floor(flown.feet, 0.0, HANG_M).unwrap();
        assert!(normal.y < 0.6, "{slope} {normal}");
        assert_eq!(flown.support, Support::Air, "{flown:?}");
        assert!((flown.velocity.y + 6.0 + GRAVITY * DT).abs() < 0.001);
    }

    #[test]
    fn a_body_that_faces_hold_just_over_floor_is_still_held() {
        let radius = BODY.radius_m;
        let slope = hollow_slope(radius, &[(80.0, 1.0), (70.0, 0.0021), (60.0, 0.05)]);
        // The wall opposite, for the middle of the round end to pass at x = -0.003, y = -0.004.
        let (sin, cos) = 80f32.to_radians().sin_cos();
        let touched = Vec3::new(-0.003, -0.004, 0.0) - Vec3::new(sin, cos, 0.0) * radius;
        let along = Vec3::new(-cos, sin, 0.0);
        let [low, high] = [touched - along * 0.05, touched + along];
        let opposite = strip(low.x, low.y, high.x, high.y);
        let feet = Vec3::new(0.0002, 0.004 - radius, 0.0);
        let floor = strip(-0.1, feet.y - 0.016, 0.1, feet.y - 0.016);
        let mesh = SolidMesh::new(&[slope, opposite.to_vec(), floor.to_vec()].concat()).unwrap();
        assert_uses_all_turns(&mesh, feet, Vec3::NEG_Y * PROBE_M, BODY);
        assert!(mesh.is_held(feet, &BODY.capsule(), LIMITS));
    }

    #[test]
    fn a_limit_below_45_degrees_is_refused() {
        let step = |degrees: f32| {
            let limits = StepLimits {
                steepest_rad: degrees.to_radians(),
                ..LIMITS
            };
            wall().step_in_air(Vec3::ZERO, Vec3::Y, GRAVITY, DT, BODY, limits)
        };
        assert_eq!(step(44.0), None);
        assert!(step(45.0).is_some());
    }

    #[test]
    fn a_step_of_0_seconds_changes_nothing_even_where_faces_hold_the_body() {
        let mesh = narrowing_gap();
        let held = last(&fly(&mesh, Vec3::Y * 2.0, Vec3::ZERO, DT));
        let paused = mesh.step_in_air(held.feet, Vec3::Z, GRAVITY, 0.0, BODY, LIMITS);
        assert_eq!(paused, Some(Flown::in_the_air(held.feet, Vec3::Z)));
    }

    #[test]
    fn a_free_slide_down_a_steep_slope_is_as_fast_as_a_fall_at_any_step_rate() {
        let mesh = mesh(&[strip(-5.0, 0.0, 0.0, 0.0), ramp(50.0, 0.0, 3.0)]);
        // The feet of a body that touches the slope over x = 2.
        let from = Vec3::new(2.0, 2.552, 0.0);
        for rate in RATES {
            let steps = fly(&mesh, from, Vec3::ZERO, 1.0 / rate);
            let touching = steps.iter().filter(|s| s.met_wall).count();
            assert!(touching > 5, "{rate} {touching}");
            let (_, sliding) = steps.split_last().unwrap();
            for (step, slid) in sliding.iter().enumerate() {
                let falling = GRAVITY * (step + 1) as f32 / rate;
                assert!((slid.velocity.y + falling).abs() < 0.01, "{rate} {slid:?}");
            }
            let seconds = steps.len() as f32 / rate - landed_at(&steps, 0.0).seconds_left;
            let fall_s = (2.0 * from.y / GRAVITY).sqrt();
            assert!((seconds - fall_s).abs() < 0.01, "{rate} {seconds}");
        }
    }

    #[test]
    fn a_hard_landing_on_a_steep_slope_gives_level_speed_down_it() {
        let mesh = mesh(&[strip(-5.0, 0.0, 0.0, 0.0), ramp(50.0, 0.0, 3.0)]);
        let steps = fly(&mesh, Vec3::new(2.0, 5.5, 0.0), Vec3::ZERO, DT);
        let met = steps.iter().find(|s| s.met_wall).unwrap();
        assert!(met.velocity.y < -7.0, "{met:?}");
        let down_the_slope = met.velocity.y / 50f32.to_radians().tan();
        assert!((met.velocity.x - down_the_slope).abs() < 0.01, "{met:?}");
    }

    /// A level floor and two upright walls `degrees` apart that meet at x = 1.
    fn corner_triangles(degrees: f32) -> Vec<[Vec3; 3]> {
        let (sin, cos) = (0.5 * degrees).to_radians().sin_cos();
        let wall_to = |side: f32| {
            let end = Vec3::new(1.0 - 3.0 * cos, 0.0, side * 3.0 * sin);
            quad(Vec3::X, end, end + Vec3::Y * 3.0, Vec3::new(1.0, 3.0, 0.0))
        };
        [level(), wall_to(1.0), wall_to(-1.0)].concat()
    }

    fn corner(degrees: f32) -> SolidMesh {
        SolidMesh::new(&corner_triangles(degrees)).unwrap()
    }

    /// Feet a millimetre short of where the body touches both walls of `corner(degrees)`.
    fn deep_in_the_corner(degrees: f32) -> Vec3 {
        Vec3::X * (1.0 - BODY.radius_m / (0.5 * degrees).to_radians().sin() - 0.001)
    }

    #[test]
    fn a_jump_in_an_acute_corner_rises_in_full_while_forward_is_held() {
        for degrees in [60.0, 80.0] {
            let from = deep_in_the_corner(degrees);
            let run = Vec3::new(4.5, JUMP, 0.0);
            let steps = fly_forward(&corner(degrees), from, run, DT, LIMITS);
            let rise = peak(&steps);
            assert!((rise - RISE).abs() < 0.003, "{degrees} {rise}");
            let end = landed_at(&steps, 0.0);
            assert!(end.feet.x < from.x + 0.002, "{degrees} {end:?}");
        }
    }

    #[test]
    fn a_body_falls_freely_in_an_acute_corner_while_forward_is_held() {
        // What a fall of 1 takes under `GRAVITY`.
        let free_fall_s = (2.0 / GRAVITY).sqrt();
        for degrees in [60.0, 80.0] {
            for dt in STEPS {
                let from = deep_in_the_corner(degrees) + Vec3::Y;
                let steps = fly_forward(&corner(degrees), from, Vec3::X * 4.5, dt, LIMITS);
                let end = landed_at(&steps, 0.0);
                let seconds = steps.len() as f32 * dt - end.seconds_left;
                assert!(
                    (seconds - free_fall_s).abs() < 0.02,
                    "{degrees} {dt} {seconds}"
                );
            }
        }
    }

    /// `narrowing_gap` with the line where its faces meet falling by `slope` along +z.
    fn falling_gutter(slope: f32) -> SolidMesh {
        let faces = [strip(0.0, 0.0, 2.0, 3.464), strip(0.0, 0.0, -2.0, 3.464)].concat();
        let sloped: Vec<[Vec3; 3]> = faces
            .iter()
            .map(|triangle| triangle.map(|v| v - Vec3::Y * (slope * v.z)))
            .collect();
        SolidMesh::new(&sloped).unwrap()
    }

    #[test]
    fn a_body_in_a_sloping_gutter_slides_down_it() {
        for degrees in [10.0f32, 30.0] {
            let slope = degrees.to_radians().tan();
            let mesh = falling_gutter(slope);
            // The feet of a body that touches both faces over z = 0.
            let resting = BODY.radius_m * ((4.0 + slope * slope).sqrt() - 1.0);
            for dt in STEPS {
                let steps = fly(&mesh, Vec3::Y * 2.0, Vec3::ZERO, dt);
                // Before the gutter ends at z = 5.
                let index = (1.2 / dt).round() as usize - 1;
                assert!(steps.len() > index, "{degrees} {dt} {:?}", last(&steps));
                let slid = steps[index];
                assert_eq!(slid.support, Support::Air, "{degrees} {dt}");
                let downhill = slid.feet.z > 0.5 && slid.feet.x.abs() < 0.05;
                assert!(downhill, "{degrees} {dt} {slid:?}");
                let on_the_line = resting - slope * slid.feet.z;
                let off = (slid.feet.y - on_the_line).abs();
                assert!(off < 0.02, "{degrees} {dt} {slid:?}");
            }
        }
    }

    /// Three faces of 60 degrees that meet at the origin and lean apart.
    fn pit() -> SolidMesh {
        let rim = [60.0f32, 180.0, 300.0].map(|degrees| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            Vec3::new(4.0 * cos, 3.464, 4.0 * sin)
        });
        SolidMesh::new(&[
            [Vec3::ZERO, rim[0], rim[1]],
            [Vec3::ZERO, rim[1], rim[2]],
            [Vec3::ZERO, rim[2], rim[0]],
        ])
        .unwrap()
    }

    #[test]
    fn a_pit_of_three_steep_faces_holds_the_body_at_its_bottom() {
        let mesh = pit();
        for dt in STEPS {
            let held = last(&fly(&mesh, Vec3::new(0.05, 2.0, 0.03), Vec3::ZERO, dt));
            assert_eq!(held.support, Support::Wedged, "{dt} {held:?}");
            assert!(held.feet.distance(Vec3::Y * 0.3) < 0.01, "{dt} {held:?}");
        }
    }

    #[test]
    fn a_hop_too_small_to_clear_the_faces_is_still_a_hop() {
        let mesh = narrowing_gap();
        let held = last(&fly(&mesh, Vec3::Y * 2.0, Vec3::ZERO, DT));
        let hop = mesh
            .step_in_air(held.feet, Vec3::Y * 0.3, GRAVITY, DT, BODY, LIMITS)
            .unwrap();
        assert_eq!(hop.support, Support::Air, "{hop:?}");
        assert!(hop.velocity.y > 0.1, "{hop:?}");
    }

    #[test]
    fn a_lip_adds_no_upward_speed_to_a_running_jump() {
        let mesh = SolidMesh::new(&block(1.78, 0.75)).unwrap();
        let run = Vec3::new(4.5, JUMP, 0.0);
        let steps = fly_forward(&mesh, Vec3::ZERO, run, DT, LIMITS);
        // The lip was met: it took some of the run.
        assert!(steps.iter().any(|s| s.velocity.x < 4.4));
        for (step, flown) in steps.iter().enumerate() {
            let taken_off = (JUMP - GRAVITY * DT * (step + 1) as f32).max(0.0);
            assert!(flown.velocity.y <= taken_off + 0.001, "{step} {flown:?}");
        }
        assert!(peak(&steps) < RISE + 0.1, "{}", peak(&steps));
    }

    #[test]
    fn a_jump_is_not_caught_by_a_lip_it_is_still_rising_past() {
        let mesh = SolidMesh::new(&block(0.5, 0.45)).unwrap();
        // Far enough down to know the floor under the middle while the round end meets the lip.
        let limits = StepLimits {
            down_m: 0.5,
            ..LIMITS
        };
        let run = Vec3::new(4.5, JUMP, 0.0);
        landed_at(&fly_forward(&mesh, Vec3::ZERO, run, DT, limits), 0.45);
    }

    #[test]
    fn on_a_lip_the_floor_under_the_middle_is_the_floor_come_down_on() {
        let mesh = SolidMesh::new(&block(0.9, 0.2)).unwrap();
        let end = last(&fly(&mesh, Vec3::new(0.8, 1.0, 0.0), Vec3::ZERO, DT));
        assert_eq!(end.support, Support::Floor { normal: Vec3::Y });
        // The rim is on the edge, well over the floor under the middle.
        assert!((end.feet.y - 0.183).abs() < 0.005, "{end:?}");
    }

    #[test]
    fn a_ridge_over_floor_too_steep_is_not_come_down_on() {
        let mesh = mesh(&[
            level(),
            strip(-1.0, 0.0, 0.0, 1.2),
            strip(0.0, 1.2, 1.0, 0.0),
        ]);
        for dt in STEPS {
            landed_at(&fly(&mesh, Vec3::new(0.03, 2.0, 0.0), Vec3::ZERO, dt), 0.0);
        }
    }

    #[test]
    fn a_leaning_roof_ends_the_rise_as_a_flat_one_does() {
        let mesh = mesh(&[level(), strip(-2.0, 1.0, 2.0, 3.0)]);
        let steps = fly(&mesh, Vec3::ZERO, Vec3::Y * JUMP, DT);
        assert!(steps.iter().any(|s| s.met_roof));
        assert!(!steps.iter().any(|s| s.met_roof && s.velocity.y > 0.0));
    }

    #[test]
    fn a_wall_is_no_roof_and_a_roof_no_wall() {
        let at_a_wall = fly(&wall(), Vec3::ZERO, Vec3::new(3.0, JUMP, 0.0), DT);
        assert!(at_a_wall.iter().any(|s| s.met_wall));
        assert!(!at_a_wall.iter().any(|s| s.met_roof));

        let roofed = mesh(&[level(), strip(-5.0, 2.0, 5.0, 2.0)]);
        let under_a_roof = fly(&roofed, Vec3::ZERO, Vec3::Y * JUMP, DT);
        assert!(under_a_roof.iter().any(|s| s.met_roof));
        assert!(!under_a_roof.iter().any(|s| s.met_wall));
    }

    #[test]
    fn a_long_step_follows_the_arc_to_a_roof_that_its_chord_would_miss() {
        let mesh = mesh(&[level(), strip(-5.0, 2.0, 5.0, 2.0)]);
        let flown = mesh
            .step_in_air(Vec3::ZERO, Vec3::Y * JUMP, GRAVITY, 0.7, BODY, LIMITS)
            .unwrap();
        assert!(flown.met_roof, "{flown:?}");
    }

    #[test]
    fn a_landing_tells_the_seconds_it_did_not_fly() {
        let mesh = mesh(&[level()]);
        for dt in [1.0 / 30.0, DT, 1.0 / 144.0, 0.1] {
            let steps = fly(&mesh, Vec3::ZERO, Vec3::Y * JUMP, dt);
            let (end, before) = steps.split_last().unwrap();
            assert!(before.iter().all(|s| s.seconds_left == 0.0), "{dt}");
            let flight = steps.len() as f32 * dt - end.seconds_left;
            assert!((flight - AIR_S).abs() < 0.002, "{dt} {flight}");
        }
    }

    #[test]
    fn a_body_that_stands_on_floor_has_the_whole_step_left() {
        let mesh = mesh(&[level()]);
        let flown = mesh
            .step_in_air(Vec3::ZERO, Vec3::X, GRAVITY, 0.1, BODY, LIMITS)
            .unwrap();
        assert!((flown.seconds_left - 0.1).abs() < 0.001, "{flown:?}");
    }

    #[test]
    fn a_wall_met_on_the_way_down_does_not_change_the_seconds_left() {
        let velocity = Vec3::new(3.0, -3.0, 0.0);
        let height = 0.02;
        // Within one step the body meets the wall first and the floor after it.
        let flown = wall()
            .step_in_air(
                Vec3::new(0.685, height, 0.0),
                velocity,
                GRAVITY,
                DT,
                BODY,
                LIMITS,
            )
            .unwrap();
        assert!(flown.met_wall, "{flown:?}");
        let end = landed_at(&[flown], 0.0);
        let fall_s = ((9.0 + 2.0 * GRAVITY * height).sqrt() - 3.0) / GRAVITY;
        assert!((end.seconds_left - (DT - fall_s)).abs() < 0.001, "{end:?}");
    }

    #[test]
    fn far_from_the_origin_no_less_than_0_seconds_are_left() {
        let far = Vec3::new(900.0, 1600.0, 900.0);
        let mesh = SolidMesh::new(&moved_by(&level(), far)).unwrap();
        let mut landings = 0;
        for step in 0..60 {
            let feet = far + Vec3::Y * (0.0001 * step as f32);
            let flown = mesh
                .step_in_air(feet, Vec3::Y * -0.1, GRAVITY, DT, BODY, LIMITS)
                .unwrap();
            assert!((0.0..=DT).contains(&flown.seconds_left), "{flown:?}");
            landings += usize::from(flown.support != Support::Air);
        }
        assert!(landings > 10, "{landings}");
    }

    /// The seconds a body takes to the floor while its player holds forward, at three step rates.
    fn seconds_down_while_forward_is_held(mesh: &SolidMesh, from: Vec3) -> [f32; 3] {
        RATES.map(|rate| {
            let steps = fly_forward(mesh, from, Vec3::X * 4.5, 1.0 / rate, LIMITS);
            assert!(steps.iter().any(|s| s.met_wall), "{rate}");
            steps.len() as f32 / rate - landed_at(&steps, 0.0).seconds_left
        })
    }

    fn assert_alike(seconds: [f32; 3], at_most: f32) {
        let longest = seconds.into_iter().fold(f32::MIN, f32::max);
        let shortest = seconds.into_iter().fold(f32::MAX, f32::min);
        assert!(longest - shortest < 0.05, "{seconds:?}");
        assert!(longest < at_most, "{seconds:?}");
    }

    #[test]
    fn holding_forward_on_a_steep_face_does_not_slow_the_fall() {
        let slope = mesh(&[strip(-5.0, 0.0, 0.0, 0.0), ramp(50.0, 0.0, 3.0)]);
        let from = Vec3::new(1.0, 3.0, 0.0);
        assert_alike(seconds_down_while_forward_is_held(&slope, from), 1.3);

        // A wall that leans back by 10 degrees.
        let wall = mesh(&[level(), strip(1.0, 0.0, 1.529, 3.0)]);
        let from = Vec3::new(0.8, 1.5, 0.0);
        assert_alike(seconds_down_while_forward_is_held(&wall, from), 0.65);
    }

    #[test]
    fn holding_forward_in_a_corner_that_leans_back_does_not_slow_the_fall() {
        let lean = 10f32.to_radians().tan();
        let faces: Vec<[Vec3; 3]> = corner_triangles(80.0)
            .iter()
            .map(|triangle| triangle.map(|v| v + Vec3::X * (lean * v.y)))
            .collect();
        let mesh = SolidMesh::new(&faces).unwrap();
        let from = deep_in_the_corner(80.0) + Vec3::Y * 1.5;
        assert_alike(seconds_down_while_forward_is_held(&mesh, from), 0.65);
    }

    #[test]
    fn a_body_held_in_a_nearly_level_gutter_can_be_steered_both_ways_along_it() {
        let mesh = falling_gutter(0.3f32.to_radians().tan());
        let held = last(&fly(&mesh, Vec3::Y * 1.0, Vec3::ZERO, DT));
        assert_eq!(held.support, Support::Wedged, "{held:?}");
        for along in [Vec3::Z * 3.0, Vec3::Z * -3.0] {
            let mut flown = held;
            for _ in 0..30 {
                let velocity = along.with_y(flown.velocity.y);
                flown = mesh
                    .step_in_air(flown.feet, velocity, GRAVITY, DT, BODY, LIMITS)
                    .unwrap();
            }
            let gone = (flown.feet - held.feet).dot(along.normalize());
            assert!((1.3..1.6).contains(&gone), "{along} {flown:?}");
        }
    }

    #[test]
    fn a_body_does_not_climb_a_gutter_it_is_driven_up() {
        for degrees in [2.0f32, 10.0] {
            let slope = degrees.to_radians().tan();
            let mesh = falling_gutter(slope);
            let from = Vec3::Y * (BODY.radius_m * ((4.0 + slope * slope).sqrt() - 1.0) + 0.001);
            let uphill = Vec3::Z * -3.0;
            for rate in RATES {
                let dt = 1.0 / rate;
                let coasting = fly(&mesh, from, uphill, dt);
                let steered = fly_forward(&mesh, from, uphill, dt, LIMITS);
                for steps in [coasting, steered] {
                    // The play between the two faces lets it creep. Running up would be 0.1 m and
                    // 0.5 m.
                    let a_second = steps.len().min(rate as usize);
                    let highest = peak(&steps[..a_second]);
                    assert!(highest < from.y + 0.04, "{degrees} {rate} {highest}");
                }
            }
        }
    }
}
