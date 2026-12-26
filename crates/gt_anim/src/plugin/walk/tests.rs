use super::*;
use crate::{FootCycle, Stance, WalkState};
use bevy::ecs::system::SystemState;
use std::f32::consts::{FRAC_PI_4, PI, TAU};

const SPEED: f32 = 0.37;
const CYCLE: f32 = 0.74;
const STRIDE: FootCycle = FootCycle::Stride(Stance {
    start: 0.25,
    end: 0.75,
});
/// From the thigh to the ankle of the straight leg, on average.
const LEG: f32 = 0.777;
/// Each scale of the figure at each frame rate.
const RUNS: [(f32, u32); 4] = [(1.0, 30), (1.0, 144), (3.0, 30), (3.0, 144)];

type Poses = SystemState<(
    TransformHelper<'static, 'static>,
    Query<'static, 'static, &'static Transform>,
)>;

fn joint(world: &mut World, parent: Entity, name: &str, at: [f32; 3]) -> Entity {
    world
        .spawn((
            Name::new(name.to_owned()),
            Transform::from_translation(Vec3::from_array(at)),
            ChildOf(parent),
        ))
        .id()
}

/// The joints of a scanned figure: straight legs whose knees lie a little to the outside.
fn figure(world: &mut World, scale: f32) -> WalkRig {
    let model = world.spawn(Transform::from_scale(Vec3::splat(scale))).id();
    let root = joint(world, model, "Root", [0.0; 3]);
    let hips = joint(world, root, "Hips", [0.0, 0.86652, 0.0]);
    let spine = joint(world, hips, "Spine", [0.0, 0.13224, 0.0]);
    joint(world, spine, "Head", [0.0, 0.47502, 0.0]);
    let limbs = [
        (spine, "Arm.L", [0.17922, 0.39672, 0.0]),
        (spine, "Arm.R", [-0.17922, 0.39672, 0.0]),
        (hips, "Thigh.L", [0.11818, 0.0, -0.01878]),
        (hips, "Thigh.R", [-0.14079, 0.0, -0.0075]),
    ];
    let [_, _, left, right] = limbs.map(|(parent, name, at)| joint(world, parent, name, at));
    for (thigh, side, out) in [(left, "L", 0.02086), (right, "R", -0.02484)] {
        let shin = joint(world, thigh, &format!("Shin.{side}"), [out, -0.38802, 0.0]);
        joint(world, shin, &format!("Foot.{side}"), [0.0, -0.38802, 0.0]);
    }
    let roles = RoleNames::new([
        "Hips",
        "Spine",
        "Chest",
        "Head",
        "Arm.L",
        "Forearm.L",
        "Arm.R",
        "Forearm.R",
        "Thigh.L",
        "Shin.L",
        "Foot.L",
        "Thigh.R",
        "Shin.R",
        "Foot.R",
    ]);
    let mut state: SystemState<(Query<&Children>, Query<&Name>, TransformHelper)> =
        SystemState::new(world);
    let (children, names, helper) = state.get(world).unwrap();
    WalkRig::bind(model, &roles, 0.2 * scale, &children, &names, &helper).unwrap()
}

/// What one frame shows, in the world.
struct Picture {
    hips: Vec3,
    legs: [Chain; 2],
    /// The clip's ankles before the correction.
    clip: [Vec3; 2],
    planted: [bool; 2],
}

/// A figure on a walk clip that swings straight legs from the hips, so that every bend of a
/// knee and every lift of a foot is the rig's.
struct Walker {
    world: World,
    rig: WalkRig,
    poses: Poses,
    walk: WalkState,
    rules: WalkRules,
    dt: f32,
}

impl Walker {
    fn new(scale: f32, hz: u32) -> Self {
        let mut world = World::new();
        let rig = figure(&mut world, scale);
        let poses = SystemState::new(&mut world);
        Self {
            world,
            rig,
            poses,
            walk: WalkState::default(),
            rules: WalkRules {
                units_per_metre: scale,
                cycle_metres: CYCLE,
                ..default()
            },
            dt: 1.0 / hz as f32,
        }
    }

