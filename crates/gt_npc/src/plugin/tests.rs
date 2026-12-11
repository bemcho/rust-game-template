use std::time::Duration;

use bevy::time::TimeUpdateStrategy;

use super::*;
use crate::{Ends, FollowEnd, Reaction, ReactionEnd, Route, RouteEnd, WhenBlocked};

const SQUARE: [[f32; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
/// Two legs, 10 m and 30 m.
const BENT: [[f32; 2]; 3] = [[0.0, 0.0], [10.0, 0.0], [10.0, 30.0]];

/// The time one frame of a test passes, 50 ms.
const FRAME: Duration = Duration::from_millis(50);

/// A rectangle on the ground the test motor lets nobody step into.
#[derive(Component)]
struct Wall {
    low: Vec2,
    high: Vec2,
}

/// Keeps [`NpcSystems`] from running while set.
#[derive(Resource, Default)]
struct Held(bool);

/// The game's side: moves each NPC the way it wants to go.
fn motor(time: Res<Time>, walls: Query<&Wall>, mut movers: Query<(&NpcMove, &mut Transform)>) {
    for (wanted, mut transform) in &mut movers {
        let to = transform.translation.xz() + wanted.velocity * time.delta_secs();
        let into_a_wall = walls
            .iter()
            .any(|wall| to.cmpge(wall.low).all() && to.cmple(wall.high).all());
        if !into_a_wall {
            transform.translation.x = to.x;
            transform.translation.z = to.y;
        }
    }
}

/// Pushes overlapping bodies apart, each by half the overlap.
fn separate(mut bodies: Query<(&Body, &mut Transform)>) {
    let mut pairs = bodies.iter_combinations_mut();
    while let Some([(a, mut a_at), (b, mut b_at)]) = pairs.fetch_next() {
        let offset = (b_at.translation - a_at.translation).xz();
        let overlap = a.radius + b.radius - offset.length();
        if overlap > 0.0 {
            let push = offset.normalize_or(Vec2::X) * overlap * 0.5;
            a_at.translation -= Vec3::new(push.x, 0.0, push.y);
            b_at.translation += Vec3::new(push.x, 0.0, push.y);
        }
    }
}

/// An app stepped in frames of 50 ms, and every route, follow and reaction
/// message it wrote.
pub(super) struct Run {
    pub app: App,
    pub reached: Vec<(Entity, usize)>,
    pub ended: Vec<(Entity, RouteEnd)>,
    pub blocked: Vec<(Entity, usize, WhenBlocked)>,
    pub followed: Vec<(Entity, FollowEnd)>,
    pub noticed: Vec<(Entity, Entity)>,
    pub reactions: Vec<(Entity, Entity, ReactionEnd)>,
}

impl Run {
    pub fn new() -> Run {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin, NpcPlugin::new()))
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .init_resource::<Held>()
            .configure_sets(Update, NpcSystems.run_if(|held: Res<Held>| !held.0))
            .add_systems(Update, motor.after(NpcSystems));
        // The first update passes no time.
        app.update();
        Run {
            app,
            reached: Vec::new(),
            ended: Vec::new(),
            blocked: Vec::new(),
            followed: Vec::new(),
            noticed: Vec::new(),
            reactions: Vec::new(),
        }
    }

    pub fn frame(&mut self) {
        self.app.update();
        let world = self.app.world_mut();
        let mut reached = world.resource_mut::<Messages<PointReached>>();
        self.reached
            .extend(reached.drain().map(|m| (m.npc, m.index)));
        let mut ended = world.resource_mut::<Messages<RouteEnded>>();
        self.ended.extend(ended.drain().map(|m| (m.npc, m.end)));
        let mut blocked = world.resource_mut::<Messages<RouteBlocked>>();
        self.blocked
            .extend(blocked.drain().map(|m| (m.npc, m.index, m.then)));
        let mut followed = world.resource_mut::<Messages<FollowEnded>>();
        self.followed
            .extend(followed.drain().map(|m| (m.npc, m.end)));
        let mut noticed = world.resource_mut::<Messages<Noticed>>();
        self.noticed
            .extend(noticed.drain().map(|m| (m.npc, m.what)));
        let mut reactions = world.resource_mut::<Messages<ReactionEnded>>();
        self.reactions
            .extend(reactions.drain().map(|m| (m.npc, m.what, m.end)));
    }

    /// A wall around everything: the test motor refuses every step.
    pub fn wall_in(&mut self) {
        self.app.world_mut().spawn(Wall {
            low: Vec2::splat(-1000.0),
            high: Vec2::splat(1000.0),
        });
    }

    pub fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.frame();
        }
    }

    /// Holds [`NpcSystems`], or lets it run: virtual time goes on either
    /// way.
    pub fn hold(&mut self, held: bool) {
        self.app.world_mut().resource_mut::<Held>().0 = held;
    }

    /// One frame that passes `millis` milliseconds, then the usual 50 ms
    /// frames again.
    pub fn long_frame(&mut self, millis: u64) {
        let long = TimeUpdateStrategy::ManualDuration(Duration::from_millis(millis));
        self.app.world_mut().insert_resource(long);
        self.frame();
        self.app
            .world_mut()
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
    }

    /// An NPC of radius 0.5 m at `at`, walking `route`.
    pub fn walker(&mut self, npc: Npc, at: Vec2, route: Route) -> Entity {
        let walk = (npc, body(0.5), place(at), WalkRoute::new(route));
        self.app.world_mut().spawn(walk).id()
    }

    /// A [`walker`] of radius 0.5 m at `at`, on `walk`.
    fn on(&mut self, walk: WalkRoute, at: Vec2) -> Entity {
        let walk = (walker(), body(0.5), place(at), walk);
        self.app.world_mut().spawn(walk).id()
    }

    /// Steps until a blocked walk goes on, at most `limit` frames.
    fn frames_to_a_block(&mut self, limit: u32) {
        for _ in 0..limit {
            self.frame();
            if !self.blocked.is_empty() {
                return;
            }
        }
        panic!("no walk was blocked in {limit} frames");
    }

    /// A body that is not an NPC.
    pub fn parked(&mut self, at: Vec2, radius: f32) -> Entity {
        self.app.world_mut().spawn((body(radius), place(at))).id()
    }

    /// A body of `radius` at `at` that its `tags` say what it is.
    pub fn tagged(&mut self, at: Vec2, radius: f32, tags: u32) -> Entity {
        self.app
            .world_mut()
            .spawn((Body { radius, tags }, place(at)))
            .id()
    }

    /// A body that is not an NPC, `y` metres above the ground plane.
    pub fn parked_at_height(&mut self, at: Vec2, y: f32, radius: f32) -> Entity {
        let transform = Transform::from_xyz(at.x, y, at.y);
        let placed = (transform, GlobalTransform::from(transform));
        self.app.world_mut().spawn((body(radius), placed)).id()
    }

    /// An NPC of radius 0.5 m at `at` that reacts as `reacts` says.
    pub fn reacter(&mut self, npc: Npc, at: Vec2, reacts: Reacts) -> Entity {
        self.app
            .world_mut()
            .spawn((npc, body(0.5), place(at), reacts))
            .id()
    }

    /// What `npc` noticed, in order.
    pub fn noticed_by(&self, npc: Entity) -> Vec<Entity> {
        self.noticed
            .iter()
            .filter(|(reactor, _)| *reactor == npc)
            .map(|&(_, what)| what)
            .collect()
    }

    /// How `npc`'s reactions ended, in order, and at what.
    pub fn reactions_of(&self, npc: Entity) -> Vec<(Entity, ReactionEnd)> {
        self.reactions
            .iter()
            .filter(|(reactor, ..)| *reactor == npc)
            .map(|&(_, what, end)| (what, end))
            .collect()
    }

    /// Reactions under way, as the crate counted them.
    pub fn reacting(&self) -> u32 {
        self.app.world().resource::<NpcStats>().reacting
    }

    pub fn get<T: Component>(&self, entity: Entity) -> &T {
        self.app.world().get::<T>(entity).unwrap()
    }

    pub fn change<T: Component<Mutability = bevy::ecs::component::Mutable>>(
        &mut self,
        entity: Entity,
        change: impl FnOnce(&mut T),
    ) {
        change(&mut self.app.world_mut().get_mut::<T>(entity).unwrap());
    }

    pub fn state(&self, entity: Entity) -> NpcState {
        *self.get::<NpcState>(entity)
    }

    pub fn velocity(&self, entity: Entity) -> Vec2 {
        self.get::<NpcMove>(entity).velocity
    }

    pub fn at(&self, entity: Entity) -> Vec2 {
        self.get::<Transform>(entity).translation.xz()
    }

    fn walking_a_route(&self, entity: Entity) -> bool {
        self.app.world().get::<WalkRoute>(entity).is_some()
    }

    fn npcs(&self) -> u32 {
        self.app.world().resource::<NpcStats>().npcs
    }

    /// The state after each of `count` frames, as runs: (state, frames).
    fn state_runs(&mut self, entity: Entity, count: u32) -> Vec<(NpcState, u32)> {
        let mut runs: Vec<(NpcState, u32)> = Vec::new();
        for _ in 0..count {
            self.frame();
            let state = self.state(entity);
            match runs.last_mut() {
                Some((last, frames)) if *last == state => *frames += 1,
                _ => runs.push((state, 1)),
            }
        }
        runs
    }

    /// Each unbroken run of `Resting` frames of the only walker, in `count`
    /// frames: (the point reached last when it began, frames).
    fn rests(&mut self, npc: Entity, count: u32) -> Vec<(usize, u32)> {
        let mut rests: Vec<(usize, u32)> = Vec::new();
        let mut resting = false;
        for _ in 0..count {
            self.frame();
            let was_resting = resting;
            resting = self.state(npc) == NpcState::Resting;
            if !resting {
                continue;
            }
            match rests.last_mut() {
                Some((_, frames)) if was_resting => *frames += 1,
                _ => rests.push((self.reached.last().expect("a point").1, 1)),
            }
        }
        rests
    }

    /// Steps until a route ends, at most `limit` frames: the frames it took.
    fn frames_to_an_end(&mut self, limit: u32) -> u32 {
        let before = self.ended.len();
        for frame in 1..=limit {
            self.frame();
            if self.ended.len() > before {
                return frame;
            }
        }
        panic!("no route ended in {limit} frames");
    }
}

