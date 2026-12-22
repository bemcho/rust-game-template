//! What the Settings screen's tooltips say: which row each description is
//! about, what a description must hold, and which rows still lack one.

use crate::menu::MODES;
use crate::values::{MASTER, switch_text};

/// Names one row of the Settings screen.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowId {
    Mode,
    Resolution,
    VSync,
    ReduceMotion,
    /// The master volume.
    Master,
    /// The graphics preset.
    Preset,
    /// A volume channel besides master, by its name.
    Volume(String),
    /// A game's Game or Graphics tab row, by its [`crate::GameRow::key`].
    GameRow(String),
    /// An action on the Controls tab, by its name in the settings file.
    Action(String),
}

/// What a tooltip says about a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowHelp {
    /// What the setting does.
    pub about: String,
    /// `(stored value, text)` pairs. The box shows the text of the value the
    /// row shows as `"<shown choice>: <text>"`.
    pub choices: Vec<(String, String)>,
}

impl RowHelp {
    /// What is said about the stored `value`.
    pub(crate) fn about_choice(&self, value: &str) -> Option<&str> {
        let mut choices = self.choices.iter();
        choices
            .find(|(known, _)| known == value)
            .map(|(_, text)| text.as_str())
    }
}

/// What [`crate::rows_without_help`] found lacking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MissingHelp {
    /// The row has no description.
    Row(RowId),
    /// The row is described, but these of its stored values are not. Only the
    /// Preset, Mode and game rows are asked for them.
    Choices { row: RowId, values: Vec<String> },
}

/// A row the screen offers, and the values it can store.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Offered {
    pub row: RowId,
    pub values: Vec<String>,
}

/// The descriptions, in the order they were given.
#[derive(Debug, Default)]
pub(crate) struct HelpBook(Vec<(RowId, RowHelp)>);

