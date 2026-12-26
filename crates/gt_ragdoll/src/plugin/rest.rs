//! Rest measured over a window of solver ticks.

use bevy::prelude::*;

use super::rig::Ragdoll;
use crate::rules::{ResponseError, ResponseRules, RestRules};

/// Rest measured over a window: each sample must be supported and slow, and no part may
/// drift from where it was when the window opened. Moving resets it.
///
/// It requires sustained, supported pose stability. Instantaneous velocity is still a hard
/// safety guard; low-amplitude contact jitter is judged by the actual segment envelopes
/// over the whole dwell, not its angular derivative.
#[derive(Clone, Debug, Default)]
pub struct RestWindow {
    rules: RestRules,
    elapsed: f32,
    anchor: Vec<(Vec3, Quat)>,
    held: Vec<(Vec3, Quat)>,
}

impl RestWindow {
    pub fn new(rules: RestRules) -> Self {
        Self {
            rules,
            ..Self::default()
        }
    }

    /// One solver tick: `true` and `elapsed` grows while at rest; `false` resets it.
    pub fn observe(&mut self, ragdoll: &Ragdoll, world: &World, dt: f32) -> bool {
        if self.anchor.is_empty() {
            self.anchor = ragdoll.rest_pose();
        }
        let (linear, angular) = ragdoll.speed(world);
        let (core, limbs) = ragdoll.rest_pose_change(&self.anchor);
        if self
            .rules
            .admits(ragdoll.supported(world), linear, angular, core, limbs)
        {
            self.elapsed += dt;
            true
        } else {
            self.elapsed = 0.0;
            self.anchor.clear();
            self.held.clear();
            false
        }
    }

    /// Draw one sampled pose until supported rest breaks. Keep observing the
    /// solver each tick even when the displayed body is held. Returns true on hold.
    pub fn write_pose(
        &mut self,
        rig: &Ragdoll,
        world: &mut World,
        alpha: f32,
        rules: &ResponseRules,
    ) -> Result<bool, ResponseError> {
        rules.validate()?;
        if rig.bodies.is_empty() || (!self.held.is_empty() && self.held.len() != rig.bodies.len()) {
            return Err(ResponseError::MissingBody);
        }
        if self.elapsed < rules.settle_seconds {
            rig.write_pose(world, alpha);
            return Ok(false);
        }
        if self.held.is_empty() {
            self.held = rig.rest_pose();
        }
        rig.write_samples(world, self.held.iter().copied());
        Ok(true)
    }

    /// Seconds at rest so far.
    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }

    /// The parts' poses when the window opened.
    pub fn anchor(&self) -> &[(Vec3, Quat)] {
        &self.anchor
    }
}
