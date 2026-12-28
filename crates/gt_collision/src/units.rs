//! The index of moving units, refilled every frame, and the push that keeps them apart.

use std::f32::consts::TAU;

use crate::cells::CellMap;
use crate::shape::{self, Bounds};

/// Units closer than this, in metres, have no direction between them.
const COINCIDENT: f32 = 0.001;
/// A heavier unit counts as this heavy, so that two of them still add up to a finite sum.
const MAX_WEIGHT: f32 = 1.0e30;
/// A unit with a larger radius is left out: every refill files it in each cell it covers.
const MAX_RADIUS: f32 = 100.0;

/// How hard units are pushed apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeparationRules {
    /// The part of the overlaps closed in one frame; below 1 damps the overshoot in a crowd.
    pub strength: f32,
    /// The fastest a push may move a unit, in metres a second.
    pub max_speed: f32,
}

impl Default for SeparationRules {
    fn default() -> Self {
        Self {
            strength: 0.5,
            max_speed: 6.0,
        }
    }
}

/// A unit as the index knows it: a disc under the caller's id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct UnitEntry {
    pub(crate) id: u64,
    pub(crate) pos: [f32; 2],
    pub(crate) radius: f32,
    /// The heavier of two units moves less.
    pub(crate) weight: f32,
}

impl UnitEntry {
    /// A bad unit is left out, so that it cannot poison its neighbours or stall a refill.
    pub(crate) fn is_valid(&self) -> bool {
        let radius = self.radius > 0.0 && self.radius <= MAX_RADIUS;
        self.pos.iter().all(|v| v.is_finite()) && radius
    }

    fn bounds(&self) -> Bounds {
        square(self.pos, self.radius)
    }
}

/// What separation found for one unit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Push {
    /// How far to move this frame, in metres.
    pub(crate) push: [f32; 2],
    pub(crate) pair_tests: u32,
    /// The deepest overlap, as a fraction of the two radii's sum.
    pub(crate) max_overlap: f32,
}

/// Units found by where they are.
pub(crate) struct UnitGrid {
    map: CellMap,
    /// The cell map's slot numbers index this.
    units: Vec<UnitEntry>,
}

impl UnitGrid {
    /// `cell` is the side of a cell in metres.
    pub(crate) fn new(cell: f32) -> Self {
        Self {
            map: CellMap::new(cell),
            units: Vec::new(),
        }
    }

    /// Replaces every unit, reusing the storage of the last fill.
    pub(crate) fn refill(&mut self, units: impl IntoIterator<Item = UnitEntry>) {
        self.map.clear();
        self.units.clear();
        for unit in units.into_iter().filter(UnitEntry::is_valid) {
            self.map.insert(self.units.len() as u32, unit.bounds());
            self.units.push(unit);
        }
        self.map.drop_empty();
    }

    pub(crate) fn len(&self) -> usize {
        self.units.len()
    }

    /// Units whose disc comes within `reach` of `point`.
    pub(crate) fn near(
        &self,
        point: [f32; 2],
        reach: f32,
    ) -> impl Iterator<Item = &UnitEntry> + '_ {
        // A negative reach asks for units the point is deep inside: search at the point.
        self.candidates(square(point, reach.max(0.0)))
            .filter(move |unit| distance(point, unit.pos) - unit.radius <= reach)
    }

    /// Units whose disc's bounds meet the rectangle with corners `a` and `b`, in any order.
    pub(crate) fn in_rect(
        &self,
        a: [f32; 2],
        b: [f32; 2],
    ) -> impl Iterator<Item = &UnitEntry> + '_ {
        let rect = shape::ordered(a, b);
        self.candidates(rect)
            .filter(move |unit| shape::meet(unit.bounds(), rect))
    }

    /// The push that moves `unit` away from the units it overlaps. It depends only on where
    /// they all are, not on the order they are asked in.
    pub(crate) fn separation(&self, unit: UnitEntry, rules: SeparationRules, dt: f32) -> Push {
        let mut found = Push::default();
        if !unit.is_valid() {
            return found;
        }
        let mut sum = [0.0, 0.0];
        for other in self.candidates(unit.bounds()) {
            if other.id == unit.id {
                continue;
            }
            found.pair_tests += 1;
            let apart = distance(unit.pos, other.pos);
            let radii = unit.radius + other.radius;
            let overlap = radii - apart;
            if overlap <= 0.0 {
                continue;
            }
            let direction = if apart < COINCIDENT {
                pair_direction(unit.id, other.id)
            } else {
                [0, 1].map(|axis| (unit.pos[axis] - other.pos[axis]) / apart)
            };
            let moved = overlap * share(unit.weight, other.weight);
            sum = [0, 1].map(|axis| sum[axis] + direction[axis] * moved);
            found.max_overlap = found.max_overlap.max(overlap / radii);
        }
        // No time, no movement: a negative or zero `dt` caps the push at nothing.
        let cap = (rules.max_speed * dt).max(0.0);
        found.push = capped(sum.map(|v| v * rules.strength), cap);
        found
    }

    /// Units sharing a cell with `bounds`, each once.
    fn candidates(&self, bounds: Bounds) -> impl Iterator<Item = &UnitEntry> + '_ {
        self.map
            .query(bounds)
            .map(|slot| &self.units[slot as usize])
    }
}

