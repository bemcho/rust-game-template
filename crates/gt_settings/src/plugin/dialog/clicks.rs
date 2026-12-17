//! How a click gets into a dialog. A click acts at once and the dialog is drawn
//! again in the same frame, so the second half of a double click can land on
//! something the player never saw: an answer, or a window that opened over the
//! dialog.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::picking::PickingSettings;
use bevy::picking::events::Pointer;
use bevy::prelude::*;

use super::{DialogInputs, QueuedInput};
use crate::dialog::DialogInput;

/// How far the pointer may slip between the two halves of a double click, in its
/// logical pixels. Desktops allow 4 or 5. Twice that forgives a hasty hand, and is
/// less than the gap of 12 between two stock buttons: going on to another one acts.
/// Stock rows are only 4 apart, so quick clicks on the edges of two neighbours count
/// as one double click. It is meant for a mouse: two taps of a finger often land
/// further apart, and then both act.
const SAME_PLACE_PX: f32 = 10.0;

/// The last primary click queued for a dialog. Kept apart from the dialogs: the
/// node is gone by the second half of a double click, and its dialog may be too.
#[derive(Resource, Default)]
pub(super) struct LastClick(Option<QueuedClick>);

struct QueuedClick {
    node: Entity,
    position: Vec2,
    /// When it was released, or the last further click of the same burst, which was dropped.
    at: Duration,
}

/// Queues the clicks on dialogs, apart from those meant for what stood there before.
#[derive(SystemParam)]
pub(super) struct DialogClicks<'w> {
    inputs: ResMut<'w, DialogInputs>,
    last: ResMut<'w, LastClick>,
    picking: Res<'w, PickingSettings>,
    /// Runs on while the game is paused, as it is under most dialogs.
    time: Res<'w, Time<Real>>,
}

impl DialogClicks<'_> {
    /// Takes `click`, which goes no further, as `input` for `dialog`.
    pub(super) fn queue(
        &mut self,
        click: &mut On<PointerClick>,
        dialog: Entity,
        input: DialogInput,
    ) {
        click.propagate(false);
        if click.button != PointerButton::Primary {
            return;
        }
        let at = self.time.elapsed();
        if self.meant_for_an_earlier_node(click.entity, &click.pointer, click.duration) {
            // The third of a triple click is measured from this one.
            if let Some(last) = &mut self.last.0 {
                last.at = at;
            }
            return;
        }
        self.last.0 = Some(QueuedClick {
            node: click.entity,
            position: click.pointer.position,
            at,
        });
        self.inputs.0.push((dialog, QueuedInput::Menu(input, None)));
    }

    /// Whether `node` has taken the place of the one that the first half of this
    /// double click was made on. A node that still stands may be clicked as fast as
    /// the player likes. The pointer's id does not count: a finger has a new one at
    /// each touch. The press decides, `held` ago, so a button held down or a late
    /// frame does not turn the second half into a click of its own.
    pub(super) fn meant_for_an_earlier_node(
        &self,
        node: Entity,
        pointer: &Pointer,
        held: Duration,
    ) -> bool {
        let pressed_at = self.time.elapsed().saturating_sub(held);
        self.last.0.as_ref().is_some_and(|last| {
            last.node != node
                && last.position.distance(pointer.position) <= SAME_PLACE_PX
                && pressed_at.saturating_sub(last.at) <= self.picking.multi_click_interval
        })
    }
}