pub(super) fn body(radius: f32) -> Body {
    Body { radius, tags: 0 }
}

/// Both transforms, so the first frame already sees the entity where it is.
pub(super) fn place(at: Vec2) -> (Transform, GlobalTransform) {
    let transform = Transform::from_xyz(at.x, 0.0, at.y);
    (transform, GlobalTransform::from(transform))
}

fn route(points: &[[f32; 2]], ends: Ends) -> Route {
    Route::new(points.to_vec(), ends).unwrap()
}

/// A walk to the spot `x` metres along x.
pub(super) fn to_x(x: f32) -> Route {
    route(&[[x, 0.0]], Ends::Stop)
}

/// Walks at 2 m/s, so 0.1 m a frame.
pub(super) fn walker() -> Npc {
    Npc::new(2.0, 4.0)
}

/// The velocity of a [`walker`] heading along +x.
fn assert_full_pace_along_x(velocity: Vec2) {
    assert!(
        velocity.abs_diff_eq(Vec2::new(2.0, 0.0), 1e-4),
        "{velocity}"
    );
}

#[test]
fn a_walker_reaches_each_point_in_order() {
    let mut run = Run::new();
    let line = route(&[[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]], Ends::Stop);
    let npc = run.walker(walker(), Vec2::ZERO, line);

    run.frames(2);
    assert_eq!(run.state(npc), NpcState::Walking);
    assert_full_pace_along_x(run.velocity(npc));
    assert_eq!(run.get::<NpcMove>(npc).toward, Some(Vec2::new(10.0, 0.0)));
    assert_eq!(run.get::<WalkRoute>(npc).next_point(), 1);
    run.frames(300);

    assert_eq!(run.reached, [(npc, 0), (npc, 1), (npc, 2)]);
    assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
    assert!(!run.walking_a_route(npc));
    assert_eq!(run.state(npc), NpcState::Idle);
    assert_eq!(run.velocity(npc), Vec2::ZERO);
    assert_eq!(run.get::<NpcMove>(npc).toward, None);
}

#[test]
fn a_loop_walker_keeps_walking() {
    let mut run = Run::new();
    let npc = run.walker(walker(), Vec2::ZERO, route(&SQUARE, Ends::Loop));

    run.frames(1200);

    assert!(run.reached.len() >= 8, "{:?}", run.reached);
    for (i, &reached) in run.reached.iter().enumerate() {
        assert_eq!(reached, (npc, i % 4));
    }
    assert_eq!(run.ended, []);
}

#[test]
fn back_and_forth_rests_at_the_ends() {
    let mut run = Run::new();
    let beat = route(&[[0.0, 0.0], [10.0, 0.0]], Ends::BackAndForth);
    let npc = run.walker(walker(), Vec2::ZERO, beat.resting(3.0).unwrap());

    let runs = run.state_runs(npc, 600);

    // The last run is cut off by the end of the test.
    let whole = &runs[..runs.len() - 1];
    assert!(whole.len() >= 6, "{runs:?}");
    for (i, &(state, frames)) in whole.iter().enumerate() {
        if i % 2 == 0 {
            assert_eq!(state, NpcState::Resting, "{runs:?}");
            // 3 s are 60 frames, the frame that reached the point stands too,
            // and so does the one the rest runs out in.
            assert!((59..=62).contains(&frames), "{runs:?}");
        } else {
            assert_eq!(state, NpcState::Walking, "{runs:?}");
        }
    }
    for (i, &reached) in run.reached.iter().enumerate() {
        assert_eq!(reached, (npc, i % 2));
    }
    assert_eq!(run.ended, []);
}

#[test]
fn a_loop_rests_at_the_points_given() {
    let mut run = Run::new();
    let round = route(&SQUARE, Ends::Loop).with_rest_at(2, 1.0).unwrap();
    let npc = run.walker(walker(), Vec2::ZERO, round);

    // Once round and a little more: point 2 is reached once.
    let rests = run.rests(npc, 500);

    let reached: Vec<usize> = run.reached.iter().map(|&(_, index)| index).collect();
    assert!(reached.starts_with(&[0, 1, 2, 3, 0]), "{reached:?}");
    // 1 s are 20 frames, and the frame that reached the point stands too.
    assert!(matches!(rests[..], [(2, 20..=22)]), "{rests:?}");
}

#[test]
fn back_and_forth_rests_differ_by_end() {
    let mut run = Run::new();
    let beat = route(&[[0.0, 0.0], [6.0, 0.0]], Ends::BackAndForth)
        .with_rest_at(0, 1.0)
        .and_then(|beat| beat.with_rest_at(1, 2.0))
        .unwrap();
    let npc = run.walker(walker(), Vec2::ZERO, beat);

    // The rest at the start, the way out and the rest at the far end.
    let rests = run.rests(npc, 150);

    let [(0, first), (1, second)] = rests[..] else {
        panic!("{rests:?}");
    };
    assert!(second.abs_diff(2 * first) <= 1, "{rests:?}");
}

#[test]
fn a_stop_routes_last_rest_is_never_stood() {
    let mut run = Run::new();
    let once = route(&BENT, Ends::Stop)
        .with_rest_at(1, 1.0)
        .and_then(|once| once.with_rest_at(2, 1.0))
        .unwrap();
    let npc = run.walker(walker(), Vec2::ZERO, once);

    let rests = run.rests(npc, 500);

    assert!(matches!(rests[..], [(1, _)]), "{rests:?}");
    assert_eq!(run.reached, [(npc, 0), (npc, 1), (npc, 2)]);
    assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
    assert_eq!(run.state(npc), NpcState::Idle);
}

#[test]
fn arrival_sets_how_near_a_point_counts() {
    // Where a walker of radius 0.17 m is when its walk to x = 10 is over.
    let finished_at = |arrival: Option<f32>| {
        let mut run = Run::new();
        let npc = Npc {
            arrival,
            ..walker()
        };
        let walk = (
            npc,
            body(0.17),
            place(Vec2::ZERO),
            WalkRoute::new(to_x(10.0)),
        );
        let npc = run.app.world_mut().spawn(walk).id();
        run.frames_to_an_end(200);
        assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
        run.at(npc).distance(Vec2::new(10.0, 0.0))
    };

    // The radius or 0.5 m, and steps of 0.1 m.
    let short = finished_at(None);
    assert!((0.39..=0.51).contains(&short), "{short}");
    let near = finished_at(Some(0.005));
    assert!(near <= 0.005, "{near}");
}

