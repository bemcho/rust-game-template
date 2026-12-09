//! The walker: one upright body moved a step a frame over the game's ground and the posed
//! pillars round it. No system and no plugin: the game calls [`Walker::step`].
//!
//! The maths gives the same bits for the same inputs: keep each expression and its order.

use bevy::prelude::*;

use crate::pillar::{Pillar, Upright};
use crate::walker::{
    Gait, JumpPose, KeyState, Posture, RollClock, RollDirection, RollRules, WalkAction, WalkLimits,
    WalkerRules, fall, response,
};

/// A roll under way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roll {
    /// Where it travels, a unit vector on (x, z).
    pub direction: Vec2,
    /// The direction it was started in, for the clip.
    pub pose: RollDirection,
    rules: RollRules,
    clock: RollClock,
}

impl Roll {
    /// A roll from a body facing `facing` on (x, z).
    pub fn new(pose: RollDirection, facing: Vec2, rules: RollRules) -> Self {
        let forward = facing.normalize_or(Vec2::Y);
        // A model faces +Z; its left is local +X.
        let left = Vec2::new(forward.y, -forward.x);
        let direction = match pose {
            RollDirection::Forward => forward,
            RollDirection::Back => -forward,
            RollDirection::Left => left,
            RollDirection::Right => -left,
        };
        Self {
            direction,
            pose,
            rules,
            clock: RollClock::default(),
        }
    }

    /// Where the clip is, in seconds of [`RollRules::clip_seconds`].
    pub fn clip_time(&self) -> f32 {
        self.clock.clip_time(&self.rules)
    }

    pub fn finished(&self) -> bool {
        self.clock.finished(&self.rules)
    }

    pub(crate) fn read_key(&mut self, key: KeyState) {
        self.clock.read_key(key);
    }

    /// Advances the clock, steers toward `requested` and returns the metres to travel.
    pub(crate) fn advance(&mut self, requested: Vec2, dt: f32) -> f32 {
        let tumble = self.clock.advance(&self.rules, dt);
        if tumble.steers
            && let Some(requested) = requested.try_normalize()
        {
            let angle = self.direction.angle_to(requested);
            let (rate, step) = (self.rules.steer_rate, tumble.seconds);
            self.direction =
                Vec2::from_angle(angle.clamp(-rate * step, rate * step)).rotate(self.direction);
        }
        tumble.metres
    }
}

/// What the body is asked to do this frame. Presses are this frame's; `direction` is a unit
/// vector on (x, z) or zero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WalkIntent {
    pub direction: Vec2,
    pub posture: Posture,
    pub run: bool,
    /// The jump button pressed this frame.
    pub jump: bool,
    /// A roll button pressed this frame, the first in `RollDirection::ALL` order.
    pub roll: Option<RollDirection>,
    /// The four roll buttons, in `RollDirection::ALL` order: a held one lengthens its roll.
    pub roll_keys: [KeyState; 4],
    /// The next waypoint of an order the body follows: a long frame does not carry it past.
    pub waypoint: Option<Vec2>,
}

/// What the body moves through.
pub struct Surroundings<'a> {
    /// Where the body stands at (x, z): the point kept inside the world's edges, at the
    /// ground's height.
    pub ground: &'a dyn Fn(Vec2) -> Vec3,
    /// How deep the water is at (x, z); 0 on dry ground.
    pub water_depth: &'a dyn Fn(Vec2) -> f32,
    /// The posed pillars that stop this body, in the order the game meets them, each
    /// marked `true` for a fence (held at any height, never climbed or stood on). Leave
    /// out what the body walks through.
    pub pillars: &'a [(Pillar, bool)],
}

impl Surroundings<'_> {
    /// The pillars that are no fences.
    fn blocking(&self) -> impl Iterator<Item = Pillar> + '_ {
        self.pillars
            .iter()
            .filter(|&&(_, fence)| !fence)
            .map(|&(pillar, _)| pillar)
    }

    fn fences(&self) -> impl Iterator<Item = Pillar> + '_ {
        self.pillars
            .iter()
            .filter(|&&(_, fence)| fence)
            .map(|&(pillar, _)| pillar)
    }

    fn all(&self) -> impl Iterator<Item = Pillar> + '_ {
        self.pillars.iter().map(|&(pillar, _)| pillar)
    }

    /// Whether the step may be taken: into water no deeper than `limit`, or out of deeper.
    fn wades(&self, from: Vec2, to: Vec2, limit: f32) -> bool {
        let depth = (self.water_depth)(to);
        depth <= limit || depth < (self.water_depth)(from)
    }
}

