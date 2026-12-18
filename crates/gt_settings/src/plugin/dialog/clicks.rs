//! How a click gets into a dialog. A click acts at once and the dialog is drawn
//! again in the same frame, so the second half of a double click can land on
//! something the player never saw: an answer, or a window that opened over the
//! dialog.

use std::collections::HashMap;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::picking::PickingSettings;
use bevy::picking::pointer::PointerId;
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
    /// Where and when it was released, or the last further click of the same burst,
    /// which was dropped.
    position: Vec2,
    at: Duration,
}

/// The node under each pointer's last press on a dialog, if that press was meant
/// for what stood there before. The click takes it, and the pointer's next press on
/// an input of a dialog replaces it.
#[derive(Resource, Default)]
pub(super) struct RefusedPresses(HashMap<PointerId, Entity>);

/// Queues the clicks on dialogs, apart from those meant for what stood there before.
#[derive(SystemParam)]
pub(super) struct DialogClicks<'w> {
    inputs: ResMut<'w, DialogInputs>,
    last: ResMut<'w, LastClick>,
    refused: ResMut<'w, RefusedPresses>,
    picking: Res<'w, PickingSettings>,
    /// Runs on while the game is paused, as it is under most dialogs.
    time: Res<'w, Time<Real>>,
}

impl DialogClicks<'_> {
    /// Decides whether the click that `press` begins is refused, and says so. The
    /// player aims at the press: how long the button is held then, and where it is
    /// let go, change nothing.
    pub(super) fn judge(&mut self, press: &PointerPress) -> bool {
        let refused = self.meant_for_an_earlier_node(press);
        if refused {
            self.refused.0.insert(press.pointer.id, press.entity);
        } else {
            self.refused.0.remove(&press.pointer.id);
        }
        refused
    }

    /// Takes `click`, which goes no further, as `input` for `dialog`, unless its press
    /// was refused. One without a press acts: picking sends none, only code does.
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
        let position = click.pointer.position;
        let at = self.time.elapsed();
        if self.refused.0.remove(&click.pointer.id) == Some(click.entity) {
            // The third of a triple click is measured from this one.
            if let Some(last) = &mut self.last.0 {
                last.position = position;
                last.at = at;
            }
            return;
        }
        self.last.0 = Some(QueuedClick {
            node: click.entity,
            position,
            at,
        });
        self.inputs.0.push((dialog, QueuedInput::Menu(input, None)));
    }

    /// Whether the pressed node has taken the place of the one that the first half of
    /// this double click was made on. A node that still stands may be clicked as fast
    /// as the player likes. The pointer's id does not count: a finger has a new one at
    /// each touch. A press counts from the frame that reads it, so a late frame before
    /// that can still make the second half a click of its own.
    fn meant_for_an_earlier_node(&self, press: &PointerPress) -> bool {
        self.last.0.as_ref().is_some_and(|last| {
            last.node != press.entity
                && last.position.distance(press.pointer.position) <= SAME_PLACE_PX
                && self.time.elapsed().saturating_sub(last.at) <= self.picking.multi_click_interval
        })
    }
}
