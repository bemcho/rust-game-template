//! The autopilot: steers toward the next waypoint, easing off for sharp turns, slowing for the
//! route's bends and braking in time to stop at the target.
//!
//! It reads one leg of an order as numbers, so it works with any order follower: the game asks
//! its order for the direction first (an order may end there), then fills the [`Leg`].
//!
//! The maths gives the same bits for the same inputs: keep each expression and its order.

use bevy::prelude::*;

use super::contact;
use super::wheeled::{DriveInput, FORWARD};
use crate::rules::AutopilotRules;

/// A turn toward the waypoint wider than this, in radians, is a sharp corner.
const SHARP_CORNER: f32 = 1.2;
/// The share of the throttle a sharp corner leaves.
const CORNER_THROTTLE: f32 = 0.45;
/// Steering per radian of the angle to the waypoint, before it is clamped to full lock.
const STEERING_GAIN: f32 = 2.2;
/// The distance from the target, in metres, under which the throttle eases off toward its floor.
const THROTTLE_RAMP: f32 = 25.0;
/// The least throttle before a sharp corner takes its share.
const THROTTLE_FLOOR: f32 = 0.3;

/// What an order says this frame: the direction to the next waypoint, whether the car is
/// reversing away from an obstacle, the distance left and the waypoints still ahead (x, z).
#[derive(Clone, Copy, Debug)]
pub struct Leg<'a> {
    /// The direction to the next waypoint on (x, z), a unit vector.
    pub toward: Vec2,
    pub backing_off: bool,
    /// The distance left to the target, in metres.
    pub remaining: f32,
    pub path: &'a [[f32; 2]],
}

/// Steers along `leg`, easing off for sharp turns, slowing to `bend_speed` for the route's bends
/// and braking in time to stop at the target. While `backing_off` it reverses away from the
/// obstacle, swinging the nose toward the new leg, and reads neither `remaining` nor `path`.
pub fn autopilot(
    rules: &AutopilotRules,
    at: &Transform,
    speed: f32,
    bend_speed: f32,
    leg: Leg,
) -> DriveInput {
    let position = at.translation.xz();
    let toward = leg.toward;
    let forward = (contact::heading(at.rotation) * FORWARD)
        .xz()
        .normalize_or_zero();
    let angle = (forward.y * toward.x - forward.x * toward.y).atan2(forward.dot(toward));
    if leg.backing_off {
        // Reversing turns the hull the other way for the same wheel angle.
        return DriveInput {
            throttle: -rules.reverse,
            steering: (-angle * STEERING_GAIN).clamp(-1.0, 1.0),
            brake: false,
        };
    }
    let remaining = leg.remaining;
    let stopping = speed * speed / (2.0 * rules.braking);
    let bend = bend_limit(rules, position, leg.path, bend_speed);
    let brake = remaining < stopping + 1.0 || speed.abs() > bend;
    let corner = if angle.abs() > SHARP_CORNER {
        CORNER_THROTTLE
    } else {
        1.0
    };
    DriveInput {
        throttle: if brake {
            0.0
        } else {
            (remaining / THROTTLE_RAMP).clamp(THROTTLE_FLOOR, 1.0) * corner
        },
        steering: (angle * STEERING_GAIN).clamp(-1.0, 1.0),
        brake,
    }
}

