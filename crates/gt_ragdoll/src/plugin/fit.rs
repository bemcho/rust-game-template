//! Limbs cut to the bones of the model that carries them.

use super::rig::{Ragdoll, global};
use crate::{ContactSample, PartShape, ResponseError};
use bevy::prelude::*;

impl Ragdoll {
    /// Each capsule ends at the next joint of the bind pose, and the last one of a leg at
    /// the ground the model stands on, which the samples of a foot touch as well.
    pub(super) fn fit_limbs(&mut self, world: &World) -> Result<(), ResponseError> {
        for index in 0..self.body.contacts.len() {
            let contact = &self.body.contacts[index];
            if contact.foot {
                let foot = self.bone(world, contact.bone)?.compute_transform();
                let sole = self.ground_under(world, foot.translation)?;
                self.body.contacts[index].radius = foot.translation.distance(sole) / foot.scale.x;
            }
        }
        for index in 0..self.body.parts.len() {
            let part = &self.body.parts[index];
            let PartShape::Capsule { radius, .. } = part.shape else {
                continue;
            };
            let Some(end) = self.limb_end(world, index)? else {
                continue;
            };
            let bone = self.bone(world, part.bone)?.affine().inverse();
            let end = bone.transform_point3(end);
            let length = end.y.abs();
            if length <= 2.0 * radius {
                return Err(ResponseError::InvalidBody);
            }
            let part = &mut self.body.parts[index];
            part.center = (end * 0.5).to_array();
            part.shape = PartShape::Capsule { radius, length };
        }
        Ok(())
    }

    /// The next part's joint or, on the last part, the hand or the ground under the foot.
    /// `None` for a limb that ends in nothing the body names.
    fn limb_end(&self, world: &World, index: usize) -> Result<Option<Vec3>, ResponseError> {
        let parts = &self.body.parts;
        if let Some(next) = parts.iter().find(|part| part.parent == Some(index)) {
            return Ok(Some(self.bone(world, next.bone)?.translation()));
        }
        let limb = self.bind[parts[index].bone].0;
        let on_limb = |contact: &&ContactSample| {
            world
                .get::<ChildOf>(self.bind[contact.bone].0)
                .is_some_and(|parent| parent.parent() == limb)
        };
        let Some(contact) = self.body.contacts.iter().find(on_limb) else {
            return Ok(None);
        };
        let tip = self.bone(world, contact.bone)?.translation();
        if contact.foot {
            self.ground_under(world, tip).map(Some)
        } else {
            Ok(Some(tip))
        }
    }

    /// The bind pose stands on the plane through the character root.
    fn ground_under(&self, world: &World, point: Vec3) -> Result<Vec3, ResponseError> {
        let root = global(world, self.root).ok_or(ResponseError::MissingBone)?;
        let local = root.affine().inverse().transform_point3(point);
        Ok(root.transform_point(local.with_y(0.0)))
    }

    fn bone(&self, world: &World, index: usize) -> Result<GlobalTransform, ResponseError> {
        global(world, self.bind[index].0).ok_or(ResponseError::MissingBone)
    }
}