    /// The body goes on at `speed`, in metres a second, and snaps to the ground under it.
    fn advance(
        &mut self,
        cycle: FootCycle,
        speed: f32,
        ground: impl Fn(Vec2) -> Ground,
    ) -> Picture {
        let distance = speed * self.dt * self.rules.units_per_metre;
        let mut model = self.world.get_mut::<Transform>(self.rig.model).unwrap();
        model.translation.z += distance;
        let height = ground(model.translation.xz()).height;
        model.translation.y = height;
        let frame = self
            .walk
            .advance(&self.rules, cycle, [0.0, distance], [0.0, 1.0], self.dt)
            .unwrap();
        self.play_clip(&frame);
        self.correct(&frame, ground)
    }

    /// The body stands where it is and faces `yaw`, on a clip that stands.
    fn face(&mut self, yaw: f32) -> Picture {
        let mut model = self.world.get_mut::<Transform>(self.rig.model).unwrap();
        model.rotation = Quat::from_rotation_y(yaw);
        let forward = [yaw.sin(), yaw.cos()];
        let frame = self
            .walk
            .advance(&self.rules, FootCycle::Planted, [0.0; 2], forward, self.dt)
            .unwrap();
        self.play_clip(&frame);
        self.correct(&frame, level)
    }

    fn play_clip(&mut self, frame: &WalkFrame) {
        let most = (self.rules.cycle_metres / 4.0 / LEG).asin() * frame.weight;
        let angle = (TAU * frame.phase).sin() * most;
        for (leg, angle) in self.rig.legs.into_iter().zip([-angle, angle]) {
            let mut thigh = self.world.get_mut::<Transform>(leg.thigh).unwrap();
            thigh.rotation = Quat::from_rotation_x(angle);
        }
    }

    /// Poses the figure, takes the picture and leaves the clip's pose for the next frame.
    fn correct(&mut self, frame: &WalkFrame, ground: impl Fn(Vec2) -> Ground) -> Picture {
        let clip = self.chains().map(|leg| leg.foot.translation);
        let (helper, locals) = self.poses.get(&self.world).unwrap();
        let pose = self
            .rig
            .pose(&self.rules, frame, &helper, &locals, |at| Some(ground(at)))
            .unwrap();
        let before = pose.map(|(bone, _)| (bone, *locals.get(bone).unwrap()));
        self.write(pose);
        let legs = self.chains();
        let (helper, _) = self.poses.get(&self.world).unwrap();
        let hips = global(&helper, self.rig.hips).unwrap().translation;
        self.write(before);
        Picture {
            hips,
            legs,
            clip,
            planted: self.rig.planted(),
        }
    }

    fn chains(&mut self) -> [Chain; 2] {
        let (helper, _) = self.poses.get(&self.world).unwrap();
        self.rig.legs.map(|leg| Chain::of(leg, &helper).unwrap())
    }

    fn write(&mut self, bones: [(Entity, Transform); 10]) {
        for (bone, local) in bones {
            *self.world.get_mut::<Transform>(bone).unwrap() = local;
        }
    }

    fn metres(&self, length: f32) -> f32 {
        length / self.rules.units_per_metre
    }

    /// The point of the sole under the ankle, which turns with the foot.
    fn sole(&self, side: usize, foot: Transform) -> Vec3 {
        foot.translation - foot.rotation * Vec3::Y * self.rig.legs[side].sole
    }
}

fn level(_: Vec2) -> Ground {
    Ground {
        height: 0.0,
        normal: Vec3::Y,
    }
}

/// Treads of 0.30 m across the way, the first edge at 0.45 m.
fn stairs(rise: f32, scale: f32) -> impl Fn(Vec2) -> Ground {
    move |at| {
        let tread = ((at.y / scale - 0.45) / 0.30).floor().max(-1.0) + 1.0;
        Ground {
            height: tread * rise * scale,
            normal: Vec3::Y,
        }
    }
}

