//! A route on the ground plane (world x, z) and the cursor that walks it.

/// What a route does at its last point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    /// The walk is over.
    Stop,
    /// On to the first point again.
    Loop,
    /// Back the way it came, and so on from either end.
    BackAndForth,
}

/// What a walk does when it has waited its
/// [`Npc::wait_s`](crate::Npc::wait_s) for the way to clear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WhenBlocked {
    /// The walk ends [`RouteEnd::Blocked`].
    #[default]
    End,
    /// It waits as long again, and so on until the way clears.
    WaitOn,
    /// It heads back to the point it last left, and on the other way round
    /// from there. One that has left no point yet waits on.
    TurnBack,
}

/// Why a walk along a route ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteEnd {
    /// It reached the last point of a [`Ends::Stop`] route: the first one,
    /// for a walk that turned back.
    Finished,
    /// It waited too long for the way ahead to clear, and its
    /// [`WhenBlocked`] is [`WhenBlocked::End`].
    Blocked,
    /// It went too long without getting nearer the next point.
    Stuck,
}

/// Points to walk on the ground plane (world x, z), in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    points: Vec<[f32; 2]>,
    ends: Ends,
    /// Seconds to stand at each point, one for each; 0 = none.
    rests: Vec<f32>,
}

/// The shortest leg a route may have, metres.
pub(crate) const MIN_LEG: f32 = 0.1;

impl Route {
    /// A route through `points`, without a rest at any of them.
    ///
    /// Refused, naming the problem: no points, a point that is not finite, a
    /// [`Ends::Loop`] or [`Ends::BackAndForth`] of fewer than two points, and a
    /// leg (a loop's closing leg included) shorter than 0.1 m.
    pub fn new(points: Vec<[f32; 2]>, ends: Ends) -> Result<Route, String> {
        if points.is_empty() {
            return Err("a route with no points".into());
        }
        let finite = |point: &[f32; 2]| point.iter().all(|v| v.is_finite());
        if let Some(i) = points.iter().position(|point| !finite(point)) {
            return Err(format!("point {i} is not finite: {:?}", points[i]));
        }
        if ends != Ends::Stop && points.len() < 2 {
            return Err(format!("a {ends:?} route needs at least two points"));
        }
        let rests = vec![0.0; points.len()];
        let route = Route {
            points,
            ends,
            rests,
        };
        let short = |&(a, b): &(usize, usize)| route.leg_length(a, b) < MIN_LEG;
        if let Some((a, b)) = route.legs().find(short) {
            return Err(format!(
                "the leg from point {a} to point {b} is shorter than {MIN_LEG} m"
            ));
        }
        Ok(route)
    }

    /// The same route, standing `seconds` at each end of a
    /// [`Ends::BackAndForth`]; a route of other [`Ends`] gets no rest from it.
    /// Refused when not finite or below 0.
    pub fn resting(self, seconds: f32) -> Result<Route, String> {
        check_rest(seconds)?;
        if self.ends != Ends::BackAndForth {
            return Ok(self);
        }
        let last = self.points.len() - 1;
        self.with_rest_at(0, seconds)?.with_rest_at(last, seconds)
    }

    /// The same route, standing `seconds` at point `index` each time a walker
    /// reaches it and goes on: the point that ends a walk of a [`Ends::Stop`]
    /// route is never rested at.
    ///
    /// Refused, naming the problem: a point the route does not have, and a
    /// rest that is not finite or below 0.
    pub fn with_rest_at(mut self, index: usize, seconds: f32) -> Result<Route, String> {
        let points = self.points.len();
        let Some(rest) = self.rests.get_mut(index) else {
            return Err(format!(
                "there is no point {index} on a route of {points} points"
            ));
        };
        check_rest(seconds)?;
        *rest = seconds;
        Ok(self)
    }

    /// The same ends, with the points and their rests in reverse order.
    pub fn reversed(&self) -> Route {
        let mut reversed = self.clone();
        reversed.points.reverse();
        reversed.rests.reverse();
        reversed
    }

    /// The points, as given.
    pub fn points(&self) -> &[[f32; 2]] {
        &self.points
    }

    /// What the route does at its last point.
    pub fn ends(&self) -> Ends {
        self.ends
    }

    /// Seconds to stand at point `index`; 0 for a point the route does not
    /// have.
    pub fn rest_at(&self, index: usize) -> f32 {
        self.rests.get(index).copied().unwrap_or(0.0)
    }

    /// Metres of one pass, a loop's closing leg included.
    pub fn length(&self) -> f32 {
        self.legs().map(|(a, b)| self.leg_length(a, b)).sum()
    }

    /// The spot `fraction` (0 to 1, by arc length; NaN counts as 0) of one pass
    /// along the route, and a cursor walking forward from there.
    pub(crate) fn part_way(&self, fraction: f32) -> ([f32; 2], Cursor) {
        // `clamp` would keep a NaN, which means the start here.
        let fraction = if fraction.is_nan() { 0.0 } else { fraction };
        let mut left = fraction.clamp(0.0, 1.0) * self.length();
        // A route of one point has no leg: its only spot is that point.
        let mut spot = (self.points[0], Cursor::start());
        for (a, b) in self.legs() {
            let length = self.leg_length(a, b);
            // Rounding may leave a little over at the last leg's end.
            let at = lerp(self.points[a], self.points[b], (left / length).min(1.0));
            spot = (
                at,
                Cursor {
                    next: b,
                    forward: true,
                },
            );
            if left <= length {
                break;
            }
            left -= length;
        }
        spot
    }

