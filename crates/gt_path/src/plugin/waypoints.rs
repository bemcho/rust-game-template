//! The waypoint order as a component, with its surface in `Vec2`.

use bevy::prelude::*;

use crate::waypoints::Waypoints;
use crate::{Turning, WaypointRules};

/// One mover's waypoint order: the path still ahead, target last, and the stops along it
/// (each `give` or `append` adds its last point as a stop). The game's motor asks `steer`
/// each frame and reports with `track_progress`; the game plans a leg again when
/// `wants_replan` says so, and hands the new leg to `replace_leg`. Positions are world
/// (x, z). No system of this crate reads or writes it.
#[derive(Component, Clone, Debug, Default)]
pub struct WaypointOrder(Waypoints);

impl WaypointOrder {
    /// An idle order with its own rules (`default()` has the default ones).
    pub fn new(rules: WaypointRules) -> Self {
        Self(Waypoints::new(rules))
    }

    /// The rules, which `give` and `cancel` keep.
    pub fn rules(&self) -> WaypointRules {
        self.0.rules()
    }

    /// Replaces the order with the path `waypoints`, walked from `from`. The mover runs when
    /// `run` or the path is longer than `run_distance`. `arrival` is how near the target the
    /// mover stops.
    pub fn give(&mut self, waypoints: Vec<Vec2>, from: Vec2, run: bool, arrival: f32) {
        self.0
            .give(arrays(waypoints), from.to_array(), run, arrival);
    }

    /// Holds the mover in place until `release`; there is nothing to hold without waypoints.
    pub fn hold(&mut self) {
        self.0.hold();
    }

    /// Lets a held order set off.
    pub fn release(&mut self) {
        self.0.release();
    }

    /// Whether the order waits for `release`.
    pub fn is_held(&self) -> bool {
        self.0.is_held()
    }

    /// The next stop, when its leg should be planned again from where the mover stands:
    /// after a stop is reached or a stall. A game whose solids stream in near the mover
    /// planned a far leg without them.
    pub fn wants_replan(&self) -> Option<Vec2> {
        self.0.wants_replan().map(Vec2::from)
    }

    /// Swaps the path to the next stop for `leg`, which ends at that stop (or the nearest
    /// free spot to it). An empty `leg` keeps the path and ends the request.
    pub fn replace_leg(&mut self, leg: Vec<Vec2>) {
        self.0.replace_leg(arrays(leg));
    }

    /// Adds a leg after the current target; the whole trip, measured from `from`, decides
    /// whether the mover runs.
    pub fn append(&mut self, leg: Vec<Vec2>, from: Vec2) {
        self.0.append(arrays(leg), from.to_array());
    }

    /// Distance still to travel from `at` along the remaining waypoints.
    pub fn remaining(&self, at: Vec2) -> f32 {
        self.0.remaining(at.to_array())
    }

    /// Whether any path is still ahead.
    pub fn has_waypoints(&self) -> bool {
        !self.0.waypoints().is_empty()
    }

    /// The path still ahead, target last.
    pub fn waypoints(&self) -> impl ExactSizeIterator<Item = Vec2> + Clone + '_ {
        self.0.waypoints().iter().copied().map(Vec2::from)
    }

    /// The same path borrowed as (x, z) arrays, for code that needs a slice every frame
    /// without collecting `waypoints`.
    pub fn waypoint_slice(&self) -> &[[f32; 2]] {
        self.0.waypoints()
    }

    /// The stops still ahead: the last point of each `give` and `append`.
    pub fn stops(&self) -> impl ExactSizeIterator<Item = Vec2> + Clone + '_ {
        self.0.stops().iter().copied().map(Vec2::from)
    }

    /// The last waypoint.
    pub fn target(&self) -> Option<Vec2> {
        self.0.target().map(Vec2::from)
    }

    /// Drops the order, keeping its rules.
    pub fn cancel(&mut self) {
        self.0.cancel();
    }

    /// Ground direction from `at` toward the next waypoint, or `None` once arrived, idle or
    /// held. Arriving clears the order. A mover reversing away from what blocked it passes
    /// no waypoint, and gets a zero direction while it is exactly on one.
    pub fn steer(&mut self, at: Vec2) -> Option<Vec2> {
        self.0.steer(at.to_array()).map(Vec2::from)
    }

    /// Whether the mover has a path ahead and should run it.
    pub fn runs(&self) -> bool {
        self.0.runs()
    }

    /// Whether the mover is backing away from an obstacle before the new leg. A motor that
    /// reverses does so meanwhile; one that turns on the spot just follows `steer`.
    pub fn backing_off(&self) -> bool {
        self.0.backing_off()
    }

    /// Reports a frame of `dt` seconds: the mover at `at` meant to travel `intended` metres
    /// and `moved` that far. One that keeps pushing against an obstacle backs away and asks
    /// for its leg again, and the order is dropped once the attempts have spent
    /// `backoff_budget`.
    pub fn track_progress(
        &mut self,
        at: Vec2,
        moved: f32,
        intended: f32,
        dt: f32,
        turning: Turning,
    ) {
        self.0
            .track_progress(at.to_array(), moved, intended, dt, turning);
    }
}

