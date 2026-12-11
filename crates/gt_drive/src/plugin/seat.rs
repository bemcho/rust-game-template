//! A seat: the footprint of a vehicle you can climb into, who may reach it, and where its rider
//! steps out.
//!
//! The maths gives the same bits for the same inputs: keep each expression and its order.

use bevy::prelude::*;

use super::contact;
use super::wheeled::{FORWARD, Ground};

/// How far from the footprint a rider may stand and still reach in, in metres.
pub(crate) const ENTRY_REACH: f32 = 1.65;
/// How far below the hull's origin, or above its roof, a rider may stand and still reach in, in
/// metres.
pub(crate) const ENTRY_DROP: f32 = 1.2;
pub(crate) const ROOF_REACH: f32 = 0.6;
/// How far beside a seat a rider is put, in metres.
pub(crate) const STEP_OUT: f32 = 2.0;
/// How far up or down from the hull a door spot may be and still be stepped onto, in metres.
const EASY_STEP: f32 = 1.2;
/// How far outside the hull the door spot lies, in metres.
const DOOR_REACH: f32 = 0.9;
/// The deepest water a door spot may stand in, in metres.
const DOOR_WATER: f32 = 0.75;

/// A vehicle you can climb into: its footprint, which the rider reaches for the door and steps
/// out beside, and whether it stands still for them to get in.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Seat {
    /// Half the footprint (x across, z along), in metres.
    pub half_extents: Vec2,
    /// The hull's height over its origin.
    pub height: f32,
    pub open: bool,
}

impl Seat {
    /// An open seat.
    pub const fn new(half_extents: Vec2, height: f32) -> Self {
        Self {
            half_extents,
            height,
            open: true,
        }
    }

    /// The hull's half size: its footprint's half extents and half its height.
    pub fn half_hull(&self) -> Vec3 {
        Vec3::new(self.half_extents.x, self.height / 2.0, self.half_extents.y)
    }

    /// How far `point` is from the footprint posed at `at`: infinitely far when it lies well
    /// below the hull or above its roof. Standing on the roof counts as beside it, so a rider
    /// who bailed out onto the roof can climb back in.
    pub fn distance(&self, at: &Transform, point: Vec3) -> f32 {
        let offset = at.rotation.inverse() * (point - at.translation);
        if offset.y <= -ENTRY_DROP || offset.y >= self.height + ROOF_REACH {
            return f32::INFINITY;
        }
        (offset.xz().abs() - self.half_extents)
            .max(Vec2::ZERO)
            .length()
    }

    /// Whether a rider at `point`, `grounded` or not, may get in: the seat is open and they
    /// stand on the ground within reach.
    pub fn can_enter(&self, grounded: bool, at: &Transform, point: Vec3) -> bool {
        self.open && grounded && self.distance(at, point) <= ENTRY_REACH
    }

    /// A spot a stride out from its left side, on the ground plane.
    pub fn beside(&self, at: &Transform) -> Vec3 {
        at.translation + at.rotation * Vec3::X * (self.half_extents.x + STEP_OUT)
    }
}

/// Where the rider steps out: the first door spot (left, right, back, front) within an easy step
/// of the hull's height; on a bank too steep for any, the `roof`, where they can climb back in
/// from; with the roof blocked too, the clear door spot nearest the hull's height, so a stuck
/// car never traps its driver. A spot lies on the map (`edge_margin` inside its edge), out of
/// deep water and clear of solids (`clear`, asked for the spot and for a body of `body_radius`
/// out from it).
pub fn exit_position(
    at: &Transform,
    half_extents: Vec2,
    ground: &Ground,
    edge_margin: f32,
    body_radius: f32,
    roof: Option<Vec3>,
    clear: impl Fn(Vec3) -> bool,
) -> Option<Vec3> {
    let rise = |exit: &&Vec3| (exit.y - at.translation.y).abs();
    let spots: Vec<Vec3> =
        door_spots(at, half_extents, ground, (edge_margin, body_radius), &clear).collect();
    spots
        .iter()
        .find(|exit| rise(exit) <= EASY_STEP)
        .copied()
        .or_else(|| roof.filter(|&roof| clear(roof)))
        .or_else(|| {
            spots
                .iter()
                .min_by(|a, b| rise(a).total_cmp(&rise(b)))
                .copied()
        })
}

