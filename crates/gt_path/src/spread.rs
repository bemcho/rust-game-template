//! One spot at the goal for each unit of an order: apart from each other, on ground the unit
//! fits on, and in straight sight of the goal.

use std::collections::{HashMap, VecDeque};

use crate::field::apart;
use crate::grid::Grid;
use crate::search::neighbours;
use crate::tiles::TileMap;

/// One slot for each unit, in the order of `radii` and `units` (where each one stands).
///
/// Spots are cells a walk out from `centre` comes to, no farther from it in a straight line than
/// `max_dist`: each fits its unit, is in sight of the centre and is `gap` clear of the others.
/// Larger units are placed first, and a spot goes to the nearest unit of its size that has none.
/// `held` are the spots, each with its unit's radius, that units not placed here keep: no new
/// spot is nearer to them than to another.
/// Units left over share the outermost new spots of their size, and a size with no new spot at
/// all shares `centre`, which every unit must fit on.
pub(crate) fn spread(
    grid: &Grid,
    centre: [i32; 2],
    radii: &[f32],
    units: &[[f32; 2]],
    held: &[([f32; 2], f32)],
    gap: f32,
    max_dist: f32,
) -> Vec<[f32; 2]> {
    let all_radii = radii.iter().copied().chain(held.iter().map(|&(_, r)| r));
    let largest = all_radii.fold(0.0, f32::max);
    let mut taken = Taken::new((2.0 * largest + gap).max(grid.cell_size()), gap);
    for &(spot, radius) in held {
        taken.add(spot, radius);
    }
    let mut slots = vec![grid.center(centre); radii.len()];

    let mut by_size: Vec<usize> = (0..radii.len()).collect();
    by_size.sort_by(|&a, &b| radii[b].total_cmp(&radii[a]));
    for group in by_size.chunk_by(|&a, &b| radii[a].total_cmp(&radii[b]).is_eq()) {
        let radius = radii[group[0]];
        let spots = spots(grid, centre, radius, group.len(), max_dist, &mut taken);

        let mut waiting = group.to_vec();
        for &spot in &spots {
            // The squared distance orders the same, and thousands of units make this loop long.
            let nearest = waiting
                .iter()
                .map(|&unit| {
                    let [x, z] = [0, 1].map(|k| units[unit][k] - spot[k]);
                    x * x + z * z
                })
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1));
            // There are no more spots than units.
            if let Some((nearest, _)) = nearest {
                slots[waiting.remove(nearest)] = spot;
            }
        }
        for (unit, &spot) in waiting.into_iter().zip(spots.iter().rev().cycle()) {
            slots[unit] = spot;
        }
    }
    slots
}

/// Up to `count` new spots for units of `radius`, the nearest to the centre first.
fn spots(
    grid: &Grid,
    centre: [i32; 2],
    radius: f32,
    count: usize,
    max_dist: f32,
    taken: &mut Taken,
) -> Vec<[f32; 2]> {
    let class = grid.class_of(radius);
    let middle = grid.center(centre);
    let mut found = Vec::new();
    let mut seen = TileMap::new(grid.tiles_per_side(), false);
    seen.set(centre, true);
    // Breadth first, over the cells such a unit fits on.
    let mut walk = VecDeque::from([centre]);
    while found.len() < count {
        let Some(c) = walk.pop_front() else {
            break;
        };
        let at = grid.center(c);
        if taken.has_room(at, radius) && grid.line_clear(centre, c, class) {
            taken.add(at, radius);
            found.push(at);
        }
        for (next, _) in neighbours(grid, c, class) {
            if !seen.get(next) && apart(grid.center(next), middle) <= max_dist {
                seen.set(next, true);
                walk.push_back(next);
            }
        }
    }
    found.sort_by(|&a, &b| apart(a, middle).total_cmp(&apart(b, middle)));
    found
}

/// The spots given out, in square buckets as wide as any two spots ever have to be apart: a new
/// one is compared only with those in the buckets round it.
struct Taken {
    width: f32,
    gap: f32,
    /// Each spot with the radius of its unit.
    buckets: HashMap<[i32; 2], Vec<([f32; 2], f32)>>,
}

impl Taken {
    fn new(width: f32, gap: f32) -> Taken {
        Taken {
            width,
            gap,
            buckets: HashMap::new(),
        }
    }

    fn bucket(&self, at: [f32; 2]) -> [i32; 2] {
        at.map(|v| (v / self.width).floor() as i32)
    }

    fn has_room(&self, at: [f32; 2], radius: f32) -> bool {
        let [x, z] = self.bucket(at);
        (x - 1..=x + 1)
            .flat_map(|x| (z - 1..=z + 1).map(move |z| [x, z]))
            .filter_map(|near| self.buckets.get(&near))
            .flatten()
            .all(|&(spot, theirs)| apart(at, spot) >= radius + theirs + self.gap)
    }