fn arrays(points: Vec<Vec2>) -> Vec<[f32; 2]> {
    points.into_iter().map(|point| point.to_array()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALKER_ARRIVAL: f32 = 0.35;
    const VEHICLE_ARRIVAL: f32 = 3.0;

    #[test]
    fn orders_walk_short_run_long_and_stop_on_arrival_or_when_blocked() {
        let rules = WaypointRules::default();
        let mut order = WaypointOrder::default();
        order.give(
            vec![Vec2::new(2.0, 0.0), Vec2::new(2.0, 2.0)],
            Vec2::ZERO,
            false,
            WALKER_ARRIVAL,
        );
        assert!(!order.runs());
        assert_eq!(order.steer(Vec2::ZERO), Some(Vec2::X));
        assert_eq!(
            order.steer(Vec2::new(2.0, -0.3)),
            Some(Vec2::Y),
            "next waypoint"
        );
        assert_eq!(order.steer(Vec2::new(2.0, 1.8)), None);
        assert!(order.target().is_none());

        order.give(
            vec![Vec2::new(30.0, 0.0)],
            Vec2::ZERO,
            false,
            WALKER_ARRIVAL,
        );
        assert_eq!(order.remaining(Vec2::ZERO), 30.0);
        assert!(order.runs());
        let stuck = Vec2::ZERO;
        for replan in 0..3 {
            order.track_progress(stuck, 0.0, 0.2, 0.5, Turning::InPlace);
            assert_eq!(order.wants_replan(), None, "not blocked long enough");
            order.track_progress(stuck, 0.0, 0.2, 0.5, Turning::InPlace);
            assert_eq!(
                order.wants_replan(),
                Some(Vec2::new(30.0, 0.0)),
                "blocked legs are pathfound again ({replan})"
            );
            order.replace_leg(vec![Vec2::new(0.0, 5.0), Vec2::new(30.0, 0.0)]);
            assert!(order.backing_off(), "backs away first");
            order.track_progress(stuck, 0.0, 0.2, rules.stall_seconds + 0.1, Turning::InPlace);
            assert!(!order.backing_off(), "nothing to back into: stop");
        }
        order.track_progress(stuck, 0.0, 0.2, 0.5, Turning::InPlace);
        order.track_progress(stuck, 0.0, 0.2, 0.5, Turning::InPlace);
        assert!(
            order.target().is_none(),
            "an order still blocked after replanning is dropped"
        );
    }

    #[test]
    fn a_mover_reversing_away_passes_no_waypoint() {
        let rules = WaypointRules::default();
        let mut order = WaypointOrder::default();
        let (corner, target) = (Vec2::new(4.0, 0.0), Vec2::new(4.0, 20.0));
        order.give(vec![corner, target], Vec2::ZERO, false, VEHICLE_ARRIVAL);
        order.track_progress(
            Vec2::ZERO,
            0.0,
            0.2,
            rules.stall_seconds + 0.1,
            Turning::Reversing,
        );
        assert!(order.backing_off());
        // Within the corner's reach, yet still headed for it.
        let at = Vec2::new(1.5, 0.0);
        assert_eq!(order.steer(at), Some(Vec2::X));
        order.track_progress(
            at,
            6.0,
            0.2,
            rules.backoff_seconds + 0.1,
            Turning::Reversing,
        );
        assert!(!order.backing_off());
        assert_eq!(order.steer(at), Some((target - at).normalize()));
    }

    #[test]
    fn a_walking_mover_backing_off_passes_the_waypoint_beside_it() {
        let rules = WaypointRules::default();
        let mut order = WaypointOrder::default();
        let (corner, target) = (Vec2::new(2.0, 0.0), Vec2::new(2.0, 10.0));
        order.give(vec![corner, target], Vec2::ZERO, false, WALKER_ARRIVAL);
        order.track_progress(
            Vec2::ZERO,
            0.0,
            0.2,
            rules.stall_seconds + 0.1,
            Turning::InPlace,
        );
        assert!(order.backing_off());
        // Within the corner's reach: the walker takes it and walks on.
        let at = Vec2::new(1.7, 0.0);
        assert_eq!(order.steer(at), Some((target - at).normalize()));
    }

    #[test]
    fn a_blocked_mover_backs_off_six_meters_unless_blocked_behind() {
        let rules = WaypointRules::default();
        let mut order = WaypointOrder::default();
        order.give(
            vec![Vec2::new(60.0, 0.0)],
            Vec2::ZERO,
            false,
            WALKER_ARRIVAL,
        );
        order.track_progress(
            Vec2::ZERO,
            0.0,
            0.2,
            rules.stall_seconds + 0.1,
            Turning::InPlace,
        );
        assert!(order.backing_off());
        // Backing freely: a short way back is not enough room to turn.
        let mut at = Vec2::ZERO;
        for _ in 0..10 {
            at.x -= 0.4;
            order.track_progress(at, 0.4, 0.2, 0.1, Turning::InPlace);
        }
        assert!(order.backing_off(), "only {} m back", -at.x);
        while order.backing_off() {
            at.x -= 0.4;
            order.track_progress(at, 0.4, 0.2, 0.1, Turning::InPlace);
        }
        assert!(
            (rules.backoff_distance..rules.backoff_distance + 0.4).contains(&-at.x),
            "stopped {} m back",
            -at.x
        );
        // The next stall finds something behind too: it stops backing there.
        order.track_progress(at, 0.0, 0.2, rules.stall_seconds + 0.1, Turning::InPlace);
        assert!(order.backing_off());
        order.track_progress(at, 0.0, 0.2, 0.5, Turning::InPlace);
        assert!(order.backing_off(), "a moment's stillness is not a wall");
        order.track_progress(at, 0.0, 0.2, 0.5, Turning::InPlace);
        assert!(!order.backing_off(), "backed into something");
    }

    /// How many back-offs an order makes against an obstacle that never
    /// moves, with `room` meters free behind the mover.
    fn attempts(turning: Turning, room: f32) -> u32 {
        let rules = WaypointRules::default();
        let mut order = WaypointOrder::default();
        order.give(
            vec![Vec2::new(60.0, 0.0)],
            Vec2::ZERO,
            false,
            WALKER_ARRIVAL,
        );
        let mut at = Vec2::ZERO;
        for attempt in 0..100 {
            order.track_progress(at, 0.0, 0.2, rules.stall_seconds + 0.1, turning);
            if order.target().is_none() {
                return attempt;
            }
            assert!(order.backing_off());
            if let Some(stop) = order.wants_replan() {
                order.replace_leg(vec![stop]);
            }
            // Back up into whatever lies behind, then forward into the obstacle.
            at.x -= room;
            order.track_progress(at, room, 0.2, 0.1, turning);
            if order.backing_off() {
                order.track_progress(at, 0.0, 0.2, rules.stall_seconds + 0.1, turning);
            }
            assert!(!order.backing_off());
            at.x += room;
        }
        panic!("never gave up");
    }

    #[test]
    fn the_less_room_behind_a_car_the_more_attempts_it_makes() {
        let rules = WaypointRules::default();
        assert_eq!(attempts(Turning::Reversing, rules.backoff_distance), 3);
        assert_eq!(attempts(Turning::Reversing, 2.0), 9);
        assert_eq!(attempts(Turning::Reversing, 1.0), 18);
        assert_eq!(attempts(Turning::Reversing, 0.3), 60);
        assert_eq!(
            attempts(Turning::Reversing, 0.05),
            60,
            "boxed in: 0.3 m each"
        );
        assert_eq!(
            attempts(Turning::InPlace, 0.3),
            3,
            "a walker turns on the spot"
        );
    }

    #[test]
    fn a_reached_stop_replans_the_next_leg_from_where_the_mover_stands() {
        let mut order = WaypointOrder::default();
        order.give(vec![Vec2::new(4.0, 0.0)], Vec2::ZERO, false, WALKER_ARRIVAL);
        order.append(
            vec![Vec2::new(40.0, 0.0), Vec2::new(40.0, 30.0)],
            Vec2::ZERO,
        );
        assert_eq!(order.wants_replan(), None);
        assert_eq!(order.steer(Vec2::new(4.1, 0.0)), Some(Vec2::X));
        assert_eq!(order.wants_replan(), Some(Vec2::new(40.0, 30.0)));
        // A tree streamed in on the way: the new leg ends beside the blocked stop.
        order.replace_leg(vec![Vec2::new(20.0, 10.0), Vec2::new(40.5, 30.0)]);
        assert_eq!(order.wants_replan(), None);
        assert_eq!(
            order.waypoints().collect::<Vec<_>>(),
            [Vec2::new(20.0, 10.0), Vec2::new(40.5, 30.0)]
        );
        assert_eq!(order.waypoint_slice(), [[20.0, 10.0], [40.5, 30.0]]);
        assert_eq!(order.stops().collect::<Vec<_>>(), [Vec2::new(40.5, 30.0)]);
        assert!(
            order.steer(Vec2::new(20.0, 10.1)).is_some(),
            "on along the new leg"
        );
        assert_eq!(order.steer(Vec2::new(40.5, 30.1)), None, "arrives");
        assert_eq!(order.wants_replan(), None, "nothing left to plan");
    }

    #[test]
    fn a_held_route_waits_for_shift_to_be_released() {
        let mut order = WaypointOrder::default();
        order.hold();
        assert!(!order.is_held(), "nothing to hold");
        order.give(vec![Vec2::new(4.0, 0.0)], Vec2::ZERO, false, WALKER_ARRIVAL);
        order.hold();
        order.append(vec![Vec2::new(4.0, 3.0)], Vec2::ZERO);
        assert_eq!(order.steer(Vec2::ZERO), None, "held in place");
        order.track_progress(Vec2::ZERO, 0.0, 0.2, 2.0, Turning::InPlace);
        assert_eq!(order.target(), Some(Vec2::new(4.0, 3.0)), "not a stall");
        order.release();
        assert_eq!(order.steer(Vec2::ZERO), Some(Vec2::X));
    }

    #[test]
    fn shift_clicks_queue_stops_that_clear_as_they_are_reached() {
        let mut order = WaypointOrder::default();
        order.give(vec![Vec2::new(4.0, 0.0)], Vec2::ZERO, false, WALKER_ARRIVAL);
        order.append(vec![Vec2::new(4.0, 3.0), Vec2::new(6.0, 3.0)], Vec2::ZERO);
        assert_eq!(
            order.stops().collect::<Vec<_>>(),
            [Vec2::new(4.0, 0.0), Vec2::new(6.0, 3.0)]
        );
        assert_eq!(order.target(), Some(Vec2::new(6.0, 3.0)));
        assert!(!order.runs(), "a short trip walks");
        order.append(vec![Vec2::new(16.0, 3.0)], Vec2::ZERO);
        assert!(order.runs(), "a long trip runs");
        // Reaching the first stop clears it and heads on to the next leg.
        assert_eq!(order.steer(Vec2::new(4.0, 0.2)), Some(Vec2::Y));
        assert_eq!(
            order.stops().collect::<Vec<_>>(),
            [Vec2::new(6.0, 3.0), Vec2::new(16.0, 3.0)]
        );
        assert_eq!(order.steer(Vec2::new(4.0, 3.0)), Some(Vec2::X));
        assert_eq!(order.stops().len(), 2, "a path point is no stop");
        assert_eq!(order.steer(Vec2::new(6.0, 3.0)), Some(Vec2::X));
        assert_eq!(order.stops().collect::<Vec<_>>(), [Vec2::new(16.0, 3.0)]);
    }
}
