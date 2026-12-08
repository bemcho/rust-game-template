//! Whether a body stands in the way ahead of a walker on the ground plane
//! (world x, z), and who passes when two walkers meet head-on.

use std::f32::consts::FRAC_1_SQRT_2;

/// A body as the way rule sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mover {
    /// Tells bodies apart, and decides who passes: the lower one.
    pub id: u64,
    pub at: [f32; 2],
    pub radius: f32,
    /// The unit direction an NPC walking a route heads in; `None` for any
    /// other body.
    pub heading: Option<[f32; 2]>,
    /// Free space an NPC keeps ahead of itself, metres; 0 = it never waits.
    pub gap: f32,
}

/// What the way ahead tells a walker to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// Walk on.
    Clear,
    /// Stand until the way clears.
    Wait,
    /// Walk on, to the [`pass_right`] of the heading.
    PassRight,
}

/// Whether a body at `other` stands in the corridor ahead of a walker at `at`:
/// as wide as both bodies, and reaching `gap` past where they would touch.
/// `heading` is a unit vector.
pub(crate) fn in_corridor(
    at: [f32; 2],
    heading: [f32; 2],
    radius: f32,
    gap: f32,
    other: [f32; 2],
    other_radius: f32,
) -> bool {
    let offset = [other[0] - at[0], other[1] - at[1]];
    let ahead = offset[0] * heading[0] + offset[1] * heading[1];
    let beside = (offset[0] * heading[1] - offset[1] * heading[0]).abs();
    let radii = radius + other_radius;
    ahead > 0.0 && ahead <= radii + gap && beside < radii
}

/// What `me`, heading the unit way `heading`, does about `others`. `me.heading`
/// is not read. A body in its corridor makes it wait, unless that is an NPC it
/// meets head-on and `me` has the lower id: then `me` passes it. Head-on means
/// the NPC has `me` in its own corridor, or heads against `heading`; the latter
/// holds on while `me`, stepping aside, has already left that corridor.
pub(crate) fn way(me: &Mover, heading: [f32; 2], others: impl IntoIterator<Item = Mover>) -> Way {
    // A gap of 0 means it never waits, even for a body it overlaps.
    if me.gap == 0.0 {
        return Way::Clear;
    }
    let mut answer = Way::Clear;
    for other in others {
        let in_the_way = other.id != me.id
            && in_corridor(me.at, heading, me.radius, me.gap, other.at, other.radius);
        if !in_the_way {
            continue;
        }
        let head_on = other.heading.is_some_and(|theirs| {
            let against = heading[0] * theirs[0] + heading[1] * theirs[1] < 0.0;
            against || in_corridor(other.at, theirs, other.radius, other.gap, me.at, me.radius)
        });
        if !(head_on && me.id < other.id) {
            return Way::Wait;
        }
        answer = Way::PassRight;
    }
    answer
}

/// The unit vector 45 degrees right of the unit vector `heading`.
pub(crate) fn pass_right([x, z]: [f32; 2]) -> [f32; 2] {
    // Right of (x, z) is (-z, x): half way to it, scaled back to length 1.
    [(x - z) * FRAC_1_SQRT_2, (z + x) * FRAC_1_SQRT_2]
}

#[cfg(test)]
mod tests {
    use super::*;

    const AHEAD: [f32; 2] = [1.0, 0.0];
    const BACK: [f32; 2] = [-1.0, 0.0];

    /// Radius 0.5 m, keeping 1.2 m free ahead.
    fn npc(id: u64, x: f32, heading: [f32; 2]) -> Mover {
        Mover {
            id,
            at: [x, 0.0],
            radius: 0.5,
            heading: Some(heading),
            gap: 1.2,
        }
    }

    /// A body that is not an NPC on a route.
    fn body(id: u64, x: f32) -> Mover {
        Mover {
            id,
            at: [x, 0.0],
            radius: 0.5,
            heading: None,
            gap: 0.0,
        }
    }

    #[test]
    fn the_corridor() {
        let holds = |other, radius| in_corridor([0.0, 0.0], AHEAD, 0.5, 1.2, other, radius);

        assert!(holds([2.0, 0.0], 0.5));
        assert!(!holds([2.3, 0.0], 0.5), "past the gap");
        assert!(!holds([-1.0, 0.0], 0.5), "behind");
        assert!(holds([1.0, 0.9], 0.5));
        assert!(!holds([1.0, 1.1], 0.5), "beside");
        assert!(holds([1.0, 2.0], 3.0), "a large body reaches in");
    }

