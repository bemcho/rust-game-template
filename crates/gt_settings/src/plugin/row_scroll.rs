//! Scrolling a list by whole rows, for the settings screen and the dialogs.

use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

/// Where the player has scrolled a list to, behind the offset it shows: that is
/// always a row's top or the list's end.
#[derive(Component, Default)]
pub(super) struct RowScroll {
    /// Unsnapped logical pixels, retained across redraws of the same list.
    pub(super) wheel_y: f32,
    wheel_moved: bool,
    visible_selection: Option<usize>,
    /// Navigation, activation or capture completion wants its row in view.
    pub(super) reveal_selected: bool,
}

impl RowScroll {
    pub(super) fn wheel(&mut self, delta: f32, limit: f32) {
        self.wheel_y = (self.wheel_y - delta).clamp(0.0, limit);
        self.wheel_moved |= delta != 0.0;
    }

    /// Goes on from `offset`, following no row.
    pub(super) fn rest_at(&mut self, offset: f32) {
        self.wheel_y = offset;
        self.visible_selection = None;
    }

    /// Forgets the frame's requests once its offset is shown.
    pub(super) fn settle(&mut self) {
        self.reveal_selected = false;
        self.wheel_moved = false;
    }

    /// The offset to show for `rows`, the children of a padded column in `view`,
    /// as they are laid out while the list shows the offset `shown`. `None` while
    /// the column is scaled to nothing and has no measure.
    pub(super) fn offset(
        &mut self,
        selected: usize,
        view: &ComputedNode,
        (node, transform): (&ComputedNode, &UiGlobalTransform),
        rows: &[Entity],
        layout: &Query<(&ComputedNode, &UiGlobalTransform)>,
        shown: f32,
    ) -> Option<f32> {
        let limit = scroll_limit(view);
        let padding = node.padding();
        let to_column = transform.try_inverse()?;
        let origin = padding.min_inset.y - node.size().y / 2.0;
        let scale = view.inverse_scale_factor;
        let height = (view.size().y - padding.min_inset.y - padding.max_inset.y) * scale;
        // The column includes headers, so its child indices match the menu exactly.
        let bounds = |&entity: &Entity| {
            let (row, transform) = layout.get(entity).ok()?;
            let center = to_column.transform_point2(transform.translation).y;
            // Layout uses whole pixels. Rounding removes what a panel that is
            // still scaling up costs in precision.
            let top = (center - row.size().y / 2.0 - origin).round();
            Some((top * scale, (top + row.size().y) * scale))
        };
        let selection = rows.get(selected).and_then(bounds);
        self.wheel_y = self.wheel_y.clamp(0.0, limit);
        let wanted = self.wheel_y;
        let visible =
            |y: f32| selection.is_some_and(|(top, bottom)| y <= top && bottom <= y + height);
        let stops = rows
            .iter()
            .filter_map(bounds)
            .map(|(top, _)| top)
            .take_while(|&top| top < limit)
            .chain([limit]);
        let nearest = |target: f32, follow: bool| {
            stops
                .clone()
                .filter(|&y| !follow || visible(y))
                .min_by(|a, b| (a - target).abs().total_cmp(&(b - target).abs()))
                .unwrap_or_else(|| selection.map_or(limit, |(top, _)| top.min(limit)))
        };
        // Compare both positions in the new layout so a shifted row is not a wheel step.
        let stop = nearest(wanted, false);
        let moved = self.wheel_moved && wanted != shown && stop != nearest(shown, false);
        let follow = self.reveal_selected || (!moved && self.visible_selection == Some(selected));
        let offset = if follow && selection.is_some() && !visible(stop) {
            nearest(wanted, true)
        } else {
            stop
        };
        self.visible_selection = visible(offset).then_some(selected);
        // Keep sub-row travel across idle frames, but resume from a navigation or layout correction.
        if self.reveal_selected || (!moved && offset != shown) {
            self.wheel_y = offset;
        }
        Some(offset)
    }
}

/// How far `view` scrolls, in logical pixels.
pub(super) fn scroll_limit(view: &ComputedNode) -> f32 {
    ((view.content_size().y - view.size().y) * view.inverse_scale_factor).max(0.0)
}
