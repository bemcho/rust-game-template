//! The plan of a move order: where each unit is to end up, and the fields that lead there.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use crate::field::{Field, apart, corridor};
use crate::grid::{Grid, TILE};
use crate::search::{Path, astar, snap};
use crate::spread::spread;
use crate::tiles::tile_of;

/// Units of one class whose tiles are no more than this apart, diagonals counting one, plan
/// together; so do units joined through others.
const CLUSTER_REACH: i32 = 4;

/// A unit to be ordered: where it stands on the (x, z) plane, and its radius in metres.
#[derive(Clone, Copy, Debug)]
pub struct Agent {
    pub at: [f32; 2],
    pub radius: f32,
}

/// The bounds of a plan.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// How far, in metres, a click or a unit inside a solid is moved out of it, and how far
    /// from the goal a unit's slot may be.
    pub snap_radius: f32,
    /// The cells one search may expand before it gives up.
    pub max_expansions: usize,
    /// How much a search favours cells near the goal. At 1 it finds the cheapest path; above 1
    /// it favours the goal more strongly. The bound of at most weight times the shortest
    /// path's cost for a completed search has been shown for 1.0 and 1.5. Below 1,
    /// or not finite, counts as 1.
    pub heuristic_weight: f32,
    /// The room, in metres, left between the slots of two units.
    pub gap: f32,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            snap_radius: 64.0,
            max_expansions: 2_000_000,
            heuristic_weight: 1.5,
            gap: 0.2,
        }
    }
}

/// What a plan says for one unit.
pub enum UnitPlan {
    /// Follow `field` to `slot`.
    Route { slot: [f32; 2], field: Arc<Field> },
    /// There is no room for the unit near the goal, or where it stands.
    Failed,
}

/// The slots an order that is planned again already holds.
#[derive(Default)]
pub(crate) struct Held {
    /// The slot of each agent, in their order, if it has one. May be shorter than the agents.
    pub(crate) own: Vec<Option<[f32; 2]>>,
    /// The slot and radius of each unit of the order that is not planned this time.
    pub(crate) others: Vec<([f32; 2], f32)>,
}

/// What an order cost to plan. The times are 0 on the web.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlanTiming {
    pub search_ms: f32,
    pub field_ms: f32,
    /// The cells the fields integrated.
    pub cells: usize,
    /// The cells the searches expanded.
    pub expanded: usize,
}

/// The plan of a move order.
pub struct OrderPlan {
    /// One for each agent, in their order.
    pub units: Vec<UnitPlan>,
    /// Whether a search gave up at [`Limits::max_expansions`], so a way may have been missed.
    pub capped: bool,
    pub timing: PlanTiming,
    /// Search and field time in ms by size class, excluding shared planning overhead.
    /// Like the aggregate timings, these are 0 on the web.
    pub class_ms: BTreeMap<u8, f32>,
}

/// Plans the way of every agent to the point `to`. The same arguments give the same plan.
///
/// Units near each other and of one size share a [`Field`]. Each gets a slot of its own round
/// the goal, as far as there is room. When the goal cannot be reached, the slots are round the
/// cell nearest it that can.
pub fn plan_order(grid: &Grid, agents: &[Agent], to: [f32; 2], limits: &Limits) -> OrderPlan {
    replan_order(grid, agents, to, limits, &Held::default())
}

/// [`plan_order`] for units of an order planned before. A unit keeps the slot it holds while it
/// still fits on it and the cell the slots are spread round sees it, no farther off than they
/// are spread. The others get new slots, as far as there is room clear of every held one.
pub(crate) fn replan_order(
    grid: &Grid,
    agents: &[Agent],
    to: [f32; 2],
    limits: &Limits,
    held: &Held,
) -> OrderPlan {
    let mut planner = Planner {
        grid,
        agents,
        limits,
        held,
        order: OrderPlan {
            units: agents.iter().map(|_| UnitPlan::Failed).collect(),
            capped: false,
            timing: PlanTiming::default(),
            class_ms: BTreeMap::new(),
        },
    };
    let Some((centre, largest)) = planner.centre(to) else {
        return planner.order;
    };
    let clusters = clusters(planner.members(largest));
    let paths: Vec<Path> = clusters
        .iter()
        .map(|cluster| planner.search(cluster, centre))
        .collect();

    // The clusters that can get to the centre share one set of slots round it.
    let mut slots = vec![grid.center(centre); agents.len()];
    let arriving: Vec<Member> = clusters
        .iter()
        .zip(&paths)
        .filter(|(_, path)| path.complete)
        .flat_map(|(cluster, _)| cluster.iter().copied())
        .collect();
    planner.place(&arriving, centre, &mut slots);

    for (cluster, path) in clusters.into_iter().zip(paths) {
        planner.route(cluster, path, centre, &slots);
    }
    planner.order
}