#[test]
fn a_bad_arrival_is_refused() {
    let mut run = Run::new();
    let (_, transform) = place(Vec2::ZERO);
    for (i, arrival) in [0.0, -1.0, f32::NAN, f32::INFINITY].into_iter().enumerate() {
        let bad = Npc {
            arrival: Some(arrival),
            ..walker()
        };
        assert_eq!(
            usable(&bad, Some(&body(0.5)), Some(&transform)),
            Err("Npc.arrival")
        );
        let z = 10.0 * i as f32;
        let to = route(&[[20.0, z]], Ends::Stop);
        let npc = run.walker(bad, Vec2::new(0.0, z), to);

        run.frames(2);

        assert_eq!(run.state(npc), NpcState::Idle, "{arrival}");
        assert_eq!(run.velocity(npc), Vec2::ZERO, "{arrival}");
        assert!(run.app.world().get::<Warned>(npc).is_some(), "{arrival}");
    }
    assert_eq!(run.ended, []);
}

#[test]
fn a_body_parked_ahead_ends_the_route_blocked() {
    let mut run = Run::new();
    let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
    // Both radii and the 1.2 m gap reach it from x = 7.85 on.
    run.parked(Vec2::new(10.05, 0.0), 0.5);

    let mut waited = 0;
    for _ in 0..400 {
        let in_the_corridor = 10.05 - run.at(npc).x <= 2.2;
        run.frame();
        if !run.ended.is_empty() {
            break;
        }
        let expected = if in_the_corridor {
            waited += 1;
            assert_eq!(run.velocity(npc), Vec2::ZERO);
            assert_eq!(run.get::<NpcMove>(npc).toward, Some(Vec2::new(20.0, 0.0)));
            NpcState::Waiting
        } else {
            NpcState::Walking
        };
        assert_eq!(run.state(npc), expected, "at {}", run.at(npc));
    }
    // The frame that ends it waited too: 10 s are 200 frames.
    let waited = waited + 1;
    run.frames(200);

    assert!((199..=201).contains(&waited), "{waited}");
    assert_eq!(run.ended, [(npc, RouteEnd::Blocked)]);
    assert!(!run.walking_a_route(npc));
    assert_eq!(run.state(npc), NpcState::Idle);
}

#[test]
fn wait_on_keeps_waiting_and_walks_on_once_clear() {
    let mut run = Run::new();
    let walk = WalkRoute::new(to_x(20.0)).when_blocked(WhenBlocked::WaitOn);
    assert_eq!(walk.blocked(), WhenBlocked::WaitOn);
    let npc = run.on(walk, Vec2::ZERO);
    let parked = run.parked(Vec2::new(5.0, 0.0), 0.5);

    // 25 s: it waits from the second on, and 10 s run out twice.
    run.frames(500);

    assert_eq!(run.ended, []);
    assert!(run.walking_a_route(npc));
    assert_eq!(run.state(npc), NpcState::Waiting);
    assert_eq!(run.blocked, [(npc, 0, WhenBlocked::WaitOn); 2]);

    run.app.world_mut().despawn(parked);
    run.frames_to_an_end(400);
    assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
    let short = run.at(npc).distance(Vec2::new(20.0, 0.0));
    assert!(short <= 0.5 + 1e-3, "{short}");
}

#[test]
fn turn_back_heads_for_the_point_it_left_and_walks_on() {
    let mut run = Run::new();
    let street = route(&[[-10.0, 0.0], [10.0, 0.0]], Ends::BackAndForth);
    let (walk, spot) = WalkRoute::part_way(street, 0.25);
    let npc = run.on(
        walk.when_blocked(WhenBlocked::TurnBack),
        Vec2::from_array(spot),
    );
    run.parked(Vec2::ZERO, 0.5);

    run.frames_to_a_block(300);

    assert_eq!(run.blocked, [(npc, 1, WhenBlocked::TurnBack)]);
    assert_eq!(run.get::<WalkRoute>(npc).next_point(), 0);
    assert_eq!(run.velocity(npc), Vec2::ZERO);
    assert_eq!(run.reached, []);
    run.frames(100);
    assert_eq!(run.reached, [(npc, 0)]);
    assert_eq!(run.ended, []);
}

#[test]
fn turn_back_on_a_loop_walks_the_other_way() {
    let mut run = Run::new();
    let walk = WalkRoute::new(route(&SQUARE, Ends::Loop)).when_blocked(WhenBlocked::TurnBack);
    let npc = run.on(walk, Vec2::ZERO);
    let parked = run.parked(Vec2::new(5.0, 0.0), 0.5);

    run.frames_to_a_block(300);
    assert_eq!(run.blocked, [(npc, 1, WhenBlocked::TurnBack)]);
    run.app.world_mut().despawn(parked);
    for _ in 0..400 {
        run.frame();
        if run.reached.len() == 4 {
            break;
        }
    }

    // Point 0 again, then down the points.
    assert_eq!(run.reached, [0, 0, 3, 2].map(|index| (npc, index)));
    assert_eq!(run.ended, []);
}

#[test]
fn turn_back_on_a_stop_route_finishes_at_its_first_point() {
    let mut run = Run::new();
    // 24 m along: 14 m up the second leg, heading for point 2.
    let (walk, spot) = WalkRoute::part_way(route(&BENT, Ends::Stop), 0.6);
    let npc = run.on(
        walk.when_blocked(WhenBlocked::TurnBack),
        Vec2::from_array(spot),
    );
    run.parked(Vec2::new(10.0, 19.0), 0.5);

    run.frames_to_a_block(300);
    assert_eq!(run.blocked, [(npc, 2, WhenBlocked::TurnBack)]);
    run.frames_to_an_end(400);

    assert_eq!(run.reached, [(npc, 1), (npc, 0)]);
    assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
    let short = run.at(npc).length();
    assert!(short <= 0.5 + 1e-3, "{short}");
}

#[test]
fn turn_back_before_leaving_any_point_waits_on() {
    let mut run = Run::new();
    let walk = WalkRoute::new(to_x(20.0)).when_blocked(WhenBlocked::TurnBack);
    let npc = run.on(walk, Vec2::new(-5.0, 0.0));
    run.parked(Vec2::new(-2.0, 0.0), 0.5);

    run.frames_to_a_block(300);

    assert_eq!(run.blocked, [(npc, 0, WhenBlocked::WaitOn)]);
    assert_eq!(run.get::<WalkRoute>(npc).next_point(), 0);
    assert_eq!(run.state(npc), NpcState::Waiting);
    assert_eq!(run.ended, []);
}

#[test]
fn stuck_still_ends_a_turn_back_walk() {
    let mut run = Run::new();
    let walk = WalkRoute::new(to_x(20.0)).when_blocked(WhenBlocked::TurnBack);
    let npc = run.on(walk, Vec2::ZERO);
    run.wall_in();

    run.frames_to_an_end(400);

    assert_eq!(run.ended, [(npc, RouteEnd::Stuck)]);
    assert_eq!(run.blocked, []);
}

#[test]
fn a_wide_body_off_the_line_is_waited_for() {
    let mut run = Run::new();
    let npc = run.walker(walker(), Vec2::ZERO, to_x(40.0));
    // 15 m ahead and 18 m beside, yet it covers the way.
    run.parked(Vec2::new(15.0, 18.0), 20.0);

    run.frame();

    assert_eq!(run.state(npc), NpcState::Waiting);
}

#[test]
fn a_wall_ends_the_route_stuck() {
    let mut run = Run::new();
    let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
    run.app.world_mut().spawn(Wall {
        low: Vec2::new(5.05, -5.0),
        high: Vec2::new(6.0, 5.0),
    });

    // The frame that first sees it where it stays: its last progress.
    let mut last_progress = 0;
    let mut end = 0;
    for frame in 1..=600 {
        let before = run.at(npc);
        run.frame();
        if !run.ended.is_empty() {
            end = frame;
            break;
        }
        assert_eq!(run.state(npc), NpcState::Walking);
        if run.at(npc) != before {
            last_progress = frame + 1;
        }
    }
    run.frames(200);

    // 15 s are 300 frames.
    assert!((299..=301).contains(&(end - last_progress)), "{end}");
    assert_eq!(run.ended, [(npc, RouteEnd::Stuck)]);
    assert!(!run.walking_a_route(npc));
    assert_eq!(run.velocity(npc), Vec2::ZERO);
}

