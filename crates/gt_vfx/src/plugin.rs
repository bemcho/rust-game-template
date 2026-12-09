//! The Bevy side: the blast's plugin and the glam maths of the bends and the blast's motion. The
//! bends have no system: call them where your game decides.

use std::sync::Arc;

use bevy::prelude::*;
use bevy::transform::TransformSystems;

use crate::blast::BlastLook;

mod blasts;
mod deform;
mod mesh;
mod particle;
#[cfg(test)]
mod samples;

pub use blasts::{BlastRoot, clear_blasts};
pub use deform::{Bounds, Deformation, Footprint, sag, scorch, squash, twist};
pub use mesh::{VertexData, deformed_mesh};
pub use particle::{Particle, Smoulder};

/// Sets off a blast at `at`, scaled to a body `size` metres tall. Each blast in a run is
/// numbered from 1, and its number fixes every part.
#[derive(Message, Clone, Copy, Debug)]
pub struct Blast {
    pub at: Vec3,
    pub size: f32,
}

/// In `PostUpdate`, before transform propagation: sets off the blasts sent, gives off wisps,
/// moves every part. Gate it on your running state; order it after your systems that write
/// [`Blast`].
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VfxSystems;

/// Blasts and the wisps of smouldering wrecks.
#[derive(Clone)]
pub struct VfxPlugin {
    pub look: BlastLook,
    /// The height the sparks and shards meet at world (x, z): a pure function, called for every
    /// part each frame.
    pub ground: Arc<dyn Fn([f32; 2]) -> f32 + Send + Sync>,
}

impl VfxPlugin {
    /// The stock look on `ground`, the height at world (x, z): a pure function, called for every
    /// part each frame.
    pub fn new(ground: impl Fn([f32; 2]) -> f32 + Send + Sync + 'static) -> Self {
        Self {
            look: BlastLook::default(),
            ground: Arc::new(ground),
        }
    }
}

impl Plugin for VfxPlugin {
    fn build(&self, app: &mut App) {
        if let Err(error) = self.look.validate() {
            panic!("VfxPlugin.look: {error}");
        }
        app.insert_resource(blasts::Ground(self.ground.clone()))
            .insert_resource(blasts::Look(self.look))
            .add_message::<Blast>()
            .add_systems(Startup, blasts::prepare_blast_kit)
            .configure_sets(PostUpdate, VfxSystems.before(TransformSystems::Propagate))
            .add_systems(
                PostUpdate,
                (
                    blasts::set_off_blasts,
                    blasts::give_off_wisps,
                    blasts::burn_blasts,
                )
                    .chain()
                    .in_set(VfxSystems),
            );
    }
}
