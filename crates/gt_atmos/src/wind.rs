//! The day's breeze with gusts that come and go, and how far it bends things.

use std::f32::consts::PI;

use crate::noise::{lattice_hash, lerp, rotate_by};

/// Each slot of this many seconds may carry one gust.
pub const GUST_SLOT: f32 = 24.0;

/// Wind speed, in m/s, that bends plants and trees as far as they go; [`strength`] is the
/// speed over this, at most 1.5.
pub const FULL_BEND: f32 = 6.0;

/// The gust blowing `seconds` into the run: a swell and fade of 4–10 s in about two of
/// every three slots, from 0.0 to its peak. `seed` is the climate's.
pub fn gust(seconds: f32, seed: u32) -> f32 {
    let slot = (seconds / GUST_SLOT).floor();
    let roll = |n| lattice_hash(slot as i32, n, seed.wrapping_add(40));
    if roll(0) > 0.65 {
        return 0.0;
    }
    let length = lerp(4.0, 10.0, roll(1));
    let start = roll(2) * (GUST_SLOT - length);
    let t = (seconds - slot * GUST_SLOT - start) / length;
    if !(0.0..1.0).contains(&t) {
        return 0.0;
    }
    (PI * t).sin().powi(2) * lerp(0.6, 1.0, roll(3))
}

/// The breeze, `[x, z]` in m/s, with a `gust` (0.0 to 1.0) blowing `seconds` into the
/// run: gusts veer it a little and raise it up to 3.5 times.
pub fn velocity(breeze: [f32; 2], gust: f32, seconds: f32) -> [f32; 2] {
    let turned = rotate_by(0.35 * gust * (seconds * 0.21).sin(), breeze);
    let rise = 1.0 + 2.5 * gust;
    [turned[0] * rise, turned[1] * rise]
}

/// How far wind of this `speed` bends things: about 0.1–0.3 in a breeze, near 1.0 in a
/// strong gust.
pub fn strength(speed: f32) -> f32 {
    (speed / FULL_BEND).min(1.5)
}

/// How far, and which way, wind of `strength` (see [`strength`]) bends a plant at a 1 m
/// tip: its `direction` (a unit vector on the ground plane) times `calm` plus
/// `per_strength` for each unit of strength.
pub fn bend(direction: [f32; 2], strength: f32, calm: f32, per_strength: f32) -> [f32; 2] {
    let amount = calm + per_strength * strength;
    [direction[0] * amount, direction[1] * amount]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: u32 = 0x5EA5_0001;

    #[test]
    fn gusts_rise_and_fall_within_their_slot() {
        let mut run: Option<(f32, f32)> = None; // first and last second of a run
        let mut runs = 0;
        for step in 0..96_000 {
            let seconds = step as f32 * 0.05;
            let g = gust(seconds, SEED);
            assert!((0.0..=1.0).contains(&g), "{g} at {seconds} s");
            match (g > 0.0, run) {
                (true, None) => run = Some((seconds, seconds)),
                (true, Some((first, _))) => run = Some((first, seconds)),
                (false, Some((first, last))) => {
                    assert_eq!((first / GUST_SLOT).floor(), (last / GUST_SLOT).floor());
                    assert!(last - first <= 10.05, "{first} to {last}");
                    runs += 1;
                    run = None;
                }
                (false, None) => {}
            }
        }
        assert!(runs > 80, "{runs} gusts in 4,800 s");
    }

    #[test]
    fn about_two_slots_in_three_carry_a_gust() {
        let carrying = (0..2_000)
            .filter(|slot| {
                (0..96).any(|n| gust(*slot as f32 * GUST_SLOT + n as f32 * 0.25, SEED) > 0.0)
            })
            .count();
        let share = carrying as f32 / 2_000.0;
        assert!((0.55..0.75).contains(&share), "{share}");
    }

    #[test]
    fn a_still_breeze_stays_still_and_no_gust_leaves_it_as_it_is() {
        assert_eq!(velocity([0.0, 0.0], 0.7, 33.0), [0.0, 0.0]);
        assert_eq!(velocity([1.5, -0.5], 0.0, 12.3), [1.5, -0.5]);
    }

    #[test]
    fn a_full_gust_raises_the_breeze_three_and_a_half_times() {
        let [x, z] = velocity([2.0, 0.0], 1.0, 17.0);
        let speed = (x * x + z * z).sqrt();
        assert!((speed / 2.0 - 3.5).abs() < 1e-5, "{}", speed / 2.0);
    }

    #[test]
    fn any_seed_salts_the_gusts() {
        let g = gust(30.0, u32::MAX);
        assert!((0.0..=1.0).contains(&g));
    }

    #[test]
    fn strength_is_the_speed_over_full_bend_up_to_one_and_a_half() {
        assert_eq!(strength(3.0), 0.5);
        assert_eq!(strength(FULL_BEND), 1.0);
        assert_eq!(strength(100.0), 1.5);
    }

    #[test]
    fn the_bend_is_the_direction_times_calm_plus_strength() {
        assert_eq!(bend([1.0, 0.0], 0.0, 0.05, 0.18), [0.05, 0.0]);
        assert_eq!(
            bend([1.0, 0.0], 1.0, 0.05, 0.18)[0].to_bits(),
            (0.05_f32 + 0.18).to_bits()
        );
        // Variables, so nothing is folded at compile time: each is the inline product.
        for (direction, strength) in [
            ([0.6_f32, 0.8_f32], 0.3_f32),
            ([-1.0, 0.0], 1.5),
            ([0.0, 1.0], 0.07),
            ([-0.28, 0.96], 0.5),
            ([0.8, -0.6], 1.0),
        ] {
            let [x, z] = bend(direction, strength, 0.05, 0.18);
            let amount = 0.05_f32 + 0.18 * strength;
            assert_eq!(x.to_bits(), (direction[0] * amount).to_bits());
            assert_eq!(z.to_bits(), (direction[1] * amount).to_bits());
        }
    }
}
