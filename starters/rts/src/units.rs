//! The units: two sizes, put on the ground and moved over it along `gt_path`'s
//! directions, kept apart and out of solids.

use std::sync::atomic::{AtomicU32, Ordering};

use bevy::platform::time::Instant;
use bevy::prelude::*;
use gt_collision::{Separation, SolidIndex, Unit};
use gt_npc::Body;
use gt_path::{Arrived, BLOCKED, Grid, NavAgent, NavDirection, NavGrid, NavOrder};
use gt_path::{PathFailed, PathSystems};
use gt_terrain::{Heightfield, TerrainHeights};

use crate::AppState;
use crate::motion::{advance, clamp_to_map, escape, toward, wanted_step};
use crate::nav::millis_since;
use crate::npcs;
use crate::spawn::{SPACING, is_large, spots};

/// What a unit is: its size says how fast it is and where it fits.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnitKind {
    /// A person's size: it fits through the town's lanes.
    Small,
    /// A vehicle's size.
    Large,
}

impl UnitKind {
    /// How much ground it takes, in metres.
    pub const fn radius(self) -> f32 {
        match self {
            Self::Small => 0.5,
            Self::Large => 2.0,
        }
    }

    /// How fast it goes on open ground, in metres a second.
    pub const fn speed(self) -> f32 {
        match self {
            Self::Small => 6.0,
            Self::Large => 8.0,
        }
    }

    /// Its colour, on the ground and on the maps.
    pub const fn colour(self) -> Color {
        match self {
            Self::Small => Color::srgb(0.25, 0.55, 0.95),
            Self::Large => Color::srgb(0.95, 0.45, 0.2),
        }
    }

    /// The kind of the unit with this `index`, where every `every`th is large.
    pub fn of(index: usize, every: usize) -> Self {
        if is_large(index, every) {
            Self::Large
        } else {
            Self::Small
        }
    }
}

/// How each kind of unit is drawn. Without it, as in headless tests, a unit has
/// no mesh.
#[derive(Resource)]
pub(crate) struct UnitLook {
    small: KindLook,
    large: KindLook,
}

impl UnitLook {
    /// The look of one kind.
    pub fn of(&self, kind: UnitKind) -> &KindLook {
        match kind {
            UnitKind::Small => &self.small,
            UnitKind::Large => &self.large,
        }
    }
}

/// The mesh of a kind, standing on the unit's ground point, and its materials.
pub(crate) struct KindLook {
    /// Its shape.
    pub mesh: Handle<Mesh>,
    /// Its colour.
    pub material: Handle<StandardMaterial>,
    /// Its colour while selected.
    pub selected: Handle<StandardMaterial>,
}

/// Everything a unit is made of but its look, at `at`.
pub(crate) fn unit_bundle(kind: UnitKind, at: Vec3) -> impl Bundle {
    let radius = kind.radius();
    (
        kind,
        Unit::new(radius),
        NavAgent { radius },
        // What the deer flee from and draw the wolves after.
        Body {
            radius,
            tags: npcs::PLAYER,
        },
        Transform::from_translation(at),
        // So that collision and paths see the pose in the next frame, not the origin.
        GlobalTransform::from_translation(at),
    )
}

/// Puts up to `count` units on the ground around `centre`, every `every`th of
/// them large, and returns how many found room. They stand on a lattice of
/// spots where their kind fits, or, when `stacked`, all on `centre`.
#[expect(
    clippy::too_many_arguments,
    reason = "what to place, where and on what"
)]
pub(crate) fn spawn_units(
    commands: &mut Commands,
    look: Option<&UnitLook>,
    grid: &Grid,
    heights: &Heightfield,
    centre: [f32; 2],
    count: usize,
    every: usize,
    stacked: bool,
) -> usize {
    let places = places(grid, centre, count, every, stacked);
    for &(kind, at) in &places {
        let ground = Vec3::new(at[0], heights.height_at(at), at[1]);
        let mut unit = commands.spawn(unit_bundle(kind, ground));
        if let Some(look) = look {
            let look = look.of(kind);
            unit.insert((
                Mesh3d(look.mesh.clone()),
                MeshMaterial3d(look.material.clone()),
            ));
        }
    }
    if places.len() < count {
        warn!("placed {} of {count} units", places.len());
    } else {
        info!("placed {} of {count} units", places.len());
    }
    places.len()
}

