//! The wheeled body: one fixed sub-step over a height field with traction, steering by
//! wheelbase, a ford and a road, and the loop that sizes the sub-steps for a frame.
//!
//! The maths gives the same bits for the same inputs: keep each expression and its order.

use std::f32::consts::TAU;

use bevy::prelude::*;

use super::contact::{self, Contact};
use crate::rules::{Build, DriveRules};
use crate::scalar::{freefall, response};

/// The way a hull faces in its own space.
pub(super) const FORWARD: Vec3 = Vec3::Z;
/// How fast the throttle pedal follows the driver, as a rate per second.
const THROTTLE_RESPONSE: f32 = 9.0;
/// How fast the speed follows its target while the driver holds a pedal, as a rate per second.
const SPEED_RESPONSE: f32 = 5.5;
/// How fast the steering follows its target at a standstill, as a rate per second.
const STEER_RESPONSE: f32 = 8.5;
/// How much of that rate is lost at the speed where the steering lock is smallest.
const STEER_RESPONSE_FALL: f32 = 2.5;
/// The deceleration with the brake held, in m/s².
const BRAKE: f32 = 18.0;
/// The deceleration of a throttle against the way the hull rolls, in m/s².
const REVERSAL: f32 = 8.0;
/// The deceleration with no pedal, or above the target speed, in m/s².
const COAST: f32 = 3.5;
/// How much of a metre of water slows the hull: its target speed loses this share of the depth.
const WATER_DRAG: f32 = 0.60;
/// The depth of water at which the hull is down to its wading speed, in metres.
const WADING_DEPTH: f32 = 0.25;
/// A steering error under this snaps to its target, in radians.
const STEER_SNAP: f32 = 0.002;
/// A speed error under this snaps to its target while a pedal is held, in m/s.
const SPEED_SNAP: f32 = 0.02;
/// The fastest a hull slides on a slope, in m/s.
const SLIDE_CAP: f32 = 12.0;

/// What the driver asks this frame: throttle from -1 (reverse) to 1, steering from -1 to 1 (the
/// left key is +1), and the brake.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveInput {
    pub throttle: f32,
    pub steering: f32,
    pub brake: bool,
}

/// The ground the body drives on, in the game's own terms: one closure per question, each given a
/// position on (x, z).
#[derive(Clone, Copy)]
pub struct Ground<'a> {
    /// The height of the rendered surface.
    pub height: &'a dyn Fn(Vec2) -> f32,
    /// The depth of water, 0 on dry ground.
    pub water_depth: &'a dyn Fn(Vec2) -> f32,
    /// How much of a road is under a point, from 0 to 1.
    pub road: &'a dyn Fn(Vec2) -> f32,
    /// The world's half width: it spans -`half_size` to `half_size` on both axes.
    pub half_size: f32,
}

impl Ground<'_> {
    /// Whether a body may go from `from` to `to`: into water no deeper than `limit`, or into
    /// water that is shallower than where it is.
    pub fn wades(&self, from: Vec2, to: Vec2, limit: f32) -> bool {
        let depth = (self.water_depth)(to);
        depth <= limit || depth < (self.water_depth)(from)
    }
}

/// A car's state between steps: what the drive train and the suspension carry over.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Wheeled {
    /// The speed along the heading, in m/s; negative in reverse.
    pub speed: f32,
    /// How far the throttle pedal has come, from -1 to 1.
    pub throttle: f32,
    /// The wheels' roll angle, in radians.
    pub roll: f32,
    /// The front wheels' steering angle, in radians.
    pub steer: f32,
    /// The slide on a slope the tyres cannot grip, on (x, z), in m/s.
    pub slide: Vec2,
    /// The speed of the fall, in m/s.
    pub vertical_speed: f32,
    /// Whether the tyres are on the ground.
    pub grounded: bool,
    /// How much of a road the car is on, from 0 to 1.
    pub road: f32,
    /// Each wheel's offset from its rest position, in model units.
    pub suspension: [Vec3; 4],
}

