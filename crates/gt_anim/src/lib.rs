//! Helpers for skinned characters: a budget for visible rigs, freezing of unseen rigs, a bounded
//! two-bone solver and its joint write, foot contact and swing curves over a stride phase
//! kept by distance, the legs found by role names, and a role pose laid over the pose a body
//! was holding, each frame, and given back.

mod budget;
mod plugin;
mod roles;
mod step;
mod stride;
mod walk;

pub use budget::{RigCandidate, RigRange, select_rigs};
pub use plugin::{
    Ground, LegBones, OverlayPlugin, OverlayRig, OverlaySystems, OverlayTree, RoleBone, RolePose,
    SeenRigs, UnseenRig, UnseenRigPlugin, UnseenRigSystems, WalkRig, aim_end, bind_legs,
    capture_held, freeze_unseen_rigs, lay_bones, lay_roots, note_seen_rigs, posed_bone, posed_root,
    solve_leg, solve_two_link, tag_role_bones, turn_joints,
};
pub use roles::{BoneRole, RoleNames};
pub use stride::{FootCycle, Stance, StrideRules, advance_phase, contact_weight, swing_lift};

pub use walk::{WalkError, WalkFrame, WalkRules, WalkState};