/// Which units [`spawn_units`] puts where.
fn places(
    grid: &Grid,
    centre: [f32; 2],
    count: usize,
    every: usize,
    stacked: bool,
) -> Vec<(UnitKind, [f32; 2])> {
    // The kind of the unit with this index, if it fits at `at`.
    let fitting = |index: usize, at: [f32; 2]| {
        let kind = UnitKind::of(index, every);
        grid.passable(at, kind.radius()).then_some((kind, at))
    };
    if stacked {
        return (0..count)
            .filter_map(|index| fitting(index, centre))
            .collect();
    }
    let mut places = Vec::new();
    // Blocked spots are passed over, but not for ever.
    for at in spots(centre, SPACING).take(4 * count + 64) {
        if places.len() == count {
            break;
        }
        places.extend(fitting(places.len(), at));
    }
    places
}

/// What the last frame's movement did and cost.
#[derive(Resource, Default)]
pub(crate) struct MoveStats {
    /// The time the pass over the units took, in milliseconds.
    pub ms: f32,
    /// Units that were in blocked ground.
    pub in_blocked: u32,
    /// Those of them that found no way out.
    pub stuck: u32,
}

/// What became of the orders given so far.
#[derive(Resource, Default)]
pub(crate) struct Arrivals {
    /// Units that got to their slots, or settled near them.
    pub arrived: u32,
    /// Units that gave up on the way, held back too long.
    pub held_back: u32,
    /// Units for which no path was found.
    pub failed: u32,
    /// How often the last unit under way has stopped.
    pub announced: u32,
}

/// Moves the units after `gt_path` has steered them, and keeps count of the
/// orders that ended.
pub(crate) fn add_units(app: &mut App) {
    // Headless unit, script and trace fixtures can run the motor without a pause menu.
    #[cfg(test)]
    app.init_resource::<crate::pause::PauseFrame>();

    app.init_resource::<MoveStats>()
        .init_resource::<Arrivals>()
        .add_systems(
            Startup,
            make_look.run_if(resource_exists::<Assets<StandardMaterial>>),
        )
        .add_systems(
            Update,
            (
                move_units
                    .run_if(in_state(AppState::Playing))
                    .run_if(crate::pause::gameplay_running),
                note_arrivals,
            )
                .after(PathSystems),
        );
}

fn make_look(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let selected = materials.add(Color::srgb(1.0, 0.9, 0.3));
    // Both meshes are 2 m tall around their middle, so they go up by 1 m.
    let mut look = |kind: UnitKind, mesh: Mesh| KindLook {
        mesh: meshes.add(mesh.translated_by(Vec3::Y)),
        material: materials.add(kind.colour()),
        selected: selected.clone(),
    };
    commands.insert_resource(UnitLook {
        small: look(
            UnitKind::Small,
            Capsule3d::new(UnitKind::Small.radius(), 1.0).into(),
        ),
        large: look(
            UnitKind::Large,
            Cylinder::new(UnitKind::Large.radius(), 2.0).into(),
        ),
    });
}

/// Steps every unit along its direction and away from its neighbours, never
/// into blocked ground or a solid, and sets it on the ground. One that is in
/// blocked ground anyway, as under a new building, walks out of it first.
pub(crate) fn move_units(
    time: Res<Time>,
    grid: Res<NavGrid>,
    solids: Res<SolidIndex>,
    heights: Res<TerrainHeights>,
    mut units: Query<(&UnitKind, &NavDirection, &Separation, &mut Transform)>,
    mut stats: ResMut<MoveStats>,
) {
    let started = Instant::now();
    let dt = time.delta_secs();
    let in_blocked = AtomicU32::new(0);
    let stuck = AtomicU32::new(0);
    units
        .par_iter_mut()
        .for_each(|(kind, direction, separation, mut transform)| {
            let at = transform.translation.xz().to_array();
            let moved = move_body(
                at,
                kind.radius(),
                direction.0.to_array(),
                kind.speed(),
                dt,
                separation.0.to_array(),
                &grid,
                &solids,
                &heights,
            );
            if moved.in_blocked {
                in_blocked.fetch_add(1, Ordering::Relaxed);
            }
            if moved.stuck {
                stuck.fetch_add(1, Ordering::Relaxed);
            }
            transform.translation = Vec3::new(moved.at[0], moved.ground, moved.at[1]);
        });
    *stats = MoveStats {
        ms: millis_since(started),
        in_blocked: in_blocked.into_inner(),
        stuck: stuck.into_inner(),
    };
}

