//! Bevy integration: queue group orders, plan on snapshots and steer the units.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};

#[cfg(test)]
mod glam_order;
mod replan;
mod waypoints;

pub use waypoints::WaypointOrder;

use crate::grid::CellRect;
use crate::plan::{Held, millis_since, now, replan_order};
use crate::{Agent, Field, Grid, Limits, OrderPlan, Steer, UnitPlan};

/// World-space walk grid and the bounds of background planning.
pub struct PathPlugin {
    pub low: [f32; 2],
    pub size: f32,
    pub cell: f32,
    pub max_radius: f32,
    /// None leaves one thread of the async compute pool free (at least one task).
    pub max_tasks: Option<usize>,
    pub limits: Limits,
    /// How long a unit with a plan may stay within its radius of one place before its order
    /// ends there, with [`Arrived::held_back`] set, in seconds. [`f32::INFINITY`] turns this
    /// off: then the order of a unit that cannot get near its slot never ends.
    pub held_back_s: f32,
}

impl PathPlugin {
    pub fn new(low: [f32; 2], size: f32) -> Self {
        Self {
            low,
            size,
            cell: 1.0,
            max_radius: 3.0,
            max_tasks: None,
            limits: Limits::default(),
            held_back_s: 10.0,
        }
    }
}

impl Plugin for PathPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(NavGrid(Grid::new(
            self.low,
            self.size,
            self.cell,
            self.max_radius,
        )))
        .init_resource::<NavStats>()
        .insert_resource(Orders {
            max_tasks: self.max_tasks,
            max_radius: self.max_radius,
            limits: self.limits,
            held_back_s: self.held_back_s,
            next_id: 0,
            queued: VecDeque::new(),
            running: Vec::new(),
        })
        .add_message::<MoveOrder>()
        .add_message::<Arrived>()
        .add_message::<PathFailed>()
        .add_message::<replan::LostUnit>()
        .add_systems(
            Update,
            (
                replan::drain_changes,
                poll_tasks.in_set(PollTasks),
                read_orders,
                start_tasks,
                steer,
                replan::queue_lost,
                report_stats,
            )
                .chain()
                .in_set(PathSystems),
        );
    }
}

pub(crate) fn task_cap(setting: Option<usize>, pool_threads: usize) -> usize {
    setting
        .unwrap_or_else(|| pool_threads.saturating_sub(1))
        .max(1)
}

/// Filled by the game, before [`PathSystems`].
#[derive(Resource, Deref, DerefMut)]
pub struct NavGrid(pub Grid);

/// Planning and steering statistics for the most recent frame.
#[derive(Resource, Default)]
pub struct NavStats {
    pub queued: usize,
    pub running: usize,
    /// Total number of finished plans, including superseded orders.
    pub planned: u64,
    pub fields: usize,
    pub field_bytes: usize,
    pub last_plan_ms: f32,
    pub steer_ms: f32,
}

/// A radius as it is planned and steered: none below 0, none above the plugin's `max_radius`.
fn bounded(radius: f32, max_radius: f32) -> f32 {
    radius.max(0.0).min(max_radius)
}

/// A unit that takes path orders. Position is read from its GlobalTransform.
#[derive(Component)]
#[require(NavDirection)]
pub struct NavAgent {
    /// In metres; above `max_radius` counts as that. A change of size class mid-order is not
    /// replanned. Steering floors this to 0.001 m to keep the brake distance positive.
    pub radius: f32,
}

/// The plugin's current order. Remove this component to stop the unit.
#[derive(Component)]
pub struct NavOrder {
    id: u64,
    target: Vec2,
    plan: Option<(Vec2, Arc<Field>)>,
    /// The unit's distance to its slot when it last got a tenth of its radius closer.
    best: f32,
    /// The time since then, in seconds.
    since_best: f32,
    /// Where the unit stood when it last moved its radius, once it has a plan.
    anchor: Option<Vec2>,
    /// The time since then, in seconds.
    since_moved: f32,
    next_lost_replan: Duration,
}

impl NavOrder {
    pub fn goal(&self) -> Option<Vec2> {
        self.plan
            .as_ref()
            .map(|(_, field)| Vec2::from_array(field.goal()))
    }

    pub fn slot(&self) -> Option<Vec2> {
        self.plan.as_ref().map(|(slot, _)| *slot)
    }

    pub fn path(&self) -> Option<&[[f32; 2]]> {
        self.plan.as_ref().map(|(_, field)| field.path())
    }

    /// The field the unit steers by, once its plan is in. [`Field::direction`] says where it
    /// leads from a place, or that it knows no way from there.
    pub fn field(&self) -> Option<&Field> {
        self.plan.as_ref().map(|(_, field)| field.as_ref())
    }

    pub fn target(&self) -> Vec2 {
        self.target
    }
}

/// Wanted direction (world x, z). The motor must preserve its length, which shrinks
/// when braking. It should tolerate accumulated rounding along a line grazing a
/// blocked corner.
#[derive(Component, Default)]
pub struct NavDirection(pub Vec2);

