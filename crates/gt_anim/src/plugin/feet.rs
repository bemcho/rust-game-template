//! Where each foot is: it stands where it landed, or takes a step to its next landing.

use super::walk::Ground;
use crate::{
    WalkError, WalkFrame, WalkRules,
    step::{COMMIT, arrived, held_back, lowered, risen},
    walk::Swing,
};
use bevy::prelude::*;
use std::f32::consts::PI;

/// Samples of the ground on either side of a stepping foot.
const PROBES: i32 = 12;
/// The clearance, in metres, that makes the ground at a foot fully uneven.
const UNEVEN: f32 = 0.05;
/// So many times `max_stray` away, a foot of a body under way no longer waits for the other
/// to come down.
const LEFT_BEHIND: f32 = 1.4;
/// A foot still down so late in the clip's swing waits for the next one.
const TOO_LATE: f32 = 2.0 / 3.0;

#[derive(Clone, Copy)]
pub(super) struct Footing {
    pub(super) ankle: Vec3,
    pub(super) aim: Quat,
}

impl Footing {
    /// The angle about the vertical between this foot and one that stands as `flat`.
    fn turned_from(&self, flat: Quat) -> f32 {
        let turn = self.aim * flat.inverse();
        2.0 * turn.y.abs().atan2(turn.w.abs())
    }
}

/// What the clip shows of one foot this frame, in the world.
pub(super) struct ClipFoot {
    /// The ankle over the ground plan, after narrowing.
    pub(super) at: Vec2,
    pub(super) aim: Quat,
    /// The foot's rotation when it stands on level ground.
    pub(super) flat: Quat,
    /// How high the clip has the foot above where it stands.
    pub(super) raised: f32,
    /// What the walk adds to that.
    pub(super) lift: f32,
    pub(super) swing: Option<Swing>,
}

/// The walk of the body this frame, in world units.
pub(super) struct Pace<'a> {
    pub(super) rules: &'a WalkRules,
    pub(super) frame: &'a WalkFrame,
    pub(super) body: Vec2,
    /// The unit direction of travel.
    pub(super) along: Vec2,
}

impl Pace<'_> {
    fn moving(&self) -> bool {
        self.frame.velocity != [0.0; 2]
    }

    fn world(&self, metres: f32) -> f32 {
        metres * self.rules.units_per_metre
    }
}

/// The game's ground under one foot.
pub(super) struct Terrain<'a, F> {
    pub(super) pace: &'a Pace<'a>,
    pub(super) ground: F,
    pub(super) side: usize,
    /// World height of the ankle over a sole on level ground.
    pub(super) sole: f32,
}

impl<F: Fn(Vec2) -> Option<Ground>> Terrain<'_, F> {
    fn support(&self, at: Vec2) -> Result<Ground, WalkError> {
        let refused = WalkError::InvalidGround(self.side);
        let ground = (self.ground)(at).ok_or(refused)?;
        let normal = ground.normal.try_normalize().ok_or(refused)?;
        let steepest = self.pace.rules.max_slope.cos() - 1e-6;
        if !ground.height.is_finite() || normal.y < steepest {
            return Err(refused);
        }
        Ok(Ground { normal, ..ground })
    }

    /// The foot turns with the slope about its ankle, so the ankle stands higher over the
    /// ground straight below it than on the level.
    fn ankle_height(&self, ground: Ground) -> f32 {
        ground.height + self.sole / ground.normal.y
    }

    fn stand(&self, at: Vec2, flat: Quat) -> Result<Footing, WalkError> {
        let ground = self.support(at)?;
        Ok(Footing {
            ankle: Vec3::new(at.x, self.ankle_height(ground), at.y),
            aim: Quat::from_rotation_arc(Vec3::Y, ground.normal) * flat,
        })
    }

    /// How far above the ground at `at` a foot must be to pass the steps before and behind
    /// it. The samples stay at the same places in the world while `origin` does, so what
    /// they find comes and goes with the distance alone. Ground that continues the slope
    /// under the foot asks for nothing, nor does a sample without ground or above a step.
    fn clearance(&self, at: Vec2, origin: Vec2, support: Ground) -> f32 {
        let rules = self.pace.rules;
        let reach = self.pace.world(rules.step_reach);
        let tallest = self.pace.world(rules.max_step);
        let spacing = reach / PROBES as f32;
        let along = self.pace.along;
        let own = (at - origin).dot(along) / spacing;
        let slope = -support.normal.xz().dot(along) / support.normal.y;
        let first = own.floor() as i32 - PROBES + 1;
        (first..first + 2 * PROBES)
            .filter_map(|index| {
                let offset = (index as f32 - own) * spacing;
                let ground = (self.ground)(at + along * offset)?;
                let step = ground.height - support.height - slope * offset;
                // A sample stands for the ground up to its neighbour.
                let distance = (offset.abs() - spacing).max(0.0) / reach;
                (step <= tallest).then_some(step - tallest * distance * distance)
            })
            .fold(0.0, f32::max)
    }

    /// From 0 on a plane to 1 beside a step.
    fn unevenness(&self, at: Vec2) -> Result<f32, WalkError> {
        let clearance = self.clearance(at, at, self.support(at)?);
        Ok((clearance / self.pace.world(UNEVEN)).min(1.0))
    }
}