#[test]
fn two_walkers_head_on_pass() {
    let mut run = Run::new();
    run.app.add_systems(Update, separate.after(motor));
    let a = run.walker(walker(), Vec2::ZERO, to_x(20.0));
    let b = run.walker(walker(), Vec2::new(20.0, 0.0), to_x(0.0));

    let mut aside: f32 = 0.0;
    for _ in 0..600 {
        run.frame();
        aside = aside.max(run.at(a).y.abs()).max(run.at(b).y.abs());
    }

    // One of them stepped round the other.
    assert!(aside > 0.5, "{aside}");
    assert_eq!(run.ended.len(), 2, "{:?}", run.ended);
    for npc in [a, b] {
        assert!(run.ended.contains(&(npc, RouteEnd::Finished)));
    }
}

#[test]
fn a_resting_walker_is_no_oncoming_traffic() {
    let mut run = Run::new();
    // The lower id heads east, toward one that keeps a route heading west but
    // stands on it for five seconds.
    let east = run.walker(walker(), Vec2::new(7.9, 0.0), to_x(20.0));
    let west = route(&[[0.0, 0.0], [20.0, 0.0]], Ends::BackAndForth);
    let resting = run.walker(walker(), Vec2::new(10.0, 0.0), west);
    run.change::<WalkRoute>(resting, |walk| walk.pause(5.0));

    run.frames(2);

    // Its route heads west, but it is resting: it is no walker oncoming, so
    // the other waits rather than stepping round it.
    assert_eq!(run.state(resting), NpcState::Resting);
    assert_eq!(run.state(east), NpcState::Waiting);
    assert_eq!(run.velocity(east), Vec2::ZERO);
}

#[test]
fn pause_holds_a_walker() {
    let mut run = Run::new();
    let npc = run.walker(walker(), Vec2::ZERO, to_x(40.0));
    run.frames(10);
    let held_at = run.at(npc);

    run.change::<WalkRoute>(npc, |walk| walk.pause(2.0));
    let mut resting = 0;
    for _ in 0..60 {
        run.frame();
        if run.state(npc) != NpcState::Resting {
            break;
        }
        resting += 1;
        assert_eq!(run.velocity(npc), Vec2::ZERO);
        assert_eq!(run.get::<NpcMove>(npc).toward, None);
        assert_eq!(run.at(npc), held_at);
    }

    // 2 s are 40 frames.
    assert!((39..=41).contains(&resting), "{resting}");
    assert_eq!(run.state(npc), NpcState::Walking);

    // A pause that would never end is none.
    for endless in [f32::INFINITY, f32::NAN] {
        run.change::<WalkRoute>(npc, |walk| walk.pause(endless));
        run.frame();
        assert_eq!(run.state(npc), NpcState::Walking);
    }
}

#[test]
fn a_frame_that_ends_a_rest_does_not_walk() {
    let mut run = Run::new();
    // 0.2 s without getting nearer the point ends the leg.
    let hurried = Npc {
        stuck_s: 0.2,
        ..walker()
    };
    let npc = run.walker(hurried, Vec2::ZERO, to_x(20.0));
    run.change::<WalkRoute>(npc, |walk| walk.pause(0.24));

    // A 250 ms frame outlasts the 240 ms rest: it stands out the rest, and the
    // leg's fresh clock is charged nothing for the time spent resting.
    run.long_frame(250);
    assert_eq!(run.state(npc), NpcState::Resting);
    assert_eq!(run.velocity(npc), Vec2::ZERO);
    assert_eq!(run.ended, []);

    // From the next frame it walks, and gets nearer the point as it goes.
    run.frames(2);
    assert_eq!(run.state(npc), NpcState::Walking);
    assert_full_pace_along_x(run.velocity(npc));
    assert_eq!(run.ended, []);
}

#[test]
fn part_way_starts_on_the_route() {
    let mut run = Run::new();
    // 15 m along the square's 40 m: halfway up the second leg, 5 m from
    // point 2.
    let (walk, spot) = WalkRoute::part_way(route(&SQUARE, Ends::Loop), 0.375);
    assert_eq!(spot, [10.0, 5.0]);
    assert_eq!(walk.next_point(), 2);
    assert_eq!(walk.route(), &route(&SQUARE, Ends::Loop));

    let at = Vec2::from_array(spot);
    let npc = run
        .app
        .world_mut()
        .spawn((walker(), body(0.5), place(at), walk))
        .id();
    // 5 m at 0.1 m a frame, and the arrival radius is 0.5 m.
    run.frames(60);

    assert_eq!(run.reached, [(npc, 2)]);
}

#[test]
fn a_paused_clock_and_a_held_set_freeze_every_timer() {
    let mut run = Run::new();
    let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
    run.parked(Vec2::new(1.5, 0.0), 0.5);
    run.frames(100);
    assert_eq!(run.state(npc), NpcState::Waiting);

    run.app.world_mut().resource_mut::<Time<Virtual>>().pause();
    run.frames(600);
    assert_eq!(run.ended, []);
    assert_eq!(run.state(npc), NpcState::Waiting);
    run.app
        .world_mut()
        .resource_mut::<Time<Virtual>>()
        .unpause();

    run.app.world_mut().resource_mut::<Held>().0 = true;
    // A held set leaves what the NPC wants as it is: this mark, which the
    // test motor does not move by, stays.
    let mark = Some(Vec2::new(-1.0, -1.0));
    run.change::<NpcMove>(npc, |wanted| wanted.toward = mark);
    run.frames(600);
    assert_eq!(run.ended, []);
    assert_eq!(run.reached, []);
    assert_eq!(run.get::<NpcMove>(npc).toward, mark);
    assert_eq!(run.velocity(npc), Vec2::ZERO);
    run.hold(false);

    // 10 s of waiting are 200 frames, and 100 have counted.
    let more = run.frames_to_an_end(200);
    assert!((99..=101).contains(&more), "{more}");
    assert_eq!(run.ended, [(npc, RouteEnd::Blocked)]);
}

#[test]
fn a_paused_frame_takes_no_point_and_wants_no_velocity() {
    let mut run = Run::new();
    // Both points lie within the arrival tolerance of where it stands: a
    // paused frame that took points would walk the loop for ever.
    let beat = route(&[[0.0, 0.0], [0.2, 0.0]], Ends::Loop);
    let npc = run.walker(walker(), Vec2::ZERO, beat);
    run.frame();
    assert_eq!(run.reached, [(npc, 0)]);

    let next = run.get::<WalkRoute>(npc).next_point();
    run.app.world_mut().resource_mut::<Time<Virtual>>().pause();
    run.frames(5);

    assert_eq!(run.reached, [(npc, 0)], "a point taken while paused");
    assert_eq!(run.ended, []);
    assert_eq!(run.get::<WalkRoute>(npc).next_point(), next);
    assert_eq!(run.state(npc), NpcState::Walking);
    assert_eq!(run.velocity(npc), Vec2::ZERO);
    assert_eq!(run.get::<NpcMove>(npc).toward, Some(Vec2::new(0.2, 0.0)));
}

#[test]
fn bad_npcs_stand_and_warn_once() {
    let mut run = Run::new();
    let bad = [
        Npc::new(f32::NAN, 2.0),
        Npc::new(0.0, 2.0),
        Npc::new(2.0, 1.0),
        Npc::new(2.0, f32::INFINITY),
        Npc {
            wait_s: f32::INFINITY,
            ..walker()
        },
        Npc {
            stuck_s: 0.0,
            ..walker()
        },
        Npc {
            stop_gap: -0.1,
            ..walker()
        },
        Npc {
            stop_gap: f32::NAN,
            ..walker()
        },
    ];
    // Each on a line of its own, well apart from the others.
    let line = |i: usize| {
        let z = 10.0 * i as f32;
        (Vec2::new(0.0, z), route(&[[20.0, z]], Ends::Stop))
    };
    let mut standing: Vec<Entity> = bad
        .into_iter()
        .enumerate()
        .map(|(i, npc)| {
            let (at, route) = line(i);
            run.walker(npc, at, route)
        })
        .collect();
    let (at, to) = line(8);
    let thin = (walker(), body(0.0), place(at), WalkRoute::new(to));
    standing.push(run.app.world_mut().spawn(thin).id());
    let (at, to) = line(9);
    let bodiless = (walker(), place(at), WalkRoute::new(to));
    standing.push(run.app.world_mut().spawn(bodiless).id());
    let (at, to) = line(10);
    let good = run.walker(walker(), at, to);

    run.frames(20);

    for &npc in &standing {
        assert_eq!(run.velocity(npc), Vec2::ZERO, "{npc}");
        assert_eq!(run.state(npc), NpcState::Idle, "{npc}");
        assert!(run.walking_a_route(npc), "{npc}");
    }
    assert_eq!(run.ended, []);
    assert_eq!(run.npcs(), 1);
    assert_full_pace_along_x(run.velocity(good));

    // One that goes bad on its way stops where it is.
    run.change::<Npc>(good, |npc| npc.walk = f32::NAN);
    run.frame();
    assert_eq!(run.velocity(good), Vec2::ZERO);
    assert_eq!(run.state(good), NpcState::Idle);
    assert_eq!(run.npcs(), 0);
}