#[derive(Message)]
pub struct MoveOrder {
    pub units: Vec<Entity>,
    pub to: Vec2,
}

/// A unit's order ended, and the unit stays where it is. The order and its slot are gone.
#[derive(Message)]
pub struct Arrived {
    pub unit: Entity,
    /// `false`: the unit got to its slot, within half its radius, or settled near it, within
    /// four radii after a second without getting closer.
    ///
    /// `true`: it did neither, but stayed within its radius of one place for
    /// [`PathPlugin::held_back_s`], and may be far from where it was sent. The cause is not
    /// told apart:
    /// - other units, which the grid does not hold, are in its way;
    /// - its field knows no way from where it is, and heading straight for the slot runs it
    ///   into ground its motor refuses;
    /// - it is slower than its radius in `held_back_s` seconds, anywhere on its way (a slow
    ///   kind of unit, or costly ground);
    /// - the game stopped moving it while [`PathSystems`] kept running and time passed. A
    ///   paused `Time<Virtual>` passes none.
    pub held_back: bool,
}

#[derive(Message)]
pub struct PathFailed {
    pub unit: Entity,
}

/// In Update: send orders before this set; move units after it.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PathSystems;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PollTasks;

#[derive(Resource)]
struct Orders {
    /// The setting: the pool it defaults from may not exist yet when the plugin is built.
    max_tasks: Option<usize>,
    max_radius: f32,
    limits: Limits,
    held_back_s: f32,
    next_id: u64,
    queued: VecDeque<QueuedOrder>,
    running: Vec<RunningOrder>,
}

struct QueuedOrder {
    id: u64,
    target: Vec2,
    units: Vec<Entity>,
}

struct RunningOrder {
    id: u64,
    target: Vec2,
    units: Vec<Entity>,
    task: Task<(OrderPlan, f32)>,
    changes: Vec<CellRect>,
}

fn poll_tasks(
    mut commands: Commands,
    mut orders: ResMut<Orders>,
    mut stats: ResMut<NavStats>,
    mut units: Query<(Entity, &mut NavOrder), With<NavAgent>>,
    mut failed: MessageWriter<PathFailed>,
) {
    let mut i = 0;
    while i < orders.running.len() {
        let Some((plan, ms)) = check_ready(&mut orders.running[i].task) else {
            i += 1;
            continue;
        };
        let running = orders.running.swap_remove(i);
        stats.planned += 1;
        stats.last_plan_ms = ms;
        if plan.capped {
            warn!("Path order {} reached the search expansion cap", running.id);
        }

        let mut touched = replan::TouchedFields::new(&running.changes);
        let mut rerun = false;
        let mut routed = Vec::new();
        for (unit, plan) in running.units.into_iter().zip(plan.units) {
            let Ok((_, mut order)) = units.get_mut(unit) else {
                continue;
            };
            if order.id != running.id {
                continue;
            }
            match plan {
                UnitPlan::Route { slot, field } => {
                    rerun |= touched.contains(&field);
                    let slot = Vec2::from_array(slot);
                    // Arrival progress belongs to the slot, not to the field
                    // leading to it. A lost-unit refresh may keep that same slot.
                    if order.slot() != Some(slot) {
                        order.best = f32::INFINITY;
                        order.since_best = 0.0;
                        order.anchor = None;
                        order.since_moved = 0.0;
                    }
                    order.plan = Some((slot, field));
                    routed.push(unit);
                }
                UnitPlan::Failed => {
                    order.plan = None;
                    failed.write(PathFailed { unit });
                    commands.entity(unit).remove::<NavOrder>();
                }
            }
        }
        if rerun {
            let again = QueuedOrder {
                id: running.id,
                target: running.target,
                units: routed,
            };
            replan::queue_again(&mut orders, again);
        }
    }
}

fn read_orders(
    mut commands: Commands,
    mut messages: MessageReader<MoveOrder>,
    mut orders: ResMut<Orders>,
    agents: Query<(&NavAgent, Option<&NavOrder>)>,
    mut warned: Local<HashSet<Entity>>,
) {
    for message in messages.read() {
        let mut seen = HashSet::new();
        let mut units = Vec::new();
        let id = orders.next_id;
        for &unit in &message.units {
            let Ok((agent, previous)) = agents.get(unit) else {
                continue;
            };
            if !seen.insert(unit) {
                continue;
            }
            if agent.radius > orders.max_radius && warned.insert(unit) {
                warn!(
                    "NavAgent {unit:?} has radius {} above max_radius {}",
                    agent.radius, orders.max_radius
                );
            }
            commands.entity(unit).insert(NavOrder {
                id,
                target: message.to,
                plan: None,
                best: f32::INFINITY,
                since_best: 0.0,
                anchor: None,
                since_moved: 0.0,
                next_lost_replan: previous.map_or(Duration::ZERO, |order| order.next_lost_replan),
            });
            units.push(unit);
        }
        if !units.is_empty() {
            orders.next_id += 1;
            orders.queued.push_back(QueuedOrder {
                id,
                target: message.to,
                units,
            });
        }
    }
}

