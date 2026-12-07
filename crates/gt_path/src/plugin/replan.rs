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
        orders.queued.retain(|queued| queued.id != group.id);
        orders.queued.push_back(group);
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

    fn fresh_fields(walk: &mut Walk, units: &[Entity], old: &[Arc<Field>]) {
        for _ in 0..20 {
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
        fresh_fields(&mut walk, &units, &old);
        for unit in units {
            assert_eq!(order_id(&walk, unit), id);
            assert_clear_path(&mut walk, unit);
        }
        walk.assert_arrived(&units);
        assert_eq!(walk.stats().planned, 2);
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
        fresh_fields(&mut walk, &[unit], &[old]);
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
        fresh_fields(&mut walk, &units, &old);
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
    fn a_removed_building_replans_too() {
        let mut walk = walk();
        wall(&mut walk);
        let units = route(&mut walk);
        let old = units.map(|unit| field(&walk, unit));
        walk.grid().fill([-1.0, -128.0], [1.0, 128.0], |_| OPEN);
        fresh_fields(&mut walk, &units, &old);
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
        fresh_fields(&mut walk, &[units[0]], &[old]);
        assert!(Arc::ptr_eq(&field(&walk, units[1]), &other));
        assert_eq!(walk.stats().planned, 2);
    }
}