/// What one body's frame of movement did.
pub(crate) struct Moved {
    /// Where it stands, on (world x, world z).
    pub at: [f32; 2],
    /// The ground's height there.
    pub ground: f32,
    /// It stood in blocked ground.
    pub in_blocked: bool,
    /// It stood in blocked ground and found no way out.
    pub stuck: bool,
}

/// Moves one body of `radius` from `at`, as both the units and the NPCs move:
/// `speed` metres a second along `direction` for `dt` seconds, divided by the
/// ground's cost, plus its push away from other bodies (`separation`). A step
/// into blocked ground is refused, a body pushed into a solid is pushed out of
/// it, and whatever comes of that is clamped to the map and set on the ground.
#[expect(
    clippy::too_many_arguments,
    reason = "one body: where, how big, which way and how fast, how long, what pushes it and the ground"
)]
pub(crate) fn move_body(
    at: [f32; 2],
    radius: f32,
    direction: [f32; 2],
    speed: f32,
    dt: f32,
    separation: [f32; 2],
    grid: &NavGrid,
    solids: &SolidIndex,
    heights: &TerrainHeights,
) -> Moved {
    let blocked = |at: [f32; 2]| grid.cost_at(at) == BLOCKED;
    let cost = grid.cost_at(at);
    let (step, in_blocked, stuck) = if cost == BLOCKED {
        match escape(at, grid.low(), grid.cell_size(), blocked) {
            Some(out) => (toward(at, out, speed * dt), true, false),
            None => ([0.0, 0.0], true, true),
        }
    } else {
        let paid = speed / f32::from(cost);
        (wanted_step(direction, paid, dt, separation), false, false)
    };
    let end = advance(at, step, radius, blocked, |p| {
        solids.push_out(p.into(), radius).into()
    });
    let [x, z] = clamp_to_map(end, grid.low(), grid.size());
    Moved {
        at: [x, z],
        ground: heights.height_at([x, z]),
        in_blocked,
        stuck,
    }
}

