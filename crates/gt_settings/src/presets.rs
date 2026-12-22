//! Graphics presets that carry row values: which keys each preset governs, and
//! what a change to a governed one does.

use std::collections::HashSet;

use crate::values::{Values, check_game_value, entry_value, is_file_key, is_file_value};

/// The preset the game picks itself, always the first.
pub(crate) const AUTO: &str = "Auto";

/// The preset that keeps the player's own values, after the game's.
pub(crate) const CUSTOM: &str = "Custom";

/// A game value's key, without `game.`, and the value stored for it.
pub(crate) type KeyValue = (String, String);

/// The values a game declared for the preset of this label.
pub(crate) type Declared = (String, Vec<KeyValue>);

/// What a new game value did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum GameValueChange {
    /// The preset holds the key at this value already.
    Unchanged,
    Stored,
    /// The preset held the key at another value: what it showed is now the
    /// player's own, under the preset of this index.
    MovedToCustom(usize),
}

/// The row values each preset carries. A preset governs the keys it lists.
#[derive(Clone, Debug, Default)]
pub(crate) struct Presets {
    /// By preset index; a preset past the end governs nothing.
    governed: Vec<Vec<KeyValue>>,
    /// Custom's index, when a preset carries values.
    custom: Option<usize>,
}

impl Presets {
    /// From the preset labels, `Auto` first and without Custom, and what was
    /// declared for them. The error says what was declared wrongly.
    pub(crate) fn new(labels: &[String], declared: &[Declared]) -> Result<Self, String> {
        let carries = declared.iter().any(|(_, values)| !values.is_empty());
        if carries && labels.iter().any(|label| label == CUSTOM) {
            return Err(format!(
                "the preset name {CUSTOM:?} is taken: it keeps the player's own values"
            ));
        }
        let mut governed = vec![Vec::new(); labels.len()];
        let mut seen = HashSet::new();
        for (label, values) in declared {
            if label == CUSTOM {
                return Err(format!(
                    "{CUSTOM:?} keeps the player's own values; it is given none"
                ));
            }
            let preset = labels.iter().position(|known| known == label);
            let preset = preset.ok_or_else(|| {
                format!("values are given for {label:?}, which is not a graphics preset")
            })?;
            if !seen.insert(label) {
                return Err(format!("graphics preset {label:?} is given values twice"));
            }
            check_values(label, values)?;
            governed[preset].clone_from(values);
        }
        Ok(Self {
            governed,
            custom: carries.then_some(labels.len()),
        })
    }

    pub(crate) fn custom(&self) -> Option<usize> {
        self.custom
    }

    /// What the preset governs, with its values, in the order declared.
    pub(crate) fn governed(&self, preset: usize) -> &[KeyValue] {
        self.governed.get(preset).map_or(&[], Vec::as_slice)
    }

    /// The value the preset holds `key` at, if it governs it.
    pub(crate) fn value(&self, preset: usize, key: &str) -> Option<&str> {
        entry_value(self.governed(preset), key)
    }

    /// What becomes the player's own when a key the preset governs is changed:
    /// Custom's index, and everything the preset governs as `shown` says its
    /// rows show it. Only for a preset that governs something.
    pub(crate) fn take_over(
        &self,
        preset: usize,
        shown: impl Fn(&str, &str) -> String,
    ) -> (usize, Vec<KeyValue>) {
        let custom = self
            .custom
            .expect("only a preset with values governs, and Custom comes with them");
        let governed = self.governed(preset).iter();
        let taken = governed.map(|(key, value)| (key.clone(), shown(key, value)));
        (custom, taken.collect())
    }

