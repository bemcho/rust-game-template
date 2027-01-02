//! Tooltips: a box saying what the thing under the pointer, or the one the
//! keys selected, does. `tip_box` is the box, `screen_rows` speaks for the
//! Settings screen's rows and `nodes` for a game's own UI nodes.

mod nodes;
mod screen_rows;
mod tip_box;

use bevy::math::Vec2;
use bevy::picking::pointer::PointerAction;

pub use nodes::{
    TOOLTIP_Z, Tooltip, TooltipKeepsClear, TooltipPlugin, TooltipSelection, TooltipsEnabled,
};
pub use screen_rows::{RowHelps, rows_without_help};
pub(super) use screen_rows::{
    ScreenTooltip, ValueSide, any_row_described, hear_input, offered_rows, show_box,
};
#[cfg(test)]
pub(super) use tip_box::{TooltipBox, TooltipLine};

/// Which input was used last: it decides what speaks. Opening a menu counts as
/// the keys, so its selected entry speaks until the pointer moves.
#[derive(Clone, Copy, Default)]
enum Source {
    Pointer,
    #[default]
    Keys,
}

/// Whether this is the pointer being used: moved, pressed or scrolled.
fn uses_pointer(action: &PointerAction) -> bool {
    match *action {
        PointerAction::Move { delta } => delta != Vec2::ZERO,
        PointerAction::Press(_) | PointerAction::Scroll { .. } => true,
        PointerAction::Release(_) | PointerAction::Cancel => false,
    }
}