/// A unit that can be planned for.
#[derive(Clone, Copy)]
struct Member {
    /// Its place among the agents.
    unit: usize,
    class: u8,
    /// The cell it fits on nearest to where it stands.
    start: [i32; 2],
}

struct Planner<'a> {
    grid: &'a Grid,
    agents: &'a [Agent],
    limits: &'a Limits,
    held: &'a Held,
    order: OrderPlan,
}

impl Planner<'_> {
    /// The cell the order leads to, and the largest class that fits on it: of the classes
    /// ordered, the largest that has room near `to`.
    fn centre(&self, to: [f32; 2]) -> Option<([i32; 2], u8)> {
        let mut classes: Vec<u8> = self
            .agents
            .iter()
            .map(|agent| self.grid.class_of(agent.radius))
            .collect();
        classes.sort_unstable_by(|a, b| b.cmp(a));
        classes.dedup();
        classes.into_iter().find_map(|class| {
            let cell = snap(self.grid, to, class, self.limits.snap_radius)?;
            Some((cell, class))
        })
    }

    /// The units no larger than `largest` that have room where they stand.
    fn members(&self, largest: u8) -> Vec<Member> {
        let member = |(unit, agent): (usize, &Agent)| {
            let class = self.grid.class_of(agent.radius);
            if class > largest {
                return None;
            }
            let start = snap(self.grid, agent.at, class, self.limits.snap_radius)?;
            Some(Member { unit, class, start })
        };
        self.agents.iter().enumerate().filter_map(member).collect()
    }

    /// A* for `units`, of one class, from the one nearest their middle to `goal`.
    fn search(&mut self, units: &[Member], goal: [i32; 2]) -> Path {
        let started = now();
        let from = middlemost(units);
        let (limit, weight) = (self.limits.max_expansions, self.limits.heuristic_weight);
        let path = astar(self.grid, from.start, goal, from.class, limit, weight);
        self.order.capped |= path.capped;
        self.order.timing.expanded += path.expanded;
        let ms = millis_since(started);
        self.order.timing.search_ms += ms;
        *self.order.class_ms.entry(from.class).or_default() += ms;
        path
    }

    /// Writes a slot for each of `units`, at the unit's place in `slots`: the one it holds,
    /// while that is still good round `centre`, else a new one round `centre`.
    fn place(&self, units: &[Member], centre: [i32; 2], slots: &mut [[f32; 2]]) {
        let own = |unit: usize| self.held.own.get(unit).copied().flatten();
        let mut moving = vec![false; self.agents.len()];
        let mut unplaced = Vec::new();
        for member in units {
            match own(member.unit).filter(|&slot| self.still_good(slot, centre, member.class)) {
                Some(slot) => slots[member.unit] = slot,
                None => {
                    moving[member.unit] = true;
                    unplaced.push(member.unit);
                }
            }
        }
        // Every other slot held in the order stays taken, also those of other clusters.
        let mut taken = self.held.others.clone();
        taken.extend((0..self.agents.len()).filter_map(|unit| {
            let slot = own(unit).filter(|_| !moving[unit])?;
            Some((slot, self.agents[unit].radius))
        }));

        let agents = unplaced.iter().map(|&unit| self.agents[unit]);
        let (radii, at): (Vec<f32>, Vec<[f32; 2]>) =
            agents.map(|agent| (agent.radius, agent.at)).unzip();
        let (gap, range) = (self.limits.gap, self.limits.snap_radius);
        let spots = spread(self.grid, centre, &radii, &at, &taken, gap, range);
        for (unit, spot) in unplaced.into_iter().zip(spots) {
            slots[unit] = spot;
        }
    }

    /// Whether a spread round `centre` could still give `slot` to a unit of `class`.
    fn still_good(&self, slot: [f32; 2], centre: [i32; 2], class: u8) -> bool {
        let sees = |cell| self.grid.line_clear(centre, cell, class);
        apart(slot, self.grid.center(centre)) <= self.limits.snap_radius
            && self.grid.cell_of(slot).is_some_and(sees)
    }

    /// Gives every unit of a cluster its field and slot. `path` is the cluster's search for
    /// `centre`; if it got there, `slots` has the units' slots round it.
    fn route(
        &mut self,
        cluster: Vec<Member>,
        mut path: Path,
        centre: [i32; 2],
        slots: &[[f32; 2]],
    ) {
        let have_slots = path.complete;
        let mut left = cluster;
        loop {
            let mut theirs = slots.to_vec();
            if !path.complete {
                // As near to the centre as they can get.
                self.place(&left, path.end(), &mut theirs);
            } else if !have_slots {
                self.place(&left, centre, &mut theirs);
            }
            left = self.lead(left, &path, &theirs);
            if left.is_empty() {
                return;
            }
            // Solids cut these off inside the corridor. One of them searches for them all,
            // and those its field does not reach either go round again. Its own start is
            // always reached, so there are fewer each time.
            path = self.search(&left, centre);
        }
    }

    /// Builds the field to the end of `path`, and gives it with their slots to those of `units`
    /// it reaches. Returns the others.
    fn lead(&mut self, units: Vec<Member>, path: &Path, slots: &[[f32; 2]]) -> Vec<Member> {
        let started = now();
        let grid = self.grid;
        let goal = path.end();
        let starts: Vec<[i32; 2]> = units.iter().map(|member| member.start).collect();
        let slot_cells = units.iter().map(|m| grid.clamp_cell(slots[m.unit]));
        let around_goal = tiles_round(goal, slot_cells);
        let tiles = corridor(grid, &path.cells, &starts, &around_goal);
        let centres = path.cells.iter().map(|&c| grid.center(c)).collect();
        let (class, range) = (units[0].class, self.limits.snap_radius);
        let field = Arc::new(Field::integrate(grid, goal, class, &tiles, centres, range));
        self.order.timing.cells += field.cells();
        let ms = millis_since(started);
        self.order.timing.field_ms += ms;
        *self.order.class_ms.entry(class).or_default() += ms;

        let mut left = Vec::new();
        for member in units {
            if field.distance(member.start).is_none() {
                left.push(member);
                continue;
            }
            self.order.units[member.unit] = UnitPlan::Route {
                slot: slots[member.unit],
                field: field.clone(),
            };
        }
        left
    }
}

