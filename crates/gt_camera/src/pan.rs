//! Which way a cursor at the edge of the window pans.

/// The pan a cursor asks for from within `margin` of an edge of a window of
/// this `size`: `[right, forward]`, each -1, 0 or 1. The cursor is in window
/// coordinates, y down, so the top edge is forward. No cursor, a cursor outside
/// the window, or a margin that is not positive and finite, asks for none.
pub fn edge_direction(cursor: Option<[f32; 2]>, size: [f32; 2], margin: f32) -> [f32; 2] {
    let Some([x, y]) = cursor else {
        return [0.0; 2];
    };
    let inside = (0.0..=size[0]).contains(&x) && (0.0..=size[1]).contains(&y);
    if !(inside && margin > 0.0 && margin.is_finite()) {
        return [0.0; 2];
    }
    // -1 near the start of a side, 1 near its end.
    let side = |at: f32, length: f32| {
        if at <= margin {
            -1.0
        } else if at >= length - margin {
            1.0
        } else {
            0.0
        }
    };
    [side(x, size[0]), -side(y, size[1])]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f32; 2] = [800.0, 600.0];

    #[test]
    fn edges_give_directions() {
        assert_eq!(edge_direction(Some([2.0, 300.0]), SIZE, 10.0), [-1.0, 0.0]);
        assert_eq!(edge_direction(Some([799.0, 1.0]), SIZE, 10.0), [1.0, 1.0]);
        assert_eq!(
            edge_direction(Some([400.0, 595.0]), SIZE, 10.0),
            [0.0, -1.0]
        );
        assert_eq!(edge_direction(Some([400.0, 300.0]), SIZE, 10.0), [0.0, 0.0]);
    }

    #[test]
    fn a_cursor_outside_the_window_means_no_pan() {
        for cursor in [
            [-20.0, 300.0],
            [801.0, 300.0],
            [400.0, -1.0],
            [400.0, 601.0],
        ] {
            let direction = edge_direction(Some(cursor), SIZE, 10.0);
            assert_eq!(direction, [0.0, 0.0], "{cursor:?}");
        }
        // The window's own edges are inside it.
        assert_eq!(edge_direction(Some([800.0, 0.0]), SIZE, 10.0), [1.0, 1.0]);
    }

    #[test]
    fn no_cursor_or_no_margin_means_no_pan() {
        assert_eq!(edge_direction(None, SIZE, 10.0), [0.0, 0.0]);
        for margin in [0.0, -5.0, f32::NAN, f32::INFINITY] {
            let direction = edge_direction(Some([0.0, 0.0]), SIZE, margin);
            assert_eq!(direction, [0.0, 0.0], "margin {margin}");
        }
    }
}