/// What a step did, for the game's order follower.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Walked {
    /// The body rolled; `started` when the roll began this step.
    Rolled { started: bool },
    /// The body walked, ran, crawled, climbed, jumped or fell: where it stands on (x, z),
    /// how far it got over the ground and how far its pace would have taken it.
    Stepped { at: Vec2, moved: f32, planned: f32 },
}

/// One walking body's motion. Read by the game's animation and sound after its system that
/// calls [`Walker::step`].
///
/// `Walker::default()` is airborne: spawn a body that starts on the ground as
/// `Walker { grounded: true, ..default() }`, or its first step lands it with
/// `JumpPose::Landing { age: 0.0 }`, the cue for a landing thud.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct Walker {
    pub planar_velocity: Vec2,
    pub vertical_speed: f32,
    pub grounded: bool,
    pub gait: Gait,
    pub posture: Posture,
    pub action: WalkAction,
    pub jump_pose: JumpPose,
    pub roll: Option<Roll>,
}

impl Walker {
    /// The game holds the body: no velocity, no roll, `Overridden`. A grounded body settles
    /// to its posture's still gait unless `keep_gait` (a death's motion keeps the gait it
    /// fell in). Call it instead of [`Self::step`] for as long as the hold lasts.
    pub fn hold(&mut self, keep_gait: bool) {
        self.planar_velocity = Vec2::ZERO;
        self.action = WalkAction::Overridden;
        self.roll = None;
        self.jump_pose = JumpPose::Grounded;
        if !keep_gait && self.grounded {
            self.gait = Gait::on_ground(self.posture, false, false);
        }
    }

