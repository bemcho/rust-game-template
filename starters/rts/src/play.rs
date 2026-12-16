//! Runs the script's events as their times come, once the game plays.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use gt_camera::OrbitCamera;
use gt_collision::SolidIndex;
use gt_map::{CloseFullMap, OpenFullMap};
use gt_path::{MoveOrder, NavGrid, PathSystems};
use gt_terrain::TerrainHeights;
use gt_vfx::Blast;

use crate::buildings::{
    Building, BuildingLook, blast_from, building_at, placed_building, spawn_building,
};
use crate::cues::CueKind;
use crate::npc::{NpcLook, spawn_herd};
use crate::script::{Act, Event, Who};
use crate::sites::{Site, WANDER_HIGH, WANDER_LOW};
use crate::sound::Cue;
use crate::spawn::wander_targets;
use crate::units::{UnitKind, UnitLook, spawn_units};
use crate::{AppState, BeforePathPlanning};

/// How many units wander to one point.
const WANDER_GROUP: usize = 100;

/// The events still to come.
#[derive(Resource)]
pub(crate) struct Script {
    /// All events, by time.
    events: Vec<Event>,
    /// The first of them that has not happened.
    next: usize,
    /// Gameplay time elapsed; paused frames do not advance it.
    elapsed: Option<Duration>,
}

/// Runs `events` while playing, before paths are planned, so that an order is
/// taken up in the frame it is given. Units spawned in a frame are not yet
/// there for an order of the same frame.
pub(crate) fn add_play(app: &mut App, events: Vec<Event>) {
    app.insert_resource(Script {
        events,
        next: 0,
        elapsed: None,
    })
    .add_systems(
        Update,
        run_script
            .before(PathSystems)
            .in_set(BeforePathPlanning)
            .run_if(in_state(AppState::Playing)),
    );
}

/// Does each event once, in order, when its time has come.
fn run_script(time: Res<Time<Real>>, mut script: ResMut<Script>, mut stage: Stage) {
    // The first delta leads into play and belongs to loading.
    let elapsed = script.elapsed.map_or(Duration::ZERO, |t| t + time.delta());
    script.elapsed = Some(elapsed);
    let playing_for = elapsed.as_secs_f64();
    while let Some(event) = script.events.get(script.next).cloned() {
        if f64::from(event.at_s) > playing_for {
            break;
        }
        stage.act(event.act, script.next);
        script.next += 1;
    }
}

/// What the events act on.
#[derive(SystemParam)]
struct Stage<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: ResMut<'w, Assets<Mesh>>,
    unit_look: Option<Res<'w, UnitLook>>,
    building_look: Option<Res<'w, BuildingLook>>,
    npc_look: Option<Res<'w, NpcLook>>,
    grid: Res<'w, NavGrid>,
    heights: Res<'w, TerrainHeights>,
    solids: Res<'w, SolidIndex>,
    buildings: Query<'w, 's, &'static Transform, With<Building>>,
    units: Query<'w, 's, (Entity, &'static UnitKind)>,
    orders: MessageWriter<'w, MoveOrder>,
    cues: MessageWriter<'w, Cue>,
    blasts: MessageWriter<'w, Blast>,
    cameras: Query<'w, 's, &'static mut OrbitCamera>,
    open_map: Option<ResMut<'w, Messages<OpenFullMap>>>,
    close_map: Option<ResMut<'w, Messages<CloseFullMap>>>,
}

impl Stage<'_, '_> {
    /// Does what the event with this `index` in the script says.
    fn act(&mut self, act: Act, index: usize) {
        match act {
            Act::Spawn { count, at, every } => self.spawn(at, count, every, false),
            Act::Stack { count, at, every } => self.spawn(at, count, every, true),
            Act::Order { to, who } => {
                let units = self.units_of(who);
                self.order(units, to);
            }
            Act::Wander => self.wander(index),
            Act::Herd { count, at } => self.herd(count, at),
            Act::Build { at, size, yaw_deg } => self.build(Site {
                at,
                half: size.map(|side| side / 2.0),
                yaw: yaw_deg.to_radians(),
            }),
            Act::Raze { at } => self.raze(at),
            Act::Look { at, distance } => self.look(at, distance),
            Act::Map { open } => {
                if open {
                    if let Some(messages) = &mut self.open_map {
                        messages.write(OpenFullMap);
                    }
                } else if let Some(messages) = &mut self.close_map {
                    messages.write(CloseFullMap);
                }
            }
        }
    }

    fn spawn(&mut self, at: [f32; 2], count: usize, every: usize, stacked: bool) {
        spawn_units(
            &mut self.commands,
            self.unit_look.as_deref(),
            &self.grid,
            &self.heights.0,
            at,
            count,
            every,
            stacked,
        );
    }

