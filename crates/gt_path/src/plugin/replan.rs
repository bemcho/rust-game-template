//! Refresh live plans that touch grid changes, and individual units that leave their field.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use bevy::prelude::*;

use super::{NavAgent, NavGrid, NavOrder, Orders, QueuedOrder};
use crate::{Field, grid::CellRect};

/// Check a shared field only once for a batch of changed rectangles.
pub(super) struct TouchedFields<'a> {
    changes: &'a [CellRect],
    touched: HashMap<*const Field, bool>,
}

impl<'a> TouchedFields<'a> {
    pub(super) fn new(changes: &'a [CellRect]) -> Self {
        Self {
            changes,
            touched: HashMap::new(),
        }
    }

    pub(super) fn contains(&mut self, field: &Arc<Field>) -> bool {
        if self.changes.is_empty() {
            return false;
        }
        *self
            .touched
            .entry(Arc::as_ptr(field))
            .or_insert_with(|| self.changes.iter().any(|rect| field.touches(rect)))
    }
}

pub(super) fn drain_changes(
    mut grid: ResMut<NavGrid>,
    mut orders: ResMut<Orders>,
    units: Query<(Entity, &NavOrder), With<NavAgent>>,
) {
    let changes = grid.take_changes();
    if changes.is_empty() {
        return;
    }
    // The snapshot cannot see any of these fills. Test its returned fields on
    // completion, including when the order has no field to inspect yet.
    for running in &mut orders.running {
        running.changes.extend_from_slice(&changes);
    }
    let mut touched = TouchedFields::new(&changes);
    let affected = units
        .iter()
        .filter_map(|(_, order)| {
            let (_, field) = order.plan.as_ref()?;
            touched.contains(field).then_some(order.id)
        })
        .collect();
    queue_groups(&mut orders, units.iter(), &affected);
}

/// A group refresh supersedes any waiting individual refreshes of that order.
/// Keep the id and target; only still-current units with a route participate.
///
/// It takes the turn of the first refresh of the order still waiting: that one has not
/// started, so it sees the latest grid anyway, and newer changes must not push it back.
pub(super) fn queue_groups<'a>(
    orders: &mut Orders,
    units: impl Iterator<Item = (Entity, &'a NavOrder)>,
    affected: &HashSet<u64>,
) {
    if affected.is_empty() {
        return;
    }
    let mut groups = BTreeMap::new();
    for (unit, order) in units {
        if affected.contains(&order.id) && order.plan.is_some() {
            groups
                .entry(order.id)
                .or_insert_with(|| QueuedOrder {
                    id: order.id,
                    target: order.target,
                    units: Vec::new(),
                })
                .units
                .push(unit);
        }
    }
    for (_, mut group) in groups {
        group.units.sort_unstable();
        let turn = orders
            .queued
            .iter()
            .position(|queued| queued.id == group.id);
        orders.queued.retain(|queued| queued.id != group.id);
        orders
            .queued
            .insert(turn.unwrap_or(orders.queued.len()), group);
    }
}

/// Queues the units of a plan that was out of date when it landed, but for those a waiting
/// refresh has already. The rest of their order had its own fields checked.
pub(super) fn queue_again(orders: &mut Orders, mut again: QueuedOrder) {
    again.units.retain(|unit| {
        let mut waiting = orders.queued.iter();
        !waiting.any(|queued| queued.id == again.id && queued.units.contains(unit))
    });
    if !again.units.is_empty() {
        orders.queued.push_back(again);
    }
}

#[derive(Message)]
pub(super) struct LostUnit {
    pub(super) unit: Entity,
    pub(super) id: u64,
}