    /// Takes a new game value into `values`. A refused one changes nothing.
    pub(crate) fn change(
        &self,
        values: &mut Values,
        key: &str,
        value: &str,
        shown: impl Fn(&str, &str) -> String,
    ) -> Result<GameValueChange, String> {
        check_game_value(key, value)?;
        let Some(held) = self.value(values.preset, key) else {
            values.set_game_value(key, value)?;
            return Ok(GameValueChange::Stored);
        };
        if held == value {
            return Ok(GameValueChange::Unchanged);
        }
        let (custom, taken) = self.take_over(values.preset, shown);
        for (key, value) in taken {
            values.set_game_value(&key, &value)?;
        }
        values.set_game_value(key, value)?;
        values.preset = custom;
        Ok(GameValueChange::MovedToCustom(custom))
    }
}

/// Refuses a key or value the file could not hold, and a key given twice.
fn check_values(label: &str, values: &[KeyValue]) -> Result<(), String> {
    let mut keys = HashSet::new();
    for (key, value) in values {
        let trimmed = value.trim() == value;
        if !is_file_key(key) || !is_file_value(value) || !trimmed {
            return Err(format!(
                "graphics preset {label:?}: the file cannot hold the key {key:?} with {value:?}"
            ));
        }
        if !keys.insert(key) {
            return Err(format!("graphics preset {label:?} is given {key:?} twice"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::{Defaults, Schema};

    const AUTO_PRESET: usize = 0;
    const LOW: usize = 1;
    const HIGH: usize = 2;
    const AFTER_HIGH: usize = 3;

    fn labels(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.into()).collect()
    }

    fn pairs(pairs: &[(&str, &str)]) -> Vec<KeyValue> {
        pairs
            .iter()
            .map(|&(key, value)| (key.into(), value.into()))
            .collect()
    }

    fn declared(label: &str, values: &[(&str, &str)]) -> Declared {
        (label.into(), pairs(values))
    }

    fn declare(declared: &[Declared]) -> Result<Presets, String> {
        Presets::new(&labels(&["Auto", "Low", "High"]), declared)
    }

    fn low_holds_bloom_and_ao() -> Presets {
        declare(&[declared("Low", &[("bloom", "off"), ("ao", "off")])]).expect("declared well")
    }

    fn values(preset: usize, saved: &[(&str, &str)]) -> Values {
        let schema = Schema {
            channels: Vec::new(),
            presets: labels(&["Auto", "Low", "High", CUSTOM]),
            defaults: Defaults {
                preset,
                ..Defaults::default()
            },
        };
        let (mut values, _) = Values::from_entries(Vec::new(), &schema);
        values.game = pairs(saved);
        values
    }

    fn as_it_is(_: &str, value: &str) -> String {
        value.to_owned()
    }

    #[test]
    fn without_values_there_is_no_custom() {
        for given in [vec![], vec![declared("Low", &[])]] {
            assert_eq!(declare(&given).expect("declared well").custom(), None);
        }
    }

    #[test]
    fn values_bring_custom_after_the_games_presets() {
        assert_eq!(low_holds_bloom_and_ao().custom(), Some(AFTER_HIGH));
    }

    #[test]
    fn a_preset_governs_only_what_it_lists() {
        let presets = declare(&[declared("Auto", &[("bloom", "on")])]).expect("declared well");
        assert_eq!(presets.value(AUTO_PRESET, "bloom"), Some("on"));
        assert_eq!(presets.value(AUTO_PRESET, "ao"), None);
        assert_eq!(presets.value(HIGH, "bloom"), None);
        assert_eq!(presets.value(AFTER_HIGH, "bloom"), None);
    }

    fn refusal(labels_of: &[&str], given: &[Declared]) -> String {
        Presets::new(&labels(labels_of), given).expect_err("refused")
    }

    #[test]
    fn values_for_a_label_that_is_no_preset_are_refused() {
        let error = refusal(&["Auto"], &[declared("Ultra", &[])]);
        assert!(error.contains("not a graphics preset"), "{error}");
    }

    #[test]
    fn values_for_custom_are_refused() {
        let error = refusal(&["Auto"], &[declared(CUSTOM, &[])]);
        assert!(error.contains("is given none"), "{error}");
    }

    #[test]
    fn a_game_preset_named_custom_is_refused_beside_values() {
        let given = [declared("Auto", &[("bloom", "on")])];
        let error = refusal(&["Auto", CUSTOM], &given);
        assert!(error.contains("is taken"), "{error}");
    }

    #[test]
    fn a_game_preset_named_custom_stays_the_games_without_values() {
        let presets = Presets::new(&labels(&["Auto", CUSTOM]), &[]).expect("as before");
        assert_eq!(presets.custom(), None);
    }

    #[test]
    fn a_label_given_twice_is_refused() {
        let twice = [declared("Low", &[("bloom", "on")]), declared("Low", &[])];
        let error = refusal(&["Auto", "Low"], &twice);
        assert!(error.contains("given values twice"), "{error}");
    }

    #[test]
    fn a_key_given_twice_is_refused() {
        let twice = [declared("Low", &[("bloom", "on"), ("bloom", "off")])];
        let error = refusal(&["Auto", "Low"], &twice);
        assert!(error.contains("\"bloom\" twice"), "{error}");
    }

    #[test]
    fn a_value_the_file_cannot_hold_is_refused() {
        for entry in [("a b", "1"), ("bloom", "a#b"), ("bloom", "a\nb")] {
            let error = refusal(&["Auto", "Low"], &[declared("Low", &[entry])]);
            assert!(error.contains("cannot hold"), "{error}");
        }
    }

    #[test]
    fn a_value_with_outer_spaces_is_refused_as_the_file_would_trim_it() {
        let error = refusal(&["Auto", "Low"], &[declared("Low", &[("ao", " off")])]);
        assert!(error.contains("\" off\""), "{error}");
    }

    #[test]
    fn a_key_the_preset_does_not_govern_is_stored_under_it() {
        let mut values = values(LOW, &[]);
        let change = low_holds_bloom_and_ao().change(&mut values, "clouds", "low", as_it_is);
        assert_eq!(change, Ok(GameValueChange::Stored));
        assert_eq!(values.preset, LOW);
        assert_eq!(values.game, pairs(&[("clouds", "low")]));
    }

    #[test]
    fn the_value_the_preset_holds_changes_nothing() {
        let mut values = values(LOW, &[("bloom", "on")]);
        let change = low_holds_bloom_and_ao().change(&mut values, "bloom", "off", as_it_is);
        assert_eq!(change, Ok(GameValueChange::Unchanged));
        assert_eq!(values.preset, LOW);
        assert_eq!(values.game, pairs(&[("bloom", "on")]));
    }

    #[test]
    fn a_changed_governed_key_takes_the_presets_values_over_to_custom() {
        let mut values = values(LOW, &[("ao", "high")]);
        let change = low_holds_bloom_and_ao().change(&mut values, "bloom", "on", as_it_is);
        assert_eq!(change, Ok(GameValueChange::MovedToCustom(AFTER_HIGH)));
        assert_eq!(values.preset, AFTER_HIGH);
        assert_eq!(values.game, pairs(&[("ao", "off"), ("bloom", "on")]));
    }

    #[test]
    fn what_is_taken_over_is_what_the_rows_show() {
        let shown = |key: &str, value: &str| format!("{key}-{value}");
        assert_eq!(
            low_holds_bloom_and_ao().take_over(LOW, shown),
            (
                AFTER_HIGH,
                pairs(&[("bloom", "bloom-off"), ("ao", "ao-off")])
            )
        );
    }

    #[test]
    fn a_refused_value_moves_nothing() {
        let mut values = values(LOW, &[]);
        let change = low_holds_bloom_and_ao().change(&mut values, "bloom", "a#b", as_it_is);
        assert!(change.is_err(), "{change:?}");
        assert_eq!(values.preset, LOW);
        assert!(values.game.is_empty(), "{:?}", values.game);
    }
}
