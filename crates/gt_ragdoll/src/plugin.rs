//! The Bevy and Avian side: the body on a skinned model, its get-up and its rest. No
//! plugin and no system; the game calls these from its own.

mod drive;
#[cfg(test)]
mod drive_tests;
mod fit;
#[cfg(test)]
mod fixture;
mod handover;
mod motion;
#[cfg(test)]
mod motion_tests;
mod response;
#[cfg(test)]
mod response_tests;
mod rest;
mod rig;
mod rise;

pub use drive::JointTarget;
pub use handover::{Rise, RiseStep};
pub use response::{CatchStep, Push};
pub use rest::RestWindow;
pub use rig::{Ragdoll, RagdollMetrics};
pub use rise::{Envelope, getup_facing};