    /// Every leg of one pass, as the indices of its two ends.
    fn legs(&self) -> impl Iterator<Item = (usize, usize)> {
        let n = self.points.len();
        let count = if self.ends == Ends::Loop { n } else { n - 1 };
        (0..count).map(move |i| (i, (i + 1) % n))
    }

    fn leg_length(&self, a: usize, b: usize) -> f32 {
        distance(self.points[a], self.points[b])
    }
}

fn check_rest(seconds: f32) -> Result<(), String> {
    if seconds.is_finite() && seconds >= 0.0 {
        Ok(())
    } else {
        Err(format!(
            "the rest must be finite and not below 0 s, not {seconds}"
        ))
    }
}

/// Metres between two spots on the ground plane.
pub(crate) fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// The spot `t` (0 to 1) of the way from `a` to `b`.
pub(crate) fn lerp(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Where a walker is on its route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cursor {
    /// The index of the point it heads for.
    pub next: usize,
    /// Walking up the points. A [`Ends::BackAndForth`] turns it round at its
    /// ends, and a walk that turns back does on any route.
    pub forward: bool,
}

/// What reaching a point leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arrival {
    /// Walk on, after the rest the route has at `reached`.
    Next { reached: usize },
    /// The walk is over.
    Finished { reached: usize },
}

impl Cursor {
    /// Heading for the first point.
    pub fn start() -> Cursor {
        Cursor {
            next: 0,
            forward: true,
        }
    }

    /// Heads for point `to`, and walks the other way round from here on.
    pub fn turn(&mut self, to: usize) {
        self.next = to;
        self.forward = !self.forward;
    }

