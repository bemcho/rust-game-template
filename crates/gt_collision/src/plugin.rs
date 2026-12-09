//! The Bevy side: the plugin, the components, the two indices, and the systems that fill them.

use std::sync::atomic::{AtomicU32, Ordering};

use bevy::platform::collections::HashSet;
use bevy::prelude::*;
#[cfg(feature = "gizmos")]
use bevy::transform::TransformSystems;

use crate::shape::{Bounds, Footprint, Shape};
use crate::solids::{self, SolidGrid};
use crate::units::{SeparationRules, UnitEntry, UnitGrid};

#[cfg(feature = "gizmos")]
mod gizmos;
mod pillars;
mod walker;

pub use pillars::{Pillars, posed_pillars};
pub use walker::{Roll, Surroundings, WalkIntent, Walked, Walker};

const SHOW_FLAG: &str = "--show-collision";

/// Indexes the solids and units and computes each unit's [`Separation`], in [`CollisionSystems`].
pub struct CollisionPlugin {
    /// The side of the solid index's cells, in metres; above zero.
    pub solid_cell: f32,
    /// The side of the unit index's cells, in metres; above zero.
    pub unit_cell: f32,
    pub separation: SeparationRules,
    /// Whether to draw the footprints and unit discs; needs the `gizmos` feature, and Bevy's
    /// gizmo plugins in the app.
    pub show: bool,
}

impl CollisionPlugin {
    pub fn new() -> Self {
        Self {
            solid_cell: 8.0,
            unit_cell: 2.0,
            separation: SeparationRules::default(),
            show: false,
        }
    }

    /// `new`, with `show` set by `--show-collision`; every other argument is ignored.
    pub fn from_args(args: &[String]) -> Self {
        Self {
            show: args.iter().any(|arg| arg == SHOW_FLAG),
            ..Self::new()
        }
    }
}

impl Default for CollisionPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for CollisionPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(SolidIndex(SolidGrid::new(self.solid_cell)))
            .insert_resource(UnitIndex(UnitGrid::new(self.unit_cell)))
            .insert_resource(Rules(self.separation))
            .init_resource::<CollisionStats>()
            .init_resource::<RemovedSolids>()
            .init_resource::<WarnedSolids>()
            .init_resource::<WarnedUnits>()
            .add_message::<SolidsChanged>()
            .add_observer(on_solid_removed)
            .add_observer(on_unit_removed)
            .add_systems(
                PreUpdate,
                (index_solids, refill_units, separate_units, count_indexed)
                    .chain()
                    .in_set(CollisionSystems),
            );
        if self.show {
            #[cfg(feature = "gizmos")]
            app.add_systems(PostUpdate, gizmos::draw.after(TransformSystems::Propagate));
            #[cfg(not(feature = "gizmos"))]
            warn!("{SHOW_FLAG} (`CollisionPlugin::show`) needs gt_collision's `gizmos` feature");
        }
    }
}

/// The crate's systems, in `PreUpdate`: movement ordered after them, as in `Update`, sees
/// indices and separations that match the positions it moves from. They run in every state,
/// loading included. To hold them, as while paused:
/// `app.configure_sets(PreUpdate, CollisionSystems.run_if(...))`; the indices, separations and
/// stats then keep their last values, and no change to a solid is lost. Removals and despawns
/// are seen through an `On<Remove<Solid>>` observer, and queue up until the systems run again.
///
/// They read each `GlobalTransform` as the last propagation left it. So an entity spawned
/// earlier in the same frame (in `First` or `PreUpdate`) is seen at its unpropagated transform
/// for one frame and corrected the next, with a [`SolidsChanged`] covering both places.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CollisionSystems;

/// A static obstacle: the shape, centred on the entity's `GlobalTransform` and turned by its
/// rotation about Y. Sizes are world metres; scale is ignored. A solid with a size that is
/// negative, not finite or above 1,000 m, or with a pose that is not finite, is left out.
#[derive(Component, Clone, Copy, Debug)]
pub struct Solid(pub Shape);