#[derive(Clone, Copy)]
struct Step {
    from: Footing,
    uneven_from: f32,
    /// The landing and how uneven the ground is there, once settled.
    land: Option<(Footing, f32)>,
    /// From 0 to 1.
    share: f32,
    /// A step of the walk goes by the distance walked, any other by the time.
    walks: bool,
}

impl Step {
    fn begin<F: Fn(Vec2) -> Option<Ground>>(
        from: Footing,
        walks: bool,
        terrain: &Terrain<F>,
    ) -> Result<Self, WalkError> {
        Ok(Self {
            from,
            uneven_from: terrain.unevenness(from.ankle.xz())?,
            land: None,
            share: 0.0,
            walks,
        })
    }

    fn swing(&self, clip: &ClipFoot) -> Option<Swing> {
        clip.swing.filter(|_| self.walks)
    }

    fn pass(&mut self, clip: &ClipFoot, pace: &Pace) {
        let share = match self.swing(clip) {
            Some(swing) => self.share + (1.0 - self.share) * swing.advance,
            None => {
                let share = self.share + pace.frame.dt / pace.rules.step_seconds;
                // The clip still moves the foot to where it will stand.
                let stopping = !pace.moving() && pace.frame.weight > 0.0;
                if stopping {
                    share.min(self.share.max(COMMIT))
                } else {
                    share
                }
            }
        };
        self.share = share.min(1.0);
    }

    fn landing(&self, clip: &ClipFoot, pace: &Pace) -> Vec2 {
        if let Some(swing) = self.swing(clip) {
            let ahead = (pace.body - clip.at).dot(pace.along) + pace.world(swing.landing);
            clip.at + pace.along * (ahead * pace.frame.weight)
        } else {
            let seconds = (1.0 - self.share) * pace.rules.step_seconds;
            clip.at + Vec2::from_array(pace.frame.velocity) * seconds
        }
    }

    /// Without ground to stand on ahead, the foot comes down where the clip has it now.
    fn settle<F: Fn(Vec2) -> Option<Ground>>(
        &self,
        clip: &ClipFoot,
        terrain: &Terrain<F>,
    ) -> Result<(Footing, f32), WalkError> {
        let ahead = self.landing(clip, terrain.pace);
        let land = terrain
            .stand(ahead, clip.flat)
            .or_else(|_| terrain.stand(clip.at, clip.flat))?;
        Ok((land, terrain.unevenness(land.ankle.xz())?))
    }

    fn pose<F: Fn(Vec2) -> Option<Ground>>(
        &self,
        clip: &ClipFoot,
        terrain: &Terrain<F>,
    ) -> Result<Footing, WalkError> {
        let from = self.from.ankle;
        let mut at = clip
            .at
            .lerp(from.xz(), held_back(self.share, self.uneven_from));
        if let Some((land, uneven)) = self.land {
            at = at.lerp(land.ankle.xz(), arrived(self.share, uneven));
        }
        let support = terrain.support(at)?;
        let floor = terrain.ankle_height(support);
        let clearance = terrain.clearance(at, from.xz(), support);
        let above = clearance + clip.raised + self.lift(clip, terrain.pace);
        let up = risen(self.share);
        let mut height = from.y.lerp(floor + above, up);
        let mut aim = self.from.aim.slerp(clip.aim, up);
        if let Some((land, _)) = self.land {
            let down = lowered(self.share);
            height = height.lerp(land.ankle.y, down);
            aim = aim.slerp(land.aim, down);
        }
        Ok(Footing {
            ankle: Vec3::new(at.x, height.max(floor), at.y),
            aim,
        })
    }

