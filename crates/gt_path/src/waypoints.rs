//! One mover's waypoint order: the path still ahead, the stops along it, and what to do
//! when the mover is blocked. Nothing here moves anything: the game's motor asks for a
//! direction and reports how far it got.

use crate::flat::{distance, normalize_or_zero, sub};

/// How a blocked mover turns onto a new leg.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turning {
    /// On the spot: the room behind does not matter, and every attempt costs a full back-off.
    InPlace,
    /// Backing and filling, as a car does: an attempt costs only the room it found behind,
    /// so a tight spot buys more of them, and no waypoint is passed while reversing.
    Reversing,
}

/// How a waypoint order follows its path. Lengths in metres, times in seconds.
/// The defaults suit a walking hero and a car.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaypointRules {
    /// A trip longer than this runs. Default 9.
    pub run_distance: f32,
    /// A waypoint before the last counts as reached within this many arrival radii.
    /// Default 1.7.
    pub waypoint_slack: f32,
    /// Moving less than this share of the intended distance is blocked. Default 0.15.
    pub stall_ratio: f32,
    /// Blocked this long, the mover backs off and the leg is planned again. Default 0.8.
    pub stall_seconds: f32,
    /// How far a back-off goes. Default 6, which gives a car room to swing round.
    pub backoff_distance: f32,
    /// Back-off travel an order may spend before it is dropped. Default 18.
    pub backoff_budget: f32,
    /// The least a reversing back-off is charged, at most `backoff_distance`. Default 0.3.
    pub min_backoff_charge: f32,
    /// The longest a back-off lasts. Default 4.
    pub backoff_seconds: f32,
}

impl Default for WaypointRules {
    fn default() -> Self {
        Self {
            run_distance: 9.0,
            waypoint_slack: 1.7,
            stall_ratio: 0.15,
            stall_seconds: 0.8,
            backoff_distance: 6.0,
            backoff_budget: 18.0,
            min_backoff_charge: 0.3,
            backoff_seconds: 4.0,
        }
    }
}

/// The remaining path, target last, and the stops along it still ahead.
#[derive(Clone, Debug, Default)]
pub(crate) struct Waypoints {
    rules: WaypointRules,
    waypoints: Vec<[f32; 2]>,
    stops: Vec<[f32; 2]>,
    run: bool,
    arrival: f32,
    stalled: f32,
    /// Waiting for `release` before setting off.
    held: bool,
    /// The leg to the next stop should be planned again from where the mover stands.
    replan: bool,
    /// Back-off travel spent so far, in metres, out of the budget.
    spent: f32,
    /// Seconds left backing away from the obstacle that blocked the mover.
    backoff: f32,
    /// Whether that back-off reverses the mover, as a car's does; one that turns on the
    /// spot walks on toward the new leg instead.
    reversing: bool,
    /// Where the mover stalled, to measure how far it has backed away.
    stalled_at: [f32; 2],
}

impl Waypoints {
    pub(crate) fn new(rules: WaypointRules) -> Self {
        Self {
            rules,
            ..Self::default()
        }
    }

    pub(crate) fn rules(&self) -> WaypointRules {
        self.rules
    }

    pub(crate) fn give(
        &mut self,
        waypoints: Vec<[f32; 2]>,
        from: [f32; 2],
        run: bool,
        arrival: f32,
    ) {
        let rules = self.rules;
        *self = Self {
            run: run || path_length(from, &waypoints) > rules.run_distance,
            stops: waypoints.last().copied().into_iter().collect(),
            waypoints,
            arrival,
            ..Self::new(rules)
        };
    }

    pub(crate) fn hold(&mut self) {
        self.held = !self.waypoints.is_empty();
    }

    pub(crate) fn release(&mut self) {
        self.held = false;
    }

    pub(crate) fn is_held(&self) -> bool {
        self.held
    }

    pub(crate) fn wants_replan(&self) -> Option<[f32; 2]> {
        self.stops.first().copied().filter(|_| self.replan)
    }

    pub(crate) fn replace_leg(&mut self, leg: Vec<[f32; 2]>) {
        self.replan = false;
        let (Some(&stop), Some(&end)) = (self.stops.first(), leg.last()) else {
            return;
        };
        let Some(reach) = self.waypoints.iter().position(|&point| point == stop) else {
            return;
        };
        self.waypoints.splice(..=reach, leg);
        self.stops[0] = end;
    }

    pub(crate) fn append(&mut self, leg: Vec<[f32; 2]>, from: [f32; 2]) {
        self.stops.extend(leg.last().copied());
        self.waypoints.extend(leg);
        self.run = self.run || path_length(from, &self.waypoints) > self.rules.run_distance;
    }

    pub(crate) fn remaining(&self, at: [f32; 2]) -> f32 {
        path_length(at, &self.waypoints)
    }

    pub(crate) fn waypoints(&self) -> &[[f32; 2]] {
        &self.waypoints
    }

    pub(crate) fn stops(&self) -> &[[f32; 2]] {
        &self.stops
    }

    pub(crate) fn target(&self) -> Option<[f32; 2]> {
        self.waypoints.last().copied()
    }

    pub(crate) fn cancel(&mut self) {
        *self = Self::new(self.rules);
    }