/// The units grouped by class, and within a class by how near their tiles are.
fn clusters(members: Vec<Member>) -> Vec<Vec<Member>> {
    let mut by_tile: BTreeMap<(u8, [i32; 2]), Vec<Member>> = BTreeMap::new();
    for member in members {
        let key = (member.class, tile_of(member.start));
        by_tile.entry(key).or_default().push(member);
    }
    let mut clusters = Vec::new();
    while let Some(((class, tile), mut cluster)) = by_tile.pop_first() {
        let mut open = vec![tile];
        while let Some([x, z]) = open.pop() {
            for x in x - CLUSTER_REACH..=x + CLUSTER_REACH {
                for z in z - CLUSTER_REACH..=z + CLUSTER_REACH {
                    if let Some(near) = by_tile.remove(&(class, [x, z])) {
                        cluster.extend(near);
                        open.push([x, z]);
                    }
                }
            }
        }
        clusters.push(cluster);
    }
    clusters
}

/// The unit whose start is nearest the mean of all starts; of equals, the lowest cell index.
fn middlemost(units: &[Member]) -> Member {
    let mean = [0, 1].map(|k| {
        let sum: f64 = units.iter().map(|m| f64::from(m.start[k])).sum();
        sum / units.len() as f64
    });
    let off = |m: &Member| {
        let [x, z] = [0, 1].map(|k| f64::from(m.start[k]) - mean[k]);
        x * x + z * z
    };
    *units
        .iter()
        .min_by(|a, b| {
            let index = |m: &Member| [m.start[1], m.start[0]];
            off(a).total_cmp(&off(b)).then(index(a).cmp(&index(b)))
        })
        .expect("a cluster has units")
}

