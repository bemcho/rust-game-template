//! Which game rows of the Settings screen have an effect only while another row
//! shows one of some values.

use bevy::prelude::*;

use super::Binding;
use super::tooltip::offered_rows;
use crate::condition::{ConditionBook, RowCondition};
use crate::menu::Menu;

/// When the game's Settings rows have an effect, added by
/// [`super::SettingsPlugin`]. Register in a startup system. A row without a
/// condition is always normal; one whose condition is not met is grey, cannot
/// be changed and shows the reason. Its stored value is kept.
#[derive(Resource, Default)]
pub struct RowConditions(ConditionBook);

impl RowConditions {
    /// The game row `key`, on the Game or the Graphics tab, can be changed only
    /// while `condition.row` shows one of `condition.values`, applied or not.
    ///
    /// # Errors
    /// Refuses no values, a blank reason or one with a line break, a row that
    /// depends on itself or on a row without choices (volumes, keys, the
    /// resolution), a mode or switch value that does not exist, a second
    /// condition for `key`, and a chain: a condition on a row that another
    /// condition depends on, or that depends on a row with one.
    ///
    /// An unknown row key or choice may only be known once every row is
    /// registered: [`Self::problems`] tells those, the screen warns of each
    /// once when it opens, and such a condition greys nothing.
    pub fn enable_when(&mut self, key: &str, condition: RowCondition) -> Result<(), String> {
        self.0.add(key, condition)
    }

    /// One line for each row or value of a condition that the screen does not
    /// offer. `A` is the plugin's action type.
    ///
    /// # Panics
    /// If the world has no `SettingsPlugin<A>`.
    pub fn problems<A: Copy + Eq + Send + Sync + 'static>(world: &World) -> Vec<String> {
        world
            .resource::<Self>()
            .0
            .problems(&offered_rows::<A>(world))
    }

    pub(super) fn problems_of<A: Copy + Eq>(&self, menu: &Menu<A, Binding>) -> Vec<String> {
        self.0.problems(&menu.offered())
    }

    pub(super) fn book(&self) -> &ConditionBook {
        &self.0
    }
}