    pub(crate) fn steer(&mut self, at: [f32; 2]) -> Option<[f32; 2]> {
        if self.held {
            return None;
        }
        while let Some(&next) = self.waypoints.first() {
            let reach = if self.waypoints.len() == 1 {
                self.arrival
            } else {
                self.arrival * self.rules.waypoint_slack
            };
            // Reversing away from what blocked it, the mover passes no
            // waypoint: the leg planned there may turn off right beside it.
            let reversing = self.backing_off() && self.reversing;
            if reversing || distance(at, next) > reach {
                return Some(normalize_or_zero(sub(next, at)));
            }
            self.waypoints.remove(0);
            if self.stops.first() == Some(&next) {
                self.stops.remove(0);
                // The next leg was planned from afar: plan it again from here.
                self.replan = !self.stops.is_empty();
            }
        }
        self.cancel();
        None
    }

    pub(crate) fn runs(&self) -> bool {
        !self.waypoints.is_empty() && self.run
    }

    pub(crate) fn backing_off(&self) -> bool {
        self.backoff > 0.0
    }

    pub(crate) fn track_progress(
        &mut self,
        at: [f32; 2],
        moved: f32,
        intended: f32,
        dt: f32,
        turning: Turning,
    ) {
        if self.waypoints.is_empty() || self.held || intended <= 0.0 {
            return;
        }
        let rules = self.rules;
        self.stalled = if moved < intended * rules.stall_ratio {
            self.stalled + dt
        } else {
            0.0
        };
        if self.backing_off() {
            self.backoff -= dt;
            let backed = distance(at, self.stalled_at);
            // Far enough back, backed into something too, or out of time.
            if backed >= rules.backoff_distance
                || self.stalled > rules.stall_seconds
                || self.backoff <= 0.0
            {
                self.backoff = 0.0;
                self.stalled = 0.0;
                self.spent += match turning {
                    Turning::InPlace => rules.backoff_distance,
                    Turning::Reversing => {
                        backed.clamp(rules.min_backoff_charge, rules.backoff_distance)
                    }
                };
            }
            return;
        }
        if self.stalled > rules.stall_seconds {
            // Half a charge of slack absorbs the rounding of many small ones.
            if self.spent < rules.backoff_budget - rules.min_backoff_charge / 2.0 {
                self.replan = true;
                self.stalled = 0.0;
                self.stalled_at = at;
                self.backoff = rules.backoff_seconds;
                self.reversing = turning == Turning::Reversing;
            } else {
                self.cancel();
            }
        }
    }
}

/// The length of the way from `from` along `waypoints`.
pub(crate) fn path_length(from: [f32; 2], waypoints: &[[f32; 2]]) -> f32 {
    waypoints
        .iter()
        .fold((from, 0.0), |(at, sum), &next| {
            (next, sum + distance(at, next))
        })
        .1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_rules_are_the_documented_numbers() {
        let rules = WaypointRules::default();
        assert_eq!(rules.run_distance, 9.0);
        assert_eq!(rules.waypoint_slack, 1.7);
        assert_eq!(rules.stall_ratio, 0.15);
        assert_eq!(rules.stall_seconds, 0.8);
        assert_eq!(rules.backoff_distance, 6.0);
        assert_eq!(rules.backoff_budget, 18.0);
        assert_eq!(rules.min_backoff_charge, 0.3);
        assert_eq!(rules.backoff_seconds, 4.0);
    }

    #[test]
    fn give_and_cancel_keep_the_rules() {
        let rules = WaypointRules {
            run_distance: 100.0,
            ..WaypointRules::default()
        };
        let mut order = Waypoints::new(rules);
        let give = |order: &mut Waypoints| {
            order.give(vec![[30.0, 0.0]], [0.0, 0.0], false, 0.35);
        };
        give(&mut order);
        assert!(!order.runs(), "30 m is under this order's run distance");

        order.track_progress([0.0, 0.0], 0.0, 0.2, 1.0, Turning::InPlace);
        order.hold();
        give(&mut order);
        assert!(!order.is_held());
        assert!(!order.backing_off());
        assert_eq!(order.wants_replan(), None);

        order.cancel();
        assert_eq!(order.rules(), rules);
        assert_eq!(order.target(), None);
        give(&mut order);
        assert!(!order.runs());
    }

    #[test]
    fn custom_rules_change_the_slack() {
        let path = vec![[2.0, 0.0], [2.0, 5.0]];
        // 1.3 m short of the corner: past one arrival radius, within 1.7 of them.
        let at = [0.7, 0.0];
        let toward = |point| Some(normalize_or_zero(sub(point, at)));

        let mut strict = Waypoints::new(WaypointRules {
            waypoint_slack: 1.0,
            ..WaypointRules::default()
        });
        strict.give(path.clone(), [0.0, 0.0], false, 1.0);
        assert_eq!(strict.steer(at), toward([2.0, 0.0]));

        let mut slack = Waypoints::default();
        slack.give(path, [0.0, 0.0], false, 1.0);
        assert_eq!(slack.steer(at), toward([2.0, 5.0]));
    }

    #[test]
    fn a_reversing_mover_on_its_waypoint_gets_no_direction() {
        let mut order = Waypoints::default();
        order.give(vec![[4.0, 0.0], [4.0, 20.0]], [0.0, 0.0], false, 3.0);
        order.track_progress([0.0, 0.0], 0.0, 0.2, 1.0, Turning::Reversing);
        assert!(order.backing_off());
        assert_eq!(order.steer([4.0, 0.0]), Some([0.0, 0.0]));
    }
}