#[test]
fn a_route_taken_away_leaves_it_standing() {
    let mut run = Run::new();
    let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
    run.frames(5);

    run.app.world_mut().entity_mut(npc).remove::<WalkRoute>();
    run.frame();

    assert_eq!(run.velocity(npc), Vec2::ZERO);
    assert_eq!(run.get::<NpcMove>(npc).toward, None);
    assert_eq!(run.state(npc), NpcState::Idle);
    assert_eq!(run.npcs(), 1);
    assert_eq!(run.ended, []);
}

#[test]
fn removing_an_npc_stands_it_and_ends_its_reaction() {
    let mut run = Run::new();
    let watched = 1;
    let wolf = run.reacter(
        Npc::new(1.5, 7.0),
        Vec2::ZERO,
        Reacts::new(Reaction::chase(watched)),
    );
    let deer = run.tagged(Vec2::new(15.0, 0.0), 0.5, watched);
    run.frames(10);
    assert_eq!(run.state(wolf), NpcState::Chasing(deer));
    assert_eq!(run.reacting(), 1);

    // The `Npc` taken away: nothing is left to steer it, so the crate's own
    // move is zeroed, it stands, and its reaction ends where it stands.
    run.app.world_mut().entity_mut(wolf).remove::<Npc>();
    run.frame();

    assert_eq!(run.reactions_of(wolf), [(deer, ReactionEnd::Gone)]);
    assert_eq!(run.velocity(wolf), Vec2::ZERO);
    assert_eq!(run.get::<NpcMove>(wolf).toward, None);
    assert_eq!(run.state(wolf), NpcState::Idle);
    assert_eq!(run.reacting(), 0);

    // And the test motor, which moves whatever has a move, has nothing to move.
    let at = run.at(wolf);
    run.frames(10);
    assert_eq!(run.at(wolf), at);
}

#[test]
fn an_npc_that_becomes_unusable_restarts_the_routes_clock() {
    let mut run = Run::new();
    // 2 m/s, and 1 s without getting nearer the point ends the leg.
    let hurried = Npc {
        stuck_s: 1.0,
        ..Npc::new(2.0, 7.0)
    };
    // It cannot see the threat: only the notice starts the flight.
    let startles = Reaction {
        notice: 0.0,
        max_s: 30.0,
        ..Reaction::flee(1)
    };
    let walker = run
        .app
        .world_mut()
        .spawn((
            hurried,
            body(0.5),
            place(Vec2::ZERO),
            WalkRoute::new(to_x(20.0)),
            Reacts::new(startles),
        ))
        .id();
    // Half a second on its way, so the leg has a best of its own already.
    run.frames(10);
    assert_eq!(run.reached, []);

    // A threat 20 m to its side, noticed now: it flees away from the point.
    let threat = run.tagged(Vec2::new(0.0, 20.0), 0.5, 1);
    run.app.world_mut().write_message(Notice {
        npc: walker,
        what: threat,
    });
    run.frames(30);
    assert_eq!(run.state(walker), NpcState::Fleeing(threat));

    // Its body taken away mid-flight: the reaction ends `Gone`, and the route
    // takes its clocks back afresh with it.
    run.app.world_mut().entity_mut(walker).remove::<Body>();
    run.frame();
    assert_eq!(run.reactions_of(walker), [(threat, ReactionEnd::Gone)]);
    assert_eq!(run.ended, []);
    run.frames(5);

    // Back on its route with the fresh clock it keeps getting nearer, and the
    // old clock, 19 m from the point, would have ended it `Stuck` on the way.
    run.app.world_mut().entity_mut(walker).insert(body(0.5));
    let back = run.frames_to_an_end(400);
    assert!(back > 100, "{back} frames back");
    assert_eq!(run.ended, [(walker, RouteEnd::Finished)]);
    assert_eq!(run.reached, [(walker, 0)]);
}

#[test]
fn a_warning_is_marked_on_its_entity() {
    let mut run = Run::new();
    // A speed that is not a number: it is warned about and stands.
    let bad = run.walker(Npc::new(f32::NAN, 2.0), Vec2::ZERO, to_x(20.0));
    let good = run.walker(walker(), Vec2::new(0.0, 10.0), to_x(20.0));

    run.frames(2);

    // The record of a warning is the marker on the entity, and it goes when
    // the entity does: nothing is kept for the ones that are gone.
    assert!(run.app.world().get::<Warned>(bad).is_some());
    assert!(run.app.world().get::<Warned>(good).is_none());
    assert_eq!(run.velocity(bad), Vec2::ZERO);
}

#[test]
fn a_bad_npc_names_the_field_that_keeps_it_out() {
    let (_, transform) = place(Vec2::ZERO);
    let good = body(0.5);
    let spot = |npc: Npc, body: Option<&Body>, transform: Option<&GlobalTransform>| {
        usable(&npc, body, transform)
    };

    let bad = [
        (
            Npc {
                walk: f32::NAN,
                ..walker()
            },
            "Npc.walk",
        ),
        (
            Npc {
                walk: 0.0,
                ..walker()
            },
            "Npc.walk",
        ),
        (
            Npc {
                run: f32::INFINITY,
                ..walker()
            },
            "Npc.run",
        ),
        (Npc::new(2.0, 1.0), "Npc.run"),
        (
            Npc {
                stop_gap: -0.1,
                ..walker()
            },
            "Npc.stop_gap",
        ),
        (
            Npc {
                wait_s: f32::INFINITY,
                ..walker()
            },
            "Npc.wait_s",
        ),
        (
            Npc {
                stuck_s: 0.0,
                ..walker()
            },
            "Npc.stuck_s",
        ),
    ];
    for (npc, field) in bad {
        assert_eq!(spot(npc, Some(&good), Some(&transform)), Err(field));
    }
    assert_eq!(spot(walker(), None, Some(&transform)), Err("Body"));
    assert_eq!(spot(walker(), Some(&good), None), Err("GlobalTransform"));
    let thin = body(0.0);
    assert_eq!(
        spot(walker(), Some(&thin), Some(&transform)),
        Err("Body.radius")
    );
    let (_, nowhere) = place(Vec2::new(f32::NAN, f32::NAN));
    assert_eq!(
        spot(walker(), Some(&good), Some(&nowhere)),
        Err("GlobalTransform position")
    );
    assert_eq!(
        spot(walker(), Some(&good), Some(&transform)),
        Ok(Vec2::ZERO)
    );
}

#[test]
fn a_zero_stop_gap_is_valid_and_never_waits() {
    let mut run = Run::new();
    let pushy = Npc {
        stop_gap: 0.0,
        ..walker()
    };
    let npc = run.walker(pushy, Vec2::ZERO, to_x(20.0));
    run.parked(Vec2::new(5.0, 0.0), 0.5);
    run.frame();
    assert_eq!(run.npcs(), 1);

    let runs = run.state_runs(npc, 400);

    assert!(
        runs.iter().all(|&(state, _)| state != NpcState::Waiting),
        "{runs:?}"
    );
    assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
}

/// A walker that sets out for the far end of a line along x, with a body
/// parked on it at x = 10.05: both radii and the 1.2 m gap reach it from
/// x = 7.85 on, which is 79 frames of 0.1 m.
const AT_THE_BODY: u32 = 90;

/// The frames of a walk along x that no body stopped: it never waited.
fn walked_through(run: &mut Run, npc: Entity) {
    let runs = run.state_runs(npc, 400);
    assert!(
        runs.iter().all(|&(state, _)| state != NpcState::Waiting),
        "{runs:?}"
    );
    assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
}

#[test]
fn a_walker_does_not_wait_for_a_body_it_ignores() {
    let mut run = Run::new();
    let blind = Npc {
        ignores: 0b10,
        ..walker()
    };
    let npc = run.walker(blind, Vec2::ZERO, to_x(20.0));
    run.tagged(Vec2::new(10.05, 0.0), 0.5, 0b10);

    walked_through(&mut run, npc);
    assert!(run.blocked.is_empty());
}

