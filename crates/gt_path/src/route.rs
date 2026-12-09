//! The line a waypoint order draws on the ground: laid over a surface the game gives,
//! rebuilt only when the waypoints change, with the leg from the mover laid each frame.
//! Nothing here draws: the game feeds `WaypointOrder::waypoint_slice` and draws the points
//! as it likes. World positions are (x, z) as `[f32; 2]`; line points are `[x, y, z]`.

use crate::flat::{distance, lerp};

/// How a route line is sampled. Lengths in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RouteRules {
    /// Metres between the points of the line: close enough to follow hills. Default 2.
    pub step: f32,
    /// At most this many steps in one leg, so a click across the map stays cheap. At least 1
    /// (`leg_points` panics on 0). Default 64.
    pub max_steps: usize,
    /// How far the line floats over the surface, in metres. Default 0.08.
    pub lift: f32,
}

impl Default for RouteRules {
    fn default() -> Self {
        Self {
            step: 2.0,
            max_steps: 64,
            lift: 0.08,
        }
    }
}

/// The points of the leg `from`..`to`, about `rules.step` metres apart (`rules.max_steps`
/// steps at most), both ends exact.
pub fn leg_points(
    from: [f32; 2],
    to: [f32; 2],
    rules: RouteRules,
) -> impl Iterator<Item = [f32; 2]> {
    let steps = ((distance(from, to) / rules.step).ceil() as usize).clamp(1, rules.max_steps);
    (0..=steps).map(move |i| {
        if i == steps {
            to
        } else {
            lerp(from, to, i as f32 / steps as f32)
        }
    })
}

/// The leg `from`..`to` laid over `surface`, the height at a point, lifted by `rules.lift`.
pub fn drape<'a>(
    from: [f32; 2],
    to: [f32; 2],
    rules: RouteRules,
    surface: impl Fn([f32; 2]) -> f32 + 'a,
) -> impl Iterator<Item = [f32; 3]> + 'a {
    leg_points(from, to, rules).map(move |at| [at[0], surface(at) + rules.lift, at[1]])
}

/// The draped line through an order's waypoints (world x, z) from the first one on. The
/// waypoints change only when an order is given, appended to, or reaches one, so the line
/// is laid over the surface then (precalculated once) rather than every frame; only the leg
/// from the moving mover to the first waypoint is laid each frame, by `from`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RouteLine {
    waypoints: Vec<[f32; 2]>,
    line: Vec<[f32; 3]>,
}

impl RouteLine {
    /// Rebuilds the line if `waypoints` differ from the last ones; whether it did.
    pub fn refresh(
        &mut self,
        waypoints: &[[f32; 2]],
        rules: RouteRules,
        surface: impl Fn([f32; 2]) -> f32,
    ) -> bool {
        if self.waypoints == waypoints {
            return false;
        }
        self.waypoints = waypoints.to_vec();
        self.line.clear();
        match waypoints {
            [] => {}
            [only] => self
                .line
                .extend(drape(*only, *only, rules, &surface).take(1)),
            _ => {
                for leg in waypoints.windows(2) {
                    let skip = usize::from(!self.line.is_empty());
                    self.line
                        .extend(drape(leg[0], leg[1], rules, &surface).skip(skip));
                }
            }
        }
        true
    }

    /// The line from the first waypoint on, as `refresh` last laid it.
    pub fn line(&self) -> &[[f32; 3]] {
        &self.line
    }

