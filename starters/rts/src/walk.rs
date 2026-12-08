//! The walk grid's rules, in std types: what a cell costs, and which rectangles
//! of cells to fill.

use std::f32::consts::SQRT_2;

use gt_collision::Footprint;
use gt_path::{BLOCKED, OPEN};

/// Ground this steep, in radians, or steeper cannot be walked on.
pub const STEEP: f32 = 0.7;
/// Ground this steep, in radians, or steeper is slow going.
pub const SLOW: f32 = 0.45;
/// The cost of a cell of slow ground.
pub const SLOW_COST: u8 = 3;

/// The cost of a cell on ground of this `slope`, in radians; `touched` says
/// that a solid reaches into it.
pub fn cell_cost(slope: f32, touched: bool) -> u8 {
    if touched || !slope.is_finite() || slope >= STEEP {
        BLOCKED
    } else if slope >= SLOW {
        SLOW_COST
    } else {
        OPEN
    }
}

/// Whether `footprint` reaches into the square cell of side `cell` around
/// `centre`: it comes closer to the centre than the cell's corners are.
pub fn touches(footprint: &Footprint, centre: [f32; 2], cell: f32) -> bool {
    footprint.distance(centre) < cell * SQRT_2 / 2.0
}

/// A rectangle on the ground, between its corners `[x, z]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// The corner with the smallest x and z.
    pub min: [f32; 2],
    /// The corner with the largest x and z.
    pub max: [f32; 2],
}

impl Rect {
    /// This rectangle with `by` more metres on every side.
    pub fn grown(self, by: f32) -> Rect {
        Rect {
            min: self.min.map(|c| c - by),
            max: self.max.map(|c| c + by),
        }
    }

    /// Whether the two overlap or touch.
    pub fn meets(&self, other: &Rect) -> bool {
        (0..2).all(|k| self.min[k] <= other.max[k] && other.min[k] <= self.max[k])
    }

    /// The smallest rectangle that holds both.
    pub fn union(self, other: Rect) -> Rect {
        Rect {
            min: [0, 1].map(|k| self.min[k].min(other.min[k])),
            max: [0, 1].map(|k| self.max[k].max(other.max[k])),
        }
    }
}

/// Unions the rectangles that meet, until none do; the others stay as they are,
/// so that no fill spans the ground between two changes far apart.
pub fn merge_meeting(rects: Vec<Rect>) -> Vec<Rect> {
    let mut merged: Vec<Rect> = Vec::new();
    for mut rect in rects {
        // A union can reach a rectangle that neither of its parts met.
        while let Some(index) = merged.iter().position(|other| rect.meets(other)) {
            rect = rect.union(merged.swap_remove(index));
        }
        merged.push(rect);
    }
    merged
}

