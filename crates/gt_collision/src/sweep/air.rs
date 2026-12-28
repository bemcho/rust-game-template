//! A standing capsule in the air over a [`SolidMesh`]: jumping and falling.

use std::f32::consts::FRAC_1_SQRT_2;

use parry3d::math::Vec3;
use parry3d::shape::Capsule;

use super::{BodySize, GAP, LEAVING, SKIN_M, SolidMesh, StepLimits};

/// The longest a piece of a step in the air lasts, so that the arc is followed closely however
/// long the caller's step is.
const PIECE_S: f32 = 1.0 / 60.0;
/// A longer step moves nothing: it is a mistake, and its pieces would take for ever.
const LONGEST_STEP_S: f32 = 1.0;
/// How many faces one piece is turned along before the rest of its way is dropped.
const TURNS: u8 = 4;
/// The least share of a way that is counted as going into a face, for one that only grazes it.
const LEAST_CLOSING: f32 = 0.05;
/// How far down a body is tried to see whether faces hold it.
const PROBE_M: f32 = 0.01;
/// A body that goes down by less than this share of the try is held.
const HELD_SHARE: f32 = 0.1;

/// What holds a body up after a step in the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Support {
    /// Nothing: it goes on through the air.
    Air,
    /// Floor no steeper than the limit, with its upward normal: walk it with
    /// [`SolidMesh::step`] from here.
    Floor { normal: Vec3 },
    /// Faces too steep to stand on, between which it can go no lower. It is at rest. `step` may
    /// find no floor here: a take-off, or a level speed along the faces, gets it out.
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
}

impl Flown {
    fn in_the_air(feet: Vec3, velocity: Vec3) -> Self {
        Self {
            feet,
            velocity,
            support: Support::Air,
            met_wall: false,
            met_roof: false,
        }
    }
}

/// The face a body in the air runs into.
#[derive(Clone, Copy, PartialEq)]
enum Face {
    /// Floor to come down on, with the normal of what is under the body's middle.
    Floor(Vec3),
    /// No steeper than the limit and yet not to stand on: the body rises past it, or it is the
    /// lip of a drop.
    Gentle,
    /// A wall or a slope beyond the limit.
    Steep,
    Roof,
}

impl Face {
    /// `motion` after meeting this face: only what goes into it is lost.
    fn turn(self, motion: Vec3, normal: Vec3) -> Vec3 {
        match self {
            Self::Floor(_) | Self::Gentle => along(motion, normal),
            // The rise ends here.
            Self::Roof => along(motion.with_y(motion.y.min(0.0)), normal),
            // The level way into a leaning face is lost first, so that it never lifts the body.
            Self::Steep => along(
                along(motion, normal.with_y(0.0).normalize_or_zero()),
                normal,
            ),
        }
    }
}