/// A moving disc that is kept apart from the others. A unit whose position is not finite, or
/// whose radius is not above zero or is above 100 m, is left out and gets no separation.
#[derive(Component, Clone, Copy, Debug)]
#[require(Separation)]
pub struct Unit {
    /// In metres.
    pub radius: f32,
    /// The heavier of two overlapping units moves less.
    pub weight: f32,
}

impl Unit {
    /// A unit of `radius` metres that weighs its radius squared, as its area does.
    pub fn new(radius: f32) -> Self {
        Self {
            radius,
            weight: radius * radius,
        }
    }
}

/// How far the crate wants the unit moved this frame, in metres on (x, z); the game moves it.
/// It keeps units apart, not out of solids: pass the moved position through
/// [`SolidIndex::push_out`].
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Separation(pub Vec2);

/// The solids, found by where they are on (x, z).
///
/// A solid spawned or changed in `Update` is indexed the next frame. One just despawned may
/// still be returned, with its stale `Entity`, until [`CollisionSystems`] run again.
#[derive(Resource)]
pub struct SolidIndex(SolidGrid);

impl SolidIndex {
    /// `point` moved out of the solids a disc of `radius` there overlaps. In a gap narrower
    /// than the disc it may still overlap.
    pub fn push_out(&self, point: Vec2, radius: f32) -> Vec2 {
        self.0.push_out(point.to_array(), radius).into()
    }

    /// Solids whose bounds meet the rectangle with corners `a` and `b`, in any order.
    pub fn in_rect(&self, a: Vec2, b: Vec2) -> impl Iterator<Item = (Entity, Footprint)> + '_ {
        self.0.in_rect(a.to_array(), b.to_array()).map(solid_hit)
    }

    /// Solids closer to `point` than `reach`.
    pub fn near(&self, point: Vec2, reach: f32) -> impl Iterator<Item = (Entity, Footprint)> + '_ {
        self.0.near(point.to_array(), reach).map(solid_hit)
    }
}

/// The units, found by where they were when [`CollisionSystems`] last ran. A unit despawned
/// since may still be returned, with its stale `Entity`.
#[derive(Resource)]
pub struct UnitIndex(UnitGrid);

impl UnitIndex {
    /// Units whose disc comes within `reach` of `point`, with position and radius.
    pub fn near(&self, point: Vec2, reach: f32) -> impl Iterator<Item = (Entity, Vec2, f32)> + '_ {
        self.0.near(point.to_array(), reach).map(unit_hit)
    }

    /// Units whose disc's bounds meet the rectangle with corners `a` and `b`, in any order.
    pub fn in_rect(&self, a: Vec2, b: Vec2) -> impl Iterator<Item = (Entity, Vec2, f32)> + '_ {
        self.0.in_rect(a.to_array(), b.to_array()).map(unit_hit)
    }
}

/// What the last run of [`CollisionSystems`] indexed and cost.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct CollisionStats {
    pub solids: u32,
    pub units: u32,
    /// Neighbours examined by separation, a pair counted once from each side.
    pub pair_tests: u32,
    /// The deepest unit overlap, as a fraction of the two radii's sum.
    pub max_overlap: f32,
}

/// The ground where a solid was added, removed, moved or reshaped: its old and new bounds.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct SolidsChanged {
    pub min: Vec2,
    pub max: Vec2,
}

#[derive(Resource)]
struct Rules(SeparationRules);

/// The entities that lost their [`Solid`], by removal or despawn, since [`CollisionSystems`] last
/// ran. An observer fills it: `RemovedComponents` forgets after two frames, and a game may hold
/// the systems for longer.
#[derive(Resource, Default)]
struct RemovedSolids(Vec<Entity>);

/// The entities already warned about, so that each is named only once. An entity is forgotten
/// when its component goes, so that the sets do not grow for good.
#[derive(Resource, Default)]
struct WarnedSolids(HashSet<Entity>);

#[derive(Resource, Default)]
struct WarnedUnits(HashSet<Entity>);

fn on_solid_removed(
    event: On<Remove<Solid>>,
    mut removed: ResMut<RemovedSolids>,
    mut warned: ResMut<WarnedSolids>,
) {
    removed.0.push(event.entity);
    warned.0.remove(&event.entity);
}