impl HelpBook {
    pub(crate) fn add(&mut self, row: RowId, help: RowHelp) -> Result<(), String> {
        if matches!(&row, RowId::Volume(name) if name == MASTER) {
            return Err("the master volume's description is for RowId::Master".into());
        }
        if self.get(&row).is_some() {
            return Err(format!("{row:?} is already described"));
        }
        check_texts(&row, &help)?;
        check_choices(&row, &help)?;
        self.0.push((row, help));
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn get(&self, row: &RowId) -> Option<&RowHelp> {
        let mut entries = self.0.iter();
        entries
            .find(|(known, _)| known == row)
            .map(|(_, help)| help)
    }

    /// One line for each description of a row, or of a choice, that the screen
    /// does not offer.
    pub(crate) fn problems(&self, offered: &[Offered]) -> Vec<String> {
        let mut problems = Vec::new();
        for (row, help) in &self.0 {
            let Some(known) = offered.iter().find(|known| known.row == *row) else {
                problems.push(format!(
                    "settings: {row:?} is described, but the screen has no such row"
                ));
                continue;
            };
            let unknown = help
                .choices
                .iter()
                .filter(|(value, _)| !known.values.contains(value));
            problems.extend(unknown.map(|(value, _)| {
                format!("settings: {row:?} is described with the choice {value:?}, which it does not offer")
            }));
        }
        problems
    }

    pub(crate) fn missing(&self, offered: &[Offered]) -> Vec<MissingHelp> {
        offered
            .iter()
            .filter_map(|known| self.lacking(known))
            .collect()
    }

    fn lacking(&self, offered: &Offered) -> Option<MissingHelp> {
        let row = offered.row.clone();
        let Some(help) = self.get(&row) else {
            return Some(MissingHelp::Row(row));
        };
        if !wants_choice_texts(&row) {
            return None;
        }
        let undescribed = offered
            .values
            .iter()
            .filter(|value| help.about_choice(value).is_none());
        let values: Vec<String> = undescribed.cloned().collect();
        (!values.is_empty()).then_some(MissingHelp::Choices { row, values })
    }
}

fn check_texts(row: &RowId, help: &RowHelp) -> Result<(), String> {
    let blank_choice = help.choices.iter().any(|(_, text)| text.trim().is_empty());
    if help.about.trim().is_empty() || blank_choice {
        return Err(format!("the description of {row:?} has a blank text"));
    }
    Ok(())
}

/// What can be told without the screen: whether the row has choices, a choice
/// given twice, and a value that is never a mode or a switch.
fn check_choices(row: &RowId, help: &RowHelp) -> Result<(), String> {
    if !help.choices.is_empty() && !has_choices(row) {
        return Err(format!("{row:?} has no choices to describe"));
    }
    let values = fixed_values(row);
    for (index, (value, _)) in help.choices.iter().enumerate() {
        if help.choices[..index]
            .iter()
            .any(|(other, _)| other == value)
        {
            return Err(format!("the description of {row:?} gives {value:?} twice"));
        }
        if values.as_ref().is_some_and(|known| !known.contains(value)) {
            return Err(format!("{row:?} never offers the choice {value:?}"));
        }
    }
    Ok(())
}

pub(crate) fn has_choices(row: &RowId) -> bool {
    matches!(
        row,
        RowId::Mode | RowId::VSync | RowId::ReduceMotion | RowId::Preset | RowId::GameRow(_)
    )
}

fn wants_choice_texts(row: &RowId) -> bool {
    matches!(row, RowId::Mode | RowId::Preset | RowId::GameRow(_))
}

/// The values of a row whose choices never differ between games.
pub(crate) fn fixed_values(row: &RowId) -> Option<Vec<String>> {
    match row {
        RowId::Mode => Some(MODES.iter().map(ToString::to_string).collect()),
        RowId::VSync | RowId::ReduceMotion => Some(vec![switch_text(false), switch_text(true)]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn help(about: &str, choices: &[(&str, &str)]) -> RowHelp {
        RowHelp {
            about: about.into(),
            choices: choices
                .iter()
                .map(|&(value, text)| (value.into(), text.into()))
                .collect(),
        }
    }

    fn offered(row: RowId, values: &[&str]) -> Offered {
        Offered {
            row,
            values: values.iter().map(|&value| value.into()).collect(),
        }
    }

    fn refused(row: RowId, given: RowHelp) -> String {
        HelpBook::default().add(row, given).expect_err("refused")
    }

    #[test]
    fn a_blank_text_is_refused() {
        assert!(refused(RowId::Mode, help("  ", &[])).contains("blank"));
        assert!(refused(RowId::Mode, help("a", &[("windowed", " ")])).contains("blank"));
    }

    #[test]
    fn a_second_description_of_a_row_is_refused_and_the_first_stays() {
        let mut book = HelpBook::default();
        book.add(RowId::Mode, help("first", &[])).unwrap();
        let error = book.add(RowId::Mode, help("second", &[])).unwrap_err();
        assert!(error.contains("already"), "{error}");
        assert_eq!(book.get(&RowId::Mode).unwrap().about, "first");
    }

    #[test]
    fn a_choice_given_twice_is_refused() {
        let twice = help("a", &[("windowed", "x"), ("windowed", "y")]);
        assert!(refused(RowId::Mode, twice).contains("twice"));
    }

    #[test]
    fn choices_for_a_row_without_any_are_refused() {
        let rows = [
            RowId::Master,
            RowId::Resolution,
            RowId::Volume("music".into()),
            RowId::Action("jump".into()),
        ];
        for row in rows {
            let error = refused(row, help("a", &[("1", "x")]));
            assert!(error.contains("no choices"), "{error}");
        }
    }

    #[test]
    fn a_choice_no_mode_or_switch_has_is_refused_at_once() {
        for row in [RowId::Mode, RowId::VSync, RowId::ReduceMotion] {
            let error = refused(row, help("a", &[("maybe", "x")]));
            assert!(error.contains("never offers"), "{error}");
        }
        let mut book = HelpBook::default();
        book.add(RowId::VSync, help("a", &[("on", "x"), ("off", "y")]))
            .unwrap();
    }

    #[test]
    fn the_master_volume_has_one_name() {
        let error = refused(RowId::Volume("master".into()), help("a", &[]));
        assert!(error.contains("RowId::Master"), "{error}");
    }

    #[test]
    fn a_row_or_choice_the_screen_does_not_offer_is_a_problem() {
        let mut book = HelpBook::default();
        book.add(RowId::GameRow("clouds".into()), help("a", &[("huge", "x")]))
            .unwrap();
        book.add(RowId::Volume("radio".into()), help("a", &[]))
            .unwrap();
        book.add(RowId::Mode, help("a", &[("windowed", "x")]))
            .unwrap();
        let rows = [
            offered(RowId::GameRow("clouds".into()), &["off", "high"]),
            offered(RowId::Mode, &["windowed"]),
        ];
        let problems = book.problems(&rows);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("\"huge\""), "{problems:?}");
        assert!(problems[1].contains("radio"), "{problems:?}");
    }

    #[test]
    fn a_switch_is_not_asked_for_its_choices() {
        let mut book = HelpBook::default();
        book.add(RowId::VSync, help("a", &[])).unwrap();
        book.add(RowId::Preset, help("a", &[("Auto", "x")]))
            .unwrap();
        let rows = [
            offered(RowId::VSync, &["off", "on"]),
            offered(RowId::Preset, &["Auto", "Low"]),
        ];
        let lacking = MissingHelp::Choices {
            row: RowId::Preset,
            values: vec!["Low".into()],
        };
        assert_eq!(book.missing(&rows), [lacking]);
    }
}