    /// The line as drawn: the leg from the mover at `at` to the first waypoint, laid now,
    /// then the cached line after its first point. Empty without waypoints. Call `refresh`
    /// with the same waypoints first, in the same system.
    pub fn from<'a>(
        &'a self,
        at: [f32; 2],
        rules: RouteRules,
        surface: impl Fn([f32; 2]) -> f32 + 'a,
    ) -> impl Iterator<Item = [f32; 3]> + 'a {
        self.waypoints
            .first()
            .map(|&next| drape(at, next, rules, surface))
            .into_iter()
            .flatten()
            .chain(self.line.iter().skip(1).copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: RouteRules = RouteRules {
        step: 2.0,
        max_steps: 64,
        lift: 0.08,
    };

    /// Rolling ground to lay a line over.
    fn hills(at: [f32; 2]) -> f32 {
        (at[0] * 0.05).sin() * 4.0 + (at[1] * 0.03).cos() * 2.0
    }

    /// The same ground with water over it past x = 60.
    fn wet_hills(at: [f32; 2]) -> f32 {
        hills(at) + if at[0] > 60.0 { 0.5 } else { 0.0 }
    }

    fn gap(a: [f32; 2], b: [f32; 2]) -> f32 {
        distance(a, b)
    }

    #[test]
    fn a_segment_is_sampled_evenly_with_exact_ends_and_a_capped_count() {
        let (from, to) = ([3.0, -4.0], [11.0, 2.0]);
        let points = leg_points(from, to, RULES).collect::<Vec<_>>();
        assert_eq!((points[0], *points.last().unwrap()), (from, to));
        // 10 m long: five steps of 2 m, all on the segment and evenly spaced.
        assert_eq!(points.len(), 6);
        let step = gap(from, to) / 5.0;
        for pair in points.windows(2) {
            assert!((gap(pair[0], pair[1]) - step).abs() < 1e-4);
        }
        assert!(points.iter().all(|p| {
            let (leg, off) = (
                [to[0] - from[0], to[1] - from[1]],
                [p[0] - from[0], p[1] - from[1]],
            );
            (off[0] * leg[1] - off[1] * leg[0]).abs() < 1e-3
        }));
        // A click across the map costs no more than the cap, and a short hop still has both ends.
        let far = leg_points([0.0, 0.0], [12_000.0, 0.0], RULES).collect::<Vec<_>>();
        assert_eq!(far.len(), RULES.max_steps + 1);
        assert_eq!(far.last(), Some(&[12_000.0, 0.0]));
        let hop = leg_points([0.0, 0.0], [0.5, 0.0], RULES).collect::<Vec<_>>();
        assert_eq!(hop, [[0.0, 0.0], [0.5, 0.0]]);
    }

    #[test]
    fn the_route_lies_on_the_surface_it_is_given() {
        let (from, to) = ([40.0, -40.0], [70.0, -10.0]);
        let line = drape(from, to, RULES, wet_hills).collect::<Vec<_>>();
        assert!(line.len() > 10);
        for point in &line {
            let at = [point[0], point[2]];
            assert_eq!(point[1].to_bits(), (wet_hills(at) + RULES.lift).to_bits());
        }
        assert_eq!([line[0][0], line[0][2]], from);
        let last = line.last().unwrap();
        assert_eq!([last[0], last[2]], to);
    }

    #[test]
    fn the_line_rebuilds_only_when_the_waypoints_change() {
        let mut route = RouteLine::default();
        let waypoints = [[10.0, 0.0], [10.0, 8.0], [0.0, 8.0]];
        let [first, second, third] = waypoints;
        let xz = |point: &[f32; 3]| [point[0], point[2]];
        assert!(route.refresh(&waypoints, RULES, hills));
        // Waypoint 0 first, then the legs through the rest, each leg's start not repeated.
        assert_eq!(xz(route.line().first().unwrap()), first);
        assert_eq!(xz(route.line().last().unwrap()), third);
        let legs =
            drape(first, second, RULES, hills).count() + drape(second, third, RULES, hills).count();
        assert_eq!(route.line().len(), legs - 1);
        assert!(
            !route.refresh(&waypoints, RULES, hills),
            "unchanged: nothing to rebuild"
        );
        assert!(
            route.refresh(&waypoints[1..], RULES, hills),
            "a waypoint reached"
        );
        assert_eq!(xz(route.line().first().unwrap()), second);
        assert!(
            route.refresh(&waypoints[1..2], RULES, hills),
            "a single point left"
        );
        assert_eq!(route.line().len(), 1);
        assert!(route.refresh(&[], RULES, hills), "the order ended");
        assert!(route.line().is_empty());
        assert!(!route.refresh(&[], RULES, hills));
    }

    #[test]
    fn from_lays_the_mover_s_leg_then_the_line_after_its_first_point() {
        let mut route = RouteLine::default();
        let waypoints = [[10.0, 0.0], [10.0, 8.0]];
        route.refresh(&waypoints, RULES, hills);
        let drawn = route.from([0.0, 0.0], RULES, hills).collect::<Vec<_>>();
        let expected = drape([0.0, 0.0], [10.0, 0.0], RULES, hills)
            .chain(route.line()[1..].iter().copied())
            .collect::<Vec<_>>();
        assert_eq!(drawn, expected);
        assert_eq!(drawn.last().map(|p| [p[0], p[2]]), Some([10.0, 8.0]));
    }

    #[test]
    fn without_waypoints_nothing_is_drawn() {
        let mut route = RouteLine::default();
        route.refresh(&[[10.0, 0.0], [10.0, 8.0]], RULES, hills);
        route.refresh(&[], RULES, hills);
        assert_eq!(route.from([3.0, 3.0], RULES, hills).count(), 0);
    }

    #[test]
    fn the_default_rules_are_two_metres_64_steps_and_8_cm() {
        assert_eq!(
            RouteRules::default(),
            RouteRules {
                step: 2.0,
                max_steps: 64,
                lift: 0.08
            }
        );
    }
}
