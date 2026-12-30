//! A physical body for a skinned character on Avian. A fall starts from the animated
//! pose with the character's velocity, optional limb motion and one bounded hit.
//! Optional joint drives let a character brace while the solver controls its motion.
//! The solved pose goes back onto the skin between ticks. Once the body rests,
//! an authored get-up returns it to idle on the ground. The game owns the timing,
//! animation and world colliders. This crate registers no plugin or system.

mod body;
mod getup;
mod plugin;
mod rules;

pub use body::{
    ContactSample, GetUpKey, JointLimit, PartKind, PartShape, RagdollBody, RagdollPart,
};
pub use plugin::{
    CatchStep, Envelope, JointTarget, Push, Ragdoll, RagdollMetrics, RestWindow, Rise, RiseStep,
    getup_facing,
};
pub use rules::{
    BallArc, JointDriveRules, MotionRules, RagdollRules, ResponseError, ResponseRules, RestRules,
};
