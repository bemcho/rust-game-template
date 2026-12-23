//! Where a tooltip's box goes. Everything is in logical UI pixels from the
//! window's top left corner.

/// Between the box and what it is placed by.
const GAP: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    fn grown(self, by: f32) -> Area {
        Area {
            left: self.left - by,
            top: self.top - by,
            right: self.right + by,
            bottom: self.bottom + by,
        }
    }

    pub(crate) fn contains_middle_of(&self, other: Area) -> bool {
        let x = (other.left + other.right) / 2.0;
        let y = (other.top + other.bottom) / 2.0;
        (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
    }

    pub(crate) fn overlaps(&self, (x, y): (f32, f32), (width, height): (f32, f32)) -> bool {
        x < self.right && x + width > self.left && y < self.bottom && y + height > self.top
    }
}

/// The anchor of a box that stands beside `row` rather than by the pointer:
/// right of it, their tops level.
pub(crate) fn beside_row(row: Area) -> (f32, f32) {
    (row.right, row.top - GAP)
}

/// The top left corner of a box of `box_size` by `anchor`: below and right of
/// it, flipped to the other side where it would leave the `window`, and kept
/// [`GAP`] off `keep_clear` where there is room for that. Where no place in
/// the window is clear of `keep_clear`, that wins: the box goes to its roomier
/// side and runs out of the window.
pub(crate) fn place(
    anchor: (f32, f32),
    box_size: (f32, f32),
    keep_clear: Area,
    window: (f32, f32),
) -> (f32, f32) {
    let at = (
        by_anchor(anchor.0, box_size.0, window.0),
        by_anchor(anchor.1, box_size.1, window.1),
    );
    // The gap counts as covered: else the box would hop by it while the anchor
    // moves across a row.
    if keep_clear.grown(GAP).overlaps(at, box_size) {
        clear_of(keep_clear, at, box_size, window)
    } else {
        at
    }
}

/// On one axis: after the anchor, or before it when that would leave the window.
fn by_anchor(anchor: f32, length: f32, limit: f32) -> f32 {
    let after = anchor + GAP;
    let at = if after + length <= limit {
        after
    } else {
        anchor - GAP - length
    };
    at.min(limit - length).max(0.0)
}