/// A cell of every tile of the rectangle round `goal` and `cells`. A straight line from the goal
/// to a slot stays inside it, so a corridor with these tiles reaches every slot in sight.
fn tiles_round(goal: [i32; 2], cells: impl Iterator<Item = [i32; 2]>) -> Vec<[i32; 2]> {
    let (min, max) = cells.fold((goal, goal), |(min, max), c| {
        (
            [0, 1].map(|k| min[k].min(c[k])),
            [0, 1].map(|k| max[k].max(c[k])),
        )
    });
    let (min, max) = (tile_of(min), tile_of(max));
    (min[1]..=max[1])
        .flat_map(|z| (min[0]..=max[0]).map(move |x| [x * TILE, z * TILE]))
        .collect()
}

/// The clock for `PlanTiming`. `std` has none on the web, so there the timings stay 0.
pub(crate) fn now() -> Option<Instant> {
    (!cfg!(all(target_arch = "wasm32", target_os = "unknown"))).then(Instant::now)
}

pub(crate) fn millis_since(started: Option<Instant>) -> f32 {
    started.map_or(0.0, |s| s.elapsed().as_secs_f32() * 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::tests::Lcg;
    use crate::grid::{BLOCKED, OPEN};

    fn map(size: f32) -> Grid {
        Grid::new([0.0, 0.0], size, 1.0, 3.0)
    }

    fn paint(grid: &mut Grid, low: [f32; 2], high: [f32; 2], cost: u8) {
        grid.fill(low, high, |_| cost);
    }

    /// Walls 2 m thick round the square between the two corners.
    fn wall_round(grid: &mut Grid, low: [f32; 2], high: [f32; 2]) {
        paint(grid, low, high, BLOCKED);
        paint(grid, low.map(|v| v + 2.0), high.map(|v| v - 2.0), OPEN);
    }

    /// `count` units of `radius` in rows of ten, 2 m apart, from `low`.
    fn blob(low: [f32; 2], count: usize, radius: f32) -> Vec<Agent> {
        (0..count)
            .map(|i| Agent {
                at: [
                    low[0] + (i % 10) as f32 * 2.0 + 0.5,
                    low[1] + (i / 10) as f32 * 2.0 + 0.5,
                ],
                radius,
            })
            .collect()
    }

    fn unit(at: [f32; 2]) -> Agent {
        Agent { at, radius: 0.5 }
    }

    fn plan(grid: &Grid, agents: &[Agent], to: [f32; 2]) -> OrderPlan {
        plan_order(grid, agents, to, &Limits::default())
    }

    /// The slot and the field of every unit, none of which has failed. Each slot is one its
    /// unit fits on and its field reaches.
    fn routes(grid: &Grid, agents: &[Agent], plan: &OrderPlan) -> Vec<([f32; 2], Arc<Field>)> {
        assert_eq!(plan.units.len(), agents.len());
        plan.units
            .iter()
            .zip(agents)
            .enumerate()
            .map(|(i, (unit, agent))| {
                let UnitPlan::Route { slot, field } = unit else {
                    panic!("unit {i} failed");
                };
                let c = grid.cell_of(*slot).unwrap();
                assert_eq!(field.class(), grid.class_of(agent.radius), "unit {i}");
                assert!(grid.passable_cell(c, field.class()), "unit {i}: {slot:?}");
                assert!(field.distance(c).is_some(), "unit {i}: {slot:?} unreached");
                (*slot, field.clone())
            })
            .collect()
    }

    /// The fields of the routes, each once.
    fn fields(routes: &[([f32; 2], Arc<Field>)]) -> Vec<Arc<Field>> {
        let mut fields: Vec<Arc<Field>> = Vec::new();
        for (_, field) in routes {
            if !fields.iter().any(|seen| Arc::ptr_eq(seen, field)) {
                fields.push(field.clone());
            }
        }
        fields
    }

    fn reaches(grid: &Grid, field: &Field, at: [f32; 2]) -> bool {
        field.distance(grid.cell_of(at).unwrap()).is_some()
    }

    #[test]
    fn one_group_shares_one_field() {
        let grid = map(512.0);
        let agents = blob([50.0, 50.0], 100, 0.5);
        let order = plan(&grid, &agents, [400.0, 300.0]);
        let routes = routes(&grid, &agents, &order);
        assert_eq!(fields(&routes).len(), 1);
        assert!(!order.capped);
        assert!(order.timing.cells >= 1000, "{}", order.timing.cells);
        assert!(order.timing.search_ms > 0.0 && order.timing.field_ms > 0.0);
    }

    #[test]
    fn a_scattered_selection_makes_several_plans() {
        let grid = map(2048.0);
        let mut agents = blob([100.0, 100.0], 20, 0.5);
        agents.extend(blob([1100.0, 100.0], 20, 0.5));
        let order = plan(&grid, &agents, [600.0, 900.0]);
        let routes = routes(&grid, &agents, &order);
        assert_eq!(fields(&routes).len(), 2);
        assert!(!Arc::ptr_eq(&routes[0].1, &routes[20].1));
        // One order, one set of spots: the two groups do not share any.
        for (i, (slot, _)) in routes.iter().enumerate() {
            assert!(routes[..i].iter().all(|(other, _)| other != slot));
        }
    }

    #[test]
    fn a_mixed_order_splits_by_class() {
        let grid = map(512.0);
        let mut agents = blob([50.0, 50.0], 20, 0.5);
        agents.extend(blob([50.0, 60.0], 10, 2.0));
        let order = plan(&grid, &agents, [400.0, 300.0]);
        let fields = fields(&routes(&grid, &agents, &order));
        let mut classes: Vec<u8> = fields.iter().map(|f| f.class()).collect();
        classes.sort_unstable();
        assert_eq!(classes, [1, 3]);
        assert_eq!(order.class_ms.keys().copied().collect::<Vec<_>>(), [1, 3]);
        let class_total: f32 = order.class_ms.values().sum();
        assert!((class_total - order.timing.search_ms - order.timing.field_ms).abs() < 0.01);
    }

    /// A channel from beside the blob to far south of any corridor of an order going east: the
    /// walls are closed to the north, and the only opening is at z = 224.
    fn channel() -> Grid {
        let mut grid = map(512.0);
        paint(&mut grid, [80.0, 90.0], [88.0, 224.0], BLOCKED);
        paint(&mut grid, [82.0, 92.0], [86.0, 224.0], OPEN);
        grid
    }

    #[test]
    fn a_unit_cut_off_from_its_corridor_gets_its_own_plan() {
        let grid = channel();
        let mut agents = blob([100.0, 100.0], 50, 0.5);
        agents.push(unit([83.5, 100.5]));
        let order = plan(&grid, &agents, [300.0, 100.0]);
        let routes = routes(&grid, &agents, &order);
        let (slot, own) = &routes[50];
        assert!(!Arc::ptr_eq(own, &routes[0].1));
        assert!(reaches(&grid, own, agents[50].at));
        assert!(!reaches(&grid, &routes[0].1, agents[50].at));
        // It still goes where the order says, to a spot of its own.
        assert_eq!(own.goal(), routes[0].1.goal());
        assert!(routes[..50].iter().all(|(other, _)| other != slot));
    }

    #[test]
    fn units_cut_off_together_share_their_new_plan() {
        let grid = channel();
        let mut agents = blob([100.0, 100.0], 50, 0.5);
        agents.extend([100.5, 104.5, 108.5].map(|z| unit([83.5, z])));
        let order = plan(&grid, &agents, [300.0, 100.0]);
        let routes = routes(&grid, &agents, &order);
        assert_eq!(fields(&routes).len(), 2);
        for i in 50..53 {
            assert!(reaches(&grid, &routes[i].1, agents[i].at), "unit {i}");
        }
    }

    #[test]
    fn units_with_no_way_to_the_others_goal_spread_where_they_can_get() {
        let mut grid = map(512.0);
        wall_round(&mut grid, [70.0, 90.0], [90.0, 110.0]);
        let mut agents = blob([100.0, 100.0], 50, 0.5);
        agents.extend([95.5, 99.5, 104.5].map(|z| unit([80.5, z])));
        let order = plan(&grid, &agents, [300.0, 100.0]);
        let routes = routes(&grid, &agents, &order);
        for i in 50..53 {
            let (slot, field) = &routes[i];
            assert!(reaches(&grid, field, agents[i].at), "unit {i}");
            // Inside the walls, by the side nearest the goal, and not on top of the others.
            assert!((72.0..88.0).contains(&slot[0]), "unit {i}: {slot:?}");
            assert!((92.0..108.0).contains(&slot[1]), "unit {i}: {slot:?}");
            assert!(field.goal()[0] > 86.0, "{:?}", field.goal());
            assert!(grid.segment_clear(field.goal(), *slot, 1), "unit {i}");
            assert!(routes[50..i].iter().all(|(other, _)| other != slot));
        }
        // The others are not held back by them.
        assert!(routes[..50].iter().all(|(slot, _)| slot[0] > 280.0));
    }

    #[test]
    fn a_shut_in_middle_unit_does_not_keep_the_others_from_the_click() {
        let mut grid = map(512.0);
        wall_round(&mut grid, [70.0, 90.0], [90.0, 110.0]);
        // Most of the selection is shut in, so the cluster's first search starts in there.
        let mut agents: Vec<Agent> = (0..30)
            .map(|i| unit([74.5 + (i % 6) as f32 * 2.0, 94.5 + (i / 6) as f32 * 2.0]))
            .collect();
        agents.extend(blob([100.0, 100.0], 10, 0.5));
        let order = plan(&grid, &agents, [300.0, 100.0]);
        let routes = routes(&grid, &agents, &order);
        for (i, (slot, _)) in routes.iter().enumerate() {
            if i < 30 {
                assert!(slot[0] < 88.0, "unit {i}: {slot:?}");
            } else {
                let off = (slot[0] - 300.0).hypot(slot[1] - 100.0);
                assert!(off < 10.0, "unit {i}: {slot:?}");
            }
        }
    }

    #[test]
    fn a_click_inside_a_solid_snaps_out() {
        let mut grid = map(512.0);
        paint(&mut grid, [290.0, 290.0], [310.0, 310.0], BLOCKED);
        let agents = blob([50.0, 50.0], 40, 0.5);
        let order = plan(&grid, &agents, [300.0, 300.0]);
        for (slot, _) in routes(&grid, &agents, &order) {
            let inside = slot.iter().all(|v| (290.0..310.0).contains(v));
            assert!(!inside, "{slot:?}");
        }
    }

    #[test]
    fn an_unreachable_goal_sends_units_to_the_nearest_reached_cell() {
        let mut grid = map(512.0);
        wall_round(&mut grid, [280.0, 280.0], [320.0, 320.0]);
        let agents = blob([50.0, 50.0], 40, 0.5);
        let order = plan(&grid, &agents, [300.0, 300.0]);
        for (slot, _) in routes(&grid, &agents, &order) {
            // The distance outside the walls' square.
            let off = [0, 1].map(|k| (280.0 - slot[k]).max(slot[k] - 320.0).max(0.0));
            let off = off[0].hypot(off[1]);
            assert!(off > 0.0 && off <= 10.0, "{slot:?} is {off} m out");
        }
        assert!(!order.capped);
    }

    #[test]
    fn a_search_that_hits_its_limit_is_reported() {
        let grid = map(512.0);
        let agents = blob([50.0, 50.0], 10, 0.5);
        let limits = Limits {
            max_expansions: 50,
            ..Limits::default()
        };
        let order = plan_order(&grid, &agents, [400.0, 400.0], &limits);
        assert!(order.capped);
        routes(&grid, &agents, &order);
    }

    #[test]
    fn the_expansions_are_counted_and_the_weight_lowers_them() {
        let mut grid = map(512.0);
        paint(&mut grid, [200.0, 0.0], [204.0, 300.0], BLOCKED);
        let agents = blob([50.0, 50.0], 10, 0.5);
        let [cheapest, weighted] = [1.0, 1.5].map(|heuristic_weight| {
            let limits = Limits {
                heuristic_weight,
                ..Limits::default()
            };
            let order = plan_order(&grid, &agents, [400.0, 100.0], &limits);
            let path = routes(&grid, &agents, &order)[0].1.path().len();
            // Every cell of the path but the goal was expanded.
            assert!(order.timing.expanded >= path - 1);
            order.timing.expanded
        });
        assert_eq!(Limits::default().heuristic_weight, 1.5);
        assert!(weighted < cheapest, "{weighted}, {cheapest}");
    }

    #[test]
    fn no_room_within_snap_radius_fails_every_unit() {
        let mut grid = map(512.0);
        paint(&mut grid, [0.0, 0.0], [512.0, 512.0], BLOCKED);
        paint(&mut grid, [40.0, 40.0], [70.0, 70.0], OPEN);
        let agents = blob([45.0, 45.0], 20, 0.5);
        let order = plan(&grid, &agents, [255.0, 55.0]);
        assert_eq!(order.units.len(), 20);
        assert!(order.units.iter().all(|u| matches!(u, UnitPlan::Failed)));
    }

    #[test]
    fn units_that_fit_nowhere_near_the_goal_or_their_start_fail_alone() {
        // Open ground in the west, and from it a lane one cell wide with the goal far along it.
        let mut grid = map(512.0);
        paint(&mut grid, [0.0, 0.0], [512.0, 512.0], BLOCKED);
        paint(&mut grid, [10.0, 40.0], [100.0, 70.0], OPEN);
        paint(&mut grid, [100.0, 55.0], [300.0, 56.0], OPEN);
        let agents = [
            unit([45.5, 55.5]),
            Agent {
                at: [45.5, 50.5],
                radius: 2.0,
            },
            // Far from any open ground.
            unit([400.5, 400.5]),
        ];
        let order = plan(&grid, &agents, [280.0, 55.5]);
        assert!(matches!(order.units[0], UnitPlan::Route { .. }));
        assert!(matches!(order.units[1], UnitPlan::Failed));
        assert!(matches!(order.units[2], UnitPlan::Failed));
    }

    #[test]
    fn every_slot_is_reached_even_across_a_tile_the_corridor_would_leave_out() {
        // A passage 3 cells wide runs from the goal to the south-east, over a corner of a tile
        // that holds no unit, path cell or slot. A gap of 50 m puts the second slot past it.
        let mut grid = map(512.0);
        let (goal, end) = ([127.5_f32, 100.5], [177.5_f32, 135.5]);
        let along = [0, 1].map(|k| end[k] - goal[k]);
        grid.fill([0.0, 0.0], [512.0, 512.0], |at| {
            let from = [0, 1].map(|k| at[k] - goal[k]);
            let t = (from[0] * along[0] + from[1] * along[1]) / along[0].hypot(along[1]).powi(2);
            let off = [0, 1].map(|k| from[k] - t.clamp(0.0, 1.0) * along[k]);
            let west = (90.0..128.0).contains(&at[0]) && (96.0..104.0).contains(&at[1]);
            let open = off[0].hypot(off[1]) <= 1.5 || west;
            if open { OPEN } else { BLOCKED }
        });
        let agents = [unit([100.5, 100.5]), unit([102.5, 100.5])];
        let limits = Limits {
            gap: 50.0,
            ..Limits::default()
        };
        let order = plan_order(&grid, &agents, goal, &limits);
        let routes = routes(&grid, &agents, &order);
        let far = routes.iter().map(|(slot, _)| slot[0]).fold(0.0, f32::max);
        assert!(far > 160.0, "{far}");
        assert_eq!(fields(&routes).len(), 1);
    }

    #[test]
    fn every_slot_is_reached_on_built_maps() {
        let mut rng = Lcg(17);
        let mut planned = 0;
        for _ in 0..10 {
            let mut grid = map(256.0);
            for _ in 0..500 {
                let low = [(); 2].map(|()| rng.below(256) as f32);
                let high = low.map(|v| v + 2.0 + rng.below(8) as f32);
                paint(&mut grid, low, high, BLOCKED);
            }
            let agents: Vec<Agent> = (0..80)
                .map(|i| Agent {
                    at: [(); 2].map(|()| 20.0 + rng.below(600) as f32 / 10.0),
                    radius: if i % 4 == 0 { 1.0 } else { 0.5 },
                })
                .collect();
            let to = [(); 2].map(|()| rng.below(256) as f32);
            let order = plan(&grid, &agents, to);
            for (unit, agent) in order.units.iter().zip(&agents) {
                let UnitPlan::Route { slot, field } = unit else {
                    continue;
                };
                planned += 1;
                assert!(field.distance(grid.cell_of(*slot).unwrap()).is_some());
                // Its start too, so the field leads it.
                let start = snap(&grid, agent.at, field.class(), 64.0).unwrap();
                assert!(field.distance(start).is_some(), "from {:?}", agent.at);
            }
        }
        assert!(planned > 600, "{planned}");
    }

    /// The slots of a replan of `agents` that hold `own`, beside `others`.
    fn replanned(
        grid: &Grid,
        agents: &[Agent],
        to: [f32; 2],
        own: &[Option<[f32; 2]>],
        others: &[[f32; 2]],
    ) -> Vec<[f32; 2]> {
        let held = Held {
            own: own.to_vec(),
            others: others.iter().map(|&slot| (slot, 0.5)).collect(),
        };
        let order = replan_order(grid, agents, to, &Limits::default(), &held);
        let routes = routes(grid, agents, &order);
        routes.into_iter().map(|(slot, _)| slot).collect()
    }

    /// Whether two units of 0.5 m radius have their room between these spots.
    fn clear_of(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) >= 1.2
    }

    #[test]
    fn a_replan_keeps_good_slots_and_spreads_the_rest_clear_of_all_held() {
        let grid = map(512.0);
        let agents = blob([50.0, 50.0], 3, 0.5);
        let kept = [[303.5, 100.5], [300.5, 100.5]];
        let others = [[298.5, 100.5], [300.5, 102.5]];
        let own = [Some(kept[0]), Some(kept[1])];
        let slots = replanned(&grid, &agents, [300.5, 100.5], &own, &others);
        assert_eq!(slots[..2], kept);
        for held in kept.into_iter().chain(others) {
            assert!(clear_of(slots[2], held), "{:?} by {held:?}", slots[2]);
        }
    }

    #[test]
    fn a_replan_moves_a_slot_that_is_covered_unseen_or_too_far() {
        let mut grid = map(512.0);
        paint(&mut grid, [310.0, 80.0], [312.0, 120.0], BLOCKED);
        paint(&mut grid, [296.0, 100.0], [297.0, 101.0], BLOCKED);
        let agents = blob([50.0, 50.0], 3, 0.5);
        // Under a block, behind a wall, and more than the snap radius from the click.
        let bad = [[296.5, 100.5], [320.5, 100.5], [200.5, 100.5]];
        let slots = replanned(&grid, &agents, [300.5, 100.5], &bad.map(Some), &[]);
        for (i, slot) in slots.iter().enumerate() {
            assert!(!bad.contains(slot), "unit {i}: {slot:?}");
            assert!(clear_of(*slot, [300.5, 100.5]) || *slot == [300.5, 100.5]);
            assert!(slots[..i].iter().all(|&other| clear_of(*slot, other)));
        }
    }

    #[test]
    fn a_replan_to_an_unreachable_goal_keeps_the_slots_outside_it() {
        let mut grid = map(512.0);
        wall_round(&mut grid, [280.0, 280.0], [320.0, 320.0]);
        let agents = blob([50.0, 50.0], 10, 0.5);
        let to = [300.0, 300.0];
        let order = plan(&grid, &agents, to);
        let first: Vec<[f32; 2]> = routes(&grid, &agents, &order)
            .into_iter()
            .map(|(slot, _)| slot)
            .collect();
        let own: Vec<Option<[f32; 2]>> = first.iter().copied().map(Some).collect();
        // The units have moved on, so a new spread would hand the spots out differently.
        let moved: Vec<Agent> = agents.iter().rev().copied().collect();
        assert_eq!(replanned(&grid, &moved, to, &own, &[]), first);
    }

    #[test]
    fn a_cluster_does_not_take_a_slot_another_cluster_keeps() {
        let mut grid = map(512.0);
        wall_round(&mut grid, [280.0, 280.0], [320.0, 320.0]);
        // Two clusters, both ending west of the walls, each placed on its own.
        let agents = [unit([50.5, 300.5]), unit([230.5, 300.5])];
        let to = [300.0, 300.0];
        let alone = plan(&grid, &agents[1..], to);
        let kept = routes(&grid, &agents[1..], &alone)[0].0;
        let slots = replanned(&grid, &agents, to, &[None, Some(kept)], &[]);
        assert_eq!(slots[1], kept);
        assert!(clear_of(slots[0], kept), "{:?} by {kept:?}", slots[0]);
    }

    #[test]
    fn the_plan_is_deterministic() {
        let mut grid = map(512.0);
        wall_round(&mut grid, [200.0, 200.0], [260.0, 260.0]);
        let mut agents = blob([50.0, 50.0], 60, 0.5);
        agents.extend(blob([50.0, 70.0], 10, 2.0));
        agents.extend(blob([400.0, 50.0], 10, 0.5));
        let [first, second] = [(); 2].map(|()| {
            let order = plan(&grid, &agents, [230.0, 230.0]);
            routes(&grid, &agents, &order)
                .into_iter()
                .map(|(slot, field)| (slot, field.path().to_vec()))
                .collect::<Vec<_>>()
        });
        assert_eq!(first, second);
    }
}
