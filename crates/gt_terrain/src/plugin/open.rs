//! The render asset of open ground's tile geometry.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::TileGeometry;

impl TileGeometry {
    /// The render asset: a triangle list for the render world with `u16` indices, positions
    /// and normals. Insert the game's own attributes after.
    pub fn into_mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_indices(Indices::U16(self.indices))
    }
}

#[cfg(test)]
mod tests {
    use bevy::mesh::VertexAttributeValues;

    use super::*;

    #[test]
    fn into_mesh_keeps_the_geometry() {
        let positions: Vec<[f32; 3]> = (0..9).map(|i| [i as f32, 0.5 * i as f32, 1.0]).collect();
        let normals = vec![[0.0, 1.0, 0.0]; 9];
        let indices: Vec<u16> = (0..24).collect();
        let mesh = TileGeometry {
            positions: positions.clone(),
            normals: normals.clone(),
            indices: indices.clone(),
        }
        .into_mesh();

        assert_eq!(mesh.count_vertices(), 9);
        assert_eq!(mesh.indices(), Some(&Indices::U16(indices)));
        assert_eq!(mesh.asset_usage, RenderAssetUsages::RENDER_WORLD);
        let Some(VertexAttributeValues::Float32x3(read)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("positions present");
        };
        assert_eq!(read, &positions);
        let Some(VertexAttributeValues::Float32x3(read)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("normals present");
        };
        assert_eq!(read, &normals);
    }
}
