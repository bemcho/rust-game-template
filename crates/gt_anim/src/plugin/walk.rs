//! Correct an evaluated Y-up, +Z-facing walk. All terrain queries are in world units.

use super::{
    feet::{ClipFoot, Foot, Footing, Pace, Terrain},
    legs::solve_toward_pole,
};
use crate::{
    BoneRole, LegBones, RoleNames, WalkError, WalkFrame, WalkRules, aim_end, bind_legs, posed_bone,
    turn_joints,
    walk::{hip_interval, span_sq},
};
use bevy::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct Ground {
    pub height: f32,
    pub normal: Vec3,
}

pub struct WalkRig {
    model: Entity,
    hips: Entity,
    legs: [LegBones; 2],
    upper: [Entity; 3],
    foot_bind: [Quat; 2],
    feet: [Option<Foot>; 2],
    height: Option<f32>,
}

/// The model's place and axes in the world.
struct Placement {
    origin: Vec3,
    forward: Vec3,
    left: Vec3,
    yaw: Quat,
}

impl Placement {
    fn of(model: Transform) -> Result<Self, WalkError> {
        let forward = (model.rotation * Vec3::Z)
            .reject_from_normalized(Vec3::Y)
            .try_normalize()
            .ok_or(WalkError::InvalidInput)?;
        Ok(Self {
            origin: model.translation,
            forward,
            left: Vec3::Y.cross(forward),
            yaw: Quat::from_rotation_y(forward.x.atan2(forward.z)),
        })
    }
}

/// One leg as the clip poses it, in the world.
#[derive(Clone, Copy)]
struct Chain {
    thigh: Transform,
    shin: Transform,
    foot: Transform,
}

impl Chain {
    fn of(leg: LegBones, helper: &TransformHelper) -> Result<Self, WalkError> {
        Ok(Self {
            thigh: global(helper, leg.thigh)?,
            shin: global(helper, leg.shin)?,
            foot: global(helper, leg.foot)?,
        })
    }

    fn joints(&self) -> [Vec3; 3] {
        [self.thigh, self.shin, self.foot].map(|bone| bone.translation)
    }

    fn clip_foot(
        &self,
        side: usize,
        sole: f32,
        bind: Quat,
        pace: &Pace,
        placement: &Placement,
    ) -> ClipFoot {
        let Pace { rules, frame, .. } = pace;
        let scale = rules.units_per_metre;
        let ankle = self.foot.translation;
        let width = (if side == 0 { 0.5 } else { -0.5 }) * rules.ankle_width * scale;
        let across = (ankle - placement.origin).dot(placement.left);
        let narrowed = placement.left * ((width - across) * rules.narrowing * frame.weight);
        ClipFoot {
            at: (ankle + narrowed).xz(),
            aim: self.foot.rotation,
            flat: placement.yaw * bind,
            raised: (ankle.y - placement.origin.y - sole).max(0.0),
            lift: frame.lift[side] * scale,
            swing: frame.swing[side],
        }
    }

    /// Between which heights, over the clip's, the hips can be for this foot.
    fn hip_interval(
        &self,
        ankle: Vec3,
        shift: Vec3,
        knee: [f32; 2],
    ) -> Result<[f32; 2], WalkError> {
        let reach = ankle - self.thigh.translation - shift;
        hip_interval(self.lengths(), reach.xz().length_squared(), reach.y, knee)
    }

    fn lengths(&self) -> [f32; 2] {
        let [thigh, shin, foot] = self.joints();
        [thigh.distance(shin), shin.distance(foot)]
    }

    /// `target` with its ankle where the leg reaches it from the moved hips with the knee
    /// in its range.
    fn within_reach(&self, target: Footing, shift: Vec3, knee: [f32; 2]) -> Footing {
        let [farthest, nearest] = knee.map(|flexion| span_sq(self.lengths(), flexion).sqrt());
        let hip = self.thigh.translation + shift;
        let ankle = hip + (target.ankle - hip).clamp_length(nearest, farthest);
        Footing { ankle, ..target }
    }
}

fn global(helper: &TransformHelper, entity: Entity) -> Result<Transform, WalkError> {
    helper
        .compute_global_transform(entity)
        .map(|pose| pose.compute_transform())
        .map_err(|_| WalkError::MissingBone)
}

fn local(locals: &Query<&Transform>, entity: Entity) -> Result<Transform, WalkError> {
    locals
        .get(entity)
        .copied()
        .map_err(|_| WalkError::MissingBone)
}

