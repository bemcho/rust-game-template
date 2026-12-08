//! How a unit moves on the ground in one frame, in std types: positions and
//! steps are `[x, z]` in metres.

/// How far a unit in blocked ground looks for a way out, in cells.
pub const ESCAPE_REACH: i32 = 16;
/// No piece of a step needs to be shorter than this, however small the unit.
const MIN_PIECE: f32 = 0.01;
/// How far inside the map's edge a unit stays.
const EDGE: f32 = 0.01;

/// The step a unit wants this frame: `speed` along `direction` for `dt`
/// seconds, plus its push away from other units. A direction shorter than 1 is
/// kept so: it is how a unit brakes.
pub fn wanted_step(direction: [f32; 2], speed: f32, dt: f32, separation: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|k| direction[k] * speed * dt + separation[k])
}

/// Where a unit ends up that steps by `step` from `at`. The step is taken in
/// pieces of at most half its `radius`, so that a long frame does not jump over
/// a wall. A piece that would enter blocked ground slides along it or is not
/// taken, and after every piece `push_out` moves the unit out of the solids.
/// A unit already in blocked ground is not held back. A step that is not finite
/// is not taken.
pub fn advance(
    at: [f32; 2],
    step: [f32; 2],
    radius: f32,
    blocked: impl Fn([f32; 2]) -> bool,
    push_out: impl Fn([f32; 2]) -> [f32; 2],
) -> [f32; 2] {
    // An endless step would be cut into billions of pieces.
    if !step.iter().all(|c| c.is_finite()) {
        return push_out(at);
    }
    let longest = (radius / 2.0).max(MIN_PIECE);
    let pieces = (step[0].hypot(step[1]) / longest).ceil().max(1.0);
    let piece = step.map(|c| c / pieces);
    let mut pos = at;
    for _ in 0..pieces as u32 {
        let mut next = [pos[0] + piece[0], pos[1] + piece[1]];
        if blocked(next) && !blocked(pos) {
            next = slide(pos, piece, &blocked);
        }
        pos = push_out(next);
    }
    pos
}

/// Takes only one axis of `piece`, the longer one if that stays out of blocked
/// ground, or stays at `pos`.
fn slide(pos: [f32; 2], piece: [f32; 2], blocked: impl Fn([f32; 2]) -> bool) -> [f32; 2] {
    let along_x = [pos[0] + piece[0], pos[1]];
    let along_z = [pos[0], pos[1] + piece[1]];
    let tries = if piece[0].abs() >= piece[1].abs() {
        [along_x, along_z]
    } else {
        [along_z, along_x]
    };
    tries.into_iter().find(|&to| !blocked(to)).unwrap_or(pos)
}

/// The way out for a unit in blocked ground: the centre of an open cell of side
/// `cell`, on the grid that starts at `low`. The cells are searched in rings
/// around the unit's own; of the first ring with an open cell, the nearest to
/// `at` wins, and of equally near ones the one with the lowest z, then x.
pub fn escape(
    at: [f32; 2],
    low: [f32; 2],
    cell: f32,
    blocked: impl Fn([f32; 2]) -> bool,
) -> Option<[f32; 2]> {
    let [x, z] = [0, 1].map(|k| ((at[k] - low[k]) / cell).floor() as i32);
    let centre = |dx: i32, dz: i32| {
        [
            low[0] + ((x + dx) as f32 + 0.5) * cell,
            low[1] + ((z + dz) as f32 + 0.5) * cell,
        ]
    };
    let distance = |to: [f32; 2]| (to[0] - at[0]).hypot(to[1] - at[1]);
    (1..=ESCAPE_REACH).find_map(|ring| {
        // By z, then x: `min_by` keeps the first of equally near cells.
        (-ring..=ring)
            .flat_map(|dz| (-ring..=ring).map(move |dx| (dx, dz)))
            .filter(|&(dx, dz)| dx.abs().max(dz.abs()) == ring)
            .map(|(dx, dz)| centre(dx, dz))
            .filter(|&to| !blocked(to))
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
    })
}

/// A step from `at` towards `to`, at most `length` long and never past it.
pub fn toward(at: [f32; 2], to: [f32; 2], length: f32) -> [f32; 2] {
    let way = [to[0] - at[0], to[1] - at[1]];
    let far = way[0].hypot(way[1]);
    if far <= length {
        way
    } else {
        way.map(|c| c * length / far)
    }
}