    /// The walker reached the point it headed for: take the one after it.
    pub fn arrive(&mut self, route: &Route) -> Arrival {
        let reached = self.next;
        let points = route.points.len();
        let last = points - 1;
        match route.ends {
            Ends::Stop if reached == if self.forward { last } else { 0 } => {
                return Arrival::Finished { reached };
            }
            Ends::BackAndForth if reached == 0 || reached == last => {
                self.forward = reached == 0;
            }
            _ => {}
        }
        // One up or one down the points; only a loop wraps from an end.
        let step = if self.forward { 1 } else { last };
        self.next = (reached + step) % points;
        Arrival::Next { reached }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two legs, 10 m and 30 m.
    const BENT: [[f32; 2]; 3] = [[0.0, 0.0], [10.0, 0.0], [10.0, 30.0]];
    const SQUARE: [[f32; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];

    fn route(points: &[[f32; 2]], ends: Ends) -> Route {
        Route::new(points.to_vec(), ends).unwrap()
    }

    /// The first `count` arrivals from the start, each with the cursor it leaves.
    fn arrivals(route: &Route, count: usize) -> Vec<(Arrival, Cursor)> {
        let mut cursor = Cursor::start();
        (0..count).map(|_| (cursor.arrive(route), cursor)).collect()
    }

    fn assert_spot((at, cursor): ([f32; 2], Cursor), expected: [f32; 2], next: usize) {
        assert!(
            distance(at, expected) < 1e-3,
            "{at:?} is not at {expected:?}"
        );
        assert_eq!(
            cursor,
            Cursor {
                next,
                forward: true
            }
        );
    }

    fn assert_refused(result: Result<Route, String>, part: &str) {
        let error = result.unwrap_err();
        assert!(error.contains(part), "{error:?} does not name {part:?}");
    }

    #[test]
    fn a_loop_wraps_and_never_finishes() {
        let walked = arrivals(&route(&BENT, Ends::Loop), 7);

        for (i, (arrival, cursor)) in walked.into_iter().enumerate() {
            let expected = Arrival::Next { reached: i % 3 };
            assert_eq!(arrival, expected);
            assert_eq!(cursor.next, (i + 1) % 3);
        }
    }

    #[test]
    fn back_and_forth_turns_at_the_ends() {
        let walked = arrivals(&route(&BENT, Ends::BackAndForth), 6);

        // reached, then the cursor: next, forward
        let expected = [
            (0, 1, true),
            (1, 2, true),
            (2, 1, false),
            (1, 0, false),
            (0, 1, true),
            (1, 2, true),
        ];
        let expected = expected
            .map(|(reached, next, forward)| (Arrival::Next { reached }, Cursor { next, forward }));
        assert_eq!(walked, expected);
    }

    #[test]
    fn a_stop_route_finishes_at_its_last_point() {
        let walked: Vec<Arrival> = arrivals(&route(&BENT, Ends::Stop), 3)
            .into_iter()
            .map(|(arrival, _)| arrival)
            .collect();
        let expected = [
            Arrival::Next { reached: 0 },
            Arrival::Next { reached: 1 },
            Arrival::Finished { reached: 2 },
        ];
        assert_eq!(walked, expected);

        let there = route(&[[4.0, 5.0]], Ends::Stop);
        assert_eq!(
            Cursor::start().arrive(&there),
            Arrival::Finished { reached: 0 }
        );
    }

    #[test]
    fn a_turned_loop_cursor_walks_down() {
        let square = route(&SQUARE, Ends::Loop);
        let mut cursor = Cursor {
            next: 2,
            forward: true,
        };

        cursor.turn(1);

        for reached in [1, 0, 3, 2] {
            assert_eq!(cursor.arrive(&square), Arrival::Next { reached });
        }
    }

    #[test]
    fn a_turned_stop_cursor_finishes_at_the_first_point() {
        let bent = route(&BENT, Ends::Stop);
        let mut cursor = Cursor {
            next: 2,
            forward: true,
        };

        cursor.turn(1);

        assert_eq!(cursor.arrive(&bent), Arrival::Next { reached: 1 });
        assert_eq!(cursor.arrive(&bent), Arrival::Finished { reached: 0 });
    }

    #[test]
    fn part_way_is_by_arc_length() {
        let bent = route(&BENT, Ends::Stop);
        assert_spot(bent.part_way(0.5), [10.0, 10.0], 2);
        assert_spot(bent.part_way(0.0), [0.0, 0.0], 1);
        assert_spot(bent.part_way(1.0), [10.0, 30.0], 2);
        assert_spot(bent.part_way(1.5), [10.0, 30.0], 2);
        assert_spot(bent.part_way(-0.5), [0.0, 0.0], 1);
        assert_spot(bent.part_way(f32::NAN), [0.0, 0.0], 1);

        let square = route(&SQUARE, Ends::Loop);
        assert_spot(square.part_way(0.875), [0.0, 5.0], 0);

        let there = route(&[[4.0, 5.0]], Ends::Stop);
        assert_spot(there.part_way(0.5), [4.0, 5.0], 0);
    }

    #[test]
    fn reversed_keeps_ends_and_rests() {
        let beat = route(&BENT, Ends::BackAndForth)
            .with_rest_at(0, 3.0)
            .and_then(|beat| beat.with_rest_at(1, 1.0))
            .unwrap();

        let back = beat.reversed();

        assert_eq!(back.points(), [BENT[2], BENT[1], BENT[0]]);
        assert_eq!(back.ends(), Ends::BackAndForth);
        assert_eq!(
            [back.rest_at(0), back.rest_at(1), back.rest_at(2)],
            [0.0, 1.0, 3.0]
        );
    }

    #[test]
    fn resting_keeps_its_meaning() {
        let beat = route(&BENT, Ends::BackAndForth).resting(3.0).unwrap();
        assert_eq!(
            [beat.rest_at(0), beat.rest_at(1), beat.rest_at(2)],
            [3.0, 0.0, 3.0]
        );
        let round = route(&SQUARE, Ends::Loop).resting(3.0).unwrap();
        assert!((0..4).all(|i| round.rest_at(i) == 0.0));
        let once = route(&BENT, Ends::Stop).resting(3.0).unwrap();
        assert!((0..3).all(|i| once.rest_at(i) == 0.0));
    }

    #[test]
    fn with_rest_at_refuses_by_name() {
        let bent = route(&BENT, Ends::Stop);
        assert_refused(bent.clone().with_rest_at(3, 1.0), "point 3");
        for bad in [-1.0, f32::NAN, f32::INFINITY] {
            assert_refused(bent.clone().with_rest_at(1, bad), "rest");
        }
        assert_eq!(bent.rest_at(99), 0.0);
    }

    #[test]
    fn length_counts_a_loops_closing_leg() {
        assert_eq!(route(&SQUARE, Ends::Loop).length(), 40.0);
        assert_eq!(route(&SQUARE, Ends::Stop).length(), 30.0);
    }

    #[test]
    fn bad_routes_are_refused_by_name() {
        assert_refused(Route::new(Vec::<[f32; 2]>::new(), Ends::Stop), "no points");
        for bad in [f32::NAN, f32::INFINITY] {
            let points = vec![[0.0, 0.0], [bad, 0.0]];
            assert_refused(Route::new(points, Ends::Stop), "point 1");
        }
        for ends in [Ends::Loop, Ends::BackAndForth] {
            assert_refused(Route::new(vec![[0.0, 0.0]], ends), "two points");
        }
        let short = vec![[0.0, 0.0], [0.05, 0.0]];
        assert_refused(Route::new(short, Ends::Stop), "leg");
        // Only the closing leg is short, so only a loop of these is refused.
        let nearly_closed = [[0.0, 0.0], [10.0, 0.0], [0.0, 0.05]];
        assert_refused(Route::new(nearly_closed.to_vec(), Ends::Loop), "leg");
        let open = route(&nearly_closed, Ends::Stop);

        for bad in [-1.0, f32::INFINITY, f32::NAN] {
            assert_refused(open.clone().resting(bad), "rest");
        }
        assert_eq!(open.resting(0.0).unwrap().rest_at(0), 0.0);
    }
}