    /// The units an order for `who` names, by `Entity`.
    fn units_of(&self, who: Who) -> Vec<Entity> {
        let mut units: Vec<Entity> = self
            .units
            .iter()
            .filter(|&(_, &kind)| match who {
                Who::All => true,
                Who::Small => kind == UnitKind::Small,
                Who::Large => kind == UnitKind::Large,
            })
            .map(|(unit, _)| unit)
            .collect();
        units.sort_unstable();
        units
    }

    fn order(&mut self, units: Vec<Entity>, to: [f32; 2]) {
        let [x, z] = to;
        info!("Ordered {} units to ({x:.0}, {z:.0})", units.len());
        // The same cues as the mouse's.
        self.cues.write(Cue::flat(if units.is_empty() {
            CueKind::Refused
        } else {
            CueKind::Order
        }));
        self.orders.write(MoveOrder {
            units,
            to: to.into(),
        });
    }

    /// Sends the units off in groups, each to its own point; where to follows
    /// from the event's `index`, so every run is the same.
    fn wander(&mut self, index: usize) {
        let units = self.units_of(Who::All);
        let groups = units.chunks(WANDER_GROUP);
        let seed = 1 + index as u32;
        let targets = wander_targets(groups.len(), seed, WANDER_LOW, WANDER_HIGH);
        for (group, to) in groups.zip(targets) {
            self.order(group.to_vec(), to);
        }
    }

    /// Puts `count` deer on small loops round `at`: the load test's herd.
    fn herd(&mut self, count: usize, at: [f32; 2]) {
        let placed = spawn_herd(
            &mut self.commands,
            self.npc_look.as_deref(),
            &self.grid,
            &self.heights.0,
            count,
            at,
        );
        let [x, z] = at;
        info!("Herd: {placed} of {count} deer at ({x:.0}, {z:.0})");
    }

    fn build(&mut self, site: Site) {
        let building = spawn_building(
            &mut self.commands,
            &mut self.meshes,
            self.building_look.as_deref(),
            &self.heights.0,
            site,
        );
        // What walks by may see it and gather at it, for a while.
        placed_building(&mut self.commands, building, site);
        let [x, z] = site.at;
        info!("Placed a building at ({x:.0}, {z:.0})");
        self.cues.write(Cue::flat(CueKind::Build));
    }

    fn raze(&mut self, at: [f32; 2]) {
        let [x, z] = at;
        match building_at(at.into(), &self.solids, &self.buildings) {
            Some(building) => {
                if let Ok(pose) = self.buildings.get(building) {
                    self.blasts.write(blast_from(pose));
                }
                self.commands.entity(building).despawn();
                info!("Removed a building at ({x:.0}, {z:.0})");
                self.cues.write(Cue::flat(CueKind::Raze));
            }
            None => {
                warn!("No building at ({x:.0}, {z:.0})");
                self.cues.write(Cue::flat(CueKind::Refused));
            }
        }
    }