fn along(motion: Vec3, normal: Vec3) -> Vec3 {
    motion - normal * motion.dot(normal).min(0.0)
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

impl SolidMesh {
    /// Moves a standing body through `seconds` in the air: `velocity` carries it and `gravity`,
    /// downward, pulls it. It moves along walls and loses only the speed into them, a roof ends
    /// its rise, it comes down on floor within `limits.steepest_rad` and slides down what is
    /// steeper. A take-off is an upward `velocity`; a body that stands on floor and is not
    /// rising is on that floor at once. The level speed is kept unless a face takes it, so a
    /// game that steers in the air sets it before each call.
    ///
    /// Everything is in the mesh's units. `None`, and nothing has moved, for numbers that are
    /// not finite, a body with no radius or lower than it is wide, and `seconds` below 0 or
    /// above 1.
    pub fn step_in_air(
        &self,
        feet: Vec3,
        velocity: Vec3,
        gravity: f32,
        seconds: f32,
        body: BodySize,
        limits: StepLimits,
    ) -> Option<Flown> {
        let finite = feet.is_finite()
            && velocity.is_finite()
            && gravity.is_finite()
            && body.is_finite()
            && limits.is_finite();
        let capsule_shaped = body.radius_m > 0.0 && body.height_m >= 2.0 * body.radius_m;
        if !(finite && capsule_shaped && (0.0..=LONGEST_STEP_S).contains(&seconds)) {
            return None;
        }
        let pieces = (seconds / PIECE_S).ceil().max(1.0) as u32;
        let piece_s = seconds / pieces as f32;
        let capsule = body.capsule();
        let mut flown = Flown::in_the_air(feet, velocity);
        for _ in 0..pieces {
            self.fly_piece(&mut flown, gravity, piece_s, &capsule, limits);
            if matches!(flown.support, Support::Floor { .. }) {
                break;
            }
        }
        Some(flown)
    }

    fn fly_piece(
        &self,
        flown: &mut Flown,
        gravity: f32,
        seconds: f32,
        capsule: &Capsule,
        limits: StepLimits,
    ) {
        let pull = Vec3::NEG_Y * gravity;
        // The exact arc under gravity, so that its height does not depend on the step.
        let way = (flown.velocity + pull * (0.5 * seconds)) * seconds;
        flown.velocity += pull * seconds;
        flown.support = Support::Air;
        self.glide(flown, way, capsule, limits);
        let coming_down = flown.support == Support::Air && flown.velocity.y <= 0.0;
        if coming_down && self.is_held(flown.feet, capsule, limits) {
            flown.velocity = Vec3::ZERO;
            flown.support = Support::Wedged;
        }
    }

    /// Carries a body along `way`, turned along the faces it meets, until it comes down.
    fn glide(&self, flown: &mut Flown, mut way: Vec3, capsule: &Capsule, limits: StepLimits) {
        for _ in 0..TURNS {
            let Some(met) = self.run_into(flown.feet, way, capsule) else {
                flown.feet += way;
                return;
            };
            let face = self.face_of(&met, way, limits);
            if let Face::Floor(normal) = face {
                flown.feet = met.touching;
                flown.velocity.y = 0.0;
                flown.support = Support::Floor { normal };
                return;
            }
            flown.met_wall |= face == Face::Steep;
            flown.met_roof |= face == Face::Roof;
            flown.feet = met.short;
            way = face.turn(met.left, met.normal);
            flown.velocity = face.turn(flown.velocity, met.normal);
        }
    }

    fn run_into(&self, from: Vec3, way: Vec3, capsule: &Capsule) -> Option<Met> {
        let forward = way.try_normalize()?;
        let length = way.length();
        // Looks past the end, so that the body never ends in exact touch with a face.
        let ahead = way + forward * 2.0 * GAP;
        let hit = self.cast(capsule, from, ahead, LEAVING)?;
        let reach = ahead.length() * hit.time_of_impact;
        let closing = (-forward.dot(hit.normal1)).max(LEAST_CLOSING);
        let covered = (reach - GAP / closing).clamp(0.0, length);
        let off_the_face = (reach - covered) * closing;
        Some(Met {
            touching: from + forward * reach.min(length),
            short: from + forward * covered + hit.normal1 * (GAP - off_the_face).max(0.0),
            left: way - forward * covered,
            normal: hit.normal1,
        })
    }

    fn face_of(&self, met: &Met, way: Vec3, limits: StepLimits) -> Face {
        if limits.is_walkable(met.normal) {
            match self.floor_to_come_down_on(met.touching, limits) {
                Some(under) if way.y <= 0.0 => Face::Floor(under),
                _ => Face::Gentle,
            }
        } else if met.normal.y < -FRAC_1_SQRT_2 {
            Face::Roof
        } else {
            Face::Steep
        }
    }

    /// The normal of walkable floor under the body's middle, near enough below the feet for
    /// `step` to find it again. The rim alone on a ledge is not enough.
    fn floor_to_come_down_on(&self, feet: Vec3, limits: StepLimits) -> Option<Vec3> {
        self.floor(feet, SKIN_M, limits.down_m)
            .map(|(_, normal)| normal)
            .filter(|&normal| limits.is_walkable(normal))
    }

    /// Whether faces hold a body so that it can go no lower.
    fn is_held(&self, feet: Vec3, capsule: &Capsule, limits: StepLimits) -> bool {
        let mut tried = Flown::in_the_air(feet, Vec3::ZERO);
        self.glide(&mut tried, Vec3::NEG_Y * PROBE_M, capsule, limits);
        tried.support == Support::Air && feet.y - tried.feet.y < HELD_SHARE * PROBE_M
    }
}

#[cfg(test)]
mod tests {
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

    fn mesh(parts: &[[[Vec3; 3]; 2]]) -> SolidMesh {
        SolidMesh::new(&parts.concat()).unwrap()
    }

    /// Steps a body until something holds it, for 10 s at most.
    fn fly_with(
        mesh: &SolidMesh,
        mut feet: Vec3,
        mut velocity: Vec3,
        gravity: f32,
        dt: f32,
        body: BodySize,
        limits: StepLimits,
    ) -> Vec<Flown> {
        let mut steps = Vec::new();
        while (steps.len() as f32) * dt < 10.0 {
            let flown = mesh
                .step_in_air(feet, velocity, gravity, dt, body, limits)
                .unwrap();
            (feet, velocity) = (flown.feet, flown.velocity);
            steps.push(flown);
            if flown.support != Support::Air {
                break;
            }
        }
        steps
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

    /// Level floor with a block 0.5 high from x = 0.9.
    fn kerb() -> Vec<[Vec3; 3]> {
        [
            strip(-5.0, 0.0, 0.9, 0.0),
            strip(0.9, 0.0, 0.9, 0.5),
            strip(0.9, 0.5, 5.0, 0.5),
        ]
        .concat()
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
    fn platform() -> SolidMesh {
        mesh(&[
            level(),
            strip(-5.0, 2.0, 0.0, 2.0),
            strip(0.0, 0.0, 0.0, 2.0),
        ])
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
        let larger: Vec<[Vec3; 3]> = kerb().iter().map(|t| t.map(|v| v * 3.0)).collect();
        let jump = |mesh: &SolidMesh, rules: WalkerRules, limits: StepLimits| {
            let velocity = Vec3::new(rules.walk, rules.jump, 0.0);
            let body = capsule_of(rules.standing);
            fly_with(mesh, Vec3::ZERO, velocity, rules.gravity, DT, body, limits)
        };
        let small = SolidMesh::new(&kerb()).unwrap();
        let large = SolidMesh::new(&larger).unwrap();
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
}
