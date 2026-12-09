//! The Bevy and Avian side: the body on a skinned model, its get-up and its rest. No
//! plugin and no system; the game calls these from its own.

#[cfg(test)]
mod fixture;
mod rest;
mod rig;
mod rise;

pub use rest::RestWindow;
pub use rig::{Ragdoll, RagdollMetrics};
pub use rise::getup_facing;
