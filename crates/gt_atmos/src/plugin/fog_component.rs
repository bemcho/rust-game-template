//! The ground fog's per-camera component and the resources a game feeds it with. The
//! render pass that draws it joins in `plugin/fog.rs`.

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::ExtractComponent;
use bevy::render::extract_resource::ExtractResource;
use bevy::render::render_resource::ShaderType;

use crate::fog::{FOG_EXTRA, FOG_SOURCES, FogLook};

/// Per-camera fog parameters, uploaded as the shader's `GroundFog` uniform: seventeen
/// `vec4`s, 272 bytes, in this order. [`feed_ground_fog`](super::feed_ground_fog) writes
/// the lanes the weather and the sky own; [`GroundFog::new`] the ones the look owns; the
/// `extra` lanes are the game's, never read by the crate.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, ExtractComponent, ShaderType)]
#[extract_app(RenderApp)]
pub struct GroundFog {
    /// The fog field's origin (x, z), one over its extent, and a spare.
    pub field: Vec4,
    /// The fog tendency and the overview fade.
    pub weather: Vec4,
    /// The layer's top range (m) and its extinction range (1/m).
    pub shape: Vec4,
    /// The wind's drift (x, z) and the slow churn phase.
    pub wind: Vec4,
    /// The exposed sky light.
    pub ambient: Vec4,
    /// The box with no fog: centre (x, z) and half extents.
    pub clear_box: Vec4,
    /// The cover of the cloud layers (0-1) and how dark rain clouds grow.
    pub clouds: Vec4,
    /// The settled fog: its top range (m) and its extinction range (1/m), thin to dense.
    pub settled: Vec4,
    /// The dense sources' top (m above the ground, 0 while none gives off) and their
    /// extinction (1/m).
    pub source_look: Vec4,
    /// The dense sources the fog thickens over, each (x, z, radius, strength), none
    /// where the strength is 0.
    pub sources: [Vec4; FOG_SOURCES],
    /// The game's lanes: the crate never reads or writes them.
    pub extra: [Vec4; FOG_EXTRA],
}

impl GroundFog {
    /// A component with the lanes a [`FogLook`] fixes: the field, the layers' shape, the
    /// settled fog and the clear box. The rest is zero until the feed writes it.
    pub fn new(look: &FogLook) -> Self {
        Self {
            field: Vec4::new(
                look.field_origin[0],
                look.field_origin[1],
                1.0 / look.field_extent,
                0.0,
            ),
            shape: Vec4::from_array(look.shape()),
            settled: Vec4::from_array(look.settled()),
            clear_box: Vec4::from_array(look.clear_box),
            ..default()
        }
    }
}

/// Clears a camera's ground fog and clouds, for an interior: no extinction in the low
/// layer or the settled one, no clouds, no dense sources. The game's `extra` lanes are its
/// own to clear.
pub fn clear_ground_fog(fog: &mut GroundFog) {
    fog.shape.z = 0.0;
    fog.shape.w = 0.0;
    fog.settled.z = 0.0;
    fog.settled.w = 0.0;
    fog.clouds = Vec4::ZERO;
    fog.sources = [Vec4::ZERO; FOG_SOURCES];
}

/// Where the fog turns dense, set by the game and read by the feed.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct DenseFog {
    /// (x, z, radius, strength) of the nearest sources; strength 0 is none.
    pub sources: [Vec4; FOG_SOURCES],
}

/// The height of the ground under the view, written by the game each frame: the overview
/// fade is the camera's height above it. With `None` the feed writes nothing.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub struct ViewGround(pub Option<f32>);

/// The fog field's texture, shared with the render world: the surface height in two
/// halves (r and g), the affinity (b) and the settled share (a).
#[derive(Resource, Clone, ExtractResource)]
#[extract_app(RenderApp)]
pub struct FogField(pub Handle<Image>);

/// The game's overlay texture, which its own fragment reads (the crate's default one
/// ignores it); with none the pass binds a one-texel white image.
#[derive(Resource, Clone, ExtractResource)]
#[extract_app(RenderApp)]
pub struct FogOverlay(pub Handle<Image>);

/// What the fog pass is asked to draw: the fragment, and the layers' look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogPass {
    /// The fragment shader the pass draws with.
    pub fragment: FogFragment,
    /// The shape of the layers a camera sees.
    pub look: FogLook,
}

/// The fragment shader of the fog pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FogFragment {
    /// The crate's own: the ground fog and the clouds, composited by the ray's direction.
    Default,
    /// The game's, at this asset path: it imports the crate's library and adds its own
    /// terms through the overlay and the `extra` lanes.
    Path(&'static str),
}