/// Counts how the units' orders end, and says when no unit is under way any
/// more. Others the paths steer, as the caravan's leader, are not counted.
fn note_arrivals(
    mut arrived: MessageReader<Arrived>,
    mut failed: MessageReader<PathFailed>,
    units: Query<(), With<UnitKind>>,
    ordered: Query<(), (With<UnitKind>, With<NavOrder>)>,
    mut arrivals: ResMut<Arrivals>,
    mut under_way: Local<bool>,
) {
    for order in arrived.read().filter(|order| units.contains(order.unit)) {
        if order.held_back {
            arrivals.held_back += 1;
        } else {
            arrivals.arrived += 1;
        }
    }
    arrivals.failed += failed
        .read()
        .filter(|order| units.contains(order.unit))
        .count() as u32;
    let still_under_way = !ordered.is_empty();
    if *under_way && !still_under_way {
        info!(
            "Every unit has arrived: {} arrived, {} held back, {} failed",
            arrivals.arrived, arrivals.held_back, arrivals.failed
        );
        arrivals.announced += 1;
    }
    *under_way = still_under_way;
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashSet};
    use std::time::Duration;

    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use gt_collision::{CollisionPlugin, Footprint, Shape, Solid};
    use gt_path::{BLOCKED, MoveOrder, NavStats, PathPlugin, Steer};
    use gt_terrain::Layout;

    use super::*;
    use crate::land;
    use crate::nav::{add_nav, fill_rect};
    use crate::sites::{START, town};
    use crate::walk::Rect;

    const FRAME: Duration = Duration::from_millis(50);
    /// Some 90 times what the wall test takes, planning included.
    const MAX_UPDATES: u32 = 30_000;

    fn flat(_: [f32; 2]) -> f32 {
        0.0
    }

    /// A map of 128 m in play, with the walk grid's refills and the units'
    /// systems, in frames of 50 ms.
    fn app(height: fn([f32; 2]) -> f32) -> App {
        let map = Layout {
            size: 128.0,
            ..Layout::default()
        };
        let paths = PathPlugin::new(map.min_corner(), map.size);
        app_over(Heightfield::build(map, &height), paths)
    }

    /// [`app`] on `heights`, with the walk grid and planning of `paths`.
    fn app_over(heights: Heightfield, paths: PathPlugin) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            StatesPlugin,
            CollisionPlugin::new(),
            paths,
        ))
        .insert_state(AppState::Playing)
        .insert_resource(TerrainHeights(heights))
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        add_nav(&mut app);
        add_units(&mut app);
        app
    }

    /// Fills the whole walk grid from the ground and the solids indexed so far.
    fn fill_whole_grid(app: &mut App) {
        app.world_mut()
            .run_system_cached(
                |mut grid: ResMut<NavGrid>,
                 heights: Res<TerrainHeights>,
                 solids: Res<SolidIndex>| {
                    let (low, size) = (grid.low(), grid.size());
                    let whole = Rect {
                        min: low,
                        max: low.map(|v| v + size),
                    };
                    fill_rect(&mut grid, &heights, &solids, whole);
                },
            )
            .expect("the system runs");
    }

    /// [`step_by`] a frame of 50 ms.
    fn step(app: &mut App) -> bool {
        step_by(app, FRAME)
    }

    /// One frame of `frame`; returns whether time passed in it. While paths are
    /// being planned none does, so that nothing here depends on how long that
    /// takes.
    fn step_by(app: &mut App, frame: Duration) -> bool {
        let stats = app.world().resource::<NavStats>();
        let planning = stats.queued + stats.running > 0;
        let frame = if planning {
            std::thread::yield_now();
            Duration::ZERO
        } else {
            frame
        };
        app.insert_resource(TimeUpdateStrategy::ManualDuration(frame));
        app.update();
        !planning
    }

    fn spawn_solid(app: &mut App, half: [f32; 2]) -> Footprint {
        let shape = Shape::Rect { half };
        let transform = Transform::IDENTITY;
        app.world_mut()
            .spawn((Solid(shape), transform, GlobalTransform::from(transform)));
        Footprint::new(shape, [0.0, 0.0], 0.0)
    }

    /// Places `count` units as the game does, every fifth large, and returns
    /// how many found room.
    fn place(app: &mut App, centre: [f32; 2], count: usize, stacked: bool) -> usize {
        place_every(app, centre, count, 5, stacked)
    }

    /// [`place`] with every `every`th unit large.
    fn place_every(
        app: &mut App,
        centre: [f32; 2],
        count: usize,
        every: usize,
        stacked: bool,
    ) -> usize {
        app.world_mut()
            .run_system_cached_with(
                |In((centre, count, every, stacked)): In<([f32; 2], usize, usize, bool)>,
                 mut commands: Commands,
                 grid: Res<NavGrid>,
                 heights: Res<TerrainHeights>| {
                    spawn_units(
                        &mut commands,
                        None,
                        &grid,
                        &heights,
                        centre,
                        count,
                        every,
                        stacked,
                    )
                },
                (centre, count, every, stacked),
            )
            .expect("the system runs")
    }

    fn units(app: &mut App) -> Vec<(Entity, UnitKind, Vec3)> {
        let world = app.world_mut();
        world
            .query::<(Entity, &UnitKind, &Transform)>()
            .iter(world)
            .map(|(entity, &kind, transform)| (entity, kind, transform.translation))
            .collect()
    }

    fn move_stats(app: &App) -> (u32, u32) {
        let stats = app.world().resource::<MoveStats>();
        (stats.in_blocked, stats.stuck)
    }

    /// No unit's centre is closer to `solid` than its radius, less `slack`.
    fn assert_clear_of(app: &mut App, solid: &Footprint, slack: f32) {
        for (unit, kind, at) in units(app) {
            let distance = solid.distance([at.x, at.z]);
            assert!(
                distance >= kind.radius() - slack,
                "{unit} {kind:?} at {at} is {distance} m from the solid"
            );
        }
    }

    #[test]
    fn unit_kinds_have_radii_in_the_wave_range() {
        for kind in [UnitKind::Small, UnitKind::Large] {
            assert!((0.3..=3.0).contains(&kind.radius()), "{kind:?}");
            assert!(kind.speed() > 0.0, "{kind:?}");
        }
    }

    #[test]
    fn a_unit_s_mesh_stands_on_its_ground_point() {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>();
        app.world_mut()
            .run_system_cached(make_look)
            .expect("the system runs");
        let look = app.world().resource::<UnitLook>();
        let meshes = app.world().resource::<Assets<Mesh>>();
        for kind in [UnitKind::Small, UnitKind::Large] {
            let mesh = meshes.get(&look.of(kind).mesh).expect("a mesh");
            let positions = mesh
                .attribute(Mesh::ATTRIBUTE_POSITION)
                .and_then(|values| values.as_float3())
                .expect("positions");
            let lowest = positions.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
            assert!(lowest.abs() < 1e-4, "{kind:?} starts {lowest} m up");
        }
    }

    #[test]
    fn units_are_not_spawned_on_blocked_ground() {
        let mut app = app(flat);
        app.world_mut()
            .resource_mut::<NavGrid>()
            .fill([-10.0, -10.0], [10.0, 10.0], |_| BLOCKED);
        assert_eq!(place(&mut app, [0.0, 0.0], 50, false), 50);
        let spawned = units(&mut app);
        assert_eq!(spawned.len(), 50);
        let large = spawned
            .iter()
            .filter(|(_, kind, _)| *kind == UnitKind::Large);
        assert_eq!(large.count(), 10);
        let grid = app.world().resource::<NavGrid>();
        for (_, kind, at) in &spawned {
            assert!(grid.passable([at.x, at.z], kind.radius()), "{kind:?} {at}");
        }
        let spots: HashSet<[i32; 2]> = spawned
            .iter()
            .map(|(_, _, at)| [at.x as i32, at.z as i32])
            .collect();
        assert_eq!(spots.len(), 50);
    }

    #[test]
    fn with_no_room_the_lattice_gives_up() {
        let mut app = app(flat);
        app.world_mut()
            .resource_mut::<NavGrid>()
            .fill([-64.0, -64.0], [64.0, 64.0], |_| BLOCKED);
        assert_eq!(place(&mut app, [0.0, 0.0], 3, false), 0);
        assert!(units(&mut app).is_empty());
    }

    #[test]
    fn stacked_units_stand_on_one_point_if_their_kind_fits_there() {
        let mut app = app(flat);
        // A blocked cell next but one to the centre: no room for a large unit.
        app.world_mut()
            .resource_mut::<NavGrid>()
            .fill([2.0, 0.0], [3.0, 1.0], |_| BLOCKED);
        assert_eq!(place(&mut app, [0.5, 0.5], 10, true), 8);
        for (_, kind, at) in units(&mut app) {
            assert_eq!((kind, at.x, at.z), (UnitKind::Small, 0.5, 0.5));
        }
    }

    #[test]
    fn units_go_round_a_wall_and_arrive() {
        let mut app = app(flat);
        let wall = spawn_solid(&mut app, [1.0, 20.0]);
        step(&mut app);
        step(&mut app);
        fill_whole_grid(&mut app);
        assert_eq!(place(&mut app, [-30.0, 0.0], 10, false), 10);
        let walkers: Vec<Entity> = units(&mut app).iter().map(|(unit, ..)| *unit).collect();
        let to = Vec2::new(30.0, 0.0);
        app.world_mut().write_message(MoveOrder {
            units: walkers.clone(),
            to,
        });

        let mut arrived = HashSet::new();
        let mut frames = 0;
        let mut updates = 0_u32;
        while frames < 1500 && app.world().resource::<Arrivals>().announced == 0 {
            // A plan that never ends lets no frame count, so count updates too.
            updates += 1;
            assert!(
                updates <= MAX_UPDATES,
                "still under way after {MAX_UPDATES} updates, {frames} of them frames: \
                 is a path plan stuck?"
            );
            frames += u32::from(step(&mut app));
            assert_clear_of(&mut app, &wall, 0.05);
            assert_eq!(move_stats(&app), (0, 0));
            let mut messages = app.world_mut().resource_mut::<Messages<Arrived>>();
            arrived.extend(messages.drain().map(|message| message.unit));
        }
        assert_eq!(arrived, walkers.into_iter().collect::<HashSet<_>>());
        for (unit, _, at) in units(&mut app) {
            let off = Vec2::new(at.x, at.z).distance(to);
            assert!(off <= 20.0, "{unit} ended {off} m from the target");
        }
        for _ in 0..5 {
            step(&mut app);
        }
        let arrivals = app.world().resource::<Arrivals>();
        assert_eq!(
            (
                arrivals.arrived,
                arrivals.held_back,
                arrivals.failed,
                arrivals.announced
            ),
            (10, 0, 0, 1)
        );
    }

    #[test]
    fn a_unit_that_gave_up_is_not_counted_as_arrived() {
        let mut app = App::new();
        app.add_message::<Arrived>()
            .add_message::<PathFailed>()
            .init_resource::<Arrivals>()
            .add_systems(Update, note_arrivals);
        let unit = app.world_mut().spawn(UnitKind::Small).id();
        for held_back in [false, true, false] {
            app.world_mut().write_message(Arrived { unit, held_back });
        }
        app.update();
        let arrivals = app.world().resource::<Arrivals>();
        assert_eq!((arrivals.arrived, arrivals.held_back), (2, 1));
    }

    /// The town walk without the window: 60 large units at the start, ordered
    /// into the town's street, with `gt_path`'s `held_back_s` as given.
    fn town_order(held_back_s: f32) -> App {
        let heights = Heightfield::build(Layout::default(), &land::height);
        // The part of the game's walk grid round the town and the start. Its
        // corner is a whole number of 32 m path tiles from the map's, so that
        // plans here cover the same tiles as in the game.
        let mut paths = PathPlugin::new([160.0, -384.0], 256.0);
        paths.held_back_s = held_back_s;
        let mut app = app_over(heights, paths);
        for site in town() {
            let transform = Transform::from_xyz(site.at[0], 0.0, site.at[1])
                .with_rotation(Quat::from_rotation_y(site.yaw));
            let solid = Solid(Shape::Rect { half: site.half });
            app.world_mut()
                .spawn((solid, transform, GlobalTransform::from(transform)));
        }
        step(&mut app);
        step(&mut app);
        fill_whole_grid(&mut app);
        assert_eq!(place_every(&mut app, START, 60, 1, false), 60);
        let walkers: Vec<Entity> = units(&mut app).iter().map(|(unit, ..)| *unit).collect();
        app.world_mut().write_message(MoveOrder {
            units: walkers,
            to: Vec2::new(270.0, -257.0),
        });
        app
    }

    /// Steps frames of `frame` until every order has ended, `limit` frames at
    /// most. Returns how many passed, and the units whose orders ended held
    /// back, each with where it stood.
    fn until_arrived(app: &mut App, frame: Duration, limit: u32) -> (u32, Vec<(Entity, Vec2)>) {
        let mut held_back = Vec::new();
        let mut frames = 0;
        // Updates since time last passed: a plan that never ends lets none pass.
        let mut waiting = 0_u32;
        while frames < limit && app.world().resource::<Arrivals>().announced == 0 {
            if step_by(app, frame) {
                frames += 1;
                waiting = 0;
            } else {
                waiting += 1;
                assert!(waiting <= MAX_UPDATES, "is a path plan stuck?");
            }
            let mut messages = app.world_mut().resource_mut::<Messages<Arrived>>();
            let ended: Vec<Entity> = messages
                .drain()
                .filter_map(|message| message.held_back.then_some(message.unit))
                .collect();
            for unit in ended {
                let transform = app.world().get::<Transform>(unit).expect("a unit");
                held_back.push((unit, transform.translation.xz()));
            }
        }
        (frames, held_back)
    }

    /// A line for each unit still under way, and how many of them are in each
    /// state. "On field" is `gt_path` knowing a way: along its field, back onto
    /// it, or straight to a slot in sight. "Lost" is knowing none.
    fn under_way(app: &mut App) -> (Vec<String>, BTreeMap<&'static str, u32>) {
        let world = app.world_mut();
        let mut query = world.query::<(
            Entity,
            &UnitKind,
            &Transform,
            &NavOrder,
            &NavDirection,
            &Separation,
        )>();
        let grid = world.resource::<NavGrid>();
        let mut lines = Vec::new();
        let mut counts = BTreeMap::new();
        for (unit, kind, transform, order, direction, push) in query.iter(world) {
            let at = transform.translation.xz();
            let (radius, slot) = (kind.radius(), order.slot());
            let off = slot.map(|slot| at.distance(slot));
            let in_blocked = grid.cost_at(at.to_array()) == BLOCKED;
            let closed = !grid.passable(at.to_array(), radius);
            let low = Vec2::from_array(grid.low());
            let off_map = at.cmplt(low).any() || at.cmpge(low + grid.size()).any();
            let steering = match (order.field(), slot) {
                _ if off_map => "off map",
                (Some(field), Some(slot)) => {
                    match field.direction(grid, at.to_array(), slot.to_array(), radius) {
                        Steer::Direction(_) => "on field",
                        Steer::Lost => "lost",
                    }
                }
                _ => "no plan",
            };
            // Where the field leads, and the point the unit heads for now.
            let to_goal = order
                .field()
                .map(|field| at.distance(Vec2::from_array(field.goal())));
            let target = order
                .field()
                .zip(slot)
                .and_then(|(field, slot)| field.target(grid, at.to_array(), slot.to_array()));
            for (state, holds) in [
                ("in a BLOCKED cell", in_blocked),
                ("in a cell closed to its class", closed),
                ("steering on field", steering == "on field"),
                ("steering lost", steering == "lost"),
                ("steering off map", steering == "off map"),
                ("steering with no plan", steering == "no plan"),
                ("pushed", push.0 != Vec2::ZERO),
            ] {
                *counts.entry(state).or_insert(0) += u32::from(holds);
            }
            lines.push(format!(
                "{unit} {kind:?} (radius {radius} m) at {at}, slot {slot:?}, {off:?} m off, \
                 cell BLOCKED: {in_blocked}, closed to its class: {closed}, \
                 steering: {steering}, {to_goal:?} m from the goal, target {target:?}, \
                 direction {}, push {}",
                direction.0, push.0
            ));
        }
        (lines, counts)
    }

    /// Every order of the town walk ends, and none by being held back: the
    /// queue into the street clears. The slots reach past both ends of the
    /// street, so some units must pass the units that have settled in it.
    #[test]
    fn sixty_large_units_ordered_into_the_town_all_end_their_orders() {
        /// 90 s of 50 ms frames; in the walk the last of 57 orders ended at 60 s.
        const FRAMES: u32 = 1800;
        let default = PathPlugin::new([0.0; 2], 64.0).held_back_s;
        let mut app = town_order(default);
        let (frames, held_back) = until_arrived(&mut app, FRAME, FRAMES);
        let (open, _) = under_way(&mut app);
        let seconds = frames as f32 * FRAME.as_secs_f32();
        assert!(
            open.is_empty(),
            "{} orders still open after {seconds} s:\n{}",
            open.len(),
            open.join("\n")
        );
        assert!(
            held_back.is_empty(),
            "{} orders ended held back: {held_back:?}",
            held_back.len()
        );
        let arrivals = app.world().resource::<Arrivals>();
        assert_eq!(
            (arrivals.arrived, arrivals.failed, arrivals.announced),
            (60, 0, 1)
        );
    }

    /// No check: the town walk with the held-back rule off, to show what the
    /// units that do not arrive are doing. Run it with
    /// `cargo test -p rts town_diagnostic -- --ignored --nocapture`.
    #[test]
    #[ignore = "prints a diagnosis: run it by name with --nocapture"]
    fn town_diagnostic() {
        /// The walk's frame, so that the units meet as they do there.
        const WALK_FRAME: Duration = Duration::from_millis(22);
        /// 121 s of them; in the walk the last of 57 orders ended at 60 s.
        const FRAMES: u32 = 5500;
        let mut app = town_order(f32::INFINITY);
        let (frames, _) = until_arrived(&mut app, WALK_FRAME, FRAMES);
        let (open, counts) = under_way(&mut app);
        let arrivals = app.world().resource::<Arrivals>();
        println!(
            "town_diagnostic: after {} s, {} arrived, {} failed, {} still under way",
            frames as f32 * WALK_FRAME.as_secs_f32(),
            arrivals.arrived,
            arrivals.failed,
            open.len()
        );
        for line in &open {
            println!("{line}");
        }
        for (state, count) in counts {
            println!("{count} of {} {state}", open.len());
        }
    }

    #[test]
    fn a_building_dropped_on_units_leaves_none_inside() {
        let mut app = app(flat);
        for row in 0..4 {
            for column in 0..5 {
                let at = Vec3::new(column as f32 * 1.2 - 2.4, 0.0, row as f32 * 1.2 - 1.8);
                app.world_mut().spawn(unit_bundle(UnitKind::Small, at));
            }
        }
        step(&mut app);
        let building = spawn_solid(&mut app, [2.0, 2.0]);
        step(&mut app);
        assert!(move_stats(&app).0 > 0, "no unit was caught");
        for _ in 0..99 {
            step(&mut app);
        }
        assert_clear_of(&mut app, &building, 0.01);
        assert_eq!(move_stats(&app), (0, 0));
    }

    #[test]
    fn units_stand_on_the_ground() {
        fn plane(p: [f32; 2]) -> f32 {
            0.1 * p[0] - 0.05 * p[1] + 3.0
        }
        let mut app = app(plane);
        for (kind, x) in [(UnitKind::Small, -20.0), (UnitKind::Large, 30.0)] {
            app.world_mut()
                .spawn(unit_bundle(kind, Vec3::new(x, 0.0, 10.0)));
        }
        app.update();
        for (_, _, at) in units(&mut app) {
            let ground = app
                .world()
                .resource::<TerrainHeights>()
                .height_at([at.x, at.z]);
            assert!((at.y - ground).abs() < 1e-4, "{at} not on {ground}");
        }
    }

    #[test]
    fn a_unit_moves_at_its_speed_and_slower_on_slow_ground() {
        let mut app = app(flat);
        // Every unit is told to walk along x, after `gt_path` has had its say.
        app.add_systems(
            Update,
            (|mut directions: Query<&mut NavDirection>| {
                for mut direction in &mut directions {
                    direction.0 = Vec2::X;
                }
            })
            .after(PathSystems)
            .before(move_units),
        );
        app.world_mut()
            .resource_mut::<NavGrid>()
            .fill([-64.0, 8.0], [64.0, 12.0], |_| 3);
        let walkers = [
            (UnitKind::Small, 0.0, 0.3),
            (UnitKind::Large, -10.0, 0.4),
            (UnitKind::Small, 10.0, 0.1),
        ]
        .map(|(kind, z, step)| {
            let unit = app
                .world_mut()
                .spawn(unit_bundle(kind, Vec3::new(0.0, 0.0, z)))
                .id();
            (unit, step)
        });
        // The first frame of an app takes no time.
        app.update();
        let x = |app: &App, unit| app.world().get::<Transform>(unit).unwrap().translation.x;
        let before = walkers.map(|(unit, _)| x(&app, unit));
        app.update();
        for ((unit, step), from) in walkers.into_iter().zip(before) {
            let moved = x(&app, unit) - from;
            assert!((moved - step).abs() < 1e-4, "{moved} not {step}");
        }
    }
}
