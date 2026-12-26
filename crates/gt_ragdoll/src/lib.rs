//! A physical body for a skinned character, on Avian: it falls from the animated pose with
//! the character's own velocity and one bounded hit, its solved pose is written onto the
//! skin between solver ticks, its rest is measured, and an authored get-up takes it from
//! where it lies to the idle pose, fitted to the ground. The game owns when a character
//! falls and stands, its world's colliders and its animation: no plugin, no system.

mod body;
mod getup;
mod plugin;
mod rules;

pub use body::{
    ContactSample, GetUpKey, JointLimit, PartKind, PartShape, RagdollBody, RagdollPart,
};
pub use plugin::{
    CatchStep, Envelope, Push, Ragdoll, RagdollMetrics, RestWindow, Rise, RiseStep, getup_facing,
};
pub use rules::{RagdollRules, ResponseError, ResponseRules, RestRules};