    fn add(&mut self, at: [f32; 2], radius: f32) {
        let bucket = self.bucket(at);
        self.buckets.entry(bucket).or_default().push((at, radius));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::tests::Lcg;
    use crate::grid::{BLOCKED, OPEN};

    const CENTRE: [i32; 2] = [64, 64];
    const GAP: f32 = 0.2;

    /// A 128 x 128 map of 1 m cells with a block on each side of the centre.
    fn two_blocks() -> Grid {
        let mut grid = Grid::new([0.0, 0.0], 128.0, 1.0, 3.0);
        grid.fill([68.0, 60.0], [72.0, 70.0], |_| BLOCKED);
        grid.fill([54.0, 54.0], [62.0, 58.0], |_| BLOCKED);
        grid
    }

    /// Units scattered over the map, each of its own place.
    fn scattered(count: usize) -> Vec<[f32; 2]> {
        let mut rng = Lcg(3);
        (0..count)
            .map(|_| [(); 2].map(|()| rng.below(1280) as f32 / 10.0))
            .collect()
    }

    /// Every slot fits its unit and sees the centre, and no two are nearer than their units.
    fn assert_good(grid: &Grid, radii: &[f32], slots: &[[f32; 2]]) {
        assert_eq!(slots.len(), radii.len());
        for (i, (&slot, &radius)) in slots.iter().zip(radii).enumerate() {
            let c = grid.cell_of(slot).unwrap();
            let class = grid.class_of(radius);
            assert!(grid.passable_cell(c, class), "slot {i} at {slot:?}");
            assert!(grid.line_clear(CENTRE, c, class), "slot {i} at {slot:?}");
            for (j, (&other, &theirs)) in slots.iter().zip(radii).enumerate().take(i) {
                let least = radius + theirs + GAP;
                assert!(apart(slot, other) >= least, "slots {j} and {i}");
            }
        }
    }

    #[test]
    fn slots_are_apart_passable_and_in_sight() {
        let grid = two_blocks();
        let radii = [0.5; 50];
        let slots = spread(&grid, CENTRE, &radii, &scattered(50), &[], GAP, 64.0);
        assert_good(&grid, &radii, &slots);
    }

    #[test]
    fn mixed_radii_keep_their_own_spacing() {
        let grid = two_blocks();
        let radii: Vec<f32> = (0..25)
            .map(|i| if i % 5 == 0 { 2.0 } else { 0.5 })
            .collect();
        let slots = spread(&grid, CENTRE, &radii, &scattered(25), &[], GAP, 64.0);
        assert_good(&grid, &radii, &slots);
        for (&slot, _) in slots.iter().zip(&radii).filter(|(_, r)| **r == 2.0) {
            assert!(grid.passable_cell(grid.cell_of(slot).unwrap(), 3));
        }
    }

    #[test]
    fn the_nearest_unit_takes_the_centre_spot() {
        let grid = two_blocks();
        let centre = grid.center(CENTRE);
        let units = [[centre[0], centre[1] + 50.0], [centre[0] - 5.0, centre[1]]];
        let slots = spread(&grid, CENTRE, &[0.5; 2], &units, &[], GAP, 64.0);
        assert_eq!(slots[1], centre);
        assert!(apart(slots[0], centre) >= 1.2);
    }

    #[test]
    fn too_little_room_shares_the_outer_spots() {
        let mut grid = Grid::new([0.0, 0.0], 128.0, 1.0, 3.0);
        grid.fill([0.0, 0.0], [128.0, 128.0], |_| BLOCKED);
        grid.fill([64.0, 63.0], [100.0, 66.0], |_| OPEN);
        let slots = spread(&grid, CENTRE, &[0.5; 30], &scattered(30), &[], GAP, 10.0);
        assert_eq!(slots.len(), 30);
        for &slot in &slots {
            assert!(
                grid.passable_cell(grid.cell_of(slot).unwrap(), 1),
                "{slot:?}"
            );
            assert!(apart(slot, grid.center(CENTRE)) <= 10.0, "{slot:?}");
        }
        let mut distinct = slots.clone();
        distinct.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        distinct.dedup();
        assert!(distinct.len() < 30, "{}", distinct.len());
        // The ones left over are not all sent to one place.
        let most = distinct
            .iter()
            .map(|d| slots.iter().filter(|&s| s == d).count())
            .max()
            .unwrap();
        assert!(most <= 30_usize.div_ceil(distinct.len()), "{most}");
    }

    #[test]
    fn a_radius_with_no_spot_at_all_shares_the_centre() {
        // One open cell: the larger of the two sizes takes it.
        let mut grid = Grid::new([0.0, 0.0], 128.0, 1.0, 3.0);
        grid.fill([0.0, 0.0], [128.0, 128.0], |_| BLOCKED);
        grid.fill([64.0, 64.0], [65.0, 65.0], |_| OPEN);
        let radii = [0.4, 0.5, 0.4];
        let slots = spread(&grid, CENTRE, &radii, &scattered(3), &[], GAP, 64.0);
        assert_eq!(slots, [grid.center(CENTRE); 3]);
    }

    #[test]
    fn no_slot_is_farther_than_the_range_in_a_straight_line() {
        let grid = two_blocks();
        let slots = spread(&grid, CENTRE, &[0.5; 200], &scattered(200), &[], GAP, 12.0);
        for slot in slots {
            assert!(apart(slot, grid.center(CENTRE)) <= 12.0, "{slot:?}");
        }
    }
}
