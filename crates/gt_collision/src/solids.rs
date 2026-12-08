//! The index of static solids, updated one footprint at a time.

use std::collections::HashMap;

use crate::cells::CellMap;
use crate::shape::{self, Bounds, Footprint, Shape};

/// `push_out` goes round at most twice: leaving one solid can put the point into another.
const PUSH_PASSES: usize = 2;
/// The most solids one pass pushes out of, the deepest first.
const PUSH_SOLIDS: usize = 8;
/// The largest radius or half size of a solid, in metres: one insert files it in every cell it
/// covers.
const MAX_SIZE: f32 = 1000.0;

/// Whether the index can take `footprint`: a finite pose, and sizes from 0 to [`MAX_SIZE`].
pub(crate) fn fits(footprint: &Footprint) -> bool {
    let sizes = match footprint.shape() {
        Shape::Circle { radius } => [radius, radius],
        Shape::Rect { half } => half,
    };
    let [x, z] = footprint.center();
    [x, z, footprint.yaw()].iter().all(|v| v.is_finite())
        && sizes.iter().all(|size| (0.0..=MAX_SIZE).contains(size))
}

/// Footprints under the caller's keys, found by where they are.
pub(crate) struct SolidGrid {
    map: CellMap,
    /// The cell map's slot numbers index this; `None` is a free slot.
    slots: Vec<Option<(u64, Footprint)>>,
    free: Vec<u32>,
    by_key: HashMap<u64, u32>,
}

impl SolidGrid {
    /// `cell` is the side of a cell in metres.
    pub(crate) fn new(cell: f32) -> Self {
        Self {
            map: CellMap::new(cell),
            slots: Vec::new(),
            free: Vec::new(),
            by_key: HashMap::new(),
        }
    }

    /// Inserts or replaces. Returns the ground that changed, covering the old and new bounds,
    /// or `None` when the key already holds this footprint.
    pub(crate) fn set(&mut self, key: u64, footprint: Footprint) -> Option<Bounds> {
        let held = self.by_key.get(&key);
        if held.is_some_and(|&slot| self.slots[slot as usize] == Some((key, footprint))) {
            return None;
        }
        let old = self.remove(key);
        let slot = self.free.pop().unwrap_or_else(|| {
            self.slots.push(None);
            (self.slots.len() - 1) as u32
        });
        let bounds = footprint.bounds();
        self.slots[slot as usize] = Some((key, footprint));
        self.by_key.insert(key, slot);
        self.map.insert(slot, bounds);
        Some(old.map_or(bounds, |old| union(old, bounds)))
    }

    /// Returns the bounds of the removed footprint, or `None` for an unknown key.
    pub(crate) fn remove(&mut self, key: u64) -> Option<Bounds> {
        let slot = self.by_key.remove(&key)?;
        let (_, footprint) = self.slots[slot as usize].take()?;
        let bounds = footprint.bounds();
        self.map.remove(slot, bounds);
        self.free.push(slot);
        Some(bounds)
    }

    pub(crate) fn len(&self) -> usize {
        self.by_key.len()
    }

    /// Solids whose bounds meet the rectangle with corners `a` and `b`, in any order.
    pub(crate) fn in_rect(
        &self,
        a: [f32; 2],
        b: [f32; 2],
    ) -> impl Iterator<Item = (u64, Footprint)> + '_ {
        let rect = shape::ordered(a, b);
        self.candidates(rect)
            .filter(move |(_, footprint)| shape::meet(footprint.bounds(), rect))
    }

    /// Solids closer to `point` than `reach`.
    pub(crate) fn near(
        &self,
        point: [f32; 2],
        reach: f32,
    ) -> impl Iterator<Item = (u64, Footprint)> + '_ {
        // A negative reach asks for solids the point is deep inside: search at the point.
        let span = reach.max(0.0);
        let bounds = (point.map(|v| v - span), point.map(|v| v + span));
        self.candidates(bounds)
            .filter(move |(_, footprint)| footprint.distance(point) < reach)
    }

    /// `point` moved out of the solids a disc of `radius` there overlaps. In a gap narrower
    /// than the disc it may still overlap.
    pub(crate) fn push_out(&self, mut point: [f32; 2], radius: f32) -> [f32; 2] {
        for _ in 0..PUSH_PASSES {
            let overlapping = self.deepest(point, radius);
            // Open ground: the point stays put, so another pass would find the same nothing.
            if overlapping[0].is_none() {
                break;
            }
            for (_, footprint) in overlapping.into_iter().flatten() {
                point = footprint.push_out(point, radius);
            }
        }
        point
    }

    /// The overlapping solids with their distances, deepest first, filled from the front.
    fn deepest(&self, point: [f32; 2], radius: f32) -> [Option<(f32, Footprint)>; PUSH_SOLIDS] {
        let mut kept = [None; PUSH_SOLIDS];
        for (_, footprint) in self.near(point, radius) {
            let mut carried = (footprint.distance(point), footprint);
            // Insertion into the sorted array: each shallower entry moves one place down,
            // and the last one falls off a full array.
            for place in &mut kept {
                match place {
                    None => {
                        *place = Some(carried);
                        break;
                    }
                    Some(held) if carried.0 < held.0 => std::mem::swap(held, &mut carried),
                    Some(_) => {}
                }
            }
        }
        kept
    }

    /// Solids sharing a cell with `bounds`, each once.
    fn candidates(&self, bounds: Bounds) -> impl Iterator<Item = (u64, Footprint)> + '_ {
        self.map
            .query(bounds)
            .filter_map(|slot| self.slots[slot as usize])
    }
}

