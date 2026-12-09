//! The ground of a big map: a height grid from one height function, its meshes,
//! its queries and a material that shows height and slope; and open ground, drawn from a
//! live height function past any fixed map.

mod flat;
mod heightfield;
mod layout;
mod mesh;
pub mod noise;
mod open;
mod plugin;
mod raycast;
mod stream;

pub use heightfield::Heightfield;
pub use layout::Layout;
pub use mesh::Tier;
pub use open::{GroundPatch, OpenGround, Rings, Stitch, TileGeometry, TileGrid, TileVertex};
pub use plugin::{
    Ground, GroundExtension, GroundMaterial, GroundParams, TerrainChunk, TerrainFocus,
    TerrainHeights, TerrainPlugin, TerrainStats, TerrainSystems,
};

/// What the crate's tests share.
#[cfg(test)]
mod testing {
    use crate::Layout;

    /// A map of two by two default tiles.
    pub fn small() -> Layout {
        Layout {
            size: 256.0,
            ..Layout::default()
        }
    }

    pub fn plane(p: [f32; 2]) -> f32 {
        0.5 * p[0] - 0.25 * p[1] + 3.0
    }

    pub fn bumpy(p: [f32; 2]) -> f32 {
        5.0 * (1.3 * p[0]).sin() * (0.7 * p[1]).cos()
    }

    pub fn close3(a: [f32; 3], b: [f32; 3], tolerance: f32) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() <= tolerance)
    }

    pub fn normalize(v: [f32; 3]) -> [f32; 3] {
        let length = v.iter().map(|c| c * c).sum::<f32>().sqrt();
        v.map(|c| c / length)
    }

    /// `count` points scattered over the map, the same ones on every run.
    pub fn pseudo_random_points(count: usize, layout: Layout) -> Vec<[f32; 2]> {
        let mut state: u32 = 0x9e37_79b9;
        let mut coordinate = move || {
            // xorshift32
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state as f32 / u32::MAX as f32 - 0.5) * layout.size
        };
        (0..count).map(|_| [coordinate(), coordinate()]).collect()
    }
}