    /// Only over the ground: the starter keeps the focus at its height.
    fn look(&mut self, at: [f32; 2], distance: f32) {
        for mut camera in &mut self.cameras {
            let orbit = &mut camera.0;
            (orbit.focus[0], orbit.focus[2]) = (at[0], at[1]);
            orbit.distance = distance;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use gt_collision::{CollisionPlugin, Shape, Solid};
    use gt_path::PathPlugin;
    use gt_terrain::{Heightfield, Layout};

    use super::*;
    use crate::RtsPlugin;
    use crate::buildings::BLAST_SIZE;
    use crate::nav::add_nav;
    use crate::script::parse;
    use crate::units::add_units;

    /// A flat map of 512 m in play, running `script`, in frames of 100 ms: the
    /// first update starts the script's clock, and the eleventh is 1 s later.
    pub(crate) fn app(script: &str) -> App {
        let map = Layout {
            size: 512.0,
            ..Layout::default()
        };
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            StatesPlugin,
            CollisionPlugin::new(),
            PathPlugin::new(map.min_corner(), map.size),
        ))
        .insert_state(AppState::Playing)
        .init_resource::<Assets<Mesh>>()
        .insert_resource(TerrainHeights(Heightfield::build(map, &|_| 0.0)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        app.add_message::<Cue>().add_message::<Blast>();
        add_nav(&mut app);
        add_units(&mut app);
        add_play(&mut app, parse(script).expect("a good script"));
        app
    }

    /// Runs `frames` updates and returns the orders sent in them.
    pub(crate) fn run(app: &mut App, frames: usize) -> Vec<(Vec<Entity>, Vec2)> {
        let mut sent = Vec::new();
        for _ in 0..frames {
            app.update();
            let mut orders = app.world_mut().resource_mut::<Messages<MoveOrder>>();
            sent.extend(orders.drain().map(|order| (order.units, order.to)));
        }
        sent
    }

    /// The units and their kinds, by `Entity`.
    fn units(app: &mut App) -> Vec<(Entity, UnitKind)> {
        let world = app.world_mut();
        let mut units: Vec<(Entity, UnitKind)> = world
            .query::<(Entity, &UnitKind)>()
            .iter(world)
            .map(|(unit, &kind)| (unit, kind))
            .collect();
        units.sort_unstable_by_key(|&(unit, _)| unit);
        units
    }

    fn names(units: &[(Entity, UnitKind)]) -> Vec<Entity> {
        units.iter().map(|&(unit, _)| unit).collect()
    }

    #[test]
    fn script_ignores_the_delta_entering_play_and_counts_the_current_step() {
        let scratch = crate::tests::Scratch::new("script-start");
        let mut app = crate::input::tests::app(&scratch);
        app.update();
        add_play(&mut app, parse("0 look 1 0 80; 0.05 look 2 0 80").unwrap());
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        app.update();
        assert_eq!(app.world().resource::<Script>().next, 1);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            16,
        )));
        for _ in 0..3 {
            app.update();
            assert_eq!(app.world().resource::<Script>().next, 1);
        }
        app.update();
        assert_eq!(app.world().resource::<Script>().next, 2);
    }

    #[test]
    fn rts_pause_holds_a_moving_unit_and_script_through_resume() {
        use crate::tests::{Scratch, key, orbit};
        use bevy::input::ButtonState;
        let scratch = Scratch::new("script-pause");
        let mut app = crate::input::tests::app(&scratch);
        let unit = crate::input::tests::unit(&mut app, Vec2::ZERO);
        let x = |app: &App| app.world().get::<Transform>(unit).unwrap().translation.x;
        add_play(&mut app, parse("0 order 40 0; 1 look 12 0 80").unwrap());
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        app.update();
        let start = x(&app);
        run(&mut app, 5);
        let before = x(&app);
        assert!(before > start);
        let focus = orbit(&mut app).focus;
        key(&mut app, KeyCode::Escape, ButtonState::Pressed);
        for frame in 0..15 {
            match frame {
                1 => key(&mut app, KeyCode::Escape, ButtonState::Released),
                14 => key(&mut app, KeyCode::Escape, ButtonState::Pressed),
                _ => {}
            }
            app.update();
            assert_eq!(x(&app), before);
            assert_eq!(orbit(&mut app).focus, focus);
            assert_eq!(app.world().resource::<Script>().next, 1);
        }
        run(&mut app, 4);
        assert!(x(&app) > before);
        assert_eq!(app.world().resource::<Script>().next, 1);
        app.update();
        assert_eq!(orbit(&mut app).focus[0], 12.0);
        assert_eq!(app.world().resource::<Script>().next, 2);
    }

    #[test]
    fn events_fire_once_at_their_time() {
        let mut app = app("0 spawn 10 0 0; 1 order 20 0");
        assert!(run(&mut app, 1).is_empty());
        let spawned = units(&mut app);
        assert_eq!(spawned.len(), 10);
        // Up to 0.9 s.
        assert!(run(&mut app, 9).is_empty());
        let sent = run(&mut app, 2);
        assert_eq!(sent, vec![(names(&spawned), Vec2::new(20.0, 0.0))]);
        assert!(run(&mut app, 10).is_empty());
        assert_eq!(units(&mut app).len(), 10);
    }

    #[test]
    fn an_order_names_only_its_kind() {
        let mut app = app("0 spawn 10 0 0; 1 order 20 0 large; 1 order 30 0 small");
        let sent = run(&mut app, 12);
        let of = |app: &mut App, wanted| {
            let mut units = units(app);
            units.retain(|&(_, kind)| kind == wanted);
            names(&units)
        };
        let large = of(&mut app, UnitKind::Large);
        let small = of(&mut app, UnitKind::Small);
        assert_eq!((large.len(), small.len()), (2, 8));
        assert_eq!(
            sent,
            vec![(large, Vec2::new(20.0, 0.0)), (small, Vec2::new(30.0, 0.0))]
        );
    }

    #[test]
    fn wander_orders_groups_of_100() {
        let mut app = app("0 spawn 250 0 0; 1 wander");
        let sent = run(&mut app, 12);
        let sizes: Vec<usize> = sent.iter().map(|(units, _)| units.len()).collect();
        assert_eq!(sizes, [100, 100, 50]);
        let ordered: Vec<Entity> = sent.iter().flat_map(|(units, _)| units.clone()).collect();
        assert_eq!(ordered, names(&units(&mut app)));
        // The wander is event 1 of the script, so its seed is 2.
        let targets: Vec<[f32; 2]> = sent.iter().map(|(_, to)| to.to_array()).collect();
        assert_eq!(targets, wander_targets(3, 2, WANDER_LOW, WANDER_HIGH));
        for to in targets {
            let inside = (0..2).all(|k| (WANDER_LOW[k]..=WANDER_HIGH[k]).contains(&to[k]));
            assert!(inside, "{to:?}");
        }
    }

    #[test]
    fn a_stack_puts_the_units_on_one_point() {
        let mut app = app("0 stack 10 20 -30");
        run(&mut app, 1);
        let world = app.world_mut();
        let places: Vec<Vec2> = world
            .query_filtered::<&Transform, With<UnitKind>>()
            .iter(world)
            .map(|transform| transform.translation.xz())
            .collect();
        assert_eq!(places, vec![Vec2::new(20.0, -30.0); 10]);
    }

    #[test]
    fn the_herd_puts_deer_on_small_loops() {
        use crate::npc::Cast;
        use crate::npcs::NpcKind;
        use gt_npc::WalkRoute;

        let mut app = app("0 herd 5 0 0");
        run(&mut app, 1);
        let world = app.world_mut();
        let mut walkers = world.query::<(&Cast, &WalkRoute, &Transform)>();
        let deer: Vec<(Vec<[f32; 2]>, [f32; 2])> = walkers
            .iter(world)
            .filter(|(cast, ..)| cast.0 == NpcKind::Deer)
            .map(|(_, walk, transform)| {
                (
                    walk.route().points().to_vec(),
                    transform.translation.xz().to_array(),
                )
            })
            .collect();
        assert_eq!(deer.len(), 5);
        for (points, at) in deer {
            assert_eq!(points.len(), 4, "{points:?}");
            let mut length = 0.0;
            for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
                length += (b[0] - a[0]).hypot(b[1] - a[1]);
            }
            assert!((length - 24.0).abs() < 1e-4, "{length} m round");
            assert_eq!(at, points[0], "not at its loop's first point");
        }
    }

    fn buildings(app: &mut App) -> Vec<(Shape, Transform)> {
        let world = app.world_mut();
        world
            .query_filtered::<(&Solid, &Transform), With<Building>>()
            .iter(world)
            .map(|(solid, &transform)| (solid.0, transform))
            .collect()
    }

    #[test]
    fn build_and_raze_by_script() {
        let mut app = app("0 build 10 10 8 4 30; 0.5 raze -40 -40; 1 raze 10 10");
        run(&mut app, 1);
        let built = buildings(&mut app);
        assert_eq!(built.len(), 1);
        let (shape, transform) = built[0];
        assert!(matches!(shape, Shape::Rect { half: [4.0, 2.0] }));
        assert_eq!(transform.translation.xz(), Vec2::new(10.0, 10.0));
        let turned = Quat::from_rotation_y(30_f32.to_radians());
        assert!(transform.rotation.abs_diff_eq(turned, 1e-5));
        // Past the raze of empty ground, which removes nothing.
        run(&mut app, 6);
        assert_eq!(buildings(&mut app).len(), 1);
        run(&mut app, 6);
        assert!(buildings(&mut app).is_empty());
    }

    #[test]
    fn a_scripted_raze_sets_off_a_blast_at_the_building() {
        let mut app = app("0 build 10 10 8 4 30; 0.5 raze -40 -40; 1 raze 10 10");
        let mut blasts = Vec::new();
        for _ in 0..14 {
            app.update();
            let mut sent = app.world_mut().resource_mut::<Messages<Blast>>();
            blasts.extend(sent.drain());
        }
        // The raze of empty ground sets off none; the building's takes it.
        assert!(buildings(&mut app).is_empty());
        assert_eq!(blasts.len(), 1, "{blasts:?}");
        let Blast { at, size } = blasts[0];
        let want = Vec3::new(10.0, 0.45 * BLAST_SIZE, 10.0);
        assert!(at.abs_diff_eq(want, 1e-3), "{at} for {want}");
        assert_eq!(size, BLAST_SIZE);
    }

    #[test]
    fn look_moves_the_orbit() {
        let mut app = app("0 look 100 -50 300");
        let camera = app.world_mut().spawn(OrbitCamera::default()).id();
        run(&mut app, 1);
        let orbit = app.world().get::<OrbitCamera>(camera).unwrap().0;
        assert_eq!(orbit.focus, [100.0, 0.0, -50.0]);
        assert_eq!(orbit.distance, 300.0);
    }

    #[test]
    #[should_panic(expected = "bad --script")]
    fn a_bad_script_stops_the_app_at_build() {
        let args = ["rts", "--script", "1 fly 0 0"].map(String::from);
        App::new().add_plugins(RtsPlugin::from_args(args));
    }
}