fn square(center: [f32; 2], half: f32) -> Bounds {
    (center.map(|v| v - half), center.map(|v| v + half))
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The part of an overlap the unit of weight `own` moves; the other unit moves the rest.
fn share(own: f32, other: f32) -> f32 {
    // A NaN survives the clamp, fails the test below and so splits evenly.
    let [own, other] = [own, other].map(|weight| weight.clamp(0.0, MAX_WEIGHT));
    if own + other > 0.0 {
        other / (own + other)
    } else {
        0.5
    }
}

/// A direction for two units on one spot: each pair of ids has its own, and the two units of a
/// pair get opposite ones.
fn pair_direction(own: u64, other: u64) -> [f32; 2] {
    let hash = splitmix64(own.min(other) ^ own.max(other).rotate_left(32));
    // The top 24 bits are as many as an `f32` holds exactly.
    let angle = (hash >> 40) as f32 / (1u32 << 24) as f32 * TAU;
    let sign = if own > other { -1.0 } else { 1.0 };
    [sign * angle.cos(), sign * angle.sin()]
}

pub(crate) fn splitmix64(seed: u64) -> u64 {
    let mut mixed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

/// `vector` shortened to `length` if it is longer; zero if it has no finite length, as under
/// rules with a strength that is not finite.
fn capped(vector: [f32; 2], length: f32) -> [f32; 2] {
    let found = vector[0].hypot(vector[1]);
    if !found.is_finite() {
        [0.0, 0.0]
    } else if found > length {
        vector.map(|v| v * (length / found))
    } else {
        vector
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{PI, TAU};

    const DT: f32 = 1.0 / 60.0;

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

    fn e(id: u64, x: f32, z: f32, r: f32) -> UnitEntry {
        UnitEntry {
            id,
            pos: [x, z],
            radius: r,
            weight: r * r,
        }
    }

    fn weighing(weight: f32, unit: UnitEntry) -> UnitEntry {
        UnitEntry { weight, ..unit }
    }

    fn rules(strength: f32, max_speed: f32) -> SeparationRules {
        SeparationRules {
            strength,
            max_speed,
        }
    }

    fn grid(units: &[UnitEntry]) -> UnitGrid {
        let mut grid = UnitGrid::new(2.0);
        grid.refill(units.iter().copied());
        grid
    }

    /// The push of each of two overlapping units, uncapped at half strength.
    fn pushes(a: UnitEntry, b: UnitEntry) -> [Push; 2] {
        let grid = grid(&[a, b]);
        [a, b].map(|unit| grid.separation(unit, rules(0.5, 100.0), DT))
    }

    fn close(a: [f32; 2], b: [f32; 2], epsilon: f32) -> bool {
        (a[0] - b[0]).abs() <= epsilon && (a[1] - b[1]).abs() <= epsilon
    }

    fn assert_pushes(found: [Push; 2], expected: [[f32; 2]; 2]) {
        for (push, expected) in found.iter().zip(expected) {
            assert!(close(push.push, expected, 1e-4), "{push:?} {expected:?}");
        }
    }

    /// 300 units of mixed sizes, crowded enough that most overlap some other.
    fn scene(lcg: &mut Lcg) -> Vec<UnitEntry> {
        (0..300)
            .map(|id| {
                let [x, z] = lcg.point(30.0);
                e(id, x, z, lcg.range(0.3, 3.0))
            })
            .collect()
    }

    fn ids<'a>(found: impl Iterator<Item = &'a UnitEntry>) -> Vec<u64> {
        let mut ids: Vec<u64> = found.map(|unit| unit.id).collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn default_rules() {
        assert_eq!(SeparationRules::default(), rules(0.5, 6.0));
    }

    #[test]
    fn pair_moves_equal_and_opposite() {
        let found = pushes(e(1, 0.0, 0.0, 0.5), e(2, 0.6, 0.0, 0.5));
        assert_pushes(found, [[-0.1, 0.0], [0.1, 0.0]]);
        for push in found {
            assert_eq!(push.pair_tests, 1);
            assert!((push.max_overlap - 0.4).abs() < 1e-4, "{push:?}");
        }
    }

    #[test]
    fn weights_split_the_overlap() {
        let a = weighing(3.0, e(1, 0.0, 0.0, 0.5));
        let b = weighing(1.0, e(2, 0.6, 0.0, 0.5));
        assert_pushes(pushes(a, b), [[-0.05, 0.0], [0.15, 0.0]]);
    }

    #[test]
    fn zero_weights_split_evenly() {
        let a = weighing(0.0, e(1, 0.0, 0.0, 0.5));
        let b = weighing(0.0, e(2, 0.6, 0.0, 0.5));
        assert_pushes(pushes(a, b), [[-0.1, 0.0], [0.1, 0.0]]);
    }

    #[test]
    fn unbounded_and_bad_weights_stay_finite() {
        let a = e(1, 0.0, 0.0, 0.5);
        let b = e(2, 0.6, 0.0, 0.5);
        let immovable = pushes(weighing(f32::INFINITY, a), weighing(1.0, b));
        assert_pushes(immovable, [[0.0, 0.0], [0.2, 0.0]]);
        for both in [f32::INFINITY, f32::MAX, f32::NAN, -1.0] {
            let found = pushes(weighing(both, a), weighing(both, b));
            assert_pushes(found, [[-0.1, 0.0], [0.1, 0.0]]);
        }
        let weightless = pushes(weighing(-1.0, a), weighing(1.0, b));
        assert_pushes(weightless, [[-0.2, 0.0], [0.0, 0.0]]);
    }

    #[test]
    fn lone_and_touching_units_get_zero() {
        let a = e(1, 0.0, 0.0, 0.5);
        let lone = grid(&[a]).separation(a, SeparationRules::default(), DT);
        assert_eq!(lone, Push::default());
        for push in pushes(a, e(2, 1.0, 0.0, 0.5)) {
            assert_eq!(push.push, [0.0, 0.0]);
            assert_eq!(push.max_overlap, 0.0);
        }
    }

    #[test]
    fn push_is_capped() {
        let a = e(1, 0.0, 0.0, 0.5);
        let grid = grid(&[a, e(2, 0.1, 0.0, 0.5)]);
        let push = grid.separation(a, SeparationRules::default(), DT).push;
        assert!(close(push, [-6.0 * DT, 0.0], 1e-4), "{push:?}");
    }

    #[test]
    fn zero_dt_gives_zero() {
        let a = e(1, 0.0, 0.0, 0.5);
        let grid = grid(&[a, e(2, 0.1, 0.0, 0.5)]);
        let push = grid.separation(a, SeparationRules::default(), 0.0).push;
        assert_eq!(push, [0.0, 0.0]);
    }

    #[test]
    fn coincident_pair_gets_opposite_directions() {
        let at_one_point = |a, b| pushes(e(a, 4.0, 4.0, 0.5), e(b, 4.0, 4.0, 0.5));
        let [first, second] = at_one_point(1, 2).map(|push| push.push);
        assert!(first[0].hypot(first[1]) > 0.1, "{first:?}");
        assert!(
            close(first, [-second[0], -second[1]], 1e-4),
            "{first:?} {second:?}"
        );

        let other = at_one_point(1, 3)[0].push;
        let angle = |v: [f32; 2]| v[1].atan2(v[0]);
        let apart = (angle(first) - angle(other)).rem_euclid(TAU);
        assert!(PI - (apart - PI).abs() >= 1e-3, "{first:?} {other:?}");
    }

    #[test]
    fn order_does_not_matter() {
        let mut lcg = Lcg(4);
        let units = scene(&mut lcg);
        let mut shuffled = units.clone();
        for last in (1..shuffled.len()).rev() {
            shuffled.swap(last, lcg.range(0.0, last as f32 + 1.0) as usize);
        }
        assert_ne!(shuffled, units);

        let (ordered, mixed) = (grid(&units), grid(&shuffled));
        let mut pushed = 0;
        for &unit in &units {
            let a = ordered.separation(unit, rules(0.5, 100.0), DT);
            let b = mixed.separation(unit, rules(0.5, 100.0), DT);
            assert!(close(a.push, b.push, 1e-5), "{a:?} {b:?}");
            pushed += usize::from(a.push != [0.0, 0.0]);
        }
        assert!(pushed > 100, "the scene is too sparse: {pushed}");
    }

    #[test]
    fn near_and_in_rect_match_brute_force() {
        let mut lcg = Lcg(5);
        let units = scene(&mut lcg);
        let grid = grid(&units);
        let matching = |keep: &dyn Fn(&UnitEntry) -> bool| ids(units.iter().filter(|u| keep(u)));
        let mut hits = 0;
        for _ in 0..100 {
            let (point, reach) = (lcg.point(30.0), lcg.range(-1.0, 8.0));
            let expected =
                matching(&|u| (u.pos[0] - point[0]).hypot(u.pos[1] - point[1]) - u.radius <= reach);
            hits += expected.len();
            assert_eq!(ids(grid.near(point, reach)), expected);

            let (a, b) = (lcg.point(30.0), lcg.point(30.0));
            let expected = matching(&|u| {
                (0..2).all(|i| {
                    u.pos[i] - u.radius <= a[i].max(b[i]) && u.pos[i] + u.radius >= a[i].min(b[i])
                })
            });
            hits += expected.len();
            assert_eq!(ids(grid.in_rect(a, b)), expected);
        }
        assert!(hits > 100, "the scene is too sparse: {hits}");
    }

    #[test]
    fn refill_replaces_the_last_fill() {
        let mut grid = grid(&[e(1, 0.0, 0.0, 0.5), e(2, 50.0, 50.0, 0.5)]);
        grid.refill([e(3, 101.0, 101.0, 0.5)]);
        assert_eq!(grid.len(), 1);
        assert_eq!(ids(grid.near([0.0, 0.0], f32::INFINITY)), vec![3]);
        assert_eq!(grid.map.cell_count(), 1);
    }

    #[test]
    fn refill_skips_bad_units() {
        let a = e(1, 0.0, 0.0, 0.5);
        let b = e(2, 0.6, 0.0, 0.5);
        let grid = grid(&[
            a,
            e(3, f32::NAN, 0.0, 0.5),
            e(4, 0.0, f32::INFINITY, 0.5),
            e(5, 0.2, 0.0, 0.0),
            e(6, 0.2, 0.0, f32::NAN),
            e(7, 0.2, 0.0, f32::INFINITY),
            e(8, 0.2, 0.0, 100.1),
            b,
        ]);
        assert_eq!(grid.len(), 2);
        let found = [a, b].map(|unit| grid.separation(unit, rules(0.5, 100.0), DT));
        assert_pushes(found, [[-0.1, 0.0], [0.1, 0.0]]);
        assert_eq!(found.map(|push| push.pair_tests), [1, 1]);
    }

    #[test]
    fn the_largest_unit_is_kept() {
        assert_eq!(grid(&[e(1, 0.0, 0.0, 100.0)]).len(), 1);
    }

    #[test]
    fn a_strength_that_is_not_finite_pushes_nothing() {
        let a = e(1, 0.0, 0.0, 0.5);
        let grid = grid(&[a, e(2, 0.6, 0.0, 0.5)]);
        let lone = e(3, 50.0, 50.0, 0.5);
        // The last is finite but overflows against a deep enough overlap.
        for strength in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX] {
            for unit in [a, lone] {
                let push = grid.separation(unit, rules(strength, 6.0), DT).push;
                assert!(push.iter().all(|v| v.is_finite()), "{strength}: {push:?}");
            }
        }
        let push = grid.separation(a, rules(f32::NAN, 6.0), DT).push;
        assert_eq!(push, [0.0, 0.0]);
    }

    #[test]
    fn a_bad_unit_gets_nothing() {
        let grid = grid(&[e(1, 0.0, 0.0, 0.5)]);
        for bad in [
            e(2, f32::NAN, 0.0, 0.5),
            e(2, 0.0, 0.0, f32::INFINITY),
            e(2, 0.0, 0.0, -1.0),
        ] {
            let push = grid.separation(bad, SeparationRules::default(), DT);
            assert_eq!(push, Push::default(), "{bad:?}");
        }
    }

    #[test]
    fn stack_of_200_spreads() {
        let mut units: Vec<UnitEntry> = (0..200).map(|id| e(id, 0.0, 0.0, 0.5)).collect();
        let mut grid = UnitGrid::new(2.0);
        // The cap moves a unit at most 0.1 m a step, and the settled disc is about 7 m in radius.
        for _ in 0..600 {
            grid.refill(units.iter().copied());
            let pushes: Vec<Push> = units
                .iter()
                .map(|&unit| grid.separation(unit, SeparationRules::default(), DT))
                .collect();
            for (unit, push) in units.iter_mut().zip(pushes) {
                unit.pos = [unit.pos[0] + push.push[0], unit.pos[1] + push.push[1]];
            }
        }
        grid.refill(units.iter().copied());
        assert_eq!(grid.len(), 200, "every position is finite");
        let deepest = units
            .iter()
            .map(|&unit| grid.separation(unit, SeparationRules::default(), DT))
            .fold(0.0, |deepest: f32, push| deepest.max(push.max_overlap));
        assert!(deepest <= 0.05, "{deepest}");
    }
}