    /// One step. Moves `transform`: its translation is the feet, and the body, which faces +Z
    /// at rest, turns toward its travel.
    pub fn step(
        &mut self,
        rules: &WalkerRules,
        transform: &mut Transform,
        intent: &WalkIntent,
        limits: WalkLimits,
        around: &Surroundings,
        dt: f32,
    ) -> Walked {
        debug_assert!(
            rules.standing.radius == rules.crouching.radius
                && rules.standing.radius == rules.prone.radius,
            "the three posture bodies must share one radius"
        );
        let before_grounded = self.grounded;
        let old_feet = transform.translation;
        if self.grounded {
            // All postures have the same radius: keep the lowest obstruction that can limit
            // any of them.
            let obstruction = rules
                .pillars
                .obstruction(old_feet, rules.standing, around.all());
            let requested = intent.posture;
            if requested == Posture::Prone || limits.limping {
                self.roll = None;
            }
            let requested = if self.roll.is_some() {
                Posture::Crouching
            } else {
                requested
            };
            self.posture = self.posture.resolve(requested, rules, |body| {
                rules.pillars.fits(old_feet, body, obstruction)
            });
        }
        let posture = self.posture;
        if posture == Posture::Prone || !self.grounded || limits.limping {
            self.roll = None;
        }

        // Input edges are consumed here; an invalid airborne/low request cannot
        // become a queued roll after landing. A simultaneous valid jump wins.
        let jump = !limits.limping && posture == Posture::Standing && intent.jump;
        let mut roll_started = false;
        if let Some(pose) = intent.roll
            && self.roll.is_none()
            && !limits.limping
            && !jump
            && posture != Posture::Prone
            && self.grounded
            && rules.pillars.fits(old_feet, rules.rolling, around.all())
        {
            let facing = (transform.rotation * Vec3::Z).xz();
            self.roll = Some(Roll::new(pose, facing, rules.roll));
            roll_started = true;
        }
        if let Some(roll) = &mut self.roll {
            roll.read_key(intent.roll_keys[roll.pose as usize]);
            self.roll_step(
                rules,
                transform,
                intent.direction,
                limits.roll_scale,
                around,
                dt,
            );
            return Walked::Rolled {
                started: roll_started,
            };
        }

        let crawling = posture == Posture::Prone;
        let running =
            posture == Posture::Standing && !limits.limping && limits.can_run && intent.run;
        let speed = rules.pace(posture, running, limits.limping) * limits.speed_scale;
        let desired = intent.direction * speed;
        self.planar_velocity =
            steer_velocity(self.planar_velocity, desired, dt, rules).clamp_length_max(speed);
        if dt > 0.0
            && let Some(next) = intent.waypoint
        {
            // A long frame must not carry an order past its waypoint.
            let remaining = transform.translation.xz().distance(next);
            self.planar_velocity = self.planar_velocity.clamp_length_max(remaining / dt);
        }
        let velocity = self.planar_velocity;
        if velocity.length_squared() > 0.001 {
            let target = Quat::from_rotation_y(velocity.x.atan2(velocity.y));
            transform.rotation = transform
                .rotation
                .slerp(target, response(rules.turn_rate, dt));
        }
        let step = Vec3::new(velocity.x, 0.0, velocity.y) * dt;
        let target = transform.translation + step;
        let feet = target.y;
        let body = rules.body(posture);
        let from = transform.translation.xz();
        let limit = if crawling {
            rules.crawl_wade_depth
        } else {
            rules.wade_depth
        };
        // Keep a long frame from crossing a thin pillar between endpoint checks.
        let pieces = (step.length() / (body.radius * 0.5)).ceil().max(1.0) as u32;
        let stride = step.xz() / pieces as f32;
        let mut clear = from;
        let mut probe = target.xz();
        for _ in 0..pieces {
            probe = clear + stride;
            let pushed = rules.pillars.push_out(probe, feet, body, around.blocking());
            let pushed = rules.pillars.fence_out(pushed, feet, body, around.fences());
            if !around.wades(clear, pushed, limit) {
                break;
            }
            clear = pushed;
        }
        let mut ground = supported_ground(rules, around, clear, feet, body);
        let toward = intent.direction.normalize_or_zero();
        self.action = WalkAction::choose(before_grounded, jump);
        let climb = (posture == Posture::Standing
            && self.action == WalkAction::Free
            && toward != Vec2::ZERO)
            .then(|| {
                rules
                    .pillars
                    .climb_top(probe, feet, body, toward, around.blocking())
            })
            .flatten();
        // Query overhead only if this update can rise. A planar clearance at the
        // old feet cannot admit an uphill step into a roof. Reject the step or
        // clamp a jump at its earliest overhead contact.
        let mut ceiling = None;
        if ground.y > feet
            || self.action == WalkAction::Takeoff
            || self.vertical_speed > 0.0
            || climb.is_some()
        {
            ceiling = rules
                .pillars
                .ceiling(ground.with_y(feet), body, around.all());
            if ceiling.is_some_and(|limit| ground.y > limit + 1e-4) {
                ground = supported_ground(rules, around, from, feet, body);
                ceiling = rules
                    .pillars
                    .ceiling(ground.with_y(feet), body, around.all());
            }
        }
        if dt > 0.0 && ground.xz().distance_squared(target.xz()) > 1e-8 {
            self.planar_velocity = (ground.xz() - from).clamp_length_max(step.length()) / dt;
        }
        let walked = Walked::Stepped {
            at: ground.xz(),
            moved: ground.xz().distance(from),
            planned: speed * dt,
        };

        if self.action == WalkAction::Takeoff {
            self.vertical_speed = rules.jump * limits.jump_scale;
        }
        let (mut y, mut vertical_speed, mut grounded) = match climb {
            Some(top) => (
                (feet + rules.climb * limits.speed_scale * dt).min(top),
                0.0,
                true,
            ),
            None => fall(
                transform.translation.y,
                self.vertical_speed,
                self.grounded,
                ground.y,
                dt,
                rules,
            ),
        };
        if let Some(limit) = ceiling
            && y > limit
            && y > feet
        {
            // Keep the head just below contact despite floating-point addition.
            y = (limit - 1e-4).max(feet);
            vertical_speed = 0.0;
            grounded = y <= ground.y + 1e-4;
        }
        transform.translation = Vec3::new(ground.x, y, ground.z);
        self.vertical_speed = vertical_speed;
        self.grounded = grounded;
        self.jump_pose = self.jump_pose.advance(
            before_grounded,
            grounded,
            vertical_speed,
            dt,
            rules.landing_seconds,
        );
        if grounded {
            self.action = WalkAction::Free;
        } else if self.action != WalkAction::Takeoff {
            self.action = WalkAction::Airborne;
        }
        let moving = ground.xz().distance_squared(from) > 1e-8;
        self.gait = if climb.is_some() {
            Gait::Climb
        } else if !grounded {
            Gait::Jump
        } else {
            Gait::on_ground(posture, moving, running)
        };
        walked
    }