fn start_tasks(
    mut commands: Commands,
    grid: Res<NavGrid>,
    mut orders: ResMut<Orders>,
    agents: Query<(Entity, &NavAgent, &NavOrder, Option<&GlobalTransform>)>,
    mut failed: MessageWriter<PathFailed>,
) {
    let pool = AsyncComputeTaskPool::get();
    let cap = task_cap(orders.max_tasks, pool.thread_num());
    while orders.running.len() < cap {
        // Serialize replans of one order, so a group refresh cannot race a
        // one-unit refresh with the same id. Other orders can still use free slots.
        let Some(index) = orders
            .queued
            .iter()
            .position(|queued| !orders.running.iter().any(|running| running.id == queued.id))
        else {
            break;
        };
        let queued = orders.queued.remove(index).unwrap();
        let mut units = Vec::new();
        let mut starts = Vec::new();
        let mut held = Held::default();
        for unit in queued.units {
            let Ok((_, agent, order, transform)) = agents.get(unit) else {
                continue;
            };
            if order.id != queued.id {
                continue;
            }
            let Some(transform) = transform else {
                failed.write(PathFailed { unit });
                commands.entity(unit).remove::<NavOrder>();
                continue;
            };
            units.push(unit);
            starts.push(Agent {
                at: transform.translation().xz().to_array(),
                radius: bounded(agent.radius, orders.max_radius),
            });
            held.own.push(order.slot().map(|slot| slot.to_array()));
        }
        // Every unit may have moved on to a newer order while this one waited.
        if units.is_empty() {
            continue;
        }
        // A replan of some units keeps clear of the slots of the rest of their order.
        let planned: HashSet<Entity> = units.iter().copied().collect();
        held.others = agents
            .iter()
            .filter(|(unit, _, order, _)| order.id == queued.id && !planned.contains(unit))
            .filter_map(|(_, agent, order, _)| {
                let radius = bounded(agent.radius, orders.max_radius);
                Some((order.slot()?.to_array(), radius))
            })
            .collect();
        let snapshot = grid.0.clone();
        let limits = orders.limits;
        let to = queued.target.to_array();
        let task = pool.spawn(async move {
            let started = now();
            let plan = replan_order(&snapshot, &starts, to, &limits, &held);
            (plan, millis_since(started))
        });
        orders.running.push(RunningOrder {
            id: queued.id,
            target: queued.target,
            units,
            task,
            changes: Vec::new(),
        });
    }
}

type MovingUnit<'a> = Option<(&'a NavAgent, &'a GlobalTransform, &'a mut NavOrder)>;

fn steer(
    grid: Res<NavGrid>,
    orders: Res<Orders>,
    time: Res<Time>,
    mut stats: ResMut<NavStats>,
    mut units: Query<(Entity, &mut NavDirection, MovingUnit)>,
    commands: ParallelCommands,
    mut active_time: Local<Duration>,
) {
    let started = now();
    *active_time += time.delta();
    let elapsed = *active_time;
    let dt = time.delta_secs();
    let max_radius = orders.max_radius;
    let held_back_s = orders.held_back_s;
    units
        .par_iter_mut()
        .for_each(|(unit, mut direction, moving)| {
            let Some((agent, transform, mut order)) = moving else {
                direction.0 = Vec2::ZERO;
                return;
            };
            let at = transform.translation().xz();
            let Some((slot, field)) = &order.plan else {
                direction.0 = (order.target - at).normalize_or_zero();
                return;
            };

            // A positive brake distance, even for a malformed zero-radius unit.
            let radius = bounded(agent.radius, max_radius).max(0.001);
            let slot = *slot;
            let to_slot = slot - at;
            let distance = to_slot.length();
            let steering = field.direction(&grid, at.to_array(), slot.to_array(), radius);
            let wanted = match steering {
                Steer::Direction(vector) => Vec2::from_array(vector),
                // Out of the field: head straight for the slot, braking over the last two radii
                // as the field does.
                Steer::Lost => to_slot.normalize_or_zero() * (distance / (2.0 * radius)).min(1.0),
            };
            // Off the map the field leads back onto it: nothing to replan until then.
            let needs_replan = elapsed >= order.next_lost_replan
                && grid.cell_of(at.to_array()).is_some_and(|cell| {
                    matches!(steering, Steer::Lost) || field.distance(cell).is_none()
                });
            // A tenth of the radius: a unit pressed against a crowd gains millimetres now and
            // then, and those must not keep it from settling.
            if distance < order.best - 0.1 * radius {
                order.best = distance;
                order.since_best = 0.0;
            } else {
                order.since_best += dt;
            }
            // A unit may be unable to get within four radii of its slot: a crowd the grid
            // does not hold is in the way, or it is lost and walled in, heading straight at a
            // slot behind a wall. One that stays in place for `held_back_s` gives up. That
            // does not end every order: not that of a unit that keeps moving farther than
            // its radius and never gets there.
            match order.anchor {
                Some(anchor) if anchor.distance(at) <= radius => order.since_moved += dt,
                _ => {
                    order.anchor = Some(at);
                    order.since_moved = 0.0;
                }
            }
            let close_or_settled =
                distance <= 0.5 * radius || (distance <= 4.0 * radius && order.since_best >= 1.0);
            let held_back = !close_or_settled && order.since_moved >= held_back_s;
            // A live plan or a newly polled snapshot may have an invalid slot
            // while the grid-change refresh is still pending.
            if (close_or_settled || held_back) && grid.passable(slot.to_array(), radius) {
                direction.0 = Vec2::ZERO;
                commands.command_scope(|mut commands| {
                    commands.entity(unit).remove::<NavOrder>();
                    commands.write_message(Arrived { unit, held_back });
                });
            } else {
                direction.0 = wanted;
                // Rejoining or a clear shortcut can supply a direction even when
                // the unit has no distance in its field.
                if needs_replan {
                    order.next_lost_replan = elapsed + Duration::from_secs(1);
                    commands.command_scope(|mut commands| {
                        commands.write_message(replan::LostUnit { unit, id: order.id });
                    });
                }
            }
        });
    stats.steer_ms = millis_since(started);
}

