//! When a game's Settings row has an effect: what a condition must hold, and
//! which conditions the screen can apply.

use crate::help::{Offered, RowId, fixed_values, has_choices};

/// The row has an effect only while another row shows one of these values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowCondition {
    /// The row whose shown value decides. It needs choices: the Mode, VSync,
    /// Reduce motion, Preset or a game row.
    pub row: RowId,
    /// Its stored values under which the conditional row can be changed.
    pub values: Vec<String>,
    /// The one line the grey row shows, such as "Only with Golden light off".
    pub reason: String,
}

/// The conditions, each on a game row's key, in the order they were given.
#[derive(Clone, Debug, Default)]
pub(crate) struct ConditionBook(Vec<(String, RowCondition)>);

impl ConditionBook {
    pub(crate) fn add(&mut self, key: &str, condition: RowCondition) -> Result<(), String> {
        check(key, &condition)?;
        if self.get(key).is_some() {
            return Err(format!("game row {key:?} already has a condition"));
        }
        self.check_no_chain(key, &condition)?;
        self.0.push((key.to_owned(), condition));
        Ok(())
    }

    /// The condition on the game row `key`.
    pub(crate) fn get(&self, key: &str) -> Option<&RowCondition> {
        let mut entries = self.0.iter();
        entries
            .find(|(known, _)| known == key)
            .map(|(_, condition)| condition)
    }

    /// The conditions the screen can apply. One with a problem is left out, so
    /// that a mistake never locks a row.
    pub(crate) fn applicable(&self, offered: &[Offered]) -> Self {
        let entries = self.0.iter();
        let sound = entries.filter(|(key, condition)| faults(key, condition, offered).is_empty());
        Self(sound.cloned().collect())
    }

    /// One line for each row or value of a condition that the screen does not
    /// offer.
    pub(crate) fn problems(&self, offered: &[Offered]) -> Vec<String> {
        let entries = self.0.iter();
        entries
            .flat_map(|(key, condition)| faults(key, condition, offered))
            .collect()
    }

    /// Neither end of the new condition may already be the other end of one.
    fn check_no_chain(&self, key: &str, condition: &RowCondition) -> Result<(), String> {
        if let RowId::GameRow(other) = &condition.row
            && self.get(other).is_some()
        {
            return Err(format!(
                "game row {key:?} cannot depend on {other:?}, which has a condition itself"
            ));
        }
        let own = RowId::GameRow(key.to_owned());
        if self.0.iter().any(|(_, known)| known.row == own) {
            return Err(format!(
                "game row {key:?} cannot have a condition: another row's condition depends on it"
            ));
        }
        Ok(())
    }
}

/// What can be told without the screen and without the other conditions.
fn check(key: &str, condition: &RowCondition) -> Result<(), String> {
    let row = &condition.row;
    if condition.values.is_empty() {
        return Err(format!("the condition of game row {key:?} has no values"));
    }
    if condition.reason.trim().is_empty() {
        return Err(format!(
            "the condition of game row {key:?} has a blank reason"
        ));
    }
    // It would make the row taller: unwrapped text still breaks at these.
    if condition.reason.contains(is_line_break) {
        return Err(format!(
            "the condition of game row {key:?} has a line break in its reason"
        ));
    }
    if *row == RowId::GameRow(key.to_owned()) {
        return Err(format!("game row {key:?} cannot depend on itself"));
    }
    if !has_choices(row) {
        return Err(format!("{row:?} has no choices to depend on"));
    }
    let Some(known) = fixed_values(row) else {
        return Ok(());
    };
    match condition.values.iter().find(|value| !known.contains(value)) {
        Some(value) => Err(format!("{row:?} never offers the choice {value:?}")),
        None => Ok(()),
    }
}