/// The edge of a tread between the feet.
fn split_tread(scale: f32) -> impl Fn(Vec2) -> Ground {
    move |at| Ground {
        height: if at.x < 0.0 { -0.17 * scale } else { 0.0 },
        normal: Vec3::Y,
    }
}

fn slope(gradient: Vec2) -> impl Fn(Vec2) -> Ground {
    move |at| Ground {
        height: gradient.dot(at),
        normal: Vec3::new(-gradient.x, 1.0, -gradient.y).normalize(),
    }
}

fn assert_moves_smoothly(walker: &Walker, last: &Picture, now: &Picture, foot: f32, hips: f32) {
    let speed = |from: Vec3, to: Vec3| walker.metres(from.distance(to)) / walker.dt;
    let moved = speed(last.hips, now.hips);
    assert!(moved < hips, "hips at {moved} m/s");
    for side in [0, 1] {
        let [from, to] = [last, now].map(|picture| picture.legs[side].foot.translation);
        let rose = walker.metres((to.y - from.y).abs()) / walker.dt;
        assert!(rose < foot, "foot {side} at {rose} m/s");
        if last.planted[side] && now.planted[side] {
            assert!(walker.metres(from.distance(to)) < 0.001, "foot {side} slid");
        }
    }
}

#[test]
fn a_swinging_foot_is_over_the_next_tread_before_it_crosses_the_edge() {
    for (scale, hz) in RUNS {
        for rise in [0.17, -0.17] {
            let ground = stairs(rise, scale);
            let mut walker = Walker::new(scale, hz);
            let mut last: Option<Picture> = None;
            let mut crossings = 0;
            for _ in 0..8 * hz {
                let now = walker.advance(STRIDE, SPEED, &ground);
                for side in [0, 1] {
                    let over = |picture: &Picture, height: f32| {
                        let foot = picture.legs[side].foot;
                        walker.metres(walker.sole(side, foot).y - height)
                    };
                    let tread =
                        |picture: &Picture| ground(picture.legs[side].foot.translation.xz()).height;
                    assert!(over(&now, tread(&now)) > -0.01, "foot {side} in a tread");
                    let Some(last) = &last else {
                        continue;
                    };
                    let higher = tread(last).max(tread(&now));
                    if tread(last) != tread(&now) {
                        crossings += 1;
                        assert!(over(last, higher) > 0.01 && over(&now, higher) > 0.01);
                    }
                }
                if let Some(last) = &last {
                    assert_moves_smoothly(&walker, last, &now, 2.6, 1.6);
                }
                last = Some(now);
            }
            assert!(crossings > 10, "{crossings} edges crossed");
        }
    }
}

#[test]
fn a_turned_sole_stands_on_a_slope_and_never_under_it() {
    let gradients = [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y];
    for (scale, hz) in RUNS {
        for gradient in gradients.into_iter().chain([Vec2::splat(0.7)]) {
            let ground = slope(gradient);
            let mut walker = Walker::new(scale, hz);
            let mut stood = 0;
            for _ in 0..4 * hz {
                let now = walker.advance(STRIDE, SPEED, &ground);
                for side in [0, 1] {
                    let foot = now.legs[side].foot;
                    let sole = walker.sole(side, foot);
                    let support = ground(sole.xz());
                    let gap = walker.metres(sole.y - support.height);
                    assert!(gap > -0.005, "foot {side} {gap} m under {gradient}");
                    if now.planted[side] {
                        stood += 1;
                        assert!(gap < 0.005, "foot {side} {gap} m over {gradient}");
                        assert!((foot.rotation * Vec3::Y).dot(support.normal) > 0.999);
                    }
                }
            }
            assert!(stood > 2 * hz);
        }
    }
}

