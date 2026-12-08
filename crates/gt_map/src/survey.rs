//! What of a map has been seen: a square grid of cells over the world, for a
//! fog of war. Who reveals, how far and when is the game's to say.

/// The most cells a grid may have across.
const CELLS_MAX: usize = 4096;

/// A square grid of seen flags, row by row from its `min` corner. World points
/// are (x, z) metres.
#[derive(Clone, Debug, PartialEq)]
pub struct Survey {
    min: [f32; 2],
    cell: f32,
    cells: usize,
    seen: Vec<bool>,
}

impl Survey {
    /// A grid of `cells` x `cells` squares of side `cell` metres from the world
    /// point `min`, nothing seen. An error names the field that is not usable,
    /// and its value.
    pub fn new(min: [f32; 2], cell: f32, cells: usize) -> Result<Survey, String> {
        if !min.iter().all(|v| v.is_finite()) {
            return Err(format!("Survey.min must be finite, not {min:?}"));
        }
        if !(cell.is_finite() && cell > 0.0) {
            return Err(format!(
                "Survey.cell must be finite and above 0, not {cell}"
            ));
        }
        if !(1..=CELLS_MAX).contains(&cells) {
            return Err(format!(
                "Survey.cells must be 1 to {CELLS_MAX}, not {cells}"
            ));
        }
        Ok(Survey {
            min,
            cell,
            cells,
            seen: vec![false; cells * cells],
        })
    }

    /// The grid's least corner.
    pub fn min(&self) -> [f32; 2] {
        self.min
    }

    /// The side of a cell, in metres.
    pub fn cell(&self) -> f32 {
        self.cell
    }

    /// How many cells the grid has across, and down.
    pub fn cells_across(&self) -> usize {
        self.cells
    }

    /// The cell a world point is in; `None` off the grid.
    fn index(&self, at: [f32; 2]) -> Option<usize> {
        let cell: [f32; 2] = std::array::from_fn(|i| ((at[i] - self.min[i]) / self.cell).floor());
        cell.iter()
            .all(|&c| c >= 0.0 && c < self.cells as f32)
            .then(|| cell[1] as usize * self.cells + cell[0] as usize)
    }

    /// Whether a world point is on the grid and has been seen.
    pub fn contains(&self, at: [f32; 2]) -> bool {
        self.index(at).is_some_and(|index| self.seen[index])
    }

    /// Whether a world point is on the grid and has not been seen.
    pub fn hides(&self, at: [f32; 2]) -> bool {
        self.index(at).is_some_and(|index| !self.seen[index])
    }