#[test]
fn it_still_waits_for_a_body_with_other_tags_or_none() {
    for tags in [0b01, 0] {
        let mut run = Run::new();
        let blind = Npc {
            ignores: 0b10,
            ..walker()
        };
        let npc = run.walker(blind, Vec2::ZERO, to_x(20.0));
        run.tagged(Vec2::new(10.05, 0.0), 0.5, tags);

        run.frames(AT_THE_BODY);
        assert_eq!(run.state(npc), NpcState::Waiting, "tags {tags:#b}");

        // 10 s of waiting end the route.
        run.frames_to_an_end(400);
        assert_eq!(run.ended, [(npc, RouteEnd::Blocked)], "tags {tags:#b}");
    }
}

#[test]
fn two_walkers_that_ignore_each_other_walk_through_each_other() {
    let mut run = Run::new();
    let blind = Npc {
        ignores: 0b1,
        ..walker()
    };
    let tagged = Body {
        radius: 0.5,
        tags: 0b1,
    };
    let from = |run: &mut Run, at: Vec2, to: f32| {
        let walk = (blind.clone(), tagged, place(at), WalkRoute::new(to_x(to)));
        run.app.world_mut().spawn(walk).id()
    };
    let a = from(&mut run, Vec2::ZERO, 20.0);
    let b = from(&mut run, Vec2::new(20.0, 0.0), 0.0);

    for _ in 0..400 {
        run.frame();
        for npc in [a, b] {
            // Neither waits, nor steps round the other.
            assert_ne!(run.state(npc), NpcState::Waiting);
            assert_eq!(run.at(npc).y, 0.0);
        }
    }

    assert_eq!(run.ended.len(), 2, "{:?}", run.ended);
    for npc in [a, b] {
        assert!(run.ended.contains(&(npc, RouteEnd::Finished)));
    }
}

#[test]
fn a_body_above_the_band_is_not_in_the_way() {
    let mut run = Run::new();
    let band = Npc {
        way_height: Some(3.0),
        ..walker()
    };
    let npc = run.walker(band, Vec2::ZERO, to_x(20.0));
    run.parked_at_height(Vec2::new(10.05, 0.0), 20.0, 0.5);

    walked_through(&mut run, npc);
}

#[test]
fn a_body_inside_the_band_is_in_the_way() {
    let mut run = Run::new();
    let band = Npc {
        way_height: Some(3.0),
        ..walker()
    };
    let npc = run.walker(band, Vec2::ZERO, to_x(20.0));
    run.parked_at_height(Vec2::new(10.05, 0.0), 2.9, 0.5);

    run.frames(AT_THE_BODY);

    assert_eq!(run.state(npc), NpcState::Waiting);
}

#[test]
fn a_body_below_the_band_is_not_in_the_way_either() {
    let mut run = Run::new();
    let band = Npc {
        way_height: Some(3.0),
        ..walker()
    };
    let npc = run.walker(band, Vec2::ZERO, to_x(20.0));
    run.parked_at_height(Vec2::new(10.05, 0.0), -20.0, 0.5);

    walked_through(&mut run, npc);
}

#[test]
fn a_body_exactly_the_band_away_is_not_in_the_way() {
    let mut run = Run::new();
    let band = Npc {
        way_height: Some(3.0),
        ..walker()
    };
    let npc = run.walker(band, Vec2::ZERO, to_x(20.0));
    // The band is strict: a body 3 m up is not in it.
    run.parked_at_height(Vec2::new(10.05, 0.0), 3.0, 0.5);

    walked_through(&mut run, npc);
}

#[test]
fn the_band_is_measured_from_the_walker() {
    let mut run = Run::new();
    let band = Npc {
        way_height: Some(3.0),
        ..walker()
    };
    // Both 10 m up: a body at the walker's own height is in its way.
    let transform = Transform::from_xyz(0.0, 10.0, 0.0);
    let placed = (transform, GlobalTransform::from(transform));
    let npc = run
        .app
        .world_mut()
        .spawn((band, body(0.5), placed, WalkRoute::new(to_x(20.0))))
        .id();
    run.parked_at_height(Vec2::new(10.05, 0.0), 10.0, 0.5);

    run.frames(AT_THE_BODY);

    assert_eq!(run.state(npc), NpcState::Waiting);
}

#[test]
fn the_defaults_wait_for_every_body_at_any_height() {
    for (y, tags) in [(20.0, 0), (0.0, 0xFFFF_FFFF)] {
        let mut run = Run::new();
        let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
        let transform = Transform::from_xyz(10.05, y, 0.0);
        let placed = (transform, GlobalTransform::from(transform));
        run.app
            .world_mut()
            .spawn((Body { radius: 0.5, tags }, placed));

        run.frames(AT_THE_BODY);

        assert_eq!(run.state(npc), NpcState::Waiting, "y {y}, tags {tags:#x}");
    }
}

#[test]
fn a_bad_way_height_leaves_the_npc_out_with_one_warning() {
    let mut run = Run::new();
    let bad: Vec<Entity> = [0.0, -1.0, f32::NAN, f32::INFINITY]
        .into_iter()
        .enumerate()
        .map(|(line, way_height)| {
            let npc = Npc {
                way_height: Some(way_height),
                ..walker()
            };
            let (_, transform) = place(Vec2::ZERO);
            assert_eq!(
                usable(&npc, Some(&body(0.5)), Some(&transform)),
                Err("Npc.way_height")
            );
            // Each on a line of its own.
            run.walker(npc, Vec2::new(0.0, 10.0 * line as f32), to_x(20.0))
        })
        .collect();

    run.frames(20);

    for npc in bad {
        assert_eq!(run.velocity(npc), Vec2::ZERO, "{npc}");
        assert_eq!(run.state(npc), NpcState::Idle, "{npc}");
        assert!(run.app.world().get::<Warned>(npc).is_some(), "{npc}");
    }
    assert_eq!(run.npcs(), 0);
}

/// A walker on a route that the game holds from the first frame.
fn held_walker(run: &mut Run, route: Route) -> Entity {
    let mut walk = WalkRoute::new(route);
    walk.hold(true);
    run.on(walk, Vec2::ZERO)
}

#[test]
fn a_held_walk_stands_resting_and_takes_no_point() {
    let mut run = Run::new();
    let npc = held_walker(&mut run, to_x(20.0));

    run.frames(600);

    assert_eq!(run.state(npc), NpcState::Resting);
    assert_eq!(run.velocity(npc), Vec2::ZERO);
    assert_eq!(run.get::<NpcMove>(npc).toward, None);
    assert_eq!(run.at(npc), Vec2::ZERO);
    assert_eq!(run.reached, []);
    assert!(run.get::<WalkRoute>(npc).is_held());
}

#[test]
fn a_held_walk_runs_no_clock() {
    let mut run = Run::new();
    let npc = held_walker(&mut run, to_x(20.0));

    // 60 s, with a wait of 10 s and a stuck of 15 s.
    run.frames(1_200);

    assert_eq!(run.ended, []);
    assert_eq!(run.blocked, []);
    assert!(run.walking_a_route(npc));
}

#[test]
fn releasing_the_hold_walks_on_with_fresh_clocks() {
    let mut run = Run::new();
    let walk = WalkRoute::new(to_x(20.0)).when_blocked(WhenBlocked::WaitOn);
    let npc = run.on(walk, Vec2::ZERO);
    run.parked(Vec2::new(5.0, 0.0), 0.5);
    // It waits for the body 9 s of its 10.
    while run.state(npc) != NpcState::Waiting {
        run.frame();
    }
    run.frames(180);
    assert_eq!(run.blocked, []);

    // Held 14 s: no clock runs.
    run.change::<WalkRoute>(npc, |walk| walk.hold(true));
    run.frames(280);
    assert_eq!(run.state(npc), NpcState::Resting);
    run.change::<WalkRoute>(npc, |walk| walk.hold(false));

    // Another 9 s of waiting is no more than 10 s: the wait began afresh.
    run.frames(180);
    assert_eq!(run.blocked, []);
    assert_eq!(run.state(npc), NpcState::Waiting);
    run.frames(40);
    assert_eq!(run.blocked, [(npc, 0, WhenBlocked::WaitOn)]);
}

#[test]
fn a_rest_runs_out_while_held() {
    let mut run = Run::new();
    let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
    run.change::<WalkRoute>(npc, |walk| {
        walk.pause(1.0);
        walk.hold(true);
    });

    // The pause is spent (20 frames of 50 ms) and it still stands.
    run.frames(30);
    assert_eq!(run.state(npc), NpcState::Resting);
    assert_eq!(run.at(npc), Vec2::ZERO);

    // Released, it walks at once: there is no second rest.
    run.change::<WalkRoute>(npc, |walk| walk.hold(false));
    run.frame();
    assert_eq!(run.state(npc), NpcState::Walking);
    assert_full_pace_along_x(run.velocity(npc));
}