/// Squares of side `tile` that cover the map of side `size` from its corner
/// `low`, row by row.
pub fn tiles(low: [f32; 2], size: f32, tile: f32) -> Vec<Rect> {
    let per_side = (size / tile).ceil() as u32;
    (0..per_side)
        .flat_map(|row| (0..per_side).map(move |column| [column, row]))
        .map(|index| {
            let min = [0, 1].map(|k| low[k] + index[k] as f32 * tile);
            Rect {
                min,
                max: min.map(|c| c + tile),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gt_collision::{Footprint, Shape};
    use gt_path::{BLOCKED, Grid, OPEN};

    use super::*;
    use crate::sites::{COMPOUND_CENTRE, compound};

    #[test]
    fn the_cost_follows_slope_and_solids() {
        assert_eq!(
            [
                cell_cost(0.0, false),
                cell_cost(0.45, false),
                cell_cost(0.69, false)
            ],
            [OPEN, 3, 3]
        );
        assert_eq!(
            [
                cell_cost(0.7, false),
                cell_cost(0.0, true),
                cell_cost(f32::NAN, false)
            ],
            [BLOCKED; 3]
        );
    }

    #[test]
    fn a_footprint_touches_the_cells_it_reaches_into() {
        let circle = Footprint::new(Shape::Circle { radius: 1.0 }, [0.5, 0.5], 0.0);
        let touched = |x| touches(&circle, [x, 0.5], 1.0);
        // 0.7 m from the edge reaches into a 1 m cell; 1 m does not.
        assert_eq!(
            [touched(0.5), touched(2.2), touched(2.5)],
            [true, true, false]
        );
    }

    fn rect(min: [f32; 2], max: [f32; 2]) -> Rect {
        Rect { min, max }
    }

    #[test]
    fn far_apart_changes_fill_two_rectangles() {
        let a = rect([0.0, 0.0], [10.0, 10.0]);
        let b = rect([500.0, 0.0], [510.0, 10.0]);
        assert_eq!(merge_meeting(vec![a, b]), vec![a, b]);
    }

    #[test]
    fn meeting_rectangles_merge_transitively() {
        let a = rect([0.0, 0.0], [10.0, 10.0]);
        let b = rect([10.0, 0.0], [20.0, 10.0]);
        let c = rect([19.0, 5.0], [30.0, 8.0]);
        let d = rect([100.0, 100.0], [110.0, 110.0]);
        let abc = rect([0.0, 0.0], [30.0, 10.0]);
        assert_eq!(merge_meeting(vec![a, b, c, d]), vec![abc, d]);
        // The one in the middle comes last and joins the two that are apart.
        assert_eq!(merge_meeting(vec![a, c, b]), vec![abc]);
    }

    #[test]
    fn the_load_tiles_cover_the_map_once() {
        let tiles = tiles([-2048.0, -2048.0], 4096.0, 128.0);
        assert_eq!(tiles.len(), 1024);
        let mut area = 0.0_f64;
        for (i, tile) in tiles.iter().enumerate() {
            let sides = [0, 1].map(|k| tile.max[k] - tile.min[k]);
            assert_eq!(sides, [128.0, 128.0]);
            assert!((0..2).all(|k| tile.min[k] >= -2048.0 && tile.max[k] <= 2048.0));
            area += f64::from(sides[0]) * f64::from(sides[1]);
            for other in &tiles[i + 1..] {
                let share =
                    (0..2).all(|k| tile.min[k] < other.max[k] && other.min[k] < tile.max[k]);
                assert!(!share, "{tile:?} overlaps {other:?}");
            }
        }
        assert_eq!(area, 4096.0 * 4096.0);
    }

    #[test]
    fn the_compound_is_closed_on_the_walk_grid() {
        let [x, z] = COMPOUND_CENTRE;
        let low = [x - 64.0, z - 64.0];
        let walls: Vec<Footprint> = compound().iter().map(|site| site.footprint()).collect();
        let mut grid = Grid::new(low, 128.0, 1.0, 3.0);
        grid.fill(low, [x + 64.0, z + 64.0], |centre| {
            cell_cost(0.0, walls.iter().any(|wall| touches(wall, centre, 1.0)))
        });
        // A flood from the corner cell, one step along x or z at a time.
        let centre_of = |cell: [i32; 2]| [0, 1].map(|k| low[k] + cell[k] as f32 + 0.5);
        let mut reached = HashSet::from([[0, 0]]);
        let mut open = vec![[0, 0]];
        while let Some([i, j]) = open.pop() {
            for next in [[i - 1, j], [i + 1, j], [i, j - 1], [i, j + 1]] {
                if grid.cost_at(centre_of(next)) != BLOCKED && reached.insert(next) {
                    open.push(next);
                }
            }
        }
        // The flood goes round the walls but never gets to the middle cell.
        assert!(reached.contains(&[127, 127]));
        assert!(!reached.contains(&[64, 64]));
        assert_eq!(grid.cost_at(COMPOUND_CENTRE), OPEN);
    }
}