fn on_unit_removed(event: On<Remove<Unit>>, mut warned: ResMut<WarnedUnits>) {
    warned.0.remove(&event.entity);
}

/// What can change a solid's footprint.
type Reposed = Or<(Changed<Solid>, Changed<GlobalTransform>)>;

/// Removals first, so that a solid taken off and put back in one frame stays in.
fn index_solids(
    mut removed: ResMut<RemovedSolids>,
    solids: Query<(Entity, &Solid, &GlobalTransform), Reposed>,
    mut index: ResMut<SolidIndex>,
    mut warned: ResMut<WarnedSolids>,
    mut changes: MessageWriter<SolidsChanged>,
) {
    for entity in removed.0.drain(..) {
        announce(&mut changes, index.0.remove(entity.to_bits()));
    }
    for (entity, solid, transform) in &solids {
        let footprint = footprint(*solid, transform);
        let changed = if solids::fits(&footprint) {
            index.0.set(entity.to_bits(), footprint)
        } else {
            if warned.0.insert(entity) {
                warn!("solid {entity} is left out of collision: {footprint:?}");
            }
            index.0.remove(entity.to_bits())
        };
        announce(&mut changes, changed);
    }
}

fn refill_units(
    units: Query<(Entity, &Unit, &GlobalTransform)>,
    mut index: ResMut<UnitIndex>,
    mut warned: ResMut<WarnedUnits>,
) {
    index
        .0
        .refill(units.iter().map(|(entity, unit, transform)| {
            let entry = unit_entry(entity, unit, transform);
            if !entry.is_valid() && warned.0.insert(entity) {
                warn!("unit {entity} is left out of collision: {entry:?}");
            }
            entry
        }));
}

fn separate_units(
    index: Res<UnitIndex>,
    rules: Res<Rules>,
    time: Res<Time>,
    mut units: Query<(Entity, &Unit, &GlobalTransform, &mut Separation)>,
    mut stats: ResMut<CollisionStats>,
) {
    let dt = time.delta_secs();
    let pair_tests = AtomicU32::new(0);
    // The bits of a non-negative `f32` order as its value does, so `fetch_max` works on them.
    let max_overlap = AtomicU32::new(0.0_f32.to_bits());
    units
        .par_iter_mut()
        .for_each(|(entity, unit, transform, mut separation)| {
            let entry = unit_entry(entity, unit, transform);
            let found = index.0.separation(entry, rules.0, dt);
            separation.0 = found.push.into();
            pair_tests.fetch_add(found.pair_tests, Ordering::Relaxed);
            max_overlap.fetch_max(found.max_overlap.to_bits(), Ordering::Relaxed);
        });
    stats.pair_tests = pair_tests.into_inner();
    stats.max_overlap = f32::from_bits(max_overlap.into_inner());
}

/// Fills the counts of [`CollisionStats`]; `separate_units` fills the other two fields.
fn count_indexed(
    solids: Res<SolidIndex>,
    units: Res<UnitIndex>,
    mut stats: ResMut<CollisionStats>,
) {
    stats.solids = solids.0.len() as u32;
    stats.units = units.0.len() as u32;
}

/// The solid posed on the ground: the translation's (x, z), and the yaw its local x axis has.
fn footprint(solid: Solid, transform: &GlobalTransform) -> Footprint {
    let x_axis = transform.affine().matrix3.x_axis;
    let yaw = (-x_axis.z).atan2(x_axis.x);
    Footprint::new(solid.0, transform.translation().xz().to_array(), yaw)
}

fn unit_entry(entity: Entity, unit: &Unit, transform: &GlobalTransform) -> UnitEntry {
    UnitEntry {
        id: entity.to_bits(),
        pos: transform.translation().xz().to_array(),
        radius: unit.radius,
        weight: unit.weight,
    }
}

fn announce(changes: &mut MessageWriter<SolidsChanged>, bounds: Option<Bounds>) {
    if let Some((min, max)) = bounds {
        changes.write(SolidsChanged {
            min: min.into(),
            max: max.into(),
        });
    }
}

