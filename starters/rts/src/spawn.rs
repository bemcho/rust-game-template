//! Where units are put and where they wander, in std types: positions are
//! `[x, z]` in metres.

/// The distance between spawned units: a large unit's 4 m and one more.
pub const SPACING: f32 = 5.0;

/// The points of a lattice of `spacing` around `centre`, in square rings going
/// outward: first the centre, then each ring by z, then x. It does not end.
pub fn spots(centre: [f32; 2], spacing: f32) -> impl Iterator<Item = [f32; 2]> {
    (0_i32..).flat_map(move |ring| {
        (-ring..=ring)
            .flat_map(move |dz| (-ring..=ring).map(move |dx| (dx, dz)))
            .filter(move |&(dx, dz)| dx.abs().max(dz.abs()) == ring)
            .map(move |(dx, dz)| {
                [
                    centre[0] + dx as f32 * spacing,
                    centre[1] + dz as f32 * spacing,
                ]
            })
    })
}

/// Whether the unit with this `index` is a large one: every `every`th is, from
/// the first on; with 0 none is.
pub fn is_large(index: usize, every: usize) -> bool {
    every > 0 && index.is_multiple_of(every)
}

/// A small seeded random number generator, so that a script runs the same
/// every time.
pub struct Lcg(u32);

impl Lcg {
    /// A generator whose numbers follow from `seed`.
    pub fn new(seed: u32) -> Self {
        // Spread out, or neighbouring seeds would start with nearly equal numbers.
        Self(seed.wrapping_mul(0x9E37_79B9))
    }

    /// The next number, in [0, 1).
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // The high bits are the random ones, and 24 of them are exact in an `f32`.
        (self.0 >> 8) as f32 / (1_u32 << 24) as f32
    }
}

/// Where `groups` of wandering units go: a point for each in the area between
/// `low` and `high`, the same for the same `seed`.
#[cfg_attr(not(test), expect(dead_code, reason = "the script will use it"))]
pub fn wander_targets(groups: usize, seed: u32, low: [f32; 2], high: [f32; 2]) -> Vec<[f32; 2]> {
    let mut random = Lcg::new(seed);
    (0..groups)
        .map(|_| [0, 1].map(|k| low[k] + random.unit() * (high[k] - low[k])))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::sites::{WANDER_HIGH, WANDER_LOW};

    #[test]
    fn spots_go_out_ring_by_ring() {
        let first: Vec<[f32; 2]> = spots([0.0, 0.0], 5.0).take(10).collect();
        assert_eq!(first[0], [0.0, 0.0]);
        let ring_one = &first[1..9];
        let distinct: HashSet<[i32; 2]> = ring_one.iter().map(|at| at.map(|c| c as i32)).collect();
        assert_eq!(distinct.len(), 8);
        assert!(!distinct.contains(&[0, 0]));
        assert!(ring_one.iter().flatten().all(|c| c.abs() <= 5.0));
        // By z, then x; and then the next ring.
        assert_eq!(ring_one[..3], [[-5.0, -5.0], [0.0, -5.0], [5.0, -5.0]]);
        assert_eq!(first[9], [-10.0, -10.0]);
    }

    #[test]
    fn every_fifth_is_large() {
        assert!(is_large(0, 5));
        assert!(!is_large(1, 5));
        assert!(is_large(5, 5));
        assert!((0..10).all(|index| !is_large(index, 0)));
        assert!((0..10).all(|index| is_large(index, 1)));
    }

    #[test]
    fn wander_targets_are_seeded_and_in_the_area() {
        let targets = |seed| wander_targets(50, seed, WANDER_LOW, WANDER_HIGH);
        assert_eq!(targets(1).len(), 50);
        assert_eq!(targets(1), targets(1));
        assert_ne!(targets(1), targets(2));
        for target in targets(1).into_iter().chain(targets(2)) {
            let inside = (0..2).all(|k| (WANDER_LOW[k]..WANDER_HIGH[k]).contains(&target[k]));
            assert!(inside, "{target:?}");
        }
    }

    /// The script seeds its wanders 1, 2, 3 and so on: they must not send the
    /// first group to nearly the same place each time.
    #[test]
    fn neighbouring_seeds_send_the_first_group_apart() {
        let first = |seed| wander_targets(1, seed, WANDER_LOW, WANDER_HIGH)[0];
        for seed in 1..5 {
            let (a, b) = (first(seed), first(seed + 1));
            let apart = (a[0] - b[0]).hypot(a[1] - b[1]);
            assert!(apart > 10.0, "seeds {seed} and the next: {a:?} {b:?}");
        }
    }
}
