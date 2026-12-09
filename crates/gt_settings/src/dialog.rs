//! A menu's keys, and a dialog's list and its yes/no question, as plain logic.

/// What a key means in a menu. [`menu_keys`](crate::menu_keys) reads them from
/// the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    Up,
    Down,
    Left,
    Right,
    /// Tab.
    Next,
    /// Shift+Tab.
    Previous,
    /// Enter.
    Confirm,
    /// Escape.
    Back,
    Delete,
}

/// One step from `at` among `count`, wrapping both ways; 0 when `count` is 0.
/// An `at` past the end counts as the last.
pub fn step(at: usize, count: usize, forward: bool) -> usize {
    if count == 0 {
        return 0;
    }
    let by = if forward { 1 } else { count - 1 };
    (at.min(count - 1) + by) % count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_wraps_both_ways_and_survives_an_empty_list() {
        assert_eq!(step(0, 4, false), 3);
        assert_eq!(step(3, 4, true), 0);
        assert_eq!(step(1, 4, true), 2);
        assert_eq!(step(0, 0, true), 0);
        // A list that shrank under the cursor steps from its new end.
        assert_eq!(step(5, 3, false), 1);
    }

    #[test]
    fn step_matches_the_screens_old_wrap() {
        for count in 1..=5 {
            for at in 0..count {
                for forward in [true, false] {
                    let by = if forward { 1 } else { count - 1 };
                    assert_eq!(step(at, count, forward), (at + by) % count);
                }
            }
        }
    }
}
