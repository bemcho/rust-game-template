//! What a save or a load list shows: a row per slot, and the date a save was
//! written.

use crate::Slot;

/// A row of a save or a load list. `T` is what the game decodes from a save.
#[derive(Clone, Debug, PartialEq)]
pub enum SlotRow<T> {
    /// First in a load list: the newest save that reads.
    Continue(T, Slot),
    /// A slot with a file; `None` when the game cannot read it.
    Saved(Slot, Option<T>),
    /// A player slot with no file, in a save list.
    Empty(Slot),
}

impl<T> SlotRow<T> {
    /// The slot this row stands for, whichever kind of row it is.
    pub fn slot(&self) -> Slot {
        match self {
            Self::Continue(_, slot) | Self::Saved(slot, _) | Self::Empty(slot) => *slot,
        }
    }

    /// Whether choosing the row in a load list loads a save.
    pub fn loads(&self) -> bool {
        matches!(self, Self::Continue(..) | Self::Saved(_, Some(_)))
    }
}

/// The rows of a save list: every player slot, `Saved` with the listed data or
/// `Empty`. The autosave is not offered.
pub fn save_rows<T: Clone>(player_slots: u8, listed: &[(Slot, Option<T>)]) -> Vec<SlotRow<T>> {
    (1..=player_slots)
        .map(Slot::Player)
        .map(
            |slot| match listed.iter().find(|(listed, _)| *listed == slot) {
                Some((_, data)) => SlotRow::Saved(slot, data.clone()),
                None => SlotRow::Empty(slot),
            },
        )
        .collect()
}

/// The rows of a load list: the first listed save with data as `Continue`,
/// then every listed slot as `Saved`, in the order given. `SaveSlots::list`
/// gives them newest first; a game that dates its saves itself sorts them
/// first.
pub fn load_rows<T: Clone>(listed: &[(Slot, Option<T>)]) -> Vec<SlotRow<T>> {
    let mut rows = Vec::new();
    let newest = listed
        .iter()
        .find_map(|(slot, data)| data.as_ref().map(|data| (data, *slot)));
    if let Some((data, slot)) = newest {
        rows.push(SlotRow::Continue(data.clone(), slot));
    }
    rows.extend(
        listed
            .iter()
            .map(|(slot, data)| SlotRow::Saved(*slot, data.clone())),
    );
    rows
}

/// The (year, month, day) of a count of days since 1970-01-01, by Howard
/// Hinnant's civil-from-days algorithm.
pub fn civil_date(days: u64) -> (i64, u32, u32) {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted + 2) / 5 + 1) as u32;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_load_list_starts_with_the_newest_that_reads() {
        let listed = [(Slot::Autosave, Some(30)), (Slot::Player(2), Some(10))];
        assert_eq!(
            load_rows(&listed),
            vec![
                SlotRow::Continue(30, Slot::Autosave),
                SlotRow::Saved(Slot::Autosave, Some(30)),
                SlotRow::Saved(Slot::Player(2), Some(10)),
            ]
        );
        // Without the first, the next one is the newest.
        assert_eq!(
            load_rows(&listed[1..]),
            vec![
                SlotRow::Continue(10, Slot::Player(2)),
                SlotRow::Saved(Slot::Player(2), Some(10)),
            ]
        );
    }

    #[test]
    fn a_save_that_does_not_read_is_listed_and_never_continued() {
        let rows = load_rows::<u32>(&[(Slot::Player(3), None)]);
        assert_eq!(rows, vec![SlotRow::Saved(Slot::Player(3), None)]);
        assert!(!rows[0].loads());
    }

    #[test]
    fn no_saves_leave_an_empty_load_list() {
        assert!(load_rows::<u32>(&[]).is_empty());
    }

    #[test]
    fn the_save_list_offers_every_player_slot_and_no_autosave() {
        let listed = [(Slot::Autosave, Some(30)), (Slot::Player(4), Some(10))];
        let rows = save_rows(6, &listed);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0], SlotRow::Empty(Slot::Player(1)));
        assert_eq!(rows[3], SlotRow::Saved(Slot::Player(4), Some(10)));
        assert_eq!(rows[5], SlotRow::Empty(Slot::Player(6)));
        assert!(rows.iter().all(|row| row.slot() != Slot::Autosave));
    }

    #[test]
    fn dates_count_days_from_1970() {
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(1_764_535_860 / 86_400), (2025, 11, 30));
        assert_eq!(civil_date(11_016), (2000, 2, 29));
    }
}