    /// Every cell, row by row from `min`: seen or not.
    pub fn cells(&self) -> impl Iterator<Item = bool> + '_ {
        self.seen.iter().copied()
    }

    /// This grid with the cells as [`Self::cells`] lists them, as from a save;
    /// `None` if they do not cover it.
    pub fn with_cells(self, seen: Vec<bool>) -> Option<Survey> {
        (seen.len() == self.seen.len()).then_some(Survey { seen, ..self })
    }

    /// Sees one cell; off the grid, nothing.
    pub fn reveal_cell(&mut self, column: usize, row: usize) {
        if column < self.cells && row < self.cells {
            self.seen[row * self.cells + column] = true;
        }
    }

    /// Sees every cell.
    pub fn reveal_all(&mut self) {
        self.seen.fill(true);
    }

    /// Sees every cell whose middle is within `range` metres of `at`: all of
    /// them for an infinite range, none for one that is not a number.
    pub fn reveal_around(&mut self, at: [f32; 2], range: f32) {
        // The cast and the saturating steps keep a huge range from overflowing,
        // and the clamp to the grid keeps the loops no longer than it.
        let reach = (range / self.cell).ceil() as i32;
        let [columns, rows] = std::array::from_fn(|i| {
            let centre = ((at[i] - self.min[i]) / self.cell).floor() as i32;
            let last = self.cells as i32 - 1;
            centre.saturating_sub(reach).max(0)..=centre.saturating_add(reach).min(last)
        });
        for row in rows {
            for column in columns.clone() {
                let cell = [column, row];
                let middle: [f32; 2] = std::array::from_fn(|i| {
                    cell[i] as f32 * self.cell + self.cell * 0.5 + self.min[i]
                });
                let (dx, dz) = (middle[0] - at[0], middle[1] - at[1]);
                if (dx * dx + dz * dz).sqrt() <= range
                    && let Some(index) = self.index(middle)
                {
                    self.seen[index] = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 108 cells of 32 m from (-1720, -1720).
    fn grid() -> Survey {
        Survey::new([-1720.0; 2], 32.0, 108).unwrap()
    }

    /// The world point in the middle of a cell of [`grid`].
    fn middle(column: usize, row: usize) -> [f32; 2] {
        [column, row].map(|c| -1720.0 + (c as f32 + 0.5) * 32.0)
    }

    #[test]
    fn a_new_survey_has_seen_nothing() {
        let survey = grid();
        assert_eq!(survey.cells().count(), 108 * 108);
        assert!(survey.cells().all(|seen| !seen));
        assert!(!survey.contains([0.0, 0.0]) && survey.hides([0.0, 0.0]));
        assert_eq!(
            (survey.min(), survey.cell(), survey.cells_across()),
            ([-1720.0; 2], 32.0, 108)
        );
    }

    #[test]
    fn reveal_around_takes_the_cells_whose_middles_are_in_range() {
        let mut survey = grid();
        assert_eq!(middle(50, 50), [-104.0, -104.0]);
        survey.reveal_around(middle(50, 50), 150.0);
        // 0, 128 and 135.8 m away; then 160 m twice.
        for (column, row) in [(50, 50), (54, 50), (53, 53)] {
            assert!(survey.contains(middle(column, row)), "{column}, {row}");
        }
        for (column, row) in [(55, 50), (54, 53)] {
            assert!(survey.hides(middle(column, row)), "{column}, {row}");
        }
    }

    #[test]
    fn a_range_that_is_not_finite_neither_hangs_nor_panics() {
        for range in [f32::INFINITY, f32::MAX] {
            let mut survey = grid();
            survey.reveal_around([0.0, 0.0], range);
            assert!(survey.cells().all(|seen| seen), "{range}");
        }
        for range in [f32::NAN, f32::NEG_INFINITY, f32::MIN] {
            let mut survey = grid();
            survey.reveal_around([0.0, 0.0], range);
            assert!(survey.cells().all(|seen| !seen), "{range}");
        }
        for at in [[f32::NAN; 2], [f32::INFINITY; 2], [f32::MIN; 2]] {
            let mut survey = grid();
            survey.reveal_around(at, 150.0);
            assert!(survey.cells().all(|seen| !seen), "{at:?}");
        }
    }

    #[test]
    fn off_the_grid_is_neither_seen_nor_hidden() {
        let mut survey = grid();
        for at in [[-1721.0, 0.0], [1737.0, 0.0], [f32::NAN, 0.0]] {
            assert!(!survey.contains(at) && !survey.hides(at), "{at:?}");
        }
        // From just off the left edge, only the cells on the grid.
        survey.reveal_around([-1721.0, 0.0], 150.0);
        assert!(survey.contains(middle(0, 53)));
        let columns = survey
            .cells()
            .enumerate()
            .filter_map(|(index, seen)| seen.then_some(index % 108));
        assert!(columns.max().unwrap() < 5);
    }

    #[test]
    fn cells_run_row_by_row_from_the_min_corner() {
        let mut survey = grid();
        survey.reveal_cell(2, 1);
        survey.reveal_cell(108, 0);
        survey.reveal_cell(0, 108);
        assert_eq!(survey.cells().filter(|&seen| seen).count(), 1);
        assert_eq!(survey.cells().position(|seen| seen), Some(108 + 2));
        assert!(survey.contains(middle(2, 1)));
    }

    #[test]
    fn with_cells_takes_only_a_full_grid() {
        let seen: Vec<bool> = (0..108 * 108).map(|i| i % 3 == 0).collect();
        let loaded = grid().with_cells(seen.clone()).unwrap();
        assert!(loaded.cells().eq(seen.iter().copied()));
        assert_eq!(grid().with_cells(vec![false; 108 * 108 - 1]), None);
    }

    #[test]
    fn reveal_all_sees_everything() {
        let mut survey = grid();
        survey.reveal_all();
        assert!(survey.cells().all(|seen| seen));
    }

    #[test]
    fn bad_geometry_is_refused_by_name() {
        let refused = |min, cell, cells, needle: &str| {
            let error = Survey::new(min, cell, cells).unwrap_err();
            assert!(error.contains(needle), "{error}");
        };
        refused([f32::NAN, 0.0], 32.0, 8, "Survey.min");
        refused([0.0; 2], 0.0, 8, "Survey.cell ");
        refused([0.0; 2], f32::NAN, 8, "Survey.cell ");
        refused([0.0; 2], 32.0, 0, "Survey.cells");
        refused([0.0; 2], 32.0, 5000, "Survey.cells");
    }
}