fn solid_hit((key, footprint): (u64, Footprint)) -> (Entity, Footprint) {
    (Entity::from_bits(key), footprint)
}

fn unit_hit(unit: &UnitEntry) -> (Entity, Vec2, f32) {
    (Entity::from_bits(unit.id), unit.pos.into(), unit.radius)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use bevy::transform::TransformPlugin;
    use std::f32::consts::PI;
    use std::time::Duration;

    /// Every `SolidsChanged` sent, collected each frame.
    #[derive(Resource, Default)]
    struct Seen(Vec<SolidsChanged>);

    fn collect(mut reader: MessageReader<SolidsChanged>, mut seen: ResMut<Seen>) {
        seen.0.extend(reader.read().copied());
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin, CollisionPlugin::new()))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                16,
            )))
            .init_resource::<Seen>()
            .add_systems(Update, collect);
        app
    }

    /// With the `GlobalTransform` already in place: an entity spawned between frames is
    /// otherwise seen at the identity for one frame.
    fn spawn(app: &mut App, what: impl Component, transform: Transform) -> Entity {
        app.world_mut()
            .spawn((what, transform, GlobalTransform::from(transform)))
            .id()
    }

    fn update_twice(app: &mut App) {
        app.update();
        app.update();
    }

    fn at(x: f32, z: f32) -> Transform {
        Transform::from_xyz(x, 0.0, z)
    }

    fn circle(radius: f32) -> Solid {
        Solid(Shape::Circle { radius })
    }

    fn rect(x: f32, z: f32) -> Solid {
        Solid(Shape::Rect { half: [x, z] })
    }

    fn changed(min: Vec2, max: Vec2) -> SolidsChanged {
        SolidsChanged { min, max }
    }

    fn take_seen(app: &mut App) -> Vec<SolidsChanged> {
        std::mem::take(&mut app.world_mut().resource_mut::<Seen>().0)
    }

    /// The solids in the square of side 2 around `(x, z)`.
    fn solids_around(app: &App, x: f32, z: f32) -> Vec<Entity> {
        app.world()
            .resource::<SolidIndex>()
            .in_rect(vec2(x - 1.0, z - 1.0), vec2(x + 1.0, z + 1.0))
            .map(|(entity, _)| entity)
            .collect()
    }

    fn stats(app: &App) -> CollisionStats {
        *app.world().resource::<CollisionStats>()
    }

    fn push_of(app: &App, unit: Entity) -> Vec2 {
        app.world().get::<Separation>(unit).unwrap().0
    }

    fn overlapping_pair(app: &mut App) -> [Entity; 2] {
        [0.0, 0.6].map(|x| spawn(app, Unit::new(0.5), at(x, 0.0)))
    }

    fn assert_pair_pushed(app: &App, [left, right]: [Entity; 2]) {
        // The cap of 6 m/s over 16 ms beats the half overlap of 0.1 m.
        for (unit, expected) in [(left, -0.096), (right, 0.096)] {
            let push = push_of(app, unit);
            assert!(push.abs_diff_eq(vec2(expected, 0.0), 1e-4), "{push}");
        }
    }

    #[test]
    fn solid_is_indexed_and_announced() {
        let mut app = app();
        let solid = spawn(&mut app, rect(2.0, 1.0), at(10.0, 5.0));
        update_twice(&mut app);
        assert_eq!(solids_around(&app, 10.0, 5.0), [solid]);
        assert_eq!(
            take_seen(&mut app),
            [changed(vec2(8.0, 4.0), vec2(12.0, 6.0))]
        );
        assert_eq!(stats(&app).solids, 1);
    }

    #[test]
    fn index_answers_near_and_push_out() {
        let mut app = app();
        let solid = spawn(&mut app, circle(2.0), at(0.0, 10.0));
        update_twice(&mut app);
        let index = app.world().resource::<SolidIndex>();
        let found: Vec<Entity> = index.near(vec2(0.0, 7.0), 1.5).map(|(e, _)| e).collect();
        assert_eq!(found, [solid]);
        assert_eq!(index.near(vec2(0.0, 7.0), 0.5).count(), 0);
        let out = index.push_out(vec2(0.0, 7.5), 1.0);
        assert!(out.abs_diff_eq(vec2(0.0, 7.0), 1e-4), "{out}");
    }

    #[test]
    fn yaw_matches_bevy_rotation() {
        let mut app = app();
        let turn = Quat::from_rotation_y(PI / 6.0);
        // The scale is to be ignored.
        let transform = Transform::from_rotation(turn).with_scale(Vec3::splat(3.0));
        spawn(&mut app, rect(2.0, 1.0), transform);
        update_twice(&mut app);
        let corner = turn * Vec3::new(2.0, 0.0, 1.0);
        let index = app.world().resource::<SolidIndex>();
        let (_, footprint) = index.near(Vec2::ZERO, 1.0).next().unwrap();
        assert!(footprint.distance([corner.x, corner.z]).abs() < 1e-4);
        assert!(footprint.distance([corner.x, -corner.z]) > 0.1);
    }

    #[test]
    fn moved_solid_is_found_only_at_its_new_place() {
        let mut app = app();
        let solid = spawn(&mut app, circle(1.0), at(0.0, 0.0));
        update_twice(&mut app);
        take_seen(&mut app);
        app.world_mut()
            .get_mut::<Transform>(solid)
            .unwrap()
            .translation
            .x = 50.0;
        update_twice(&mut app);
        assert_eq!(solids_around(&app, 0.0, 0.0), []);
        assert_eq!(solids_around(&app, 50.0, 0.0), [solid]);
        assert_eq!(
            take_seen(&mut app),
            [changed(vec2(-1.0, -1.0), vec2(51.0, 1.0))]
        );
    }

    #[test]
    fn reshaped_solid_is_reannounced() {
        let mut app = app();
        let solid = spawn(&mut app, rect(2.0, 1.0), at(0.0, 0.0));
        update_twice(&mut app);
        take_seen(&mut app);
        app.world_mut().entity_mut(solid).insert(circle(3.0));
        update_twice(&mut app);
        assert_eq!(
            take_seen(&mut app),
            [changed(vec2(-3.0, -3.0), vec2(3.0, 3.0))]
        );
    }

    #[test]
    fn despawned_solid_is_gone_and_announced() {
        let mut app = app();
        let solid = spawn(&mut app, circle(1.0), at(0.0, 0.0));
        update_twice(&mut app);
        take_seen(&mut app);
        app.world_mut().despawn(solid);
        update_twice(&mut app);
        assert_eq!(solids_around(&app, 0.0, 0.0), []);
        assert_eq!(stats(&app).solids, 0);
        assert_eq!(
            take_seen(&mut app),
            [changed(vec2(-1.0, -1.0), vec2(1.0, 1.0))]
        );
    }

    #[derive(Resource)]
    struct Held(bool);

    /// A game holds the set while paused, for longer than Bevy remembers removals.
    #[test]
    fn solid_despawned_while_the_set_is_held_is_gone_once_it_runs() {
        let mut app = app();
        app.insert_resource(Held(false)).configure_sets(
            PreUpdate,
            CollisionSystems.run_if(|held: Res<Held>| !held.0),
        );
        let solid = spawn(&mut app, circle(1.0), at(0.0, 0.0));
        update_twice(&mut app);
        take_seen(&mut app);
        app.world_mut().resource_mut::<Held>().0 = true;
        app.world_mut().despawn(solid);
        for _ in 0..4 {
            app.update();
        }
        app.world_mut().resource_mut::<Held>().0 = false;
        app.update();
        assert_eq!(solids_around(&app, 0.0, 0.0), []);
        assert_eq!(
            take_seen(&mut app),
            [changed(vec2(-1.0, -1.0), vec2(1.0, 1.0))]
        );
    }

    #[test]
    fn solid_taken_off_and_put_back_in_one_frame_stays() {
        let mut app = app();
        let solid = spawn(&mut app, circle(1.0), at(0.0, 0.0));
        update_twice(&mut app);
        app.world_mut()
            .entity_mut(solid)
            .remove::<Solid>()
            .insert(circle(1.0));
        app.update();
        assert_eq!(solids_around(&app, 0.0, 0.0), [solid]);
    }

    #[test]
    fn solid_gone_before_indexing_is_ignored() {
        let mut app = app();
        let solid = spawn(&mut app, circle(1.0), at(0.0, 0.0));
        app.world_mut().despawn(solid);
        update_twice(&mut app);
        assert_eq!(take_seen(&mut app), []);
    }

    #[test]
    fn bad_solids_are_left_out_and_warned_once() {
        let mut app = app();
        let good = spawn(&mut app, circle(1000.0), at(0.0, 0.0));
        let nan_turn = Quat::from_xyzw(f32::NAN, 0.0, 0.0, 1.0);
        let bad = [
            spawn(&mut app, circle(f32::NAN), at(0.0, 0.0)),
            spawn(&mut app, circle(-1.0), at(0.0, 0.0)),
            spawn(&mut app, circle(1000.1), at(0.0, 0.0)),
            spawn(&mut app, rect(f32::INFINITY, 1.0), at(0.0, 0.0)),
            spawn(&mut app, rect(1.0, -1.0), at(0.0, 0.0)),
            spawn(&mut app, rect(1.0, 1001.0), at(0.0, 0.0)),
            spawn(&mut app, circle(1.0), at(f32::NAN, 0.0)),
            spawn(&mut app, circle(1.0), at(0.0, f32::INFINITY)),
            spawn(&mut app, rect(1.0, 1.0), Transform::from_rotation(nan_turn)),
        ];
        update_twice(&mut app);
        assert_eq!(solids_around(&app, 0.0, 0.0), [good]);
        assert_eq!(stats(&app).solids, 1);
        assert_eq!(take_seen(&mut app).len(), 1);
        let warned = &app.world().resource::<WarnedSolids>().0;
        assert_eq!(warned.len(), bad.len());
        assert!(bad.iter().all(|entity| warned.contains(entity)));

        // Moved, a bad solid is looked at again: it is neither indexed nor noted twice.
        app.world_mut()
            .get_mut::<Transform>(bad[0])
            .unwrap()
            .translation
            .x = 0.5;
        update_twice(&mut app);
        assert_eq!(solids_around(&app, 0.0, 0.0), [good]);
        assert_eq!(take_seen(&mut app), []);
        assert_eq!(app.world().resource::<WarnedSolids>().0.len(), bad.len());
    }

    /// A game that keeps spawning bad entities must not grow the warned sets for good.
    #[test]
    fn warnings_are_forgotten_with_their_components() {
        let mut app = app();
        let solid = spawn(&mut app, circle(f32::NAN), at(0.0, 0.0));
        let unit = spawn(&mut app, Unit::new(0.0), at(0.0, 0.0));
        update_twice(&mut app);
        app.world_mut().despawn(solid);
        app.world_mut().entity_mut(unit).remove::<Unit>();
        update_twice(&mut app);
        assert!(app.world().resource::<WarnedSolids>().0.is_empty());
        assert!(app.world().resource::<WarnedUnits>().0.is_empty());
    }

    #[test]
    fn solid_turned_bad_is_removed_and_announced() {
        let mut app = app();
        let solid = spawn(&mut app, circle(1.0), at(0.0, 0.0));
        update_twice(&mut app);
        take_seen(&mut app);
        app.world_mut().entity_mut(solid).insert(circle(f32::NAN));
        update_twice(&mut app);
        assert_eq!(solids_around(&app, 0.0, 0.0), []);
        assert_eq!(
            take_seen(&mut app),
            [changed(vec2(-1.0, -1.0), vec2(1.0, 1.0))]
        );
    }

    #[test]
    fn overlapping_units_get_opposite_pushes() {
        let mut app = app();
        let pair = overlapping_pair(&mut app);
        update_twice(&mut app);
        assert_pair_pushed(&app, pair);
        let stats = stats(&app);
        assert_eq!((stats.units, stats.pair_tests), (2, 2));
        assert!((stats.max_overlap - 0.4).abs() < 1e-4, "{stats:?}");
    }

    #[test]
    fn paused_time_gives_zero_push() {
        let mut app = app();
        let pair = overlapping_pair(&mut app);
        app.update();
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        app.update();
        for unit in pair {
            assert_eq!(push_of(&app, unit), Vec2::ZERO);
        }
    }

    #[test]
    fn nan_unit_is_skipped_and_warned_once() {
        let mut app = app();
        let pair = overlapping_pair(&mut app);
        let lost = spawn(
            &mut app,
            Unit::new(0.5),
            Transform::from_translation(Vec3::NAN),
        );
        update_twice(&mut app);
        assert_pair_pushed(&app, pair);
        assert_eq!(push_of(&app, lost), Vec2::ZERO);
        assert_eq!(stats(&app).units, 2);
        app.update();
        let warned = &app.world().resource::<WarnedUnits>().0;
        assert_eq!(warned.iter().copied().collect::<Vec<_>>(), [lost]);
    }

    #[test]
    fn bad_radii_are_left_out_and_warned() {
        let mut app = app();
        spawn(&mut app, Unit::new(100.0), at(0.0, 0.0));
        let bad = [0.0, -1.0, f32::NAN, f32::INFINITY, 100.1]
            .map(|radius| spawn(&mut app, Unit::new(radius), at(0.0, 0.0)));
        update_twice(&mut app);
        assert_eq!(stats(&app).units, 1);
        let warned = &app.world().resource::<WarnedUnits>().0;
        assert_eq!(warned.len(), bad.len());
        assert!(bad.iter().all(|entity| warned.contains(entity)));
    }

    #[test]
    fn unit_weighs_its_radius_squared() {
        let unit = Unit::new(3.0);
        assert_eq!((unit.radius, unit.weight), (3.0, 9.0));
    }

    #[test]
    fn unit_index_answers_near() {
        let mut app = app();
        let pair = overlapping_pair(&mut app);
        update_twice(&mut app);
        let index = app.world().resource::<UnitIndex>();
        let mut near: Vec<_> = index.near(vec2(0.0, 0.0), 0.2).collect();
        near.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        assert_eq!(
            near,
            [
                (pair[0], vec2(0.0, 0.0), 0.5),
                (pair[1], vec2(0.6, 0.0), 0.5)
            ]
        );
        assert_eq!(index.near(vec2(5.0, 0.0), 0.2).count(), 0);
        assert_eq!(index.in_rect(vec2(2.0, 1.0), vec2(0.8, -1.0)).count(), 1);
    }

    #[test]
    fn from_args_reads_only_its_flag() {
        let show = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
            CollisionPlugin::from_args(&args).show
        };
        assert!(show(&["--new", "--show-collision"]));
        assert!(!show(&["--new"]));
    }

    /// How many warnings `run` logs on this thread.
    #[cfg(not(feature = "gizmos"))]
    fn warnings_in(run: impl FnOnce()) -> usize {
        use bevy::log::tracing::{Event, Level, Subscriber, subscriber};
        use bevy::log::tracing_subscriber::layer::{Context, SubscriberExt};
        use bevy::log::tracing_subscriber::{Layer, Registry};
        use std::sync::Arc;
        use std::sync::atomic::AtomicUsize;

        struct Count(Arc<AtomicUsize>);

        impl<S: Subscriber> Layer<S> for Count {
            fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
                if *event.metadata().level() == Level::WARN {
                    self.0.fetch_add(1, Ordering::Relaxed);
                }
            }
        }

        let count = Arc::new(AtomicUsize::new(0));
        let counting = Registry::default().with(Count(count.clone()));
        subscriber::with_default(counting, run);
        count.load(Ordering::Relaxed)
    }

    #[cfg(not(feature = "gizmos"))]
    #[test]
    fn show_without_feature_warns() {
        let warnings = warnings_in(|| {
            let shown = CollisionPlugin {
                show: true,
                ..CollisionPlugin::new()
            };
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, TransformPlugin, shown));
            update_twice(&mut app);
        });
        assert_eq!(warnings, 1);
    }

    #[test]
    fn default_config() {
        let plugin = CollisionPlugin::default();
        assert_eq!((plugin.solid_cell, plugin.unit_cell), (8.0, 2.0));
        assert_eq!(plugin.separation, SeparationRules::default());
        assert!(!plugin.show);
    }
}