/// Steering rate-limits requests per unit using game Time. An already waiting
/// or running refresh of that unit is enough; do not stack another behind it.
pub(super) fn queue_lost(
    mut messages: MessageReader<LostUnit>,
    mut orders: ResMut<Orders>,
    units: Query<&NavOrder, With<NavAgent>>,
) {
    if messages.is_empty() {
        return;
    }
    let mut pending: HashSet<_> = orders
        .queued
        .iter()
        .flat_map(|queued| queued.units.iter().map(move |&unit| (queued.id, unit)))
        .chain(
            orders
                .running
                .iter()
                .flat_map(|running| running.units.iter().map(move |&unit| (running.id, unit))),
        )
        .collect();
    for &LostUnit { unit, id } in messages.read() {
        let Ok(order) = units.get(unit) else { continue };
        if order.id != id || !pending.insert((id, unit)) {
            continue;
        }
        orders.queued.push_back(QueuedOrder {
            id,
            target: order.target,
            units: vec![unit],
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::Walk, *};
    use crate::{BLOCKED, OPEN};

    const TARGET: Vec2 = Vec2::new(30.5, -48.5);

    fn walk() -> Walk {
        Walk::with_plugin(PathPlugin::new([-128.0; 2], 256.0))
    }

    fn field(walk: &Walk, unit: Entity) -> Arc<Field> {
        walk.app
            .world()
            .get::<NavOrder>(unit)
            .unwrap()
            .plan
            .as_ref()
            .unwrap()
            .1
            .clone()
    }

    fn order_id(walk: &Walk, unit: Entity) -> u64 {
        walk.app.world().get::<NavOrder>(unit).unwrap().id
    }

    fn route(walk: &mut Walk) -> [Entity; 2] {
        let units = [walk.spawn(-60.5, -48.5), walk.spawn(-60.5, -46.5)];
        walk.step();
        walk.order(&units, TARGET);
        walk.step_after_tasks();
        walk.step_after_tasks();
        assert_eq!(walk.stats().planned, 1);
        units
    }

    fn wall(walk: &mut Walk) {
        walk.grid().fill([-1.0, -128.0], [1.0, 128.0], |at| {
            if (-36.0..-28.0).contains(&at[1]) {
                OPEN
            } else {
                BLOCKED
            }
        });
    }

    fn fresh_fields(walk: &mut Walk, units: &[Entity], old: &[Arc<Field>], frames_elapsed: usize) {
        for _ in frames_elapsed..20 {
            walk.step_after_tasks();
            if units
                .iter()
                .zip(old)
                .all(|(&unit, before)| !Arc::ptr_eq(&field(walk, unit), before))
            {
                return;
            }
        }
        panic!("no fresh fields within 20 frames");
    }

    fn assert_clear_path(walk: &mut Walk, unit: Entity) {
        let path = field(walk, unit);
        assert!(
            path.path()
                .iter()
                .all(|&at| walk.grid().cost_at(at) != BLOCKED)
        );
    }

    #[test]
    fn a_building_on_the_route_replans_and_units_go_round() {
        let mut walk = walk();
        let units = route(&mut walk);
        let old = units.map(|unit| field(&walk, unit));
        let id = order_id(&walk, units[0]);
        wall(&mut walk);
        // Multiple fills in one frame still request only one group plan.
        wall(&mut walk);
        walk.step_after_tasks();
        for (&unit, before) in units.iter().zip(&old) {
            assert!(Arc::ptr_eq(&field(&walk, unit), before));
        }
        fresh_fields(&mut walk, &units, &old, 1);
        for unit in units {
            assert_eq!(order_id(&walk, unit), id);
            assert_clear_path(&mut walk, unit);
        }
        walk.assert_arrived(&units);
        assert_eq!(walk.stats().planned, 2);
    }

    #[test]
    #[should_panic(expected = "no fresh fields within 20 frames")]
    fn refresh_wait_counts_frames_already_elapsed() {
        let mut walk = walk();
        let units = route(&mut walk);
        let old = units.map(|unit| field(&walk, unit));
        wall(&mut walk);
        walk.step_after_tasks();
        // The old fields are still in use, with a replacement ready to poll.
        // If the frame budget is exhausted, the helper must not advance again.
        fresh_fields(&mut walk, &units, &old, 20);
    }

    #[test]
    fn a_change_outside_the_plan_replans_nothing() {
        let mut walk = walk();
        let units = route(&mut walk);
        let old = units.map(|unit| field(&walk, unit));
        walk.grid().fill([-20.0, 2.0], [-19.0, 3.0], |_| BLOCKED);
        for _ in 0..10 {
            walk.step_after_tasks();
        }
        for (&unit, before) in units.iter().zip(&old) {
            assert!(Arc::ptr_eq(&field(&walk, unit), before));
        }
        assert_eq!(walk.stats().planned, 1);
    }

    #[test]
    fn a_change_while_planning_reruns_the_plan() {
        let mut walk = walk();
        let unit = walk.spawn(-60.5, -48.5);
        walk.step();
        walk.order(&[unit], TARGET);
        walk.step();
        assert_eq!(walk.stats().running, 1);
        wall(&mut walk);
        walk.step_after_tasks();
        assert_eq!(walk.stats().planned, 1);
        let old = field(&walk, unit);
        assert!(
            old.path()
                .iter()
                .any(|&at| walk.grid().cost_at(at) == BLOCKED)
        );
        fresh_fields(&mut walk, &[unit], &[old], 1);
        assert_clear_path(&mut walk, unit);
        assert_eq!(walk.stats().planned, 2);
    }

    #[test]
    fn an_unrelated_change_while_planning_does_not_rerun() {
        let mut walk = walk();
        let unit = walk.spawn(-60.5, -48.5);
        walk.step();
        walk.order(&[unit], TARGET);
        walk.step();
        assert_eq!(walk.stats().running, 1);
        walk.grid().fill([-20.0, 2.0], [-19.0, 3.0], |_| BLOCKED);
        walk.step_after_tasks();
        let old = field(&walk, unit);
        for _ in 0..10 {
            walk.step_after_tasks();
        }
        assert!(Arc::ptr_eq(&field(&walk, unit), &old));
        assert_eq!(walk.stats().planned, 1);
    }

    #[test]
    fn a_group_refresh_leaves_a_newer_order_alone() {
        let mut walk = walk();
        let units = route(&mut walk);
        let id = order_id(&walk, units[0]);
        let old = field(&walk, units[0]);
        wall(&mut walk);
        let to = Vec2::new(-45.5, -20.5);
        walk.order(&[units[1]], to);
        walk.step_after_tasks();
        assert_ne!(order_id(&walk, units[1]), id);
        for _ in 0..3 {
            walk.step_after_tasks();
        }
        assert_eq!(walk.stats().planned, 3);
        assert_eq!(order_id(&walk, units[0]), id);
        assert!(!Arc::ptr_eq(&old, &field(&walk, units[0])));
        let order = walk.app.world().get::<NavOrder>(units[1]).unwrap();
        assert_eq!(order.target(), to);
        assert_eq!(order.slot(), Some(to));
    }

    #[test]
    fn a_slot_inside_a_new_building_is_respread() {
        let mut walk = walk();
        let units = route(&mut walk);
        let old = units.map(|unit| field(&walk, unit));
        let slot = walk
            .app
            .world()
            .get::<NavOrder>(units[0])
            .unwrap()
            .slot()
            .unwrap();
        walk.grid().fill(
            (slot - Vec2::splat(2.0)).to_array(),
            (slot + Vec2::splat(2.0)).to_array(),
            |_| BLOCKED,
        );
        fresh_fields(&mut walk, &units, &old, 0);
        let slot = walk
            .app
            .world()
            .get::<NavOrder>(units[0])
            .unwrap()
            .slot()
            .unwrap();
        assert!(walk.grid().passable(slot.to_array(), 0.5));
        assert_eq!(walk.stats().planned, 2);
    }

    #[test]
    fn a_building_over_a_slot_prevents_arrival_before_respreading() {
        let mut walk = walk();
        let unit = walk.spawn(-60.5, -48.5);
        walk.step();
        walk.order(&[unit], TARGET);
        walk.step_after_tasks();
        walk.step_after_tasks();
        let old = field(&walk, unit);
        let id = order_id(&walk, unit);
        let slot = walk
            .app
            .world()
            .get::<NavOrder>(unit)
            .unwrap()
            .slot()
            .unwrap();
        teleport(&mut walk, unit, slot - Vec2::new(0.1, 0.0));
        walk.grid().fill(
            (slot - Vec2::splat(2.0)).to_array(),
            (slot + Vec2::splat(2.0)).to_array(),
            |_| BLOCKED,
        );
        assert!(!walk.grid().passable(slot.to_array(), 0.5));
        walk.step_after_tasks();
        assert!(walk.arrived.is_empty(), "arrived at a blocked slot");
        assert_eq!(order_id(&walk, unit), id);
        fresh_fields(&mut walk, &[unit], &[old], 1);
        let replacement = walk
            .app
            .world()
            .get::<NavOrder>(unit)
            .unwrap()
            .slot()
            .unwrap();
        assert_ne!(replacement, slot);
        assert!(walk.grid().passable(replacement.to_array(), 0.5));
    }

    #[test]
    fn a_stale_plan_cannot_arrive_at_a_slot_that_lost_clearance() {
        let mut walk = walk();
        let unit = walk.spawn(-60.5, -48.5);
        walk.app
            .world_mut()
            .get_mut::<NavAgent>(unit)
            .unwrap()
            .radius = 1.0;
        walk.step();
        walk.order(&[unit], TARGET);
        walk.step_after_tasks();
        assert_eq!(walk.stats().running, 1);
        // The running snapshot still has a clear slot at TARGET. Block only
        // its neighbour: a 1 m radius unit no longer fits at the open slot.
        teleport(&mut walk, unit, TARGET);
        walk.grid().fill(
            (TARGET - Vec2::X).to_array(),
            (TARGET - Vec2::X).to_array(),
            |_| BLOCKED,
        );
        assert_eq!(walk.grid().cost_at(TARGET.to_array()), OPEN);
        assert!(!walk.grid().passable(TARGET.to_array(), 1.0));
        walk.step_after_tasks();
        assert_eq!(walk.stats().planned, 1);
        assert!(walk.arrived.is_empty(), "arrived without slot clearance");
        let old = field(&walk, unit);
        assert_eq!(
            walk.app.world().get::<NavOrder>(unit).unwrap().slot(),
            Some(TARGET)
        );

        // Simulate a stall while the invalid plan was in use. Its accumulated
        // progress must not transfer to the different slot in the refresh.
        let mut order = walk.app.world_mut().get_mut::<NavOrder>(unit).unwrap();
        order.best = 0.0;
        order.since_best = 1.0;
        fresh_fields(&mut walk, &[unit], &[old], 1);
        let order = walk.app.world().get::<NavOrder>(unit).unwrap();
        let replacement = order.slot().unwrap();
        assert_ne!(replacement, TARGET);
        assert_eq!(order.since_best, 0.0);
        assert!(walk.grid().passable(replacement.to_array(), 1.0));
        assert!(walk.arrived.is_empty());
    }

    #[test]
    fn a_removed_building_replans_too() {
        let mut walk = walk();
        wall(&mut walk);
        let units = route(&mut walk);
        let old = units.map(|unit| field(&walk, unit));
        walk.grid().fill([-1.0, -128.0], [1.0, 128.0], |_| OPEN);
        fresh_fields(&mut walk, &units, &old, 0);
        let length = |field: &Field| {
            field
                .path()
                .windows(2)
                .map(|step| Vec2::from_array(step[0]).distance(Vec2::from_array(step[1])))
                .sum::<f32>()
        };
        // The improvement is more than the distance travelled while replanning.
        assert!(length(&field(&walk, units[0])) + 2.0 < length(&old[0]));
        assert_eq!(walk.stats().planned, 2);
    }

    fn teleport(walk: &mut Walk, unit: Entity, at: Vec2) {
        walk.app.world_mut().entity_mut(unit).insert((
            Transform::from_xyz(at.x, 0.0, at.y),
            GlobalTransform::from(Transform::from_xyz(at.x, 0.0, at.y)),
        ));
    }

    #[test]
    fn a_lost_unit_settles_even_when_its_plan_is_refreshed() {
        let mut walk = walk();
        // Class 2 needs two cells of clearance. This blocked start has no
        // reached cell within the rejoin range, but the slot 3 m away fits.
        walk.grid().fill([-2.0; 2], [2.0; 2], |_| BLOCKED);
        let unit = walk.spawn(10.5, 0.5);
        walk.app
            .world_mut()
            .get_mut::<NavAgent>(unit)
            .unwrap()
            .radius = 1.0;
        let slot = Vec2::new(3.5, 0.5);
        let at = Vec2::splat(0.5);
        walk.step();
        walk.order(&[unit], slot);
        walk.step_after_tasks();
        walk.step_after_tasks();
        let old = field(&walk, unit);
        assert_eq!(
            walk.app.world().get::<NavOrder>(unit).unwrap().slot(),
            Some(slot)
        );
        assert!(walk.grid().passable(slot.to_array(), 1.0));
        assert_eq!(
            old.direction(&walk.grid(), at.to_array(), slot.to_array(), 1.0),
            Steer::Lost
        );
        teleport(&mut walk, unit, at);
        for _ in 0..3 {
            walk.step_after_tasks();
        }
        assert_eq!(walk.stats().planned, 2);
        assert!(!Arc::ptr_eq(&field(&walk, unit), &old));
        let order = walk.app.world().get::<NavOrder>(unit).unwrap();
        assert_eq!(order.slot(), Some(slot));
        assert!(
            order.since_best >= 0.19,
            "refresh lost settling progress: {}",
            order.since_best
        );

        // The fixture's motor cannot enter another blocked cell, so the
        // normal one-second settling rule should end the order nevertheless.
        let mut frames = 3;
        while walk.arrived.is_empty() && frames < 12 {
            walk.step_after_tasks();
            frames += 1;
        }
        assert!((10..=12).contains(&frames), "{frames} frames");
        assert_eq!(walk.position(unit), at);
        assert_eq!(walk.arrived, vec![unit]);
        assert!(walk.app.world().get::<NavOrder>(unit).is_none());
    }

    #[test]
    fn a_lost_unit_replans_at_most_once_a_second() {
        let mut walk = walk();
        // Fill before the initial order so this block cannot trigger a group replan.
        walk.grid().fill([-25.0, 40.0], [-5.0, 60.0], |_| BLOCKED);
        let units = route(&mut walk);
        let other = field(&walk, units[1]);
        let id = order_id(&walk, units[0]);
        let at = Vec2::new(-15.5, 50.5);
        let slot = walk
            .app
            .world()
            .get::<NavOrder>(units[0])
            .unwrap()
            .slot()
            .unwrap();
        assert_eq!(
            field(&walk, units[0]).direction(&walk.grid(), at.to_array(), slot.to_array(), 0.5),
            Steer::Lost
        );
        teleport(&mut walk, units[0], at);
        for _ in 0..10 {
            walk.step_after_tasks();
        }
        assert_eq!(walk.stats().planned, 2);
        assert_eq!(order_id(&walk, units[0]), id);
        assert!(Arc::ptr_eq(&field(&walk, units[1]), &other));
        // Still stuck: another second later another one-unit plan is allowed.
        for _ in 0..10 {
            walk.step_after_tasks();
        }
        assert_eq!(walk.stats().planned, 3);
    }

    #[test]
    fn an_unreached_cell_replans_even_with_a_clear_direction() {
        let mut walk = walk();
        let units = route(&mut walk);
        let other = field(&walk, units[1]);
        let old = field(&walk, units[0]);
        let at = Vec2::new(30.5, 2.5);
        let slot = walk
            .app
            .world()
            .get::<NavOrder>(units[0])
            .unwrap()
            .slot()
            .unwrap();
        assert!(
            old.distance(walk.grid().cell_of(at.to_array()).unwrap())
                .is_none()
        );
        assert!(matches!(
            old.direction(&walk.grid(), at.to_array(), slot.to_array(), 0.5),
            Steer::Direction(_)
        ));
        teleport(&mut walk, units[0], at);
        fresh_fields(&mut walk, &[units[0]], &[old], 0);
        assert!(Arc::ptr_eq(&field(&walk, units[1]), &other));
        assert_eq!(walk.stats().planned, 2);
    }

    fn slot(walk: &Walk, unit: Entity) -> Vec2 {
        let order = walk.app.world().get::<NavOrder>(unit).unwrap();
        order.slot().unwrap()
    }

    fn four(walk: &mut Walk) -> [Entity; 4] {
        let units = [-48.5, -46.5, -44.5, -42.5].map(|z| walk.spawn(-60.5, z));
        walk.step();
        walk.order(&units, TARGET);
        walk.step_after_tasks();
        walk.step_after_tasks();
        assert_eq!(walk.stats().planned, 1);
        units
    }

    /// A block the group's route does not cross, to teleport a unit into: it is lost there.
    fn pit(walk: &mut Walk) -> Vec2 {
        walk.grid().fill([-25.0, 40.0], [-5.0, 60.0], |_| BLOCKED);
        Vec2::new(-15.5, 50.5)
    }

    #[test]
    fn a_lost_unit_keeps_a_slot_of_its_own() {
        let mut walk = walk();
        let at = pit(&mut walk);
        let units = route(&mut walk);
        // The other unit, which is nearer, holds the spot at the click.
        assert_eq!(slot(&walk, units[0]), TARGET);
        let held = slot(&walk, units[1]);
        let old = field(&walk, units[1]);
        teleport(&mut walk, units[1], at);
        fresh_fields(&mut walk, &[units[1]], &[old], 0);
        assert_eq!(slot(&walk, units[1]), held);
        assert_ne!(slot(&walk, units[1]), slot(&walk, units[0]));
        // The order still aims where the group does.
        let order = walk.app.world().get::<NavOrder>(units[1]).unwrap();
        assert_eq!(order.target(), TARGET);
        assert_eq!(order.goal(), Some(TARGET));
    }

    #[test]
    fn a_lost_unit_whose_slot_is_no_good_takes_one_nobody_holds() {
        let mut walk = walk();
        let at = pit(&mut walk);
        let units = route(&mut walk);
        let old = field(&walk, units[1]);
        // As if its slot had gone bad with no change to refresh the group: it is in the pit.
        let mut order = walk.app.world_mut().get_mut::<NavOrder>(units[1]).unwrap();
        order.plan.as_mut().unwrap().0 = at + Vec2::new(3.0, 0.0);
        teleport(&mut walk, units[1], at);
        fresh_fields(&mut walk, &[units[1]], &[old], 0);
        let new = slot(&walk, units[1]);
        assert!(new.distance(slot(&walk, units[0])) >= 1.2, "{new}");
        assert!(new.distance(TARGET) < 3.0, "{new}");
    }

    #[test]
    fn a_group_refresh_does_not_move_the_slots_still_good() {
        let mut walk = walk();
        let units = four(&mut walk);
        let held = units.map(|unit| slot(&walk, unit));
        // The unit with the spot at the click arrives, and two others change places.
        let first = held.iter().position(|&s| s == TARGET).unwrap();
        teleport(&mut walk, units[first], TARGET);
        walk.step_after_tasks();
        assert_eq!(walk.arrived, vec![units[first]]);
        let rest: Vec<usize> = (0..4).filter(|&i| i != first).collect();
        let [a, b] = [units[rest[0]], units[rest[2]]];
        let [at_a, at_b] = [walk.position(a), walk.position(b)];
        teleport(&mut walk, a, at_b);
        teleport(&mut walk, b, at_a);
        let moving: Vec<Entity> = rest.iter().map(|&i| units[i]).collect();
        let old: Vec<Arc<Field>> = moving.iter().map(|&unit| field(&walk, unit)).collect();
        walk.grid()
            .fill([-20.0, -30.0], [-19.0, -29.0], |_| BLOCKED);
        fresh_fields(&mut walk, &moving, &old, 0);
        for i in rest {
            assert_eq!(slot(&walk, units[i]), held[i], "unit {i}");
        }
    }

    #[test]
    fn a_covered_slot_moves_to_one_nobody_holds() {
        let mut walk = walk();
        let units = four(&mut walk);
        let held = units.map(|unit| slot(&walk, unit));
        let old = units.map(|unit| field(&walk, unit));
        let off = |i: usize| held[i].distance(TARGET);
        let covered = (0..4).max_by(|&a, &b| off(a).total_cmp(&off(b))).unwrap();
        // Its one cell, which none of the others is on or behind.
        let at = held[covered].to_array();
        walk.grid().fill(at, at, |_| BLOCKED);
        fresh_fields(&mut walk, &units, &old, 0);
        let new = slot(&walk, units[covered]);
        assert_ne!(new, held[covered]);
        for i in (0..4).filter(|&i| i != covered) {
            assert_eq!(slot(&walk, units[i]), held[i], "unit {i}");
            assert!(new.distance(held[i]) >= 1.2, "{new} beside unit {i}");
        }
    }

    #[test]
    fn a_waiting_refresh_keeps_its_turn() {
        let mut plugin = PathPlugin::new([-128.0; 2], 256.0);
        plugin.max_tasks = Some(1);
        let mut walk = Walk::with_plugin(plugin);
        let first = walk.spawn(-60.5, -48.5);
        let second = walk.spawn(-60.5, -40.5);
        walk.step();
        walk.order(&[first], TARGET);
        walk.order(&[second], TARGET + Vec2::new(0.0, 8.0));
        for _ in 0..4 {
            walk.step_after_tasks();
        }
        assert_eq!(walk.stats().planned, 2);
        walk.hold_plans();
        let waiting = |walk: &Walk| -> Vec<u64> {
            let orders = walk.app.world().resource::<Orders>();
            orders.queued.iter().map(|queued| queued.id).collect()
        };
        walk.grid()
            .fill([-20.0, -30.0], [-19.0, -29.0], |_| BLOCKED);
        walk.step();
        // The first refresh runs, the second order's waits.
        assert_eq!(waiting(&walk), [1]);
        walk.grid()
            .fill([-18.0, -30.0], [-17.0, -29.0], |_| BLOCKED);
        walk.step();
        assert_eq!(waiting(&walk), [1, 0]);
    }

    #[test]
    fn a_change_during_a_one_unit_refresh_reruns_only_that_unit() {
        let mut walk = walk();
        let at = pit(&mut walk);
        let units = route(&mut walk);
        let other = field(&walk, units[0]);
        teleport(&mut walk, units[1], at);
        walk.hold_plans();
        walk.step();
        walk.step();
        assert_eq!(walk.stats().running, 1);
        // In the lost unit's new field, far from the one the other follows.
        walk.grid().fill([-20.0, 70.0], [-19.0, 71.0], |_| BLOCKED);
        walk.take_plans();
        walk.step_after_tasks();
        walk.step_after_tasks();
        walk.step_after_tasks();
        assert_eq!(walk.stats().planned, 3);
        assert!(Arc::ptr_eq(&field(&walk, units[0]), &other));
    }

    #[test]
    fn a_unit_off_the_map_asks_for_no_replan() {
        let mut walk = walk();
        let units = route(&mut walk);
        teleport(&mut walk, units[0], Vec2::new(-140.5, -48.5));
        for _ in 0..25 {
            walk.step_after_tasks();
        }
        assert_eq!(walk.stats().planned, 1);
    }
}