#[test]
fn a_held_walk_is_no_oncoming_traffic() {
    let mut run = Run::new();
    let east = run.walker(walker(), Vec2::new(7.9, 0.0), to_x(20.0));
    let west = route(&[[0.0, 0.0], [20.0, 0.0]], Ends::BackAndForth);
    let held = run.walker(walker(), Vec2::new(10.0, 0.0), west);
    run.change::<WalkRoute>(held, |walk| walk.hold(true));

    run.frames(2);

    // Held, it has no heading, as a resting walker has: the other waits
    // rather than stepping round it.
    assert_eq!(run.state(held), NpcState::Resting);
    assert_eq!(run.state(east), NpcState::Waiting);
    assert_eq!(run.velocity(east), Vec2::ZERO);
}

#[test]
fn turn_back_sends_a_part_way_walk_down_a_back_and_forth_route() {
    let mut run = Run::new();
    // 14 m along: 4 m up the second leg, heading for point 2.
    let (walk, spot) = WalkRoute::part_way(route(&BENT, Ends::BackAndForth), 0.35);
    let npc = run.on(walk, Vec2::from_array(spot));
    assert_eq!(run.get::<WalkRoute>(npc).next_point(), 2);

    run.change::<WalkRoute>(npc, WalkRoute::turn_back);
    assert_eq!(run.get::<WalkRoute>(npc).next_point(), 1);

    for _ in 0..400 {
        run.frame();
        if run.reached.len() == 2 {
            break;
        }
    }

    // Point 1, then down to point 0, where it turns and goes up again.
    assert_eq!(run.reached, [(npc, 1), (npc, 0)]);
    assert_eq!(run.get::<WalkRoute>(npc).next_point(), 1);
    assert_eq!(run.ended, []);
}

#[test]
fn turn_back_walks_a_loop_the_other_way() {
    let mut run = Run::new();
    let walk = WalkRoute::new(route(&SQUARE, Ends::Loop));
    let npc = run.on(walk, Vec2::ZERO);
    // Reaches point 0, and sets out for point 1.
    run.frames(10);
    assert_eq!(run.reached, [(npc, 0)]);
    assert_eq!(run.get::<WalkRoute>(npc).next_point(), 1);

    run.change::<WalkRoute>(npc, WalkRoute::turn_back);
    for _ in 0..400 {
        run.frame();
        if run.reached.len() == 4 {
            break;
        }
    }

    // Point 0 again, then down the points.
    assert_eq!(run.reached, [0, 0, 3, 2].map(|index| (npc, index)));
    assert_eq!(run.ended, []);
}

#[test]
fn turn_back_before_leaving_a_point_does_nothing() {
    let mut walk = WalkRoute::new(to_x(20.0));
    walk.turn_back();
    assert_eq!(walk.next_point(), 0);
    assert_eq!(walk.last_left(), None);

    // The walk still heads for point 0 and finishes there.
    let mut run = Run::new();
    let npc = run.on(walk, Vec2::new(-5.0, 0.0));
    run.change::<WalkRoute>(npc, WalkRoute::turn_back);
    run.frames_to_an_end(400);
    assert_eq!(run.reached, [(npc, 0)]);
    assert_eq!(run.ended, [(npc, RouteEnd::Finished)]);
}

#[test]
fn last_left_names_the_point_it_last_left() {
    // A walk made by `new` has left none; one part way along a route has left
    // the point before the one it heads for; a route of one point has no leg.
    assert_eq!(WalkRoute::new(route(&SQUARE, Ends::Loop)).last_left(), None);
    let (part_way, _) = WalkRoute::part_way(route(&BENT, Ends::Stop), 0.6);
    assert_eq!((part_way.last_left(), part_way.next_point()), (Some(1), 2));
    let (one, _) = WalkRoute::part_way(to_x(5.0), 0.5);
    assert_eq!(one.last_left(), None);

    // Each arrival sets it.
    let mut run = Run::new();
    let walk = WalkRoute::new(route(&SQUARE, Ends::Loop));
    let npc = run.on(walk, Vec2::ZERO);
    assert_eq!(run.get::<WalkRoute>(npc).last_left(), None);
    run.frame();
    assert_eq!(run.get::<WalkRoute>(npc).last_left(), Some(0));
    while run.reached.len() < 2 {
        run.frame();
    }
    assert_eq!(run.get::<WalkRoute>(npc).last_left(), Some(1));

    // A turn back sets it to the point it was heading for.
    run.change::<WalkRoute>(npc, WalkRoute::turn_back);
    let walk = run.get::<WalkRoute>(npc);
    assert_eq!((walk.last_left(), walk.next_point()), (Some(2), 1));
}

/// An NPC of radius 0.5 m at `at` that keeps `gap` metres from `leader`.
fn stands_off(run: &mut Run, leader: Entity, at: Vec2, gap: f32) -> Entity {
    let npc = (
        Npc::new(1.6, 4.0),
        body(0.5),
        place(at),
        StandOff::new(leader, gap),
    );
    run.app.world_mut().spawn(npc).id()
}

/// Moves a leader by `step` on the ground plane, then runs a frame.
fn lead(run: &mut Run, leader: Entity, step: Vec2) {
    run.change::<Transform>(leader, |transform| {
        transform.translation += Vec3::new(step.x, 0.0, step.y);
    });
    run.frame();
}

#[test]
fn a_stand_off_follower_keeps_its_gap_as_the_leader_walks_away_and_back() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::ZERO, 0.5);
    let npc = stands_off(&mut run, leader, Vec2::new(-2.0, 0.0), 2.0);
    let apart = |run: &Run| run.at(leader).distance(run.at(npc));

    // The leader walks 10 m out at 1.5 m/s, and the follower closes in behind.
    for _ in 0..134 {
        lead(&mut run, leader, Vec2::new(0.075, 0.0));
    }
    run.frames(100);
    // It stands within its arrival (0.5 m) of the spot 2 m behind.
    assert_eq!(run.state(npc), NpcState::CaughtUp);
    assert!((apart(&run) - 2.0).abs() <= 0.5, "{}", apart(&run));
    assert!((run.at(npc).x - 8.0).abs() <= 0.5, "{}", run.at(npc));

    // The leader walks 4 m back into it, and it backs off, walking.
    let mut backed_off = false;
    for _ in 0..54 {
        lead(&mut run, leader, Vec2::new(-0.075, 0.0));
        backed_off |= run.state(npc) == NpcState::Following && run.velocity(npc).x < 0.0;
    }
    run.frames(100);
    assert!(backed_off);
    assert_eq!(run.state(npc), NpcState::CaughtUp);
    assert!((apart(&run) - 2.0).abs() <= 0.5, "{}", apart(&run));
    assert!((run.at(npc).x - 4.0).abs() <= 0.5, "{}", run.at(npc));
    assert_eq!(run.followed, []);
}

#[test]
fn a_held_stand_off_stands_resting() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::ZERO, 0.5);
    let npc = stands_off(&mut run, leader, Vec2::new(10.0, 0.0), 2.0);
    run.change::<StandOff>(npc, |stand| stand.hold(true));

    run.frames(20);

    assert!(run.get::<StandOff>(npc).is_held());
    assert_eq!(run.state(npc), NpcState::Resting);
    assert_eq!(run.velocity(npc), Vec2::ZERO);
    assert_eq!(run.get::<NpcMove>(npc).toward, None);
    assert_eq!(run.at(npc), Vec2::new(10.0, 0.0));

    // Released, it closes in.
    run.change::<StandOff>(npc, |stand| stand.hold(false));
    run.frames(2);
    assert_eq!(run.state(npc), NpcState::Following);
    assert!(run.velocity(npc).x < 0.0);
}

#[test]
fn losing_the_leader_ends_it_leader_gone() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::ZERO, 0.5);
    let npc = stands_off(&mut run, leader, Vec2::new(10.0, 0.0), 2.0);
    run.frames(5);
    assert_eq!(run.state(npc), NpcState::Following);
    assert_eq!(run.get::<StandOff>(npc).leader(), leader);

    run.app.world_mut().despawn(leader);
    run.frame();

    assert_eq!(run.followed, [(npc, FollowEnd::LeaderGone)]);
    assert!(run.app.world().get::<StandOff>(npc).is_none());
    assert_eq!(run.state(npc), NpcState::Idle);
    assert_eq!(run.velocity(npc), Vec2::ZERO);
}

