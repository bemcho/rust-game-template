//! Limbs cut to the bones of the model that carries them.

use super::rig::{Ragdoll, global};
use crate::{PartShape, ResponseError};
use bevy::prelude::*;

/// A foot joint this far below the root's plane still stands on it, in model units.
const ON_THE_GROUND: f32 = 1e-4;

/// Where a limb's capsule ends, and the contact sample that says so, if one does.
struct LimbEnd {
    at: Vec3,
    contact: Option<usize>,
}

impl Ragdoll {
    /// Each capsule ends at the next joint of the bind pose, and the last one of a leg at
    /// the ground the model stands on, which the samples of a foot touch as well. Every
    /// foot has to end a leg.
    pub(super) fn fit_limbs(&mut self, world: &World) -> Result<(), ResponseError> {
        self.fit_feet(world)?;
        let mut ending = vec![false; self.body.contacts.len()];
        for index in 0..self.body.parts.len() {
            let part = &self.body.parts[index];
            let PartShape::Capsule { radius, .. } = part.shape else {
                continue;
            };
            let Some(end) = self.limb_end(world, index)? else {
                continue;
            };
            if let Some(contact) = end.contact {
                ending[contact] = true;
            }
            let bone = self.bone(world, part.bone)?.affine().inverse();
            let end = bone.transform_point3(end.at);
            let length = end.y.abs();
            if length <= 2.0 * radius {
                return Err(ResponseError::InvalidBody);
            }
            let part = &mut self.body.parts[index];
            part.center = (end * 0.5).to_array();
            part.shape = PartShape::Capsule { radius, length };
        }
        let mut contacts = self.body.contacts.iter().zip(ending);
        if contacts.any(|(contact, ends_a_limb)| contact.foot && !ends_a_limb) {
            return Err(ResponseError::UnfittedFoot);
        }
        Ok(())
    }

    /// The samples of a foot reach down to the ground.
    fn fit_feet(&mut self, world: &World) -> Result<(), ResponseError> {
        for index in 0..self.body.contacts.len() {
            let contact = &self.body.contacts[index];
            if contact.foot {
                let foot = self.bone(world, contact.bone)?.compute_transform();
                let sole = self.ground_under(world, foot.translation)?;
                self.body.contacts[index].radius = foot.translation.distance(sole) / foot.scale.x;
            }
        }
        Ok(())
    }

    /// The next part's joint or, on the last part of an arm or a leg, the hand or the
    /// ground under the foot that hangs from it. `None` for a capsule that ends in nothing
    /// the body names.
    fn limb_end(&self, world: &World, index: usize) -> Result<Option<LimbEnd>, ResponseError> {
        let parts = &self.body.parts;
        if let Some(next) = parts.iter().find(|part| part.parent == Some(index)) {
            let at = self.bone(world, next.bone)?.translation();
            return Ok(Some(LimbEnd { at, contact: None }));
        }
        if parts[index].kind.core() {
            return Ok(None);
        }
        let limb = self.bind[parts[index].bone].0;
        let hanging = self
            .body
            .contacts
            .iter()
            .position(|contact| hangs_from(world, self.bind[contact.bone].0, limb));
        let Some(found) = hanging else {
            return Ok(None);
        };
        let contact = &self.body.contacts[found];
        let tip = self.bone(world, contact.bone)?.translation();
        let at = if contact.foot {
            self.ground_under(world, tip)?
        } else {
            tip
        };
        Ok(Some(LimbEnd {
            at,
            contact: Some(found),
        }))
    }

    /// The bind pose stands on the plane through the character root.
    fn ground_under(&self, world: &World, point: Vec3) -> Result<Vec3, ResponseError> {
        let root = global(world, self.root).ok_or(ResponseError::MissingBone)?;
        let local = root.affine().inverse().transform_point3(point);
        if local.y < -ON_THE_GROUND {
            return Err(ResponseError::FootBelowRoot);
        }
        Ok(root.transform_point(local.with_y(0.0)))
    }

    fn bone(&self, world: &World, index: usize) -> Result<GlobalTransform, ResponseError> {
        global(world, self.bind[index].0).ok_or(ResponseError::MissingBone)
    }
}

/// Whether `ancestor` is above `entity` in the hierarchy.
fn hangs_from(world: &World, entity: Entity, ancestor: Entity) -> bool {
    std::iter::successors(Some(entity), |&child| {
        world.get::<ChildOf>(child).map(ChildOf::parent)
    })
    .skip(1)
    .any(|above| above == ancestor)
}