/// `at` moved inside the square map of side `size` that starts at `low`. A
/// coordinate that is not a finite number is put in the middle.
pub fn clamp_to_map(at: [f32; 2], low: [f32; 2], size: f32) -> [f32; 2] {
    [0, 1].map(|k| {
        if at[k].is_finite() {
            at[k].clamp(low[k] + EDGE, low[k] + size - EDGE)
        } else {
            low[k] + size / 2.0
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall_at_x(x0: f32) -> impl Fn([f32; 2]) -> bool {
        move |p| p[0] >= x0
    }

    fn no_solids(p: [f32; 2]) -> [f32; 2] {
        p
    }

    fn assert_near(a: [f32; 2], b: [f32; 2]) {
        let near = (0..2).all(|k| (a[k] - b[k]).abs() < 1e-5);
        assert!(near, "{a:?} != {b:?}");
    }

    #[test]
    fn a_braking_direction_shortens_the_step() {
        assert_near(wanted_step([0.25, 0.0], 6.0, 0.1, [0.0, 0.0]), [0.15, 0.0]);
        assert_near(
            wanted_step([0.25, 0.0], 6.0, 0.1, [0.0, 0.02]),
            [0.15, 0.02],
        );
    }

    #[test]
    fn a_piece_into_a_wall_slides_along_it() {
        let end = advance([4.6, 0.0], [0.3, 0.2], 0.5, wall_at_x(5.0), no_solids);
        assert!(end[0] < 5.0, "{end:?}");
        assert!((end[1] - 0.2).abs() < 1e-5, "{end:?}");
        // Close enough to the wall that both pieces would enter it.
        let end = advance([4.9, 0.0], [0.3, 0.2], 0.5, wall_at_x(5.0), no_solids);
        assert_near(end, [4.9, 0.2]);
    }

    #[test]
    fn a_slide_takes_the_longer_axis_first() {
        let corner = |p: [f32; 2]| p[0] >= 5.0 && p[1] >= 1.0;
        let end = advance([4.9, 0.9], [0.2, 0.15], 1.0, corner, no_solids);
        assert_near(end, [5.1, 0.9]);
        let end = advance([4.9, 0.9], [0.15, 0.2], 1.0, corner, no_solids);
        assert_near(end, [4.9, 1.1]);
    }

    #[test]
    fn a_piece_straight_into_a_wall_is_refused() {
        let end = advance([4.9, 0.0], [0.3, 0.0], 0.5, wall_at_x(5.0), no_solids);
        assert_eq!(end, [4.9, 0.0]);
    }

    #[test]
    fn a_long_frame_does_not_cross_a_thin_wall() {
        let wall = |p: [f32; 2]| (5.0..7.0).contains(&p[0]);
        for radius in [2.0, 0.5] {
            let end = advance([4.0, 0.0], [8.0, 0.0], radius, wall, no_solids);
            assert!(end[0] < 5.0, "radius {radius}: {end:?}");
        }
    }

    #[test]
    fn every_piece_is_pushed_out_even_when_refused() {
        let push_out = |p: [f32; 2]| [p[0].min(4.5), p[1]];
        let end = advance([4.9, 0.0], [0.3, 0.0], 0.5, wall_at_x(5.0), push_out);
        assert_eq!(end, [4.5, 0.0]);
    }

    #[test]
    fn a_step_that_is_not_finite_is_not_taken() {
        let push_out = |p: [f32; 2]| [p[0].min(4.5), p[1]];
        for step in [
            [f32::INFINITY, 0.0],
            [0.0, f32::NEG_INFINITY],
            [f32::NAN; 2],
        ] {
            let asked = std::cell::Cell::new(0);
            let blocked = |_| {
                asked.set(asked.get() + 1);
                // So that a failure ends, rather than stepping billions of times.
                assert!(asked.get() < 10, "{step:?} is being stepped");
                false
            };
            let end = advance([4.9, 0.0], step, 0.5, blocked, push_out);
            assert_eq!(end, [4.5, 0.0], "{step:?}");
        }
    }

    #[test]
    fn a_unit_in_blocked_ground_is_not_refused() {
        let blocked = |p: [f32; 2]| p[0] < 10.0;
        let end = advance([3.0, 0.0], [0.5, 0.0], 0.5, blocked, no_solids);
        assert_eq!(end, [3.5, 0.0]);
    }

    #[test]
    fn a_unit_in_blocked_ground_walks_to_the_nearest_open_cell() {
        let blocked = |p: [f32; 2]| p[0] < 10.0;
        assert_eq!(
            escape([3.3, 4.2], [0.0, 0.0], 1.0, blocked),
            Some([10.5, 4.5])
        );
        assert_eq!(escape([3.3, 4.2], [0.0, 0.0], 1.0, |_| true), None);
    }

    #[test]
    fn equally_near_cells_are_taken_by_lower_z_then_lower_x() {
        let at = [0.5, 0.5];
        let found = escape(at, [0.0, 0.0], 1.0, |p| p == at);
        assert_eq!(found, Some([0.5, -0.5]));
        let found = escape(at, [0.0, 0.0], 1.0, |p| p == at || p == [0.5, -0.5]);
        assert_eq!(found, Some([-0.5, 0.5]));
    }

    #[test]
    fn escape_looks_no_farther_than_its_reach() {
        let open_from = |x0: f32| move |p: [f32; 2]| p[0] < x0;
        let reach = ESCAPE_REACH as f32;
        let last = escape([0.5, 0.5], [0.0, 0.0], 1.0, open_from(reach));
        assert_eq!(last, Some([reach + 0.5, 0.5]));
        let past = escape([0.5, 0.5], [0.0, 0.0], 1.0, open_from(reach + 1.0));
        assert_eq!(past, None);
    }

    #[test]
    fn a_unit_in_blocked_ground_ignores_its_direction() {
        let step = toward([3.3, 4.2], [10.5, 4.5], 6.0 * 0.1);
        let long = step[0].hypot(step[1]);
        assert!((long - 0.6).abs() < 1e-5, "{step:?}");
        assert!(step[0] / long > 0.99, "{step:?}");
    }

    #[test]
    fn toward_never_overshoots() {
        assert_eq!(toward([0.0, 0.0], [0.1, 0.0], 1.0), [0.1, 0.0]);
        assert_eq!(toward([2.0, 3.0], [2.0, 3.0], 1.0), [0.0, 0.0]);
    }

    #[test]
    fn a_unit_pushed_off_the_map_is_clamped_inside() {
        let low = [-2048.0, -2048.0];
        assert_eq!(
            clamp_to_map([3000.0, -2048.0], low, 4096.0),
            [2047.99, -2047.99]
        );
        assert_eq!(
            clamp_to_map([f32::NAN, f32::INFINITY], low, 4096.0),
            [0.0, 0.0]
        );
    }
}