    /// A step that the clip does not show still lifts the foot.
    fn lift(&self, clip: &ClipFoot, pace: &Pace) -> f32 {
        let least = pace.rules.stride.lift * pace.rules.flexion;
        let arc = (PI * self.share).sin().powi(2);
        clip.lift.max(pace.world(least * arc))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Foot {
    pub(super) shown: Footing,
    step: Option<Step>,
}

impl Foot {
    /// A foot first seen stands on the ground, whatever the clip does with it.
    pub(super) fn place<F: Fn(Vec2) -> Option<Ground>>(
        clip: &ClipFoot,
        terrain: &Terrain<F>,
    ) -> Result<Self, WalkError> {
        Ok(Self {
            shown: terrain.stand(clip.at, clip.flat)?,
            step: None,
        })
    }

    pub(super) fn is_down(&self) -> bool {
        self.step.is_none()
    }

    /// Height of the ankle where the body's weight is, or soon will be.
    pub(super) fn foothold(&self) -> f32 {
        match self.step {
            Some(step) => step.land.map_or(step.from, |(land, _)| land).ankle.y,
            None => self.shown.ankle.y,
        }
    }

    pub(super) fn advance<F: Fn(Vec2) -> Option<Ground>>(
        mut self,
        clip: &ClipFoot,
        other_is_down: bool,
        terrain: &Terrain<F>,
    ) -> Result<Self, WalkError> {
        self.start_step(clip, other_is_down, terrain)?;
        let Some(mut step) = self.step else {
            let at = self.shown.ankle.xz();
            self.shown.ankle = terrain.stand(at, clip.flat)?.ankle;
            return Ok(self);
        };
        if step.walks && !terrain.pace.moving() {
            step = self.interrupt(step, terrain)?;
        }
        step.pass(clip, terrain.pace);
        if step.land.is_none() && step.share > COMMIT {
            step.land = Some(step.settle(clip, terrain)?);
        }
        self.shown = step.pose(clip, terrain)?;
        self.step = (step.share < 1.0).then_some(step);
        Ok(self)
    }

    /// The walk lifts a foot at the start of the clip's swing. A foot far from the clip's,
    /// or turned far from it, steps over to it, one at a time unless the body is about to
    /// leave it behind.
    fn start_step<F: Fn(Vec2) -> Option<Ground>>(
        &mut self,
        clip: &ClipFoot,
        other_is_down: bool,
        terrain: &Terrain<F>,
    ) -> Result<(), WalkError> {
        if self.step.is_some() {
            return Ok(());
        }
        let walks = clip.swing.is_some_and(|swing| swing.at < TOO_LATE);
        let stray = self.shown.ankle.xz().distance(clip.at);
        let rules = terrain.pace.rules;
        let most = terrain.pace.world(rules.max_stray);
        let out_of_place = stray > most || self.shown.turned_from(clip.flat) > rules.max_turn;
        let left_behind = terrain.pace.moving() && stray > most * LEFT_BEHIND;
        if walks || left_behind || (out_of_place && other_is_down) {
            self.step = Some(Step::begin(self.shown, walks, terrain)?);
        }
        Ok(())
    }

    /// The body stopped in the middle of a step of the walk. A landing already settled is
    /// where the body would have come, so the foot starts again from where it is.
    fn interrupt<F: Fn(Vec2) -> Option<Ground>>(
        &self,
        step: Step,
        terrain: &Terrain<F>,
    ) -> Result<Step, WalkError> {
        if step.land.is_some() {
            Step::begin(self.shown, false, terrain)
        } else {
            Ok(Step {
                walks: false,
                ..step
            })
        }
    }
}