    #[test]
    fn the_corridor_turns_with_the_heading() {
        const DIAGONAL: [f32; 2] = [FRAC_1_SQRT_2, FRAC_1_SQRT_2];
        let holds = |other| in_corridor([0.0, 0.0], DIAGONAL, 0.5, 1.2, other, 0.5);

        assert!(holds([1.0, 1.0]));
        assert!(holds([0.0, 1.2]), "ahead by its z alone");
        assert!(!holds([-1.0, -1.0]), "behind");
    }

    #[test]
    fn a_body_ahead_makes_it_wait() {
        let me = npc(1, 0.0, AHEAD);

        assert_eq!(way(&me, AHEAD, [body(2, 1.5)]), Way::Wait);
        assert_eq!(way(&me, AHEAD, [body(2, 5.0)]), Way::Clear);
    }

    #[test]
    fn only_the_lower_entity_passes_and_only_head_on() {
        let low = npc(1, 0.0, AHEAD);
        let high = npc(2, 1.5, BACK);
        assert_eq!(way(&low, AHEAD, [high]), Way::PassRight);
        assert_eq!(way(&high, BACK, [low]), Way::Wait);

        // Both walking the same way: the rear one waits, whatever its id.
        for (rear, front) in [(1, 2), (2, 1)] {
            let rear = npc(rear, 0.0, AHEAD);
            let front = npc(front, 1.5, AHEAD);
            assert_eq!(way(&rear, AHEAD, [front]), Way::Wait);
        }

        let parked = body(3, 1.0);
        assert_eq!(way(&low, AHEAD, [high, parked]), Way::Wait);
        assert_eq!(way(&low, AHEAD, [parked, high]), Way::Wait);
    }

    #[test]
    fn a_passer_passes_on_after_leaving_the_others_corridor() {
        // Stepped aside, and heading back to its point at (10, 0).
        let [x, z] = [9.0_f32, -1.05];
        let heading = [x / x.hypot(z), z / x.hypot(z)];
        let me = Mover {
            at: [1.0, 1.05],
            ..npc(1, 0.0, heading)
        };
        let other = npc(2, 2.2, BACK);
        assert!(!in_corridor(other.at, BACK, 0.5, 1.2, me.at, 0.5));

        assert_eq!(way(&me, heading, [other]), Way::PassRight);
    }

    #[test]
    fn a_crossing_npc_with_me_in_its_corridor_is_head_on() {
        // It does not head against me (the dot of the headings is 0.6), but
        // each of the two stands in the other's corridor.
        let other = Mover {
            at: [0.5, 0.9],
            ..npc(2, 0.0, [0.6, -0.8])
        };

        assert_eq!(way(&npc(1, 0.0, AHEAD), AHEAD, [other]), Way::PassRight);
    }

    #[test]
    fn head_on_does_not_depend_on_the_others_gap() {
        // It never waits, so its corridor ends where the two would touch.
        let other = Mover {
            gap: 0.0,
            ..npc(2, 1.5, BACK)
        };

        assert_eq!(way(&npc(1, 0.0, AHEAD), AHEAD, [other]), Way::PassRight);
    }

    #[test]
    fn pass_right_turns_right() {
        // 0.7071, the x and z of a unit vector at 45 degrees.
        const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
        // Right of -z is +x.
        for (heading, expected) in [([0.0, -1.0], [HALF, -HALF]), ([1.0, 0.0], [HALF, HALF])] {
            let [x, z] = pass_right(heading);
            assert!(
                (x - expected[0]).abs() < 1e-4 && (z - expected[1]).abs() < 1e-4,
                "{heading:?} turned to {:?}",
                [x, z]
            );
        }
    }

    #[test]
    fn i_am_not_in_my_own_way() {
        let me = npc(1, 0.0, AHEAD);

        // Filed a little ahead, as an index a frame old would have it.
        assert_eq!(way(&me, AHEAD, [npc(1, 1.0, AHEAD)]), Way::Clear);
    }

    #[test]
    fn a_zero_gap_never_waits() {
        let me = Mover {
            gap: 0.0,
            ..npc(2, 0.0, AHEAD)
        };

        assert_eq!(way(&me, AHEAD, [body(3, 0.5)]), Way::Clear);
        assert_eq!(way(&me, AHEAD, [npc(1, 0.5, BACK)]), Way::Clear);
    }
}