#[test]
fn planted_soles_hold_on_split_treads_and_a_cross_slope() {
    for scale in [1.0, 3.0] {
        hold_still(scale, split_tread(scale));
        hold_still(scale, slope(Vec2::X));
    }
}

/// The body drifts less than a foot may stray, on a clip that stands.
fn hold_still(scale: f32, ground: impl Fn(Vec2) -> Ground) {
    let mut walker = Walker::new(scale, 30);
    let mut anchors = [None; 2];
    for _ in 0..30 {
        let now = walker.advance(FootCycle::Planted, 0.12, &ground);
        for (side, leg) in now.legs.iter().enumerate() {
            let ankle = leg.foot.translation;
            let sole = walker.sole(side, leg.foot);
            assert!(walker.metres((sole.y - ground(sole.xz()).height).abs()) < 0.005);
            assert!(walker.metres(ankle.distance(*anchors[side].get_or_insert(ankle))) < 0.001);
            let angle = flexion(*leg);
            let [min, max] = walker.rules.knee_range;
            assert!(angle >= min - 0.001 && angle <= max + 0.001);
        }
    }
}

#[test]
fn start_and_stop_ease_the_hips_at_both_frame_rates() {
    for (scale, hz) in RUNS {
        let mut walker = Walker::new(scale, hz);
        let mut last: Option<Picture> = None;
        let mut narrow = false;
        let mut lifted = false;
        for tick in 0..3 * hz {
            let speed = if tick < 2 * hz { SPEED } else { 0.0 };
            let now = walker.advance(STRIDE, speed, level);
            if let Some(last) = &last {
                assert_moves_smoothly(&walker, last, &now, 0.6, 0.6);
            }
            let [a, b] = now.legs.map(|leg| leg.foot.translation / scale);
            narrow |= (a.x - b.x - walker.rules.ankle_width).abs() < 0.005;
            lifted |= a.y.max(b.y) > 0.12;
            last = Some(now);
        }
        assert!(narrow && lifted);
    }
}

#[test]
fn starts_and_stops_shorter_than_the_blend_leave_no_foot_behind() {
    for (scale, hz) in RUNS {
        for (walked, period) in [(0.10, 0.20), (0.12, 0.19)] {
            let mut walker = Walker::new(scale, hz);
            let mut last: Option<Picture> = None;
            for tick in 0..10 * hz {
                let seconds = tick as f32 * walker.dt;
                let walks = seconds < 7.0 && seconds % period < walked;
                let speed = if walks { SPEED } else { 0.0 };
                let now = walker.advance(STRIDE, speed, level);
                if let Some(last) = &last {
                    assert_moves_smoothly(&walker, last, &now, 1.2, 1.0);
                }
                last = Some(now);
            }
            let end = last.unwrap();
            assert_eq!(end.planted, [true; 2]);
            for (leg, clip) in end.legs.iter().zip(end.clip) {
                let stray = walker.metres(leg.foot.translation.xz().distance(clip.xz()));
                assert!(stray <= walker.rules.max_stray, "{stray} m from the clip");
            }
        }
    }
}

#[test]
fn the_knees_bend_forward_and_never_flip() {
    for (scale, hz) in RUNS {
        let mut walker = Walker::new(scale, hz);
        let mut last = [None; 2];
        for tick in 0..4 * hz {
            let speed = if tick < hz { 0.0 } else { SPEED };
            let now = walker.advance(STRIDE, speed, level);
            for (leg, last) in now.legs.iter().zip(&mut last) {
                let [thigh, knee, ankle] = leg.joints();
                let bend = (knee - thigh).reject_from(ankle - thigh).normalize();
                assert!(
                    bend.z > 0.9 && bend.x.abs() < 0.2,
                    "the knee bends to {bend}"
                );
                assert!(bend.dot(last.replace(bend).unwrap_or(bend)) > 0.98);
            }
        }
    }
}