/// The spots beside each door, in order, that lie on the map, out of deep water and clear of
/// solids, at any height.
fn door_spots<'a>(
    at: &'a Transform,
    half_extents: Vec2,
    ground: &'a Ground<'a>,
    (edge_margin, body_radius): (f32, f32),
    clear: impl Fn(Vec3) -> bool + 'a,
) -> impl Iterator<Item = Vec3> + 'a {
    let (side, end) = (half_extents.x, half_extents.y);
    let heading = contact::heading(at.rotation);
    [
        Vec3::X * side,
        Vec3::NEG_X * side,
        -FORWARD * end,
        FORWARD * end,
    ]
    .into_iter()
    .filter_map(move |edge| {
        let sample = |reach: f32| {
            let mut point = at.translation + heading * (edge + edge.normalize() * reach);
            point.y = (ground.height)(point.xz());
            point
        };
        let exit = sample(DOOR_REACH);
        (exit.xz().abs().max_element() < ground.half_size - edge_margin
            && (ground.water_depth)(exit.xz()) <= DOOR_WATER
            && clear(sample(body_radius))
            && clear(exit))
        .then_some(exit)
    })
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    const HALF: Vec2 = Vec2::new(1.47, 2.6);
    const SEAT: Seat = Seat::new(HALF, 2.44);

    fn ground<'a>(
        height: &'a dyn Fn(Vec2) -> f32,
        water_depth: &'a dyn Fn(Vec2) -> f32,
    ) -> Ground<'a> {
        Ground {
            height,
            water_depth,
            road: &|_| 0.0,
            half_size: 2000.0,
        }
    }

    fn exit(
        at: &Transform,
        ground: &Ground,
        roof: Option<Vec3>,
        clear: impl Fn(Vec3) -> bool,
    ) -> Option<Vec3> {
        exit_position(at, HALF, ground, 5.0, 0.5, roof, clear)
    }

    #[test]
    fn a_rider_on_the_roof_can_get_in() {
        let at = Transform::from_xyz(3.0, 1.0, -2.0).with_rotation(Quat::from_rotation_y(0.7));
        let roof = at.translation + Vec3::Y * SEAT.height;
        assert!(SEAT.distance(&at, roof) <= ENTRY_REACH);
        assert_eq!(
            SEAT.distance(&at, roof + Vec3::Y * 1.0),
            f32::INFINITY,
            "not from a ledge well above the roof"
        );
    }

    #[test]
    fn a_seat_reaches_the_door_from_the_side_but_not_from_far_below_or_above() {
        let at = Transform::default();
        assert_eq!(SEAT.distance(&at, Vec3::ZERO), 0.0);
        assert_eq!(SEAT.distance(&at, Vec3::new(1.0, 1.0, -2.0)), 0.0);
        assert!((SEAT.distance(&at, Vec3::new(HALF.x + 1.0, 0.0, 0.0)) - 1.0).abs() < 1e-6);
        let below = Vec3::new(0.0, -ENTRY_DROP, 0.0);
        assert_eq!(SEAT.distance(&at, below), f32::INFINITY);
        assert!(SEAT.distance(&at, below + Vec3::Y * 0.01).is_finite());
        let above = Vec3::new(0.0, SEAT.height + ROOF_REACH, 0.0);
        assert_eq!(SEAT.distance(&at, above), f32::INFINITY);
        assert!(SEAT.distance(&at, above - Vec3::Y * 0.01).is_finite());
    }

    #[test]
    fn can_enter_needs_an_open_seat_a_grounded_rider_and_the_reach() {
        let at = Transform::default();
        let near = Vec3::new(HALF.x + 1.0, 0.0, 0.0);
        let far = Vec3::new(HALF.x + 1.7, 0.0, 0.0);
        assert!(SEAT.can_enter(true, &at, near));
        assert!(!SEAT.can_enter(false, &at, near));
        assert!(!SEAT.can_enter(true, &at, far));
        let shut = Seat {
            open: false,
            ..SEAT
        };
        assert!(!shut.can_enter(true, &at, near));
    }

    #[test]
    fn beside_is_a_stride_out_from_the_left_side() {
        let at = Transform::from_xyz(1.0, 2.0, 3.0);
        assert_eq!(
            SEAT.beside(&at),
            Vec3::new(1.0 + HALF.x + STEP_OUT, 2.0, 3.0)
        );
        let turned = at.with_rotation(Quat::from_rotation_y(FRAC_PI_2));
        let spot = SEAT.beside(&turned);
        assert!((spot - Vec3::new(1.0, 2.0, 3.0 - (HALF.x + STEP_OUT))).length() < 1e-5);
    }

    #[test]
    fn half_hull_is_the_footprint_and_half_the_height() {
        assert_eq!(SEAT.half_hull(), Vec3::new(1.47, 1.22, 2.6));
    }

    #[test]
    fn a_blocked_driver_side_exits_on_the_other_side() {
        let flat = ground(&|_| 0.0, &|_| 0.0);
        let at = Transform::from_xyz(40.0, 0.0, -20.0);
        let spot = exit(&at, &flat, None, |point| point.x < at.translation.x);
        assert!(spot.is_some_and(|point| point.x < at.translation.x - HALF.x));
        assert!(exit(&at, &flat, None, |_| false).is_none());
    }

    #[test]
    fn exit_prefers_the_first_door_spot_within_an_easy_step() {
        let at = Transform::default();
        let flat = ground(&|_| 0.0, &|_| 0.0);
        let left = exit(&at, &flat, None, |_| true).expect("a spot");
        assert!((left - Vec3::new(HALF.x + 0.9, 0.0, 0.0)).length() < 1e-5);
        let right = exit(&at, &flat, None, |point| point.x < 0.0).expect("a spot");
        assert!((right - Vec3::new(-HALF.x - 0.9, 0.0, 0.0)).length() < 1e-5);
        // A 3 m step up on the left only.
        let step = |p: Vec2| if p.x > 0.0 { 3.0 } else { 0.0 };
        let stepped = ground(&step, &|_| 0.0);
        let other = exit(&at, &stepped, None, |_| true).expect("a spot");
        assert_eq!(other.x, -HALF.x - 0.9);
    }

    #[test]
    fn exit_falls_back_to_the_roof_then_to_the_least_rise() {
        let at = Transform::default();
        // Every spot is out of an easy step: left 2 m up, right 2 m down, back 1.5 m up and
        // front 3 m down.
        let hills = |p: Vec2| match (p.x, p.y) {
            (x, _) if x > 1.0 => 2.0,
            (x, _) if x < -1.0 => -2.0,
            (_, z) if z < 0.0 => 1.5,
            _ => -3.0,
        };
        let steep = ground(&hills, &|_| 0.0);
        let roof = Vec3::new(0.0, 1.4, 0.0);
        assert_eq!(exit(&at, &steep, Some(roof), |_| true), Some(roof));
        let spot = exit(&at, &steep, Some(roof), |point| point != roof).expect("a spot");
        assert_eq!(spot.y, 1.5, "the back spot rises least");
        assert!(exit(&at, &steep, Some(roof), |_| false).is_none());
    }

    #[test]
    fn exit_refuses_deep_water_and_the_map_edge() {
        let at = Transform::default();
        let deep = |p: Vec2| if p.x > 1.0 { 1.0 } else { 0.0 };
        let wet = ground(&|_| 0.0, &deep);
        let spot = exit(&at, &wet, None, |_| true).expect("a spot");
        assert!(spot.x < 0.0, "not the left spot, in deep water");

        let mut edge = ground(&|_| 0.0, &|_| 0.0);
        edge.half_size = 100.0;
        // The margin is 5 m: the map ends for the hull at 95 m, and 1 m inside it the left
        // spot, 2.4 m farther, lies beyond.
        let at = Transform::from_xyz(94.0, 0.0, 0.0);
        let spot = exit(&at, &edge, None, |_| true).expect("a spot");
        assert!(spot.x < at.translation.x);
    }
}