fn is_line_break(character: char) -> bool {
    matches!(
        character,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// What only the screen can tell of one condition: whether it has both rows,
/// and every value.
fn faults(key: &str, condition: &RowCondition, offered: &[Offered]) -> Vec<String> {
    let find = |row: &RowId| offered.iter().find(|known| known.row == *row);
    let own = RowId::GameRow(key.to_owned());
    let mut faults = Vec::new();
    if find(&own).is_none() {
        faults.push(format!(
            "settings: {own:?} has a condition, but the screen has no such row"
        ));
    }
    let row = &condition.row;
    let Some(other) = find(row) else {
        faults.push(format!(
            "settings: {own:?} depends on {row:?}, but the screen has no such row"
        ));
        return faults;
    };
    let unknown = condition
        .values
        .iter()
        .filter(|value| !other.values.contains(value));
    faults.extend(unknown.map(|value| {
        format!(
            "settings: {own:?} depends on the choice {value:?} of {row:?}, which it does not offer"
        )
    }));
    faults
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(key: &str) -> RowId {
        RowId::GameRow(key.into())
    }

    fn when(row: RowId, values: &[&str]) -> RowCondition {
        RowCondition {
            row,
            values: values.iter().map(|&value| value.into()).collect(),
            reason: "Only with Golden light off".into(),
        }
    }

    fn offered(row: RowId, values: &[&str]) -> Offered {
        Offered {
            row,
            values: values.iter().map(|&value| value.into()).collect(),
        }
    }

    fn refused(key: &str, condition: RowCondition) -> String {
        ConditionBook::default()
            .add(key, condition)
            .expect_err("refused")
    }

    #[test]
    fn a_condition_without_values_or_reason_is_refused() {
        assert!(refused("shadows", when(game("light"), &[])).contains("no values"));
        let mut blank = when(game("light"), &["off"]);
        blank.reason = "  ".into();
        assert!(refused("shadows", blank).contains("blank"));
    }

    #[test]
    fn a_reason_with_a_line_break_is_refused() {
        let breaks = [
            '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
        ];
        for line_break in breaks {
            let mut broken = when(game("light"), &["off"]);
            broken.reason = format!("Only with{line_break}Golden light off");
            let error = refused("shadows", broken);
            assert!(error.contains("line break"), "{line_break:?}: {error}");
        }
    }

    #[test]
    fn a_row_cannot_depend_on_itself() {
        let error = refused("shadows", when(game("shadows"), &["off"]));
        assert!(error.contains("itself"), "{error}");
    }

    #[test]
    fn a_row_without_choices_decides_nothing() {
        let rows = [
            RowId::Master,
            RowId::Resolution,
            RowId::Volume("music".into()),
            RowId::Action("jump".into()),
        ];
        for row in rows {
            let error = refused("shadows", when(row, &["1"]));
            assert!(error.contains("no choices"), "{error}");
        }
    }

    #[test]
    fn a_value_no_mode_or_switch_has_is_refused_at_once() {
        for row in [RowId::Mode, RowId::VSync, RowId::ReduceMotion] {
            let error = refused("shadows", when(row, &["maybe"]));
            assert!(error.contains("never offers"), "{error}");
        }
    }

    #[test]
    fn a_second_condition_for_a_row_is_refused_and_the_first_stays() {
        let mut book = ConditionBook::default();
        book.add("shadows", when(game("light"), &["off"])).unwrap();
        let error = book
            .add("shadows", when(RowId::VSync, &["on"]))
            .unwrap_err();
        assert!(error.contains("already"), "{error}");
        assert_eq!(book.get("shadows").unwrap().row, game("light"));
    }

    #[test]
    fn a_chain_is_refused_from_either_end() {
        let mut book = ConditionBook::default();
        book.add("shadows", when(game("light"), &["off"])).unwrap();
        let after = book.add("softness", when(game("shadows"), &["on"]));
        assert!(after.unwrap_err().contains("condition itself"));
        let before = book.add("light", when(RowId::VSync, &["on"]));
        assert!(before.unwrap_err().contains("depends on it"));
        assert!(book.get("softness").is_none() && book.get("light").is_none());
    }

    #[test]
    fn two_rows_may_depend_on_one() {
        let mut book = ConditionBook::default();
        book.add("shadows", when(game("light"), &["off"])).unwrap();
        book.add("softness", when(game("light"), &["off"])).unwrap();
    }

    #[test]
    fn what_the_screen_lacks_is_a_problem_and_greys_nothing() {
        let mut book = ConditionBook::default();
        book.add("gone", when(game("light"), &["off"])).unwrap();
        book.add("shadows", when(game("nothing"), &["off"]))
            .unwrap();
        book.add("softness", when(game("light"), &["off", "dim"]))
            .unwrap();
        book.add("bloom", when(game("light"), &["off"])).unwrap();
        let rows = [
            offered(game("light"), &["off", "on"]),
            offered(game("shadows"), &["off", "on"]),
            offered(game("softness"), &["off", "on"]),
            offered(game("bloom"), &["off", "on"]),
        ];
        let problems = book.problems(&rows);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].contains("gone"), "{problems:?}");
        assert!(problems[1].contains("nothing"), "{problems:?}");
        assert!(problems[2].contains("\"dim\""), "{problems:?}");
        let applicable = book.applicable(&rows);
        let kept =
            ["gone", "shadows", "softness", "bloom"].map(|key| applicable.get(key).is_some());
        assert_eq!(kept, [false, false, false, true]);
    }
}
