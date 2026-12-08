//! The pointer rule of the UI stack.

/// `held`: one entry per mouse button with a press in progress, true when that
/// press began on the world. A press stays where it began; with none held, the
/// hover decides.
pub(crate) fn pointer_is_worlds(held: &[bool], window_hovered: bool) -> bool {
    if held.is_empty() {
        window_hovered
    } else {
        held.contains(&true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_nothing_held_the_hover_decides() {
        assert!(pointer_is_worlds(&[], true));
        assert!(!pointer_is_worlds(&[], false));
    }

    #[test]
    fn a_held_press_stays_where_it_began() {
        assert!(pointer_is_worlds(&[true], false)); // began on the world, now over a panel
        assert!(!pointer_is_worlds(&[false], true)); // began on a panel, now over the world
    }

    #[test]
    fn any_held_press_on_the_world_gives_it_the_pointer() {
        assert!(pointer_is_worlds(&[false, true], false));
    }
}