#[test]
fn a_stand_off_never_waits_for_a_body() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::ZERO, 0.5);
    let npc = stands_off(&mut run, leader, Vec2::new(10.0, 0.0), 2.0);
    // Right on its way.
    run.parked(Vec2::new(6.0, 0.0), 0.5);

    let runs = run.state_runs(npc, 200);

    assert_eq!(
        runs.iter().map(|&(state, _)| state).collect::<Vec<_>>(),
        [NpcState::Following, NpcState::CaughtUp],
        "{runs:?}"
    );
    assert!((run.at(npc).x - 2.0).abs() <= 0.5, "{}", run.at(npc));
}

#[test]
fn a_route_beats_a_stand_off_with_one_warning() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::new(0.0, 30.0), 0.5);
    let npc = run.walker(walker(), Vec2::ZERO, to_x(20.0));
    run.app
        .world_mut()
        .entity_mut(npc)
        .insert(StandOff::new(leader, 2.0));

    run.frames(3);

    assert_eq!(run.state(npc), NpcState::Walking);
    assert_full_pace_along_x(run.velocity(npc));
    assert!(run.app.world().get::<Warned>(npc).is_some());
}

#[test]
fn a_follow_beats_a_stand_off_with_one_warning() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::new(0.0, 30.0), 0.5);
    let npc = stands_off(&mut run, leader, Vec2::ZERO, 2.0);
    run.app
        .world_mut()
        .entity_mut(npc)
        .insert(Follow::new(leader, 4.0));

    run.frames(3);

    // It heads for the trail's first point, the leader's spot, not for the
    // stand-off's spot 2 m short of it.
    assert_eq!(run.state(npc), NpcState::Following);
    assert_eq!(run.get::<NpcMove>(npc).toward, Some(Vec2::new(0.0, 30.0)));
    assert!(run.app.world().get::<Warned>(npc).is_some());
}

#[test]
fn a_reaction_outranks_a_stand_off() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::ZERO, 0.5);
    let threat = run.tagged(Vec2::new(10.0, 5.0), 0.5, 1);
    let startles = Reaction {
        // It cannot see the threat: only the notice starts the flight.
        notice: 0.0,
        max_s: 3.0,
        ..Reaction::flee(1)
    };
    let npc = stands_off(&mut run, leader, Vec2::new(10.0, 0.0), 2.0);
    run.app
        .world_mut()
        .entity_mut(npc)
        .insert(Reacts::new(startles));
    run.frames(2);
    assert_eq!(run.state(npc), NpcState::Following);

    run.app
        .world_mut()
        .write_message(Notice { npc, what: threat });
    run.frames(2);

    // It runs from the threat, not to the leader.
    assert_eq!(run.state(npc), NpcState::Fleeing(threat));
    assert!(run.velocity(npc).y < 0.0);

    // Then the stand-off goes on.
    run.frames(300);
    assert_eq!(run.reactions_of(npc), [(threat, ReactionEnd::Expired)]);
    assert_eq!(run.state(npc), NpcState::CaughtUp);
    assert!((run.at(npc).distance(run.at(leader)) - 2.0).abs() <= 0.5);
}

#[test]
fn a_bad_gap_leaves_it_out_with_one_warning() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::ZERO, 0.5);
    let bad: Vec<Entity> = [-0.1, f32::NAN, f32::INFINITY]
        .into_iter()
        .enumerate()
        .map(|(line, gap)| {
            let stand = StandOff::new(leader, gap);
            assert_eq!(stand.bad_field(), Some("StandOff.gap"));
            // Each on a line of its own.
            let at = Vec2::new(10.0, 10.0 * (line + 1) as f32);
            let npc = (Npc::new(1.6, 4.0), body(0.5), place(at), stand);
            run.app.world_mut().spawn(npc).id()
        })
        .collect();
    let good = stands_off(&mut run, leader, Vec2::new(10.0, -10.0), 0.0);

    run.frames(20);

    for npc in bad {
        assert_eq!(run.state(npc), NpcState::Idle, "{npc}");
        assert_eq!(run.velocity(npc), Vec2::ZERO, "{npc}");
        assert!(run.app.world().get::<Warned>(npc).is_some(), "{npc}");
        assert!(run.app.world().get::<StandOff>(npc).is_some(), "{npc}");
    }
    assert_eq!(run.state(good), NpcState::Following);
    assert!(run.app.world().get::<Warned>(good).is_none());
}

#[test]
fn it_reads_the_leaders_pose_of_the_last_frame() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::ZERO, 0.5);
    let npc = stands_off(&mut run, leader, Vec2::new(-2.0, 0.0), 2.0);
    run.frames(2);
    assert_eq!(run.state(npc), NpcState::CaughtUp);

    // The leader jumps 10 m east. Its `GlobalTransform` is propagated after the
    // crate's systems, so this frame still sees it where it was.
    run.change::<Transform>(leader, |transform| transform.translation.x = 10.0);
    run.frame();
    assert_eq!(run.state(npc), NpcState::CaughtUp);
    assert_eq!(run.velocity(npc), Vec2::ZERO);

    // The next frame sees it, and sets out for the spot 2 m behind.
    run.frame();
    assert_eq!(run.state(npc), NpcState::Following);
    assert_eq!(run.get::<NpcMove>(npc).toward, Some(Vec2::new(8.0, 0.0)));
    assert!(run.velocity(npc).x > 0.0);
}

#[test]
fn a_paused_frame_moves_nothing() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::ZERO, 0.5);
    let npc = stands_off(&mut run, leader, Vec2::new(10.0, 0.0), 2.0);
    run.frames(2);
    assert_eq!(run.state(npc), NpcState::Following);

    run.app.world_mut().resource_mut::<Time<Virtual>>().pause();
    run.frames(5);

    assert_eq!(run.velocity(npc), Vec2::ZERO);
    assert_eq!(run.followed, []);
}

#[test]
fn a_stand_off_without_an_npc_stands_it() {
    let mut run = Run::new();
    let leader = run.parked(Vec2::ZERO, 0.5);
    let npc = stands_off(&mut run, leader, Vec2::new(10.0, 0.0), 2.0);
    run.frames(5);
    assert_eq!(run.state(npc), NpcState::Following);

    run.app.world_mut().entity_mut(npc).remove::<Npc>();
    run.frame();

    assert_eq!(run.state(npc), NpcState::Idle);
    assert_eq!(run.velocity(npc), Vec2::ZERO);
    // It is still there for a new `Npc` to steer.
    assert!(run.app.world().get::<StandOff>(npc).is_some());
}

#[test]
fn bad_config_panics() {
    let panic_of = |plugin: NpcPlugin| {
        let payload = std::panic::catch_unwind(|| {
            App::new().add_plugins(plugin);
        })
        .expect_err("the config was taken");
        payload.downcast_ref::<String>().unwrap().clone()
    };
    for cell in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let message = panic_of(NpcPlugin {
            cell,
            ..NpcPlugin::new()
        });
        assert!(message.contains("NpcPlugin.cell"), "{message}");
    }
    for sense_every in [-1.0, f32::NAN, f32::INFINITY] {
        let message = panic_of(NpcPlugin {
            sense_every,
            ..NpcPlugin::new()
        });
        assert!(message.contains("NpcPlugin.sense_every"), "{message}");
    }
    let every_frame = NpcPlugin {
        sense_every: 0.0,
        ..NpcPlugin::new()
    };
    assert_eq!(every_frame.validate(), Ok(()));
}

#[test]
fn the_index_holds_every_valid_body() {
    let mut run = Run::new();
    let tagged = (
        Body {
            radius: 0.5,
            tags: 5,
        },
        place(Vec2::new(3.0, 4.0)),
    );
    let tagged = run.app.world_mut().spawn(tagged).id();
    run.parked(Vec2::new(-50.0, 0.0), 2.0);
    run.parked(Vec2::new(0.0, 900.0), 100.0);
    run.parked(Vec2::ZERO, 200.0);
    run.parked(Vec2::new(f32::NAN, 0.0), 1.0);

    run.frame();
    let index = run.app.world().resource::<BodyIndex>();

    assert_eq!(index.near(Vec2::ZERO, 10_000.0).count(), 3);
    let near: Vec<_> = index.near(Vec2::ZERO, 6.0).collect();
    assert_eq!(near, [(tagged, Vec2::new(3.0, 4.0), 0.5, 5)]);
}