impl Default for Wheeled {
    fn default() -> Self {
        Self {
            speed: 0.0,
            throttle: 0.0,
            roll: 0.0,
            steer: 0.0,
            slide: Vec2::ZERO,
            vertical_speed: 0.0,
            grounded: true,
            road: 0.0,
            suspension: [Vec3::ZERO; 4],
        }
    }
}

impl Wheeled {
    /// How hard the engine works, from 0 to 1: the speed over the speed it could reach here.
    pub fn engine_load(&self, rules: &DriveRules) -> f32 {
        let scale = if self.speed < 0.0 {
            rules.low_range_speed
        } else {
            rules.forward_speed + (rules.road_speed - rules.forward_speed) * self.road
        };
        (self.speed.abs() / scale).min(1.0)
    }

    /// Stops the drive train and the steering; the wheels, the slide and the suspension stay.
    pub fn park(&mut self) {
        self.speed = 0.0;
        self.throttle = 0.0;
        self.steer = 0.0;
    }

    /// Whether the car is moving faster than `above` m/s either way.
    pub fn under_way(&self, above: f32) -> bool {
        self.speed.abs() > above
    }

    /// Runs `step` as often as `dt` needs: sub-steps short enough that the hull never carries
    /// further than `max_step_travel` in one, even at its top speed and sliding. Returns the
    /// turn the sub-steps added up to, in radians.
    pub fn advance(
        &mut self,
        build: &Build,
        ground: &Ground,
        at: &mut Transform,
        input: DriveInput,
        dt: f32,
        collides: impl Fn(&Transform) -> bool,
    ) -> f32 {
        let rules = &build.rules;
        // Bound travel per sweep even at the higher top speed and when sliding.
        let predicted_speed =
            self.speed.abs() + self.slide.length() + (rules.acceleration + rules.gravity) * dt;
        let steps = (dt * (1.0 / rules.step_seconds).max(predicted_speed / rules.max_step_travel))
            .ceil() as u32;
        let mut turned = 0.0;
        for _ in 0..steps {
            turned += self.step(build, ground, at, input, dt / steps as f32, &collides);
        }
        turned
    }

    /// One sub-step: the driver's input, traction, the move, and the settling on the ground or in
    /// the air. `collides` says whether the hull posed at its argument would stand in a solid.
    /// Returns the turn of the hull, in radians.
    pub fn step(
        &mut self,
        build: &Build,
        ground: &Ground,
        at: &mut Transform,
        input: DriveInput,
        dt: f32,
        collides: impl Fn(&Transform) -> bool,
    ) -> f32 {
        let (rules, chassis) = (&build.rules, &build.chassis);
        let half_extents = Vec2::from(chassis.half_extents);
        let from = at.translation.xz();
        let yaw = contact::heading(at.rotation);
        let sample =
            |center, heading| contact::sample(chassis, center, heading, |p| (ground.height)(p));
        let contact = sample(from, yaw);
        let grounded = self.grounded && at.translation.y <= contact.height + rules.contact_snap;
        if grounded {
            self.traction(
                build,
                ground,
                from,
                (yaw * FORWARD, contact.up()),
                input,
                dt,
            );
        }
        let turn = if grounded {
            self.steer.tan() * self.speed * dt / chassis.wheelbase
        } else {
            0.0
        };
        let pushing = self.speed != 0.0 || self.slide != Vec2::ZERO;
        // The hull after a step turning it by `turn`, unless a bank too steep to
        // grip, the map's edge, deep water or a solid stops it there.
        let step = |turn: f32| {
            let heading = Quat::from_rotation_y(turn) * yaw;
            let delta = ((heading * FORWARD).xz() * self.speed + self.slide) * dt;
            let to = from + delta;
            let destination = sample(to, heading);
            let climbs_bank = grounded
                && destination.height - contact.height > rules.max_grip_grade * delta.length();
            if !pushing
                || climbs_bank
                || to.abs().max_element() > ground.half_size - half_extents.length()
                || !ground.wades(from, to, rules.ford_depth)
            {
                return None;
            }
            let mut next = *at;
            next.translation.x = to.x;
            next.translation.z = to.y;
            let settled = settle(
                rules,
                &mut next,
                (at, &destination),
                (self.vertical_speed, grounded),
                turn,
                dt,
            );
            (!collides(&next)).then_some((next, destination, settled, turn))
        };
        // A turning hull can swing a corner into a rock (or up a bank) it could
        // still back or pull straight away from: then the step goes without the
        // turn.
        let stepped = step(turn).or_else(|| (turn != 0.0).then(|| step(0.0)).flatten());
        let moved = stepped.is_some();
        let (next, support, (vy, landed), turn) = stepped.unwrap_or_else(|| {
            let mut next = *at;
            let settled = settle(
                rules,
                &mut next,
                (at, &contact),
                (self.vertical_speed, grounded),
                0.0,
                dt,
            );
            (next, contact, settled, 0.0)
        });
        if !moved && pushing {
            self.speed = 0.0;
            self.slide = Vec2::ZERO;
        }
        if grounded && landed {
            let distance = if moved {
                let forward = (next.rotation * FORWARD).xz();
                (next.translation.xz() - from).dot(forward) / forward.length_squared()
            } else if !input.brake {
                self.throttle * rules.blocked_wheel_speed * dt
            } else {
                0.0
            };
            self.roll = (self.roll + distance / chassis.wheel_radius).rem_euclid(TAU);
        }
        self.grounded = landed;
        self.vertical_speed = vy;
        self.suspension = if landed {
            support.suspension(chassis)
        } else {
            [Vec3::ZERO; 4]
        };
        *at = next;
        turn
    }