impl WalkRig {
    /// Bind once before animation. max_sole is in world units, as in bind_legs.
    pub fn bind(
        model: Entity,
        roles: &RoleNames,
        max_sole: f32,
        children: &Query<&Children>,
        names: &Query<&Name>,
        helper: &TransformHelper,
    ) -> Result<Self, WalkError> {
        let (hips, legs) = bind_legs(model, roles, max_sole, children, names, helper)
            .ok_or(WalkError::MissingBone)?;
        let find = |role| {
            children
                .iter_descendants(model)
                .find(|&e| names.get(e).is_ok_and(|n| n.as_str() == roles.name(role)))
        };
        let spine = find(BoneRole::Chest).or_else(|| find(BoneRole::Spine));
        let base = global(helper, model)?.rotation.inverse();
        let foot = |leg: LegBones| -> Result<_, WalkError> {
            Ok(base * global(helper, leg.foot)?.rotation)
        };
        Ok(Self {
            model,
            hips: hips.ok_or(WalkError::MissingBone)?,
            legs,
            upper: [
                spine.ok_or(WalkError::MissingBone)?,
                find(BoneRole::UpperArmL).ok_or(WalkError::MissingBone)?,
                find(BoneRole::UpperArmR).ok_or(WalkError::MissingBone)?,
            ],
            foot_bind: [foot(legs[0])?, foot(legs[1])?],
            feet: [None; 2],
            height: None,
        })
    }

    pub fn reset(&mut self) {
        self.feet = [None; 2];
        self.height = None;
    }

    /// Which feet, the left one first, stand still where they landed.
    pub fn planted(&self) -> [bool; 2] {
        self.feet
            .map(|foot| foot.is_some_and(|foot| foot.is_down()))
    }

    /// Read all ten bones before any write. Apply the returned local transforms together.
    /// On error leave the clip; the feet stay where they were. For flight, reset and skip IK.
    pub fn pose(
        &mut self,
        rules: &WalkRules,
        frame: &WalkFrame,
        helper: &TransformHelper,
        locals: &Query<&Transform>,
        ground: impl Fn(Vec2) -> Option<Ground>,
    ) -> Result<[(Entity, Transform); 10], WalkError> {
        rules.validate()?;
        let placement = Placement::of(global(helper, self.model)?)?;
        let heading = Vec2::from_array(frame.heading);
        let pace = Pace {
            rules,
            frame,
            body: placement.origin.xz(),
            along: heading.try_normalize().unwrap_or(placement.forward.xz()),
        };
        let chains = [
            Chain::of(self.legs[0], helper)?,
            Chain::of(self.legs[1], helper)?,
        ];
        let feet = self.advance_feet(&pace, &placement, &chains, ground)?;
        let hips = global(helper, self.hips)?;
        let shift = self.hip_shift(&pace, &placement, &chains, &feet, hips.translation.y)?;

        let mut pelvis = local(locals, self.hips)?;
        let parent = hips.rotation * pelvis.rotation.inverse();
        pelvis.translation += (parent.inverse() * shift) * pelvis.scale / hips.scale;
        let mut output = [(self.hips, pelvis); 10];
        for (i, (chain, foot)) in chains.iter().zip(&feet).enumerate() {
            let bones = pose_leg(
                self.legs[i],
                chain,
                chain.within_reach(foot.shown, shift, rules.knee_range),
                shift,
                placement.forward,
                locals,
            )?;
            output[1 + i * 3..4 + i * 3].copy_from_slice(&bones);
        }
        let upper = self.pose_upper(frame, placement.left, helper, locals)?;
        output[7..].copy_from_slice(&upper);
        self.height = Some(hips.translation.y + shift.y);
        self.feet = feet.map(Some);
        Ok(output)
    }

    fn advance_feet(
        &self,
        pace: &Pace,
        placement: &Placement,
        chains: &[Chain; 2],
        ground: impl Fn(Vec2) -> Option<Ground>,
    ) -> Result<[Foot; 2], WalkError> {
        let advance = |side: usize, other: Option<Foot>| {
            let sole = self.legs[side].sole;
            let terrain = Terrain {
                pace,
                ground: &ground,
                side,
                sole,
            };
            let clip = chains[side].clip_foot(side, sole, self.foot_bind[side], pace, placement);
            let foot = match self.feet[side] {
                Some(foot) => foot,
                None => Foot::place(&clip, &terrain)?,
            };
            foot.advance(&clip, other.is_none_or(|foot| foot.is_down()), &terrain)
        };
        let first = advance(0, self.feet[1])?;
        Ok([first, advance(1, Some(first))?])
    }

