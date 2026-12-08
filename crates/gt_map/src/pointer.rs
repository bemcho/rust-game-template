//! Who owns the pointer, and whether a press was a click or a drag.

/// One of the two views of the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapPanel {
    /// The map in the node the game places.
    Minimap,
    /// The map over the whole window.
    Full,
}

/// How far, in frame shares, a held pointer may stray from its press and still
/// click.
pub(crate) const CLICK_SLOP: f32 = 0.005;

/// A press on a panel, followed until its release.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gesture {
    start: [f32; 2],
    world: [f32; 2],
    last: [f32; 2],
    dragging: bool,
    left_panel: bool,
}

impl Gesture {
    /// A press at the frame share `at` and its world point, not yet a drag.
    pub fn press(at: [f32; 2], world: [f32; 2]) -> Gesture {
        Gesture {
            start: at,
            world,
            last: at,
            dragging: false,
            left_panel: false,
        }
    }

    /// The pan since the last pan (at first, since the press), once the pointer
    /// has gone past [`CLICK_SLOP`] from the press.
    pub fn moved(&mut self, at: [f32; 2]) -> Option<[f32; 2]> {
        self.dragging |= (at[0] - self.start[0]).hypot(at[1] - self.start[1]) > CLICK_SLOP;
        if !self.dragging {
            return None;
        }
        let delta = [at[0] - self.last[0], at[1] - self.last[1]];
        self.last = at;
        Some(delta)
    }

    /// Leaving the panel disqualifies a click, even if the pointer returns.
    pub fn leave_panel(&mut self) {
        self.left_panel = true;
    }

    /// The pressed world point if it never dragged or left the panel: a click.
    pub fn release(self) -> Option<[f32; 2]> {
        (!self.dragging && !self.left_panel).then_some(self.world)
    }
}

/// Who a held press belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Hold {
    /// No press is held.
    #[default]
    Free,
    /// The press began on this panel: the pointer stays the map's.
    Map(MapPanel),
    /// The press began off the maps: the pointer stays the game's.
    World,
}

/// The next hold, and the panel that owns the pointer this frame. `over` is the
/// panel under the pointer; `pressed` and `just_pressed` are about any button.
pub(crate) fn owner(
    hold: Hold,
    over: Option<MapPanel>,
    pressed: bool,
    just_pressed: bool,
) -> (Hold, Option<MapPanel>) {
    let hold = match hold {
        Hold::Free if just_pressed => over.map_or(Hold::World, Hold::Map),
        held => held,
    };
    let panel = match hold {
        Hold::Free => over,
        Hold::Map(panel) => Some(panel),
        Hold::World => None,
    };
    // Cleared after `panel` is read: the frame of the release (which may be the
    // frame of the press) still belongs to whoever held it.
    let next = if pressed { hold } else { Hold::Free };
    (next, panel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_and_release_in_place_is_a_click() {
        let mut g = Gesture::press([0.5, 0.5], [10.0, 20.0]);
        assert_eq!(g.moved([0.503, 0.5]), None);
        assert_eq!(g.release(), Some([10.0, 20.0]));
    }

    #[test]
    fn past_the_slop_it_is_a_drag_with_exact_deltas() {
        let mut g = Gesture::press([0.5, 0.5], [10.0, 20.0]);
        assert_eq!(g.moved([0.502, 0.5]), None);
        let near = |d: [f32; 2], x: f32, y: f32| (d[0] - x).abs() < 1e-6 && (d[1] - y).abs() < 1e-6;
        let first = g.moved([0.51, 0.5]).unwrap();
        assert!(near(first, 0.01, 0.0), "from the press point: {first:?}");
        let next = g.moved([0.52, 0.51]).unwrap();
        assert!(near(next, 0.01, 0.01), "from the last move: {next:?}");
        assert_eq!(g.release(), None);
    }

    #[test]
    fn a_press_and_release_in_one_frame_is_a_click() {
        assert_eq!(
            Gesture::press([0.2, 0.7], [10.0, 20.0]).release(),
            Some([10.0, 20.0])
        );
    }

    #[test]
    fn a_press_keeps_the_pointer_where_it_began() {
        use MapPanel::Minimap;
        let over = Some(Minimap);
        // Hover.
        assert_eq!(owner(Hold::Free, over, false, false), (Hold::Free, over));
        // A world press, then dragged over the map. The release is still the
        // game's, so a selection box ends; the next frame is a hover.
        assert_eq!(owner(Hold::Free, None, true, true), (Hold::World, None));
        assert_eq!(owner(Hold::World, over, true, false), (Hold::World, None));
        assert_eq!(owner(Hold::World, over, false, false), (Hold::Free, None));
        // A map press, then dragged off and released: all of it is the map's.
        let held = Hold::Map(Minimap);
        assert_eq!(owner(Hold::Free, over, true, true), (held, over));
        assert_eq!(owner(held, None, true, false), (held, over));
        assert_eq!(owner(held, None, false, false), (Hold::Free, over));
        // Press and release in one frame.
        assert_eq!(owner(Hold::Free, over, false, true), (Hold::Free, over));
    }
}