fn assert_holds_still(walker: &Walker, last: &Picture, now: &Picture) {
    for side in [0, 1] {
        if last.planted[side] && now.planted[side] {
            let [from, to] = [last, now].map(|picture| picture.legs[side].foot);
            let slid = walker.metres(from.translation.distance(to.translation));
            assert!(slid < 0.001, "foot {side} slid {slid} m");
            let swivelled = from.rotation.angle_between(to.rotation);
            assert!(swivelled < 0.01, "foot {side} swivelled {swivelled} rad");
        }
    }
}

#[test]
fn a_standing_body_that_turns_steps_round_one_foot_at_a_time() {
    for (scale, hz) in RUNS {
        for yaw in [FRAC_PI_4, PI] {
            let mut walker = Walker::new(scale, hz);
            let mut last = walker.face(0.0);
            for _ in 0..2 * hz {
                let now = walker.face(yaw);
                assert!(now.planted[0] || now.planted[1], "both feet are up");
                assert_holds_still(&walker, &last, &now);
                last = now;
            }
            assert_eq!(last.planted, [true; 2]);
            for (leg, clip) in last.legs.iter().zip(last.clip) {
                let ahead = (leg.foot.rotation * Vec3::Z).xz();
                let off = ahead.angle_to(Vec2::new(yaw.sin(), yaw.cos())).abs();
                assert!(off <= walker.rules.max_turn, "{off} rad off {yaw}");
                let stray = walker.metres(leg.foot.translation.xz().distance(clip.xz()));
                assert!(stray <= walker.rules.max_stray, "{stray} m from the clip");
            }
        }
    }
}

/// Flexion from a straight knee.
fn flexion(leg: Chain) -> f32 {
    let [thigh, knee, ankle] = leg.joints();
    (knee - thigh).angle_between(ankle - knee)
}

/// The default stride at walking speeds. A pose that the rig cannot reach panics.
#[test]
fn a_walk_at_the_default_stride_keeps_its_standing_feet_on_stairs_and_slopes() {
    let steep = 30.0_f32.to_radians().tan();
    for (scale, hz) in RUNS {
        for speed in [0.9, 1.15, 1.4] {
            let grounds: [Box<dyn Fn(Vec2) -> Ground>; 4] = [
                Box::new(stairs(0.17, scale)),
                Box::new(stairs(-0.17, scale)),
                Box::new(slope(Vec2::Y * steep)),
                Box::new(slope(Vec2::NEG_Y * steep)),
            ];
            for ground in grounds {
                walk_at_the_default_stride(Walker::new(scale, hz), speed, &ground);
            }
        }
    }
}

fn walk_at_the_default_stride(mut walker: Walker, speed: f32, ground: &dyn Fn(Vec2) -> Ground) {
    walker.rules.cycle_metres = WalkRules::default().cycle_metres;
    let [min, max] = walker.rules.knee_range;
    let ticks = (6.0 / walker.dt) as u32;
    let mut last: Option<Picture> = None;
    let mut stood = 0;
    for _ in 0..ticks {
        let now = walker.advance(STRIDE, speed, ground);
        for (side, leg) in now.legs.into_iter().enumerate() {
            let bend = flexion(leg);
            assert!(bend > min - 0.001 && bend < max + 0.001, "knee at {bend}");
            let ankle = leg.foot.translation;
            let sole = walker.sole(side, leg.foot);
            let gap = walker.metres(sole.y - ground(ankle.xz()).height);
            assert!(gap > -0.01, "foot {side} {gap} m in the ground");
            if now.planted[side] {
                stood += 1;
                let gap = walker.metres(sole.y - ground(sole.xz()).height);
                assert!(gap.abs() < 0.005, "foot {side} stands {gap} m off");
            }
        }
        if let Some(last) = &last {
            assert_holds_still(&walker, last, &now);
        }
        last = Some(now);
    }
    assert!(stood > ticks / 2, "{stood} of {ticks}");
}