fn report_stats(orders: Res<Orders>, units: Query<&NavOrder>, mut stats: ResMut<NavStats>) {
    stats.queued = orders.queued.len();
    stats.running = orders.running.len();
    let mut fields = HashSet::new();
    let mut bytes = 0;
    for order in &units {
        if let Some((_, field)) = &order.plan
            && fields.insert(Arc::as_ptr(field))
        {
            bytes += field.bytes();
        }
    }
    stats.fields = fields.len();
    stats.field_bytes = bytes;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BLOCKED, OPEN};
    use bevy::time::TimeUpdateStrategy;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    pub(super) struct Walk {
        pub(super) app: App,
        pub(super) arrived: Vec<Entity>,
        /// Those of `arrived` whose message said they were held back.
        held_back: Vec<Entity>,
        failed: Vec<Entity>,
        slots: HashMap<Entity, Vec2>,
    }

    impl Walk {
        fn new() -> Self {
            Self::with_plugin(PathPlugin::new([-64.0, -64.0], 128.0))
        }

        pub(super) fn with_plugin(plugin: PathPlugin) -> Self {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, TransformPlugin, plugin))
                .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                    100,
                )))
                .add_systems(Update, motor.after(PathSystems));
            Self {
                app,
                arrived: Vec::new(),
                held_back: Vec::new(),
                failed: Vec::new(),
                slots: HashMap::new(),
            }
        }

        pub(super) fn spawn(&mut self, x: f32, z: f32) -> Entity {
            self.app
                .world_mut()
                .spawn((NavAgent { radius: 0.5 }, Transform::from_xyz(x, 0.0, z)))
                .id()
        }

        /// Puts `unit` at `at` at once, where steering sees it in the next frame.
        pub(super) fn teleport(&mut self, unit: Entity, at: Vec2) {
            let transform = Transform::from_xyz(at.x, 0.0, at.y);
            self.app
                .world_mut()
                .entity_mut(unit)
                .insert((transform, GlobalTransform::from(transform)));
        }

        pub(super) fn grid(&mut self) -> Mut<'_, NavGrid> {
            self.app.world_mut().resource_mut::<NavGrid>()
        }

        /// Walls a 5 m square round a unit at (0.5, 0.5) and gives it a plan to `slot`. The
        /// field sees no way out of the square, so the unit is lost and its motor, which
        /// refuses a step into a blocked cell, cannot move it. A replan would start in the
        /// second frame, which the fixture's user does not run.
        fn lost_unit(&mut self, slot: Vec2) -> Entity {
            let unit = self.spawn(0.5, 0.5);
            self.grid().fill([-2.0, -2.0], [3.0, 3.0], |_| BLOCKED);
            // The goal is 10 m away and open, well outside the square.
            self.plan_to(unit, [74, 64], slot);
            unit
        }

        /// Gives `unit`, of class 1, a plan to `slot` over a field to the cell `goal` that
        /// covers the whole map, as if an order had been planned for it.
        fn plan_to(&mut self, unit: Entity, goal: [i32; 2], slot: Vec2) {
            let grid = self.app.world().resource::<NavGrid>().0.clone();
            let per_side = grid.tiles_per_side();
            let tiles: Vec<[i32; 2]> = (0..per_side)
                .flat_map(|z| (0..per_side).map(move |x| [x, z]))
                .collect();
            let field = Field::integrate(&grid, goal, 1, &tiles, Vec::new(), 64.0);
            self.app.world_mut().entity_mut(unit).insert(NavOrder {
                id: 0,
                target: slot,
                plan: Some((slot, Arc::new(field))),
                best: f32::INFINITY,
                since_best: 0.0,
                anchor: None,
                since_moved: 0.0,
                next_lost_replan: Duration::ZERO,
            });
        }

        pub(super) fn order(&mut self, units: &[Entity], to: Vec2) {
            self.app.world_mut().write_message(MoveOrder {
                units: units.to_vec(),
                to,
            });
        }

        pub(super) fn step(&mut self) {
            self.app.update();
            let world = self.app.world_mut();
            for message in world.resource_mut::<Messages<Arrived>>().drain() {
                self.arrived.push(message.unit);
                if message.held_back {
                    self.held_back.push(message.unit);
                }
            }
            self.failed.extend(
                world
                    .resource_mut::<Messages<PathFailed>>()
                    .drain()
                    .map(|m| m.unit),
            );
            for (unit, order) in world.query::<(Entity, &NavOrder)>().iter(world) {
                if let Some(slot) = order.slot() {
                    self.slots.insert(unit, slot);
                }
            }
            // Also give a real background pool time to complete work.
            std::thread::yield_now();
        }

        // Do not advance simulated frames while waiting for an async task to finish.
        // Tests that exercise a pending task explicitly use step() instead.
        pub(super) fn step_after_tasks(&mut self) {
            wait_for_tasks(Instant::now() + Duration::from_secs(30), || {
                self.app
                    .world()
                    .resource::<Orders>()
                    .running
                    .iter()
                    .any(|running| !running.task.is_finished())
            });
            self.step();
        }

        /// Leaves finished plans unpolled until [`Walk::take_plans`]. Bevy without
        /// multi_threaded executes a task immediately, so this stands for a pending one.
        pub(super) fn hold_plans(&mut self) {
            self.app.insert_resource(PollEnabled(false)).configure_sets(
                Update,
                PollTasks.run_if(|enabled: Res<PollEnabled>| enabled.0),
            );
        }

        pub(super) fn take_plans(&mut self) {
            self.app.world_mut().resource_mut::<PollEnabled>().0 = true;
        }

        fn until(&mut self, condition: impl Fn(&Self) -> bool) {
            for _ in 0..2000 {
                if condition(self) {
                    return;
                }
                self.step_after_tasks();
            }
            assert!(condition(self), "condition not reached in 2000 frames");
        }

        pub(super) fn stats(&self) -> &NavStats {
            self.app.world().resource::<NavStats>()
        }

        pub(super) fn position(&self, unit: Entity) -> Vec2 {
            self.app
                .world()
                .get::<Transform>(unit)
                .unwrap()
                .translation
                .xz()
        }

        fn direction(&self, unit: Entity) -> Vec2 {
            self.app.world().get::<NavDirection>(unit).unwrap().0
        }

        pub(super) fn assert_arrived(&mut self, units: &[Entity]) {
            self.until(|walk| walk.arrived.len() >= units.len());
            for _ in 0..5 {
                self.step();
            }
            assert_eq!(self.arrived.len(), units.len());
            assert!(self.failed.is_empty());
            for &unit in units {
                assert_eq!(self.arrived.iter().filter(|&&e| e == unit).count(), 1);
                assert!(self.app.world().get::<NavOrder>(unit).is_none());
                assert_eq!(self.direction(unit), Vec2::ZERO);
                assert!(self.position(unit).distance(self.slots[&unit]) <= 2.0);
            }
        }
    }

    #[derive(Resource)]
    struct PollEnabled(bool);

    fn wait_for_tasks(deadline: Instant, mut pending: impl FnMut() -> bool) {
        while pending() {
            assert!(
                Instant::now() < deadline,
                "path tasks did not finish before the deadline"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    #[should_panic(expected = "path tasks did not finish before the deadline")]
    fn waiting_for_tasks_has_a_deadline() {
        // A finite stand-in for a task that is still running at the deadline:
        // without the timeout this returns rather than hanging the RED test.
        let mut pending = true;
        wait_for_tasks(Instant::now(), || std::mem::take(&mut pending));
    }

    fn motor(grid: Res<NavGrid>, mut units: Query<(&NavDirection, &mut Transform)>) {
        for (direction, mut transform) in &mut units {
            let next = transform.translation.xz() + direction.0 * 0.4;
            if grid.cost_at(next.to_array()) != BLOCKED {
                transform.translation.x = next.x;
                transform.translation.z = next.y;
            }
        }
    }

    #[test]
    fn task_cap_defaults_to_pool_threads_minus_one() {
        assert_eq!(task_cap(None, 4), 3);
        assert_eq!(task_cap(None, 1), 1);
        assert_eq!(task_cap(Some(2), 4), 2);
    }

    #[test]
    fn units_reach_their_slots_and_arrive() {
        let mut walk = Walk::new();
        walk.grid().fill([-1.0, -64.0], [1.0, 64.0], |at| {
            if (8.0..16.0).contains(&at[1]) {
                OPEN
            } else {
                BLOCKED
            }
        });
        let units = [
            walk.spawn(-20.5, -2.5),
            walk.spawn(-20.5, 0.5),
            walk.spawn(-20.5, 3.5),
        ];
        walk.step();
        walk.order(&units, Vec2::new(20.5, 0.5));
        walk.assert_arrived(&units);
        assert!(walk.held_back.is_empty(), "{:?}", walk.held_back);
        for unit in units {
            assert!(walk.position(unit).x > 15.0);
            // There is no crowding in this motor, so all can reach the tighter threshold.
            assert!(walk.position(unit).distance(walk.slots[&unit]) <= 0.25);
        }
    }

    #[test]
    fn while_planning_units_steer_at_the_click() {
        let mut walk = Walk::new();
        let unit = walk.spawn(-10.5, -5.5);
        walk.step();
        let to = Vec2::new(20.5, 10.5);
        let expected = (to - walk.position(unit)).normalize();
        walk.order(&[unit], to);
        walk.step();
        assert!(walk.direction(unit).dot(expected) >= 0.999);
        let order = walk.app.world().get::<NavOrder>(unit).unwrap();
        assert_eq!(order.target(), to);
        assert!(order.slot().is_none());
    }

    #[test]
    fn lost_retry_counts_only_updates_with_path_systems_running() {
        #[derive(Resource)]
        struct HeldPaths;

        for held_frames in [0, 15] {
            let mut walk = Walk::new();
            walk.app.configure_sets(
                Update,
                PathSystems.run_if(not(resource_exists::<HeldPaths>)),
            );
            walk.lost_unit(Vec2::new(10.5, 0.5));
            // The wall predates the plan. Discard its grid change and the first
            // retry request so the same lost plan stays in place throughout.
            walk.grid().take_changes();
            walk.step();
            assert_eq!(walk.stats().queued, 1);
            walk.app.world_mut().resource_mut::<Orders>().queued.clear();
            walk.app.insert_resource(HeldPaths);
            for _ in 0..held_frames {
                walk.step();
            }
            walk.app.world_mut().remove_resource::<HeldPaths>();
            for _ in 0..9 {
                walk.step();
                assert_eq!(walk.stats().queued, 0);
            }
            walk.step();
            assert_eq!(walk.stats().queued, 1);
        }
    }

    #[test]
    fn a_lost_fallback_brakes_over_the_last_two_radii() {
        let mut walk = Walk::new();
        // 0.8 m from the slot, of a unit of 0.5 m radius, which brakes over its last metre.
        let unit = walk.lost_unit(Vec2::new(1.3, 0.5));
        walk.step();
        let direction = walk.direction(unit);
        assert!((direction.length() - 0.8).abs() < 0.001, "{direction:?}");
        assert!(direction.normalize().dot(Vec2::X) >= 0.999, "{direction:?}");
        assert!(walk.arrived.is_empty());
    }

    #[test]
    fn an_oversized_unit_brakes_and_arrives_as_one_of_max_radius() {
        let mut walk = Walk::new();
        let unit = walk.spawn(0.5, 0.5);
        walk.app
            .world_mut()
            .get_mut::<NavAgent>(unit)
            .unwrap()
            .radius = 10.0;
        walk.step();
        walk.order(&[unit], Vec2::new(8.5, 0.5));
        walk.step_after_tasks();
        walk.step_after_tasks();
        // 3 m brakes over the last 6 m; 10 m would brake over 20 m.
        let length = walk.direction(unit).length();
        assert!(length > 0.99, "braking {length} m/m, 8 m out");
        walk.until(|walk| !walk.arrived.is_empty());
        // Within half of 3 m, not half of 10 m.
        let off = walk.position(unit).distance(walk.slots[&unit]);
        assert!(off <= 1.5, "arrived {off} m from its slot");
    }

    /// Orders a unit to (20.5, 0.5) and, after each frame, puts it where `at` says for that
    /// frame, as a crowd would hold it, with the plugin's `held_back_s` as given. Returns the
    /// frame it arrived in, if that was within 60, and whether it was held back.
    fn arrival_when_held(held_back_s: f32, at: impl Fn(u32) -> Vec2) -> Option<(u32, bool)> {
        let mut plugin = PathPlugin::new([-64.0, -64.0], 128.0);
        plugin.held_back_s = held_back_s;
        let mut walk = Walk::with_plugin(plugin);
        let unit = walk.spawn(at(0).x, at(0).y);
        walk.step();
        walk.order(&[unit], Vec2::new(20.5, 0.5));
        for frame in 1..=60 {
            walk.step_after_tasks();
            if !walk.arrived.is_empty() {
                assert_eq!(walk.arrived, vec![unit]);
                assert!(walk.failed.is_empty());
                assert!(walk.app.world().get::<NavOrder>(unit).is_none());
                assert_eq!(walk.direction(unit), Vec2::ZERO);
                return Some((frame, walk.held_back == vec![unit]));
            }
            walk.teleport(unit, at(frame));
        }
        None
    }

    /// 41 m short of the slot of [`arrival_when_held`], every frame.
    fn standing(_frame: u32) -> Vec2 {
        Vec2::new(-20.5, 0.5)
    }

    #[test]
    fn a_unit_may_be_held_back_ten_seconds_by_default() {
        assert_eq!(PathPlugin::new([-64.0; 2], 128.0).held_back_s, 10.0);
    }

    #[test]
    fn a_unit_held_back_far_from_its_slot_stops_where_it_is() {
        // Frames of 100 ms: the plan lands in the second, then three seconds pass.
        let (frame, held_back) = arrival_when_held(3.0, standing).expect("never ended");
        assert!(held_back);
        assert!((30..=35).contains(&frame), "arrived in frame {frame}");
    }

    #[test]
    fn the_plugin_says_how_long_a_unit_may_be_held_back() {
        let (frame, held_back) = arrival_when_held(1.0, standing).expect("never ended");
        assert!(held_back);
        assert!((10..=15).contains(&frame), "arrived in frame {frame}");
    }

    #[test]
    fn a_unit_pressed_near_its_slot_settles_though_it_gains_millimetres() {
        // 1.5 m from the slot, within four radii, and 1 mm nearer every frame: a strict
        // compare would count each as progress until the held-back rule ended the order.
        let pressed = |frame: u32| Vec2::new(19.0 + 0.001 * frame as f32, 0.5);
        let (frame, held_back) = arrival_when_held(3.0, pressed).expect("never ended");
        assert!(!held_back, "held back in frame {frame}");
        // The plan lands in the first frames, then one second of 100 ms frames passes.
        assert!((10..=15).contains(&frame), "arrived in frame {frame}");
    }

    #[test]
    fn a_unit_crowded_off_the_goal_goes_on_to_a_slot_hidden_from_there() {
        // The goal's centre, (0.5, 0.5), sees the slot through a door 3 m wide in a wall
        // 10 m east of it. A crowd keeps the unit 5 m off the centre, where it comes from the
        // north and where the wall hides the slot. The held-back rule is off.
        let mut plugin = PathPlugin::new([-64.0, -64.0], 128.0);
        plugin.held_back_s = f32::INFINITY;
        let mut walk = Walk::with_plugin(plugin);
        walk.grid().fill([10.0, -64.0], [11.0, 64.0], |at| {
            if (-1.0..2.0).contains(&at[1]) {
                OPEN
            } else {
                BLOCKED
            }
        });
        let unit = walk.spawn(0.5, 20.5);
        walk.step();
        let (goal, slot) = (Vec2::new(0.5, 0.5), Vec2::new(30.5, 0.5));
        walk.plan_to(unit, [64, 64], slot);
        for _ in 0..300 {
            walk.step();
            if !walk.arrived.is_empty() {
                break;
            }
            let at = walk.position(unit);
            if at.distance(goal) < 5.0 {
                walk.teleport(unit, goal + (at - goal).normalize() * 5.0);
            }
        }
        assert_eq!(
            walk.arrived,
            vec![unit],
            "stopped at {}",
            walk.position(unit)
        );
        assert!(walk.held_back.is_empty());
        assert!(walk.failed.is_empty());
        assert!(walk.position(unit).distance(slot) <= 0.25);
    }

    #[test]
    fn an_endless_held_back_time_turns_the_rule_off() {
        assert_eq!(arrival_when_held(f32::INFINITY, standing), None);
    }

    #[test]
    fn a_unit_that_creeps_on_keeps_its_order() {
        // 0.6 m every 3 s, more than its radius of 0.5 m.
        let creeping = |frame: u32| Vec2::new(-20.5 + 0.02 * frame as f32, 0.5);
        assert_eq!(arrival_when_held(3.0, creeping), None);
    }

    #[test]
    fn the_plugin_may_be_added_before_the_task_pool() {
        // Only bites when no other test has made the pool yet: run it alone to see it.
        App::new()
            .add_plugins((PathPlugin::new([-64.0; 2], 128.0), MinimalPlugins))
            .update();
    }

    #[test]
    fn a_newer_order_replaces_the_older() {
        let mut walk = Walk::new();
        let unit = walk.spawn(0.5, 0.5);
        walk.step();
        walk.order(&[unit], Vec2::new(40.5, 0.5));
        walk.step();
        let to = Vec2::new(-30.5, -10.5);
        walk.order(&[unit], to);
        walk.step();
        walk.assert_arrived(&[unit]);
        assert!(walk.position(unit).distance(to) <= 0.25);
    }

    #[test]
    fn ten_rapid_orders_cost_about_one_plan() {
        let mut plugin = PathPlugin::new([-64.0, -64.0], 128.0);
        plugin.max_tasks = Some(1);
        let mut walk = Walk::with_plugin(plugin);
        // Simulate a plan that is still pending across the burst of clicks.
        walk.hold_plans();
        let units = [walk.spawn(-30.5, 0.5), walk.spawn(-30.5, 3.5)];
        walk.step();
        for i in 0..10 {
            walk.order(&units, Vec2::new(10.5 + i as f32, 0.5));
            walk.step();
        }
        assert_eq!(walk.stats().running, 1);
        walk.take_plans();
        walk.until(|walk| walk.stats().planned == 1);
        // The first order's plan has been polled now, and must not have been applied to units
        // on a newer order, whose own plan has not come in.
        assert_eq!(walk.stats().planned, 1);
        for &unit in &units {
            let order = walk.app.world().get::<NavOrder>(unit).unwrap();
            assert!(order.slot().is_none(), "{unit:?} took the stale plan");
            assert!(order.target().x > 18.0, "{unit:?} lost its newer order");
        }
        walk.assert_arrived(&units);
        assert!(walk.stats().planned <= 2);
        assert!(units.iter().all(|&unit| walk.position(unit).x > 17.0));
    }

    #[test]
    fn orders_beyond_the_cap_wait() {
        let mut plugin = PathPlugin::new([-64.0, -64.0], 128.0);
        plugin.max_tasks = Some(1);
        let mut walk = Walk::with_plugin(plugin);
        let units = [
            walk.spawn(-10.5, -5.5),
            walk.spawn(-10.5, 0.5),
            walk.spawn(-10.5, 5.5),
        ];
        walk.step();
        for unit in units {
            walk.order(&[unit], Vec2::new(15.5, walk.position(unit).y));
        }
        walk.step();
        assert_eq!(walk.stats().running, 1);
        assert_eq!(walk.stats().queued, 2);
        walk.assert_arrived(&units);
        assert_eq!(walk.stats().planned, 3);
    }

    #[test]
    fn orders_with_bad_or_no_units_start_nothing() {
        let mut walk = Walk::new();
        let gone = walk.spawn(0.5, 0.5);
        walk.app.world_mut().despawn(gone);
        let not_agent = walk.app.world_mut().spawn(Transform::default()).id();
        walk.order(&[], Vec2::ZERO);
        walk.order(&[gone], Vec2::ZERO);
        walk.order(&[not_agent], Vec2::ZERO);
        walk.step();
        assert_eq!(walk.stats().queued, 0);
        assert_eq!(walk.stats().running, 0);
        assert_eq!(walk.stats().planned, 0);
    }

    #[test]
    fn no_room_sends_path_failed() {
        let mut plugin = PathPlugin::new([-64.0, -64.0], 128.0);
        plugin.limits.snap_radius = 3.0;
        let mut walk = Walk::with_plugin(plugin);
        walk.grid().fill([-64.0; 2], [64.0; 2], |_| BLOCKED);
        walk.grid().fill([-4.0; 2], [4.0; 2], |_| OPEN);
        let units = [walk.spawn(0.5, -0.5), walk.spawn(0.5, 1.5)];
        walk.step();
        walk.order(&units, Vec2::new(50.5, -0.5));
        walk.until(|walk| walk.failed.len() >= units.len());
        for _ in 0..5 {
            walk.step();
        }
        assert_eq!(walk.failed.len(), units.len());
        assert!(walk.arrived.is_empty());
        for unit in units {
            assert_eq!(walk.failed.iter().filter(|&&e| e == unit).count(), 1);
            assert!(walk.app.world().get::<NavOrder>(unit).is_none());
            assert_eq!(walk.direction(unit), Vec2::ZERO);
        }
    }

    #[test]
    fn an_unreachable_goal_ends_at_the_wall() {
        let mut walk = Walk::new();
        walk.grid().fill([10.0, -10.0], [30.0, 10.0], |_| BLOCKED);
        walk.grid().fill([12.0, -8.0], [28.0, 8.0], |_| OPEN);
        let units = [walk.spawn(-20.5, -2.5), walk.spawn(-20.5, 2.5)];
        walk.step();
        walk.order(&units, Vec2::new(20.5, 0.5));
        walk.assert_arrived(&units);
        for unit in units {
            let at = walk.position(unit);
            assert!(at.x < 10.0 || at.x > 30.0 || at.y < -10.0 || at.y > 10.0);
            assert!(at.distance(Vec2::new(20.5, 0.5)) < 16.0);
        }
    }

    #[test]
    fn stats_report_fields_and_time() {
        let mut walk = Walk::new();
        let units = [walk.spawn(-30.5, 0.5), walk.spawn(-30.5, 2.5)];
        walk.step();
        walk.order(&units, Vec2::new(30.5, 0.5));
        walk.until(|walk| walk.stats().planned == 1);
        assert_eq!(walk.stats().fields, 1);
        assert!(walk.stats().field_bytes > 0);
        assert!(walk.stats().last_plan_ms > 0.0);
        for unit in units {
            let order = walk.app.world().get::<NavOrder>(unit).unwrap();
            assert_eq!(order.goal(), Some(Vec2::new(30.5, 0.5)));
            assert!(!order.path().unwrap().is_empty());
        }
        walk.assert_arrived(&units);
        assert_eq!(walk.stats().fields, 0);
        assert_eq!(walk.stats().field_bytes, 0);
    }
}