/// The fastest a vehicle at `at` may go along `path` (world x, z) and still slow, at
/// `rules.braking`, to `bend_speed` by each bend ahead.
pub fn bend_limit(rules: &AutopilotRules, at: Vec2, path: &[[f32; 2]], bend_speed: f32) -> f32 {
    // How far along the route each waypoint lies, and how sharply it turns.
    let mut turns = Vec::with_capacity(path.len());
    let (mut along, mut previous) = (0.0, at);
    for (i, corner) in path.iter().copied().map(Vec2::from).enumerate() {
        along += previous.distance(corner);
        if let Some(next) = path.get(i + 1).copied().map(Vec2::from) {
            let (into, out) = (
                (corner - previous).normalize_or_zero(),
                (next - corner).normalize_or_zero(),
            );
            turns.push((along, into.perp_dot(out).atan2(into.dot(out)).abs()));
        }
        previous = corner;
    }
    let mut limit = f32::INFINITY;
    for (i, &(start, _)) in turns.iter().enumerate() {
        let turn: f32 = turns[i..]
            .iter()
            .take_while(|(along, _)| along - start < rules.bend_span)
            .map(|(_, turn)| turn)
            .sum();
        if turn > rules.bend_turn {
            let room = (start - rules.bend_lead).max(0.0);
            limit = limit.min((bend_speed * bend_speed + 2.0 * rules.braking * room).sqrt());
        }
    }
    limit
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    const RULES: AutopilotRules = AutopilotRules::STOCK;

    /// A hull at the origin facing +Z.
    fn facing_north() -> Transform {
        Transform::default()
    }

    /// A leg a long way off, straight on, with nothing to slow for.
    fn open_leg(toward: Vec2) -> Leg<'static> {
        Leg {
            toward,
            backing_off: false,
            remaining: 200.0,
            path: &[],
        }
    }

    /// A route straight ahead for 20 m and then `turns` corners of `turn` radians each, `spacing`
    /// metres apart.
    fn wiggle(turns: usize, turn: f32, spacing: f32) -> Vec<[f32; 2]> {
        let mut points = vec![[0.0, 20.0]];
        let mut heading = 0.0_f32;
        for _ in 0..turns {
            heading += turn;
            let last = points[points.len() - 1];
            points.push([
                last[0] + spacing * heading.sin(),
                last[1] + spacing * heading.cos(),
            ]);
        }
        points
    }

    #[test]
    fn steers_toward_the_waypoint_with_the_angle_times_the_gain() {
        let at = facing_north();
        let steering = |toward| autopilot(&RULES, &at, 0.0, 8.0, open_leg(toward)).steering;
        // A right angle is past full lock: clamped.
        assert_eq!(steering(Vec2::X), 1.0);
        assert_eq!(steering(Vec2::NEG_X), -1.0);
        assert_eq!(steering(Vec2::Y), 0.0);
        let off = Vec2::new(0.2_f32.sin(), 0.2_f32.cos());
        assert!((steering(off) - 0.2 * 2.2).abs() < 1e-5);
    }

    #[test]
    fn backing_off_reverses_with_the_opposite_lock() {
        let at = facing_north();
        let leg = Leg {
            toward: Vec2::X,
            backing_off: true,
            remaining: f32::NAN,
            path: &[],
        };
        let input = autopilot(&RULES, &at, 3.0, 8.0, leg);
        assert_eq!(input.throttle, -RULES.reverse);
        assert!(!input.brake);
        assert_eq!(input.steering, (-FRAC_PI_2 * 2.2).clamp(-1.0, 1.0));
        assert_eq!(input.steering, -1.0);
        let small = Vec2::new(0.2_f32.sin(), 0.2_f32.cos());
        let input = autopilot(
            &RULES,
            &at,
            3.0,
            8.0,
            Leg {
                toward: small,
                ..leg
            },
        );
        assert!((input.steering + 0.2 * 2.2).abs() < 1e-5);
    }

    #[test]
    fn brakes_in_time_to_stop_at_the_target() {
        let at = facing_north();
        let leg = |remaining| Leg {
            remaining,
            ..open_leg(Vec2::Y)
        };
        // 16 m/s at 8 m/s² takes 16 m to stop, and a metre of margin.
        let near = autopilot(&RULES, &at, 16.0, 8.0, leg(15.0));
        assert!(near.brake);
        assert_eq!(near.throttle, 0.0);
        let edge = autopilot(&RULES, &at, 16.0, 8.0, leg(17.1));
        assert!(!edge.brake);
        let far = autopilot(&RULES, &at, 16.0, 8.0, leg(200.0));
        assert!(!far.brake);
        assert_eq!(far.throttle, (200.0_f32 / 25.0).clamp(0.3, 1.0));
        assert_eq!(far.throttle, 1.0);
        let close = autopilot(&RULES, &at, 0.0, 8.0, leg(2.0));
        assert_eq!(close.throttle, 0.3);
    }

    #[test]
    fn eases_the_throttle_in_a_sharp_corner() {
        let at = facing_north();
        let toward = |angle: f32| Vec2::new(angle.sin(), angle.cos());
        let sharp = autopilot(&RULES, &at, 0.0, 8.0, open_leg(toward(1.5)));
        assert_eq!(sharp.throttle, 0.45);
        let gentle = autopilot(&RULES, &at, 0.0, 8.0, open_leg(toward(1.0)));
        assert_eq!(gentle.throttle, 1.0);
    }

    #[test]
    fn brakes_above_the_bend_limit() {
        let at = facing_north();
        let path = [[0.0, 40.0], [40.0, 40.0]];
        let leg = Leg {
            path: &path,
            ..open_leg(Vec2::Y)
        };
        // The limit 40 m from a right angle is 25 m/s: 30 m/s is over it, 20 m/s under.
        assert!(autopilot(&RULES, &at, 30.0, 8.0, leg).brake);
        assert!(!autopilot(&RULES, &at, 20.0, 8.0, leg).brake);
    }

    #[test]
    fn a_straight_path_has_no_bend_limit() {
        let path = [[0.0, 10.0], [0.0, 20.0]];
        assert_eq!(bend_limit(&RULES, Vec2::ZERO, &path, 8.0), f32::INFINITY);
    }

    #[test]
    fn a_right_angle_ahead_limits_the_speed_by_the_braking_distance() {
        let path = [[0.0, 40.0], [40.0, 40.0]];
        let limit = bend_limit(&RULES, Vec2::ZERO, &path, 8.0);
        let expected = (64.0_f32 + 2.0 * 8.0 * (40.0 - 5.0)).sqrt();
        assert!(
            (limit - expected).abs() < 1e-4,
            "{limit} against {expected}"
        );

        // Two 0.2 rad turns 5 m apart are within the span and add up past the threshold; one
        // alone does not.
        let one = wiggle(1, 0.2, 5.0);
        assert_eq!(bend_limit(&RULES, Vec2::ZERO, &one, 8.0), f32::INFINITY);
        let two = wiggle(2, 0.2, 5.0);
        let limit = bend_limit(&RULES, Vec2::ZERO, &two, 8.0);
        let expected = (64.0_f32 + 2.0 * 8.0 * (20.0 - 5.0)).sqrt();
        assert!(
            (limit - expected).abs() < 1e-4,
            "{limit} against {expected}"
        );
    }

    #[test]
    fn small_turns_that_do_not_add_up_are_no_bend() {
        // Five 3 degree turns within 8 m make 15 degrees; five 5 degree turns make 25.
        let gentle = wiggle(5, 3.0_f32.to_radians(), 1.5);
        assert_eq!(bend_limit(&RULES, Vec2::ZERO, &gentle, 8.0), f32::INFINITY);
        let sharper = wiggle(5, 5.0_f32.to_radians(), 1.5);
        assert!(bend_limit(&RULES, Vec2::ZERO, &sharper, 8.0).is_finite());
    }

    #[test]
    fn an_empty_or_one_point_path_has_no_bend_limit() {
        assert_eq!(bend_limit(&RULES, Vec2::ZERO, &[], 8.0), f32::INFINITY);
        assert_eq!(
            bend_limit(&RULES, Vec2::ZERO, &[[3.0, 4.0]], 8.0),
            f32::INFINITY
        );
    }
}