    /// A roll is a bounded sweep of the crouching body, with the support height
    /// resampled at each substep. A blocked substep ends travel instead of
    /// squeezing around a pillar, climbing, or spending the remaining frame.
    fn roll_step(
        &mut self,
        rules: &WalkerRules,
        transform: &mut Transform,
        requested: Vec2,
        scale: f32,
        around: &Surroundings,
        dt: f32,
    ) {
        let Some(mut roll) = self.roll else { return };
        let body = rules.rolling;
        let distance = roll.advance(requested, dt) * scale;
        let pieces = (distance / (rules.standing.radius * 0.5)).ceil().max(1.0) as u32;
        let stride = roll.direction * (distance / pieces as f32);
        let from = transform.translation;
        let mut at = from;
        let mut blocked = false;
        for _ in 0..pieces {
            let next = at.xz() + stride;
            let pushed = rules.pillars.push_out(next, at.y, body, around.blocking());
            let pushed = rules.pillars.fence_out(pushed, at.y, body, around.fences());
            let support = supported_ground(rules, around, next, at.y, rules.crouching);
            if pushed.distance_squared(next) > 1e-8
                || support.xz().distance_squared(next) > 1e-8
                || !around.wades(at.xz(), next, rules.crawl_wade_depth)
                || (support.y - at.y).abs() > rules.pillars.step
                || !rules.pillars.fits(support, body, around.all())
            {
                blocked = true;
                break;
            }
            at = support;
        }
        self.planar_velocity = Vec2::ZERO;
        self.vertical_speed = 0.0;
        self.jump_pose = JumpPose::Grounded;
        self.posture = Posture::Crouching;
        self.grounded = true;
        self.roll = (!blocked && !roll.finished()).then_some(roll);
        self.action = if self.roll.is_some() {
            WalkAction::Roll
        } else {
            WalkAction::Free
        };
        self.gait = if at.xz().distance_squared(from.xz()) > 1e-8 {
            Gait::CrouchWalk
        } else {
            Gait::CrouchIdle
        };
        transform.translation = at;
    }
}

/// The ground at `point`, or the top there that a body with feet at `feet` stands on.
fn supported_ground(
    rules: &WalkerRules,
    around: &Surroundings,
    point: Vec2,
    feet: f32,
    body: Upright,
) -> Vec3 {
    let ground = (around.ground)(point);
    let top = rules
        .pillars
        .support_height(ground.xz(), feet, body.radius, around.blocking());
    ground.with_y(top.map_or(ground.y, |top| top.max(ground.y)))
}