    /// The pedals and the slope: the controls at this spot, then no climbing a bank the tyres
    /// cannot grip and a slide down it. `forward` and `up` are the hull's heading and its tilted
    /// up.
    fn traction(
        &mut self,
        build: &Build,
        ground: &Ground,
        at: Vec2,
        (forward, up): (Vec3, Vec3),
        input: DriveInput,
        dt: f32,
    ) {
        let rules = &build.rules;
        self.controls(
            rules,
            input,
            (ground.water_depth)(at),
            (ground.road)(at),
            dt,
        );

        let downhill = up.xz();
        if downhill.length() > rules.max_grip_grade * up.y
            && downhill.dot(forward.xz()) * self.speed < 0.0
        {
            self.speed = 0.0;
        }
        // Resolve gravity and available tire friction along the ground plane.
        self.slide = (self.slide + downhill * (rules.gravity * up.y * dt))
            .move_towards(
                Vec2::ZERO,
                rules.max_grip_grade * rules.gravity * up.y * up.y * dt,
            )
            .clamp_length_max(SLIDE_CAP);
    }

    /// The driver's input on the drive train and the steering for `dt` seconds, over water of
    /// `depth` metres and `road` (0 to 1) under the tyres.
    pub fn controls(
        &mut self,
        rules: &DriveRules,
        input: DriveInput,
        depth: f32,
        road: f32,
        dt: f32,
    ) {
        let reversing = input.throttle * self.speed < 0.0;
        let pedal = if input.brake || reversing {
            0.0
        } else {
            input.throttle
        };
        if pedal == 0.0 || pedal * self.throttle < 0.0 {
            self.throttle = 0.0;
        }
        self.throttle += (pedal - self.throttle) * response(THROTTLE_RESPONSE, dt);

        let water = depth.min(rules.ford_depth);
        // Drop to the original speed range in wadable water.
        let wading = (water / WADING_DEPTH).clamp(0.0, 1.0);
        self.road = road.clamp(0.0, 1.0);
        let dry_speed = rules.forward_speed + (rules.road_speed - rules.forward_speed) * self.road;
        let top_speed = if pedal >= 0.0 {
            dry_speed + (rules.low_range_speed - dry_speed) * wading
        } else {
            rules.reverse_speed
        };
        let target = pedal * top_speed * (1.0 - WATER_DRAG * water);
        let acceleration = if input.brake {
            BRAKE
        } else if reversing {
            REVERSAL
        } else if pedal == 0.0 || self.speed.abs() > target.abs() {
            COAST
        } else {
            rules.acceleration * self.throttle.abs()
        };
        let error = target - self.speed;
        let step = if pedal != 0.0 && error.abs() >= SPEED_SNAP {
            error * response(SPEED_RESPONSE, dt)
        } else {
            error
        };
        let limit = acceleration * dt;
        self.speed += step.clamp(-limit, limit);

        let speed = self.speed.abs();
        let fast = (speed / rules.low_range_speed).min(1.0);
        let maximum = if speed <= rules.low_range_speed {
            rules.max_steer + (rules.fast_steer - rules.max_steer) * fast
        } else {
            // Keep a full steering input from increasing the old maximum turn rate.
            (rules.fast_steer.tan() * rules.low_range_speed / speed).atan()
        };
        let target_steer = input.steering * maximum;
        let steer_error = target_steer - self.steer;
        if steer_error.abs() < STEER_SNAP {
            self.steer = target_steer;
        } else {
            self.steer += steer_error * response(STEER_RESPONSE - fast * STEER_RESPONSE_FALL, dt);
        }
    }
}