fn clear_of(
    keep: Area,
    (x, y): (f32, f32),
    (width, height): (f32, f32),
    window: (f32, f32),
) -> (f32, f32) {
    let below = keep.bottom + GAP;
    let above = keep.top - GAP - height;
    let right = keep.right + GAP;
    let left = keep.left - GAP - width;
    if below + height <= window.1 {
        (x, below)
    } else if above >= 0.0 {
        (x, above)
    } else if right + width <= window.0 {
        (right, y)
    } else if left >= 0.0 {
        (left, y)
    } else if !keep.overlaps((x, y), (width, height)) {
        // No side has room for the gap, but the value is clear where it is.
        (x, y)
    } else if window.1 - keep.bottom >= keep.top {
        (x, keep.bottom)
    } else {
        (x, keep.top - height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: (f32, f32) = (1280.0, 720.0);
    const SHORT: (f32, f32) = (1280.0, 200.0);
    const TINY: (f32, f32) = (400.0, 200.0);
    const BOX: (f32, f32) = (420.0, 100.0);

    fn area(left: f32, top: f32, right: f32, bottom: f32) -> Area {
        Area {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn the_box_stands_by_the_anchor_clear_of_the_value_and_inside_the_window() {
        let middle = area(600.0, 300.0, 800.0, 340.0);
        let cases = [
            ("top left", (0.0, 0.0), BOX, middle, WINDOW, (12.0, 12.0)),
            (
                "top right flips left",
                (1280.0, 0.0),
                BOX,
                middle,
                WINDOW,
                (848.0, 12.0),
            ),
            (
                "bottom left flips up",
                (0.0, 720.0),
                BOX,
                middle,
                WINDOW,
                (12.0, 608.0),
            ),
            (
                "bottom right flips both",
                (1280.0, 720.0),
                BOX,
                middle,
                WINDOW,
                (848.0, 608.0),
            ),
            (
                "on the value: below it",
                (700.0, 320.0),
                BOX,
                area(640.0, 300.0, 800.0, 340.0),
                WINDOW,
                (712.0, 352.0),
            ),
            (
                "value at the bottom: above it",
                (700.0, 690.0),
                BOX,
                area(640.0, 660.0, 800.0, 700.0),
                WINDOW,
                (712.0, 548.0),
            ),
            (
                "no room above or below: right of it",
                (700.0, 100.0),
                BOX,
                area(640.0, 60.0, 800.0, 140.0),
                SHORT,
                (812.0, 0.0),
            ),
            (
                "nor right of it: left",
                (1200.0, 100.0),
                BOX,
                area(900.0, 60.0, 1100.0, 140.0),
                SHORT,
                (468.0, 0.0),
            ),
            (
                "no room for the whole gap on any side: stays where it is clear",
                (295.0, 100.0),
                (420.0, 150.0),
                area(100.0, 40.0, 300.0, 170.0),
                (730.0, 200.0),
                (307.0, 0.0),
            ),
            (
                "no room anywhere: the value wins",
                (200.0, 75.0),
                (420.0, 150.0),
                area(100.0, 60.0, 300.0, 90.0),
                TINY,
                (0.0, 90.0),
            ),
            (
                "no room anywhere, more above: the value wins",
                (200.0, 160.0),
                (420.0, 150.0),
                area(100.0, 140.0, 300.0, 170.0),
                TINY,
                (0.0, -10.0),
            ),
        ];
        for (name, anchor, size, keep, window, expected) in cases {
            let at = place(anchor, size, keep, window);
            assert_eq!(at, expected, "{name}");
            assert!(!keep.overlaps(at, size), "{name}: covers the value");
        }
    }

    #[test]
    fn a_pointer_walking_down_a_row_moves_the_box_only_with_it_or_to_the_other_side() {
        let cases = [
            ("on the value", 700.0, 300.0, 0),
            ("beside the value", 100.0, 300.0, 0),
            ("on the value at the bottom", 700.0, 660.0, 0),
            ("beside the value, out of room below", 100.0, 590.0, 1),
        ];
        for (name, x, row_top, side_changes) in cases {
            let value = area(640.0, row_top, 800.0, row_top + 40.0);
            let walk: Vec<(f32, f32)> = (0..=40u8)
                .map(|step| row_top + f32::from(step))
                .map(|y| (y, place((x, y), BOX, value, WINDOW).1))
                .collect();
            let mut changed = 0;
            for pair in walk.windows(2) {
                let ((from_y, from), (to_y, to)) = (pair[0], pair[1]);
                if (to - from).abs() > 1.0 {
                    changed += 1;
                    assert_ne!(
                        from > from_y,
                        to > to_y,
                        "{name}: hops from {from} to {to} at {to_y}"
                    );
                }
            }
            assert_eq!(changed, side_changes, "{name}: {walk:?}");
        }
    }

    #[test]
    fn a_box_beside_a_row_stands_right_of_it_level_with_its_top() {
        let row = area(300.0, 200.0, 700.0, 230.0);
        let value = area(600.0, 200.0, 700.0, 230.0);
        assert_eq!(place(beside_row(row), BOX, value, WINDOW), (712.0, 200.0));
    }

    #[test]
    fn a_row_is_in_view_by_its_middle() {
        let view = area(0.0, 100.0, 500.0, 200.0);
        assert!(view.contains_middle_of(area(0.0, 90.0, 500.0, 120.0)));
        assert!(!view.contains_middle_of(area(0.0, 70.0, 500.0, 110.0)));
        assert!(!view.contains_middle_of(area(0.0, 190.0, 500.0, 230.0)));
    }
}