fn steer_velocity(current: Vec2, desired: Vec2, dt: f32, rules: &WalkerRules) -> Vec2 {
    let braking = desired.length_squared() < current.length_squared() || current.dot(desired) < 0.0;
    let rate = if braking {
        rules.braking
    } else {
        rules.acceleration
    };
    current + (desired - current).clamp_length_max(rate * dt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::Pillars;

    const DT: f32 = 1.0 / 60.0;

    const fn disc(radius: f32, bottom: f32, top: f32) -> Pillar {
        Pillar {
            x: 0.0,
            z: 0.0,
            radius,
            bottom,
            top,
        }
    }

    const ROCK: &[Pillar] = &[Pillar::centered(0.4, 1.2)];
    const BRANCH: &[Pillar] = &[disc(0.6, 0.6, 0.9)];
    const ROOF: &[Pillar] = &[disc(1.5, 2.3, 2.7)];
    const POST: &[Pillar] = &[disc(0.3, 0.0, 1.5)];
    const WIRE: &[Pillar] = &[disc(0.05, 0.0, 2.0)];
    const SLAB: &[Pillar] = &[disc(2.0, 0.0, 1.0)];

    fn ground(at: Vec2) -> Vec3 {
        Vec3::new(at.x, 0.0, at.y)
    }

    fn dry(_: Vec2) -> f32 {
        0.0
    }

    /// Water that deepens toward -x.
    fn deep_to_the_west(at: Vec2) -> f32 {
        (-at.x).max(0.0)
    }

    fn flat(pillars: &[(Pillar, bool)]) -> Surroundings<'_> {
        Surroundings {
            ground: &ground,
            water_depth: &dry,
            pillars,
        }
    }

    fn posed(slice: &'static [Pillar], at: Vec3, fence: bool) -> Vec<(Pillar, bool)> {
        Pillars(slice)
            .posed(&GlobalTransform::from_translation(at))
            .map(|pillar| (pillar, fence))
            .collect()
    }

    fn standing() -> Walker {
        Walker {
            grounded: true,
            ..default()
        }
    }

    fn heading(direction: Vec2) -> WalkIntent {
        WalkIntent {
            direction,
            ..default()
        }
    }

    /// A forward roll button, pressed this frame when `pressed`, held while `held`.
    fn rolling(pressed: bool, held: bool) -> WalkIntent {
        let mut intent = WalkIntent {
            roll: pressed.then_some(RollDirection::Forward),
            ..default()
        };
        intent.roll_keys[RollDirection::Forward as usize].held = held;
        intent
    }

    fn step(
        walker: &mut Walker,
        pose: &mut Transform,
        intent: &WalkIntent,
        around: &Surroundings,
        dt: f32,
    ) -> Walked {
        let rules = WalkerRules::default();
        walker.step(&rules, pose, intent, WalkLimits::default(), around, dt)
    }

    /// Steps `frames` times and records the feet and the walker after each.
    fn walk(
        walker: &mut Walker,
        pose: &mut Transform,
        intent: &WalkIntent,
        around: &Surroundings,
        frames: usize,
        dt: f32,
    ) -> Vec<(Vec3, Walker)> {
        (0..frames)
            .map(|_| {
                step(walker, pose, intent, around, dt);
                (pose.translation, *walker)
            })
            .collect()
    }

    #[test]
    fn roll_steering_changes_travel_but_not_the_chosen_pose() {
        let mut roll = Roll::new(RollDirection::Left, Vec2::Y, WalkerRules::default().roll);
        roll.advance(Vec2::Y, 0.1);
        assert_eq!(roll.direction, Vec2::X);
        roll.advance(Vec2::Y, 0.2);
        assert!((Vec2::X.angle_to(roll.direction) - 0.16).abs() < 1e-6);
        assert_eq!(roll.pose, RollDirection::Left);
    }

    #[test]
    fn walks_runs_and_faces_its_travel() {
        let around = flat(&[]);
        let (mut walker, mut pose) = (standing(), Transform::default());
        let mut intent = heading(Vec2::X);
        let frames = walk(&mut walker, &mut pose, &intent, &around, 60, DT);
        let travel = pose.translation.x;
        assert!((1.7..=1.8 + 1e-4).contains(&travel), "{travel} m");
        assert_eq!(frames[59].1.gait, Gait::Walk);
        let facing = (pose.rotation * Vec3::Z).xz();
        assert!(facing.distance(Vec2::X) < 0.05, "facing {facing}");

        intent.run = true;
        walk(&mut walker, &mut pose, &intent, &around, 60, DT);
        assert_eq!(walker.gait, Gait::Run);
        assert!((walker.planar_velocity.length() - 4.5).abs() < 1e-4);
    }

    #[test]
    fn climbs_onto_a_rock_and_over_it() {
        let pillars = posed(ROCK, Vec3::new(0.0, 0.6, -5.0), false);
        let (mut walker, mut pose) = (standing(), Transform::default());
        let intent = heading(Vec2::NEG_Y);
        let around = flat(&pillars);
        let frames = walk(&mut walker, &mut pose, &intent, &around, 140, 0.05);
        assert!(frames.iter().any(|(_, w)| w.gait == Gait::Climb));
        let highest = frames.iter().map(|(at, _)| at.y).fold(0.0, f32::max);
        assert!(highest > 1.15, "reached {highest} m");
        assert!(pose.translation.z < -5.8, "stopped at {}", pose.translation);
    }

    #[test]
    fn a_fence_holds_at_any_height() {
        let pillars = posed(ROCK, Vec3::new(0.0, 0.6, -5.0), true);
        let (mut walker, mut pose) = (standing(), Transform::default());
        let intent = heading(Vec2::NEG_Y);
        let around = flat(&pillars);
        for (at, _) in walk(&mut walker, &mut pose, &intent, &around, 140, 0.05) {
            assert!(at.xz().distance(Vec2::new(0.0, -5.0)) >= 0.75 - 1e-4);
        }
        assert!(pose.translation.z > -5.0);
    }

    #[test]
    fn the_body_lies_down_under_a_branch() {
        let pillars = posed(BRANCH, Vec3::ZERO, false);
        let (mut walker, mut pose) = (standing(), Transform::default());
        let intent = WalkIntent::default();
        step(&mut walker, &mut pose, &intent, &flat(&pillars), DT);
        assert_eq!(walker.posture, Posture::Prone);
        assert_eq!(walker.gait, Gait::Prone);
    }

    #[test]
    fn a_jump_stops_under_a_roof() {
        let pillars = posed(ROOF, Vec3::ZERO, false);
        let around = flat(&pillars);
        let (mut walker, mut pose) = (standing(), Transform::default());
        let jump = WalkIntent {
            jump: true,
            ..default()
        };
        step(&mut walker, &mut pose, &jump, &around, DT);
        assert_eq!(walker.action, WalkAction::Takeoff);
        let mut heights = vec![pose.translation.y];
        let idle = WalkIntent::default();
        let frames = walk(&mut walker, &mut pose, &idle, &around, 60, DT);
        heights.extend(frames.iter().map(|(at, _)| at.y));
        let room = 2.3 - 1.8;
        assert!(heights.iter().all(|&y| y <= room), "{heights:?}");
        assert!(heights.iter().any(|&y| room - y < 0.01), "{heights:?}");
        assert!(walker.grounded);
        assert_eq!(pose.translation.y, 0.0);
    }

    #[test]
    fn a_post_ends_a_roll() {
        let pillars = posed(POST, Vec3::new(0.0, 0.0, 2.5), false);
        let around = flat(&pillars);
        let (mut walker, mut pose) = (standing(), Transform::default());
        let first = step(&mut walker, &mut pose, &rolling(true, true), &around, DT);
        assert_eq!(first, Walked::Rolled { started: true });
        for _ in 0..120 {
            if walker.roll.is_none() {
                break;
            }
            step(&mut walker, &mut pose, &rolling(false, false), &around, DT);
        }
        assert_eq!(walker.roll, None);
        assert_eq!(walker.action, WalkAction::Free);
        let z = pose.translation.z;
        assert!(z > 0.0 && z <= 2.5 - 0.3 - 0.82 + 1e-3, "stopped at {z}");
    }

    #[test]
    fn a_held_roll_goes_further_than_a_tap() {
        let around = flat(&[]);
        let travel = |held: bool| {
            let (mut walker, mut pose) = (standing(), Transform::default());
            step(&mut walker, &mut pose, &rolling(true, true), &around, DT);
            walk(
                &mut walker,
                &mut pose,
                &rolling(false, held),
                &around,
                149,
                DT,
            );
            assert_eq!(walker.roll, None);
            pose.translation.z
        };
        let full = WalkerRules::default().roll.speed * WalkerRules::default().roll.clip_seconds;
        let tapped = travel(false);
        assert!((tapped - full / 3.0).abs() < 1e-3, "tapped {tapped} m");
        let held = travel(true);
        assert!(held > 4.0 && held <= full + 1e-3, "held {held} m");
    }

    #[test]
    fn a_long_frame_cannot_cross_a_thin_wall() {
        let pillars = posed(WIRE, Vec3::new(0.0, 0.0, -1.0), true);
        let (mut walker, mut pose) = (standing(), Transform::default());
        let intent = WalkIntent {
            run: true,
            ..heading(Vec2::NEG_Y)
        };
        let around = flat(&pillars);
        for (at, _) in walk(&mut walker, &mut pose, &intent, &around, 2, 0.5) {
            assert!(at.z > -1.0, "crossed to {at}");
        }
    }

    #[test]
    fn deep_water_blocks_inward_but_allows_escape() {
        let around = Surroundings {
            water_depth: &deep_to_the_west,
            ..flat(&[])
        };
        let mut walker = standing();
        let mut pose = Transform::from_xyz(-1.2, 0.0, 0.0);
        let inward = heading(Vec2::NEG_X);
        for (at, _) in walk(&mut walker, &mut pose, &inward, &around, 30, 1.0 / 30.0) {
            assert!(at.x >= -1.2, "waded to {at}");
        }
        let out = heading(Vec2::X);
        walk(&mut walker, &mut pose, &out, &around, 30, 1.0 / 30.0);
        assert!(pose.translation.x > -1.2);
    }

    #[test]
    fn a_waypoint_caps_a_long_frame() {
        let around = flat(&[]);
        let (mut walker, mut pose) = (standing(), Transform::default());
        let intent = WalkIntent {
            waypoint: Some(Vec2::new(0.5, 0.0)),
            ..heading(Vec2::X)
        };
        for (at, _) in walk(&mut walker, &mut pose, &intent, &around, 3, 0.25) {
            assert!(at.x <= 0.5 + 1e-5, "carried to {at}");
        }
    }

    #[test]
    fn a_limping_body_neither_runs_jumps_nor_rolls() {
        let around = flat(&[]);
        let rules = WalkerRules::default();
        let limits = WalkLimits {
            limping: true,
            ..default()
        };
        let (mut walker, mut pose) = (standing(), Transform::default());
        let mut limp = |walker: &mut Walker, intent: &WalkIntent| {
            walker.step(&rules, &mut pose, intent, limits, &around, DT);
        };
        let run = WalkIntent {
            run: true,
            ..heading(Vec2::X)
        };
        for _ in 0..60 {
            limp(&mut walker, &run);
        }
        assert_eq!(walker.gait, Gait::Walk);
        assert!((walker.planar_velocity.length() - 0.9).abs() < 1e-4);
        limp(&mut walker, &WalkIntent { jump: true, ..run });
        assert!(walker.grounded);
        limp(&mut walker, &rolling(true, true));
        assert_eq!(walker.roll, None);
    }

    #[test]
    fn hold_stops_the_body() {
        let around = flat(&[]);
        let (mut walker, mut pose) = (standing(), Transform::default());
        let intent = heading(Vec2::X);
        walk(&mut walker, &mut pose, &intent, &around, 30, DT);
        walker.hold(false);
        assert_eq!(walker.planar_velocity, Vec2::ZERO);
        assert_eq!(walker.action, WalkAction::Overridden);
        assert_eq!(walker.gait, Gait::Idle);
        assert_eq!(walker.roll, None);

        walk(&mut walker, &mut pose, &intent, &around, 30, DT);
        walker.hold(true);
        assert_eq!(walker.gait, Gait::Walk);
    }

    #[test]
    fn stepping_off_a_ledge_falls() {
        let pillars = posed(SLAB, Vec3::ZERO, false);
        let around = flat(&pillars);
        let mut walker = standing();
        let mut pose = Transform::from_xyz(0.0, 1.0, 0.0);
        let intent = heading(Vec2::X);
        let frames = walk(&mut walker, &mut pose, &intent, &around, 120, DT);
        assert!(
            frames
                .iter()
                .any(|(_, w)| !w.grounded && w.gait == Gait::Jump)
        );
        assert!(walker.grounded);
        assert_eq!(pose.translation.y, 0.0);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "share one radius")]
    fn postures_of_different_radii_are_refused() {
        let mut rules = WalkerRules::default();
        rules.crouching.radius += 0.1;
        let around = flat(&[]);
        standing().step(
            &rules,
            &mut Transform::default(),
            &WalkIntent::default(),
            WalkLimits::default(),
            &around,
            DT,
        );
    }
}