    /// The common move of the hips and both thighs. The hips come down with the lower
    /// foothold and ease back, but never leave the heights the legs allow.
    fn hip_shift(
        &self,
        pace: &Pace,
        placement: &Placement,
        chains: &[Chain; 2],
        feet: &[Foot; 2],
        hips_y: f32,
    ) -> Result<Vec3, WalkError> {
        let Pace { rules, frame, .. } = pace;
        let scale = rules.units_per_metre;
        let sway = placement.left * (frame.sway * scale);
        let [low, high] = hip_limits(rules, sway, chains, feet)?;
        let lowest = feet
            .iter()
            .zip(&self.legs)
            .map(|(foot, leg)| foot.foothold() - leg.sole - placement.origin.y)
            .fold(0.0, f32::min);
        let wanted = frame.bob * scale + lowest.max(-rules.max_sink * scale);
        let step = rules.pelvis_speed * scale * frame.dt;
        let eased = self.height.map_or(wanted, |y| {
            let old = y - hips_y;
            wanted.clamp(old - step, old + step)
        });
        Ok(sway + Vec3::Y * eased.clamp(low, high))
    }

    fn pose_upper(
        &self,
        frame: &WalkFrame,
        left: Vec3,
        helper: &TransformHelper,
        locals: &Query<&Transform>,
    ) -> Result<[(Entity, Transform); 3], WalkError> {
        let [x, z] = frame.lean;
        let chest = Quat::from_scaled_axis(Vec3::new(z, frame.twist, -x));
        let arm = Quat::from_axis_angle(left, frame.arm);
        let turned = |entity: Entity, turn: Quat| -> Result<_, WalkError> {
            let mut bone = local(locals, entity)?;
            let parent = global(helper, entity)?.rotation * bone.rotation.inverse();
            bone.rotation = posed_bone(parent, bone.rotation, turn).normalize();
            Ok((entity, bone))
        };
        let [spine, arm_left, arm_right] = self.upper;
        Ok([
            turned(spine, chest)?,
            turned(arm_left, arm)?,
            turned(arm_right, arm.inverse())?,
        ])
    }
}

/// The heights, over the clip's, that the hips can have. The standing feet set them. A
/// stepping foot narrows them as far as that allows, and falls short of its target rather
/// than move a standing one.
fn hip_limits(
    rules: &WalkRules,
    sway: Vec3,
    chains: &[Chain; 2],
    feet: &[Foot; 2],
) -> Result<[f32; 2], WalkError> {
    let scale = rules.units_per_metre;
    let interval = |(chain, foot): (&Chain, &Foot)| {
        chain.hip_interval(foot.shown.ankle, sway, rules.knee_range)
    };
    let legs = move || chains.iter().zip(feet);
    let mut low = -rules.max_sink * scale;
    let mut high = rules.max_step * scale;
    for standing in legs().filter(|(_, foot)| foot.is_down()) {
        let [bottom, top] = interval(standing)?;
        low = low.max(bottom);
        high = high.min(top);
    }
    if low > high {
        return Err(WalkError::Unreachable);
    }
    // A stepping foot that no height reaches has nothing to add.
    let stepping = legs().filter(|(_, foot)| !foot.is_down());
    for [bottom, top] in stepping.filter_map(|leg| interval(leg).ok()) {
        high = top.clamp(low, high);
        low = bottom.clamp(low, high);
    }
    Ok([low, high])
}

fn pose_leg(
    leg: LegBones,
    chain: &Chain,
    target: Footing,
    shift: Vec3,
    forward: Vec3,
    locals: &Query<&Transform>,
) -> Result<[(Entity, Transform); 3], WalkError> {
    let [mut thigh, mut shin, mut foot] = [
        local(locals, leg.thigh)?,
        local(locals, leg.shin)?,
        local(locals, leg.foot)?,
    ];
    let joints = chain.joints().map(|joint| joint + shift);
    let turns = solve_toward_pole(joints, target.ankle, forward).ok_or(WalkError::Unreachable)?;
    [thigh.rotation, shin.rotation] = turn_joints(
        [chain.thigh.rotation, chain.shin.rotation],
        [thigh.rotation, shin.rotation],
        turns,
    );
    foot.rotation = aim_end(turns, chain.foot.rotation, foot.rotation, target.aim);
    Ok([(leg.thigh, thigh), (leg.shin, shin), (leg.foot, foot)])
}

#[cfg(test)]
mod tests;