fn union((a_min, a_max): Bounds, (b_min, b_max): Bounds) -> Bounds {
    (
        [a_min[0].min(b_min[0]), a_min[1].min(b_min[1])],
        [a_max[0].max(b_max[0]), a_max[1].max(b_max[1])],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lcg(u64);

    impl Lcg {
        fn range(&mut self, min: f32, max: f32) -> f32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            min + (max - min) * ((self.0 >> 40) as f32 / (1u32 << 24) as f32)
        }

        fn point(&mut self, span: f32) -> [f32; 2] {
            [self.range(-span, span), self.range(-span, span)]
        }
    }

    fn circle(radius: f32, center: [f32; 2]) -> Footprint {
        Footprint::new(Shape::Circle { radius }, center, 0.0)
    }

    fn rect(half: [f32; 2], center: [f32; 2]) -> Footprint {
        Footprint::new(Shape::Rect { half }, center, 0.0)
    }

    fn grid(footprints: &[Footprint]) -> SolidGrid {
        let mut grid = SolidGrid::new(8.0);
        for (key, &footprint) in footprints.iter().enumerate() {
            grid.set(key as u64, footprint);
        }
        grid
    }

    fn keys(found: impl Iterator<Item = (u64, Footprint)>) -> Vec<u64> {
        let mut keys: Vec<u64> = found.map(|(key, _)| key).collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn fits_takes_sizes_up_to_the_cap() {
        for good in [0.0, 1.0, 1000.0] {
            assert!(fits(&circle(good, [0.0, 0.0])), "{good}");
            assert!(fits(&rect([good, 1.0], [0.0, 0.0])), "{good}");
            assert!(fits(&rect([1.0, good], [0.0, 0.0])), "{good}");
        }
        for bad in [f32::NAN, f32::INFINITY, -1.0, 1000.1] {
            assert!(!fits(&circle(bad, [0.0, 0.0])), "{bad}");
            assert!(!fits(&rect([bad, 1.0], [0.0, 0.0])), "{bad}");
            assert!(!fits(&rect([1.0, bad], [0.0, 0.0])), "{bad}");
        }
    }

    #[test]
    fn fits_takes_only_a_finite_pose() {
        let shape = Shape::Circle { radius: 1.0 };
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for (center, yaw) in [([bad, 0.0], 0.0), ([0.0, bad], 0.0), ([0.0, 0.0], bad)] {
                let footprint = Footprint::new(shape, center, yaw);
                assert!(!fits(&footprint), "{center:?} {yaw}");
            }
        }
    }

    #[test]
    fn set_and_remove_report_bounds() {
        let mut grid = SolidGrid::new(8.0);
        let here = circle(1.0, [0.0, 0.0]);
        assert_eq!(grid.set(1, here), Some(([-1.0, -1.0], [1.0, 1.0])));
        assert_eq!(grid.set(1, here), None);
        let there = circle(1.0, [10.0, 0.0]);
        assert_eq!(grid.set(1, there), Some(([-1.0, -1.0], [11.0, 1.0])));
        assert_eq!(grid.remove(1), Some(([9.0, -1.0], [11.0, 1.0])));
        assert_eq!(grid.remove(1), None);
        assert_eq!(grid.len(), 0);
    }

    #[test]
    fn moved_and_removed_solids_leave_no_trace() {
        let mut grid = grid(&[circle(1.0, [0.0, 0.0]), circle(1.0, [20.0, 0.0])]);
        grid.set(0, circle(1.0, [100.0, 0.0]));
        grid.remove(1);
        grid.set(2, circle(1.0, [200.0, 0.0])); // takes the freed slot
        assert_eq!(
            keys(grid.in_rect([-30.0, -30.0], [30.0, 30.0])),
            Vec::<u64>::new()
        );
        assert_eq!(keys(grid.in_rect([90.0, -5.0], [210.0, 5.0])), vec![0, 2]);
        assert_eq!(grid.len(), 2);
    }

    #[test]
    fn in_rect_matches_brute_force() {
        let mut lcg = Lcg(2);
        let footprints: Vec<Footprint> = (0..300)
            .map(|i| {
                let center = lcg.point(500.0);
                if i < 150 {
                    circle(lcg.range(0.5, 10.0), center)
                } else {
                    let half = [lcg.range(0.5, 20.0), lcg.range(0.5, 20.0)];
                    let yaw = lcg.range(0.0, std::f32::consts::TAU);
                    Footprint::new(Shape::Rect { half }, center, yaw)
                }
            })
            .collect();
        let grid = grid(&footprints);
        let mut hits = 0;
        for _ in 0..200 {
            let min = lcg.point(500.0);
            let max = [
                min[0] + lcg.range(0.0, 200.0),
                min[1] + lcg.range(0.0, 200.0),
            ];
            let expected: Vec<u64> = (0..footprints.len())
                .filter(|&key| {
                    let (low, high) = footprints[key].bounds();
                    (0..2).all(|i| low[i] <= max[i] && high[i] >= min[i])
                })
                .map(|key| key as u64)
                .collect();
            hits += expected.len();
            assert_eq!(keys(grid.in_rect(min, max)), expected);
        }
        assert!(hits > 100, "the scene is too sparse: {hits}");
    }

    #[test]
    fn in_rect_accepts_swapped_corners() {
        let grid = grid(&[circle(1.0, [0.0, 0.0]), circle(1.0, [50.0, 50.0])]);
        let ordered = keys(grid.in_rect([-5.0, -5.0], [5.0, 5.0]));
        assert_eq!(ordered, vec![0]);
        assert_eq!(keys(grid.in_rect([5.0, 5.0], [-5.0, -5.0])), ordered);
        assert_eq!(keys(grid.in_rect([-5.0, 5.0], [5.0, -5.0])), ordered);
    }

    #[test]
    fn near_uses_distance() {
        let grid = grid(&[rect([2.0, 1.0], [0.0, 0.0])]);
        assert_eq!(keys(grid.near([4.0, 0.0], 2.5)), vec![0]);
        assert_eq!(keys(grid.near([4.0, 0.0], 1.5)), Vec::<u64>::new());
    }

    #[test]
    fn infinite_reach_and_corner_find_every_solid_in_them() {
        const INF: f32 = f32::INFINITY;
        let grid = grid(&[circle(1.0, [-50.0, -50.0]), circle(1.0, [1.0e6, 1.0e6])]);
        assert_eq!(keys(grid.near([0.0, 0.0], INF)), vec![0, 1]);
        assert_eq!(keys(grid.in_rect([-INF, -INF], [INF, INF])), vec![0, 1]);
        assert_eq!(keys(grid.in_rect([0.0, 0.0], [INF, INF])), vec![1]);
    }

    #[test]
    fn push_out_leaves_an_inside_corner() {
        let walls = [rect([5.0, 0.5], [0.0, 0.0]), rect([0.5, 5.0], [0.0, 0.0])];
        let out = grid(&walls).push_out([1.0, 1.0], 1.0);
        for wall in walls {
            assert!(wall.distance(out) >= 1.0 - 1e-4, "{out:?}");
        }
    }

    #[test]
    fn push_out_without_solids_is_unchanged() {
        let grid = SolidGrid::new(8.0);
        assert_eq!(grid.push_out([3.0, -4.0], 1.0), [3.0, -4.0]);
    }

    #[test]
    fn push_out_wedged_point_is_finite() {
        let grid = grid(&[circle(2.0, [-2.5, 0.0]), circle(2.0, [2.5, 0.0])]);
        let out = grid.push_out([0.0, 0.0], 1.0);
        assert!(out[0].is_finite() && out[1].is_finite(), "{out:?}");
    }

    #[test]
    fn push_out_matches_always_making_every_pass() {
        let mut lcg = Lcg(3);
        let footprints: Vec<Footprint> = (0..200)
            .map(|_| circle(lcg.range(0.5, 4.0), lcg.point(50.0)))
            .collect();
        let grid = grid(&footprints);
        let pass = |point| {
            grid.deepest(point, 1.0)
                .into_iter()
                .flatten()
                .fold(point, |point, (_, solid)| solid.push_out(point, 1.0))
        };
        let (mut open, mut moved_again) = (0, 0);
        for _ in 0..2000 {
            let start = lcg.point(60.0);
            let once = pass(start);
            let twice = pass(once);
            assert_eq!(grid.push_out(start, 1.0), twice, "{start:?}");
            open += usize::from(grid.near(start, 1.0).next().is_none());
            moved_again += usize::from(twice != once);
        }
        assert!(open > 100, "too little open ground: {open}");
        assert!(moved_again > 100, "the second pass is idle: {moved_again}");
    }

    #[test]
    fn deepest_keeps_the_eight_deepest_in_order() {
        // Ten circles on the point, shallowest first, so the last two in are the deepest.
        let circles: Vec<Footprint> = (1..=10).map(|r| circle(r as f32, [0.0, 0.0])).collect();
        let depths: Vec<f32> = grid(&circles)
            .deepest([0.0, 0.0], 1.0)
            .into_iter()
            .flatten()
            .map(|(distance, _)| distance)
            .collect();
        assert_eq!(depths, [-10.0, -9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0]);
    }
}
