//! Selection geometry, in screen pixels or metres on the ground.

/// Either axis must move more than this many pixels to start a box.
pub const DRAG_PIXELS: f32 = 4.0;
/// Metres added to a unit's radius for a click.
pub const PICK_SLACK: f32 = 1.0;

/// Whether `to` is far enough from `from` to count as a drag.
pub fn is_drag(from: [f32; 2], to: [f32; 2]) -> bool {
    (0..2).any(|k| (from[k] - to[k]).abs() > DRAG_PIXELS)
}

/// Whether the point lies inside the box, including its edges.
pub fn in_box(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> bool {
    (0..2).all(|k| (a[k].min(b[k])..=a[k].max(b[k])).contains(&p[k]))
}

/// Finds the unit whose grown disc contains the hit, preferring the least
/// signed distance to the disc's edge.
pub fn pick<E: Copy>(hit: [f32; 2], units: impl Iterator<Item = (E, [f32; 2], f32)>) -> Option<E> {
    units
        .filter_map(|(unit, at, radius)| {
            let edge = (hit[0] - at[0]).hypot(hit[1] - at[1]) - radius;
            (edge <= PICK_SLACK).then_some((unit, edge))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(unit, _)| unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_dragged_up_and_left_selects_the_same_units() {
        for (a, b) in [([0.0, 0.0], [10.0, 10.0]), ([10.0, 10.0], [0.0, 0.0])] {
            assert!(in_box([5.0, 5.0], a, b));
            assert!(in_box([0.0, 10.0], a, b));
            assert!(!in_box([11.0, 5.0], a, b));
        }
    }

    #[test]
    fn a_small_move_is_a_click() {
        assert!(!is_drag([0.0, 0.0], [4.0, 4.0]));
        assert!(is_drag([0.0, 0.0], [4.1, 0.0]));
        assert!(is_drag([0.0, 0.0], [0.0, -4.1]));
    }

    #[test]
    fn pick_prefers_the_unit_under_the_click() {
        let units = [('a', [0.0, 0.0], 0.5), ('b', [1.2, 0.0], 2.0)];
        // Both discs contain this point; b has the smaller signed distance
        // to its edge (-0.9 m rather than -0.4 m).
        assert_eq!(pick([0.1, 0.0], units.into_iter()), Some('b'));
        let spread = [units[0], ('b', [2.2, 0.0], 2.0)];
        assert_eq!(pick([0.1, 0.0], spread.into_iter()), Some('a'));
        assert_eq!(pick([2.5, 0.0], units.into_iter()), Some('b'));
        assert_eq!(pick([9.0, 9.0], units.into_iter()), None);
        assert_eq!(pick([4.2, 0.0], units.into_iter()), Some('b'));
        assert_eq!(pick([4.3, 0.0], units.into_iter()), None);
    }
}