/// Where a hull ends a sub-step: on the ground at `support` (its height and tilt), or in the
/// air, falling from `from`. Returns the new vertical speed and whether it landed.
fn settle(
    rules: &DriveRules,
    next: &mut Transform,
    (from, support): (&Transform, &Contact),
    (vy, grounded): (f32, bool),
    turn: f32,
    dt: f32,
) -> (f32, bool) {
    let prior_up = from.rotation * Vec3::Y;
    let travel = next.translation.xz() - from.translation.xz();
    let vy = if grounded {
        -prior_up.xz().dot(travel) / (prior_up.y * dt)
    } else {
        vy
    };
    let (fall_y, vy) = freefall(from.translation.y, vy, rules.gravity, dt);
    if fall_y <= support.height + rules.contact_snap {
        next.translation.y = support.height;
        if travel != Vec2::ZERO || from.rotation.dot(support.rotation).abs() < 0.9999999 {
            next.rotation = support.rotation;
        }
        (0.0, true)
    } else {
        next.translation.y = fall_y;
        next.rotation = Quat::from_rotation_y(turn) * from.rotation;
        (vy, false)
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};

    use super::*;

    const BUILD: Build = Build::TEST;
    const RULES: DriveRules = BUILD.rules;
    const WHEELBASE: f32 = BUILD.chassis.wheelbase;

    const FORWARD_INPUT: DriveInput = DriveInput {
        throttle: 1.0,
        steering: 0.0,
        brake: false,
    };

    fn ground<'a>(
        height: &'a dyn Fn(Vec2) -> f32,
        water_depth: &'a dyn Fn(Vec2) -> f32,
        road: &'a dyn Fn(Vec2) -> f32,
    ) -> Ground<'a> {
        Ground {
            height,
            water_depth,
            road,
            half_size: 2000.0,
        }
    }

    fn flat() -> Ground<'static> {
        ground(&|_| 0.0, &|_| 0.0, &|_| 0.0)
    }

    /// A hull at rest on `ground` at (x, z) facing `yaw`.
    fn parked(ground: &Ground, x: f32, z: f32, yaw: f32) -> Transform {
        let support = contact::sample(
            &BUILD.chassis,
            Vec2::new(x, z),
            Quat::from_rotation_y(yaw),
            ground.height,
        );
        Transform::from_xyz(x, support.height, z).with_rotation(support.rotation)
    }

    fn drive(
        wheeled: &mut Wheeled,
        ground: &Ground,
        at: &mut Transform,
        input: DriveInput,
        frames: usize,
        dt: f32,
    ) {
        for _ in 0..frames {
            wheeled.step(&BUILD, ground, at, input, dt, |_| false);
        }
    }

    #[test]
    fn road_boost_preserves_steering_ford_limits_and_reverse_speed() {
        let forward = DriveInput {
            steering: 1.0,
            ..FORWARD_INPUT
        };
        let mut dry = Wheeled::default();
        let mut road = Wheeled::default();
        let mut ford = Wheeled::default();
        for _ in 0..250 {
            dry.controls(&RULES, forward, 0.0, 0.0, 0.02);
            road.controls(&RULES, forward, 0.0, 1.0, 0.02);
            ford.controls(&RULES, forward, 0.32, 1.0, 0.02);
        }
        assert!((15.9..=16.0).contains(&dry.speed));
        assert!((23.9..=24.0).contains(&road.speed));
        assert!((8.0..8.2).contains(&ford.speed));
        assert!((0.99..=1.0).contains(&road.engine_load(&RULES)));
        let turn_rate = road.steer.tan() * road.speed / WHEELBASE;
        assert!((0.85..1.0).contains(&turn_rate));

        let mut reverse = Wheeled::default();
        for _ in 0..150 {
            let input = DriveInput {
                throttle: -1.0,
                ..forward
            };
            reverse.controls(&RULES, input, 0.0, 1.0, 0.02);
        }
        assert!((-4.0..-3.95).contains(&reverse.speed));
    }

    #[test]
    fn a_road_under_the_car_selects_the_faster_forward_speed() {
        let (dirt_ground, paved_ground) = (flat(), ground(&|_| 0.0, &|_| 0.0, &|_| 1.0));
        let mut speeds = [0.0, 0.0];
        for (speed, ground) in speeds.iter_mut().zip([&dirt_ground, &paved_ground]) {
            let mut at = parked(ground, 0.0, 0.0, 0.0);
            let mut wheeled = Wheeled::default();
            drive(&mut wheeled, ground, &mut at, FORWARD_INPUT, 250, 0.02);
            *speed = wheeled.speed;
        }
        assert!((15.9..=16.0).contains(&speeds[0]));
        assert!((23.9..=24.0).contains(&speeds[1]));
    }

    #[test]
    fn throttle_eases_in_and_fast_steering_stays_gentle() {
        let ground = flat();
        let mut at = parked(&ground, 0.0, 0.0, 0.0);
        let mut wheeled = Wheeled::default();
        drive(&mut wheeled, &ground, &mut at, FORWARD_INPUT, 1, 0.02);
        assert!(
            (0.005..0.08).contains(&wheeled.speed),
            "abrupt launch: {}",
            wheeled.speed
        );
        drive(&mut wheeled, &ground, &mut at, FORWARD_INPUT, 105, 0.02);

        assert!(wheeled.speed > 9.0, "throttle never built up");
        let turn = DriveInput {
            steering: 1.0,
            ..FORWARD_INPUT
        };
        drive(&mut wheeled, &ground, &mut at, turn, 1, 0.02);
        assert!(wheeled.steer > 0.0 && wheeled.steer < 0.046);
        drive(&mut wheeled, &ground, &mut at, turn, 20, 0.02);
        assert!(
            (0.17..0.32).contains(&wheeled.steer),
            "steering at speed: {}",
            wheeled.steer
        );
        let steer = wheeled.steer;
        drive(&mut wheeled, &ground, &mut at, FORWARD_INPUT, 1, 0.02);
        assert!((0.7 * steer..steer).contains(&wheeled.steer));

        let mut parked = Wheeled::default();
        let turn_in_place = DriveInput {
            throttle: 0.0,
            ..turn
        };
        for _ in 0..25 {
            parked.controls(&RULES, turn_in_place, 0.0, 0.0, 0.02);
        }
        assert!(parked.steer > 0.44, "lost low-speed steering lock");
    }

    #[test]
    fn switching_direction_stops_before_reversing_and_the_brake_takes_priority() {
        let mut wheeled = Wheeled {
            speed: 5.0,
            throttle: 1.0,
            ..default()
        };
        let reverse = DriveInput {
            throttle: -1.0,
            steering: 0.0,
            brake: false,
        };
        wheeled.controls(&RULES, reverse, 0.0, 0.0, 0.02);
        assert!(wheeled.speed > 4.7);
        let mut stopped = false;
        for _ in 0..54 {
            wheeled.controls(&RULES, reverse, 0.0, 0.0, 0.02);
            stopped |= wheeled.speed == 0.0;
        }
        assert!(stopped && wheeled.speed < -1.0);
        let pre_brake = wheeled.speed;
        let brake = DriveInput {
            brake: true,
            ..reverse
        };
        wheeled.controls(&RULES, brake, 0.0, 0.0, 0.02);
        assert!(wheeled.speed - pre_brake >= 0.35);
        for _ in 0..20 {
            wheeled.controls(&RULES, brake, 0.0, 0.0, 0.02);
        }
        assert_eq!(wheeled.speed, 0.0);
    }

    #[test]
    fn throttle_spins_blocked_wheels_in_either_direction_but_braking_stops_them() {
        let ground = flat();
        let rest = parked(&ground, 0.0, 0.0, 0.0);
        for throttle in [-1.0, 1.0] {
            let mut at = rest;
            let mut wheeled = Wheeled::default();
            for _ in 0..10 {
                let before = wheeled.roll;
                let input = DriveInput {
                    throttle,
                    ..FORWARD_INPUT
                };
                wheeled.step(&BUILD, &ground, &mut at, input, 0.02, |_| true);
                let spin = (wheeled.roll - before + PI).rem_euclid(TAU) - PI;
                assert!(spin * throttle > 0.005);
                assert_eq!(at.translation, rest.translation);
                assert_eq!(wheeled.speed, 0.0);
            }
            let before = wheeled.roll;
            for brake in [true, false] {
                let input = DriveInput {
                    throttle: if brake { throttle } else { 0.0 },
                    steering: 0.0,
                    brake,
                };
                wheeled.step(&BUILD, &ground, &mut at, input, 0.02, |_| true);
                assert_eq!(wheeled.roll, before);
            }
        }
    }

    #[test]
    fn an_unsupported_hull_falls_freely_and_lands_at_the_clearance() {
        let ground = flat();
        let mut at = Transform::from_xyz(0.0, 8.0, 0.0);
        let mut wheeled = Wheeled::default();
        let idle = DriveInput {
            throttle: 0.0,
            ..FORWARD_INPUT
        };
        for _ in 0..10 {
            wheeled.advance(&BUILD, &ground, &mut at, idle, 0.05, |_| false);
        }
        let fallen = 8.0 - at.translation.y;
        assert!(
            (fallen - 0.5 * 9.81 * 0.5_f32.powi(2)).abs() < 0.015,
            "fell {fallen} m"
        );
        for _ in 0..30 {
            wheeled.advance(&BUILD, &ground, &mut at, idle, 0.05, |_| false);
        }
        assert!((at.translation.y - BUILD.chassis.clearance).abs() < 0.005);
    }

    #[test]
    fn throttle_and_brakes_cannot_hold_the_hull_on_a_steep_slope() {
        // A 0.9 grade rising toward +z, the hull facing uphill.
        let rise = |p: Vec2| 0.9 * p.y;
        let ground = ground(&rise, &|_| 0.0, &|_| 0.0);
        let support = contact::sample(&BUILD.chassis, Vec2::ZERO, Quat::IDENTITY, rise);
        assert!(support.up().z.abs() > RULES.max_grip_grade * support.up().y);
        for brake in [false, true] {
            let mut at = parked(&ground, 0.0, 0.0, 0.0);
            let mut wheeled = Wheeled::default();
            let input = DriveInput {
                brake,
                ..FORWARD_INPUT
            };
            drive(&mut wheeled, &ground, &mut at, input, 50, 0.02);
            assert!(at.translation.z < -0.5, "hull clung to the slope at {at:?}");
            assert!(at.translation.y < support.height - 0.5);
        }
    }

    #[test]
    fn a_slope_too_steep_to_grip_is_refused_going_up_and_slid_down() {
        let rise = |p: Vec2| 0.9 * p.y;
        let ground = ground(&rise, &|_| 0.0, &|_| 0.0);
        let mut at = parked(&ground, 0.0, 0.0, 0.0);
        let mut wheeled = Wheeled::default();
        for _ in 0..50 {
            drive(&mut wheeled, &ground, &mut at, FORWARD_INPUT, 1, 0.02);
            assert!(at.translation.z <= 1e-4, "climbed to {at:?}");
        }
        // With the brake on, the slide still takes it down.
        let braking = DriveInput {
            brake: true,
            ..FORWARD_INPUT
        };
        let before = at.translation;
        drive(&mut wheeled, &ground, &mut at, braking, 25, 0.02);
        assert!(at.translation.z < before.z && at.translation.y < before.y);
    }

    #[test]
    fn coasting_slows_the_car_at_the_coast_rate() {
        let mut wheeled = Wheeled {
            speed: 10.0,
            ..default()
        };
        let idle = DriveInput {
            throttle: 0.0,
            ..FORWARD_INPUT
        };
        wheeled.controls(&RULES, idle, 0.0, 0.0, 0.02);
        assert!((wheeled.speed - (10.0 - 3.5 * 0.02)).abs() < 1e-5);
    }

    #[test]
    fn a_long_slide_is_capped() {
        let rise = |p: Vec2| 0.9 * p.y;
        let ground = ground(&rise, &|_| 0.0, &|_| 0.0);
        let mut at = parked(&ground, 0.0, 0.0, 0.0);
        let mut wheeled = Wheeled::default();
        let braking = DriveInput {
            brake: true,
            ..FORWARD_INPUT
        };
        for _ in 0..600 {
            wheeled.advance(&BUILD, &ground, &mut at, braking, 0.02, |_| false);
            assert!(wheeled.slide.length() <= 12.0 + 1e-4);
        }
        assert!(wheeled.slide.length() > 12.0 - 1e-2, "{}", wheeled.slide);
    }

    #[test]
    fn a_ford_slows_the_hull_and_a_pool_beyond_the_limit_stops_it() {
        // A ford: 0.32 m of water everywhere, within the 0.6 m limit.
        let shallow = ground(&|_| 0.0, &|_| 0.32, &|_| 0.0);
        let mut at = parked(&shallow, 0.0, 0.0, 0.0);
        let mut wheeled = Wheeled::default();
        drive(&mut wheeled, &shallow, &mut at, FORWARD_INPUT, 250, 0.02);
        assert!((8.0..8.2).contains(&wheeled.speed), "{}", wheeled.speed);

        // A pool from z = 30 that is deeper than the limit.
        let pool = |p: Vec2| if p.y >= 30.0 { 0.9 } else { 0.0 };
        let deep = ground(&|_| 0.0, &pool, &|_| 0.0);
        let mut at = parked(&deep, 0.0, 0.0, 0.0);
        let mut wheeled = Wheeled::default();
        drive(&mut wheeled, &deep, &mut at, FORWARD_INPUT, 500, 0.02);
        assert!(at.translation.z < 30.0 && at.translation.z > 29.0);
        assert_eq!(wheeled.speed, 0.0);
    }

    #[test]
    fn the_map_edge_stops_the_hull_by_its_half_diagonal() {
        let edge = Ground {
            half_size: 100.0,
            ..flat()
        };
        let limit = 100.0 - Vec2::from(BUILD.chassis.half_extents).length();
        let east = FRAC_PI_2;

        let mut at = parked(&edge, limit - 1e-4, 0.0, east);
        let start = at.translation;
        let mut wheeled = Wheeled::default();
        drive(&mut wheeled, &edge, &mut at, FORWARD_INPUT, 20, 0.02);
        assert_eq!(at.translation.xz(), start.xz());
        assert_eq!(wheeled.speed, 0.0);

        let mut at = parked(&edge, limit - 5.0, 0.0, east);
        let mut wheeled = Wheeled::default();
        drive(&mut wheeled, &edge, &mut at, FORWARD_INPUT, 100, 0.02);
        assert!(at.translation.x > limit - 5.0 + 1.0);
        assert!(at.translation.x <= limit);
    }

    #[test]
    fn a_turn_that_would_hit_is_retried_straight() {
        let ground = flat();
        let mut at = parked(&ground, 0.0, 0.0, 0.0);
        let start_forward = contact::heading(at.rotation) * FORWARD;
        let mut wheeled = Wheeled {
            speed: 8.0,
            throttle: 1.0,
            steer: 0.3,
            ..default()
        };
        let turns = |next: &Transform| {
            (contact::heading(next.rotation) * FORWARD - start_forward).length() > 1e-4
        };
        let turn = wheeled.step(&BUILD, &ground, &mut at, FORWARD_INPUT, 0.02, turns);
        assert_eq!(turn, 0.0);
        assert!(at.translation.z > 0.1, "the hull did not advance");
        assert!(!turns(&at));
    }

    #[test]
    fn park_stops_the_throttle_the_speed_and_the_steer_but_not_the_roll() {
        let ground = flat();
        let mut at = parked(&ground, 0.0, 0.0, 0.0);
        let mut wheeled = Wheeled::default();
        let input = DriveInput {
            steering: 1.0,
            ..FORWARD_INPUT
        };
        drive(&mut wheeled, &ground, &mut at, input, 100, 0.02);
        assert!(wheeled.speed > 0.0 && wheeled.throttle > 0.0 && wheeled.steer != 0.0);
        wheeled.slide = Vec2::new(1.0, 2.0);
        let kept = wheeled.clone();
        wheeled.park();
        assert_eq!(
            (wheeled.speed, wheeled.throttle, wheeled.steer),
            (0.0, 0.0, 0.0)
        );
        assert_eq!(wheeled.roll, kept.roll);
        assert_ne!(wheeled.roll, 0.0);
        assert_eq!(wheeled.slide, kept.slide);
        assert_eq!(wheeled.suspension, kept.suspension);
    }

    #[test]
    fn engine_load_is_the_speed_over_its_range() {
        let at = |speed, road| Wheeled {
            speed,
            road,
            ..default()
        };
        assert_eq!(at(8.0, 0.0).engine_load(&RULES), 0.5);
        assert_eq!(at(12.0, 1.0).engine_load(&RULES), 0.5);
        assert_eq!(at(-5.0, 0.0).engine_load(&RULES), 0.5);
        assert_eq!(at(100.0, 0.0).engine_load(&RULES), 1.0);
        assert_eq!(at(-100.0, 1.0).engine_load(&RULES), 1.0);
    }

    #[test]
    fn under_way_is_faster_than_a_speed_either_way() {
        let at = |speed| Wheeled { speed, ..default() };
        assert!(at(2.0).under_way(1.0) && at(-2.0).under_way(1.0));
        assert!(!at(0.5).under_way(1.0) && !at(-1.0).under_way(1.0));
    }

    #[test]
    fn wades_is_true_into_shallow_or_out_of_deep() {
        // The water's depth is the x of the point.
        let depth = ground(&|_| 0.0, &|p| p.x, &|_| 0.0);
        let wades = |from: f32, to: f32| depth.wades(Vec2::new(from, 0.0), Vec2::new(to, 0.0), 0.6);
        assert!(wades(0.0, 0.5));
        assert!(!wades(0.0, 0.9));
        assert!(wades(0.9, 0.8));
        assert!(!wades(0.5, 0.9));
    }

    #[test]
    fn advance_runs_the_same_steps_as_a_hand_rolled_loop() {
        let ground = flat();
        let input = DriveInput {
            steering: 0.5,
            ..FORWARD_INPUT
        };
        for dt in [1.0 / 60.0, 0.05, 0.1] {
            for speed in [0.0, 5.0, 24.0] {
                let start = Wheeled {
                    speed,
                    throttle: 1.0,
                    ..default()
                };
                let pose = parked(&ground, 3.0, -2.0, 0.4);

                let (mut by_advance, mut advanced) = (start.clone(), pose);
                let turned =
                    by_advance.advance(&BUILD, &ground, &mut advanced, input, dt, |_| false);

                let (mut by_hand, mut walked) = (start.clone(), pose);
                let predicted = speed.abs() + 0.0 + (6.0 + 9.81) * dt;
                let steps = (dt * (1.0_f32 / 0.025).max(predicted / 0.25)).ceil() as u32;
                let mut total = 0.0;
                for _ in 0..steps {
                    total += by_hand.step(
                        &BUILD,
                        &ground,
                        &mut walked,
                        input,
                        dt / steps as f32,
                        |_| false,
                    );
                }

                assert_eq!(by_advance, by_hand, "dt {dt}, speed {speed}");
                assert_eq!(advanced, walked, "dt {dt}, speed {speed}");
                assert_eq!(turned.to_bits(), total.to_bits(), "dt {dt}, speed {speed}");
                assert_ne!(advanced, pose);
            }
        }
    }
}
