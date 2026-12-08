//! The chunks while playing: fine meshes around the foci, coarse ones elsewhere.

use std::collections::{HashMap, HashSet};

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};

use super::{TerrainChunk, TerrainFocus, TerrainHeights, TerrainStats};
use crate::mesh::{MeshData, tile_mesh};
use crate::stream::{Focus, wanted_tiles};
use crate::{Heightfield, Tier};

/// The plugin's settings for fine meshes.
#[derive(Resource)]
pub(super) struct UploadConfig {
    pub per_frame: usize,
    pub casts_shadows: bool,
}

/// The mesh a chunk goes back to when its fine one is dropped.
#[derive(Component)]
pub(super) struct CoarseMesh(pub Handle<Mesh>);

/// What the streaming works on, from the moment the chunks exist.
#[derive(Resource)]
pub(super) struct Streaming {
    /// The chunk of every tile.
    chunks: HashMap<[u32; 2], Entity>,
    /// The tiles that want a fine mesh, nearest to a focus first.
    wanted: Vec<[u32; 2]>,
    /// The fine meshes being built, or built and waiting to be uploaded.
    pub pending: HashMap<[u32; 2], Task<MeshData>>,
}

impl Streaming {
    pub fn new(chunks: HashMap<[u32; 2], Entity>) -> Self {
        Self {
            chunks,
            wanted: Vec::new(),
            pending: HashMap::new(),
        }
    }
}

/// The render asset of a tile's mesh.
pub(super) fn chunk_mesh(data: MeshData) -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, data.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals)
    .with_inserted_indices(Indices::U16(data.indices))
}

/// Sends the chunks that are no longer wanted back to their coarse mesh, and
/// starts the fine meshes that are missing.
pub(super) fn retarget(
    mut commands: Commands,
    heights: Res<TerrainHeights>,
    foci: Query<(&GlobalTransform, &TerrainFocus)>,
    mut streaming: ResMut<Streaming>,
    mut chunks: Query<(Entity, &mut TerrainChunk, &mut Mesh3d, &CoarseMesh)>,
) {
    let foci: Vec<Focus> = foci
        .iter()
        .map(|(transform, focus)| {
            let at = transform.translation();
            Focus {
                at: [at.x, at.z],
                radius: focus.radius,
            }
        })
        .collect();
    let fine: HashSet<[u32; 2]> = chunks
        .iter()
        .filter(|(_, chunk, ..)| chunk.tier == Tier::Fine)
        .map(|(_, chunk, ..)| chunk.tile)
        .collect();
    // A tile being built is held on to like a fine one, or a focus resting on
    // the line would cancel and restart its task over and over.
    let held = fine
        .iter()
        .chain(streaming.pending.keys())
        .copied()
        .collect();
    let wanted = wanted_tiles(heights.layout(), &foci, &held);
    let keep: HashSet<[u32; 2]> = wanted.iter().copied().collect();

    for (entity, mut chunk, mut mesh, coarse) in &mut chunks {
        if chunk.tier == Tier::Fine && !keep.contains(&chunk.tile) {
            chunk.tier = Tier::Coarse;
            mesh.0 = coarse.0.clone();
            commands.entity(entity).insert(NotShadowCaster);
        }
    }
    // Dropping a task cancels it.
    streaming.pending.retain(|tile, _| keep.contains(tile));
    for &tile in wanted.iter().filter(|tile| !fine.contains(*tile)) {
        streaming
            .pending
            .entry(tile)
            .or_insert_with(|| build_fine(heights.0.clone(), tile));
    }
    streaming.wanted = wanted;
}

fn build_fine(field: Heightfield, tile: [u32; 2]) -> Task<MeshData> {
    AsyncComputeTaskPool::get().spawn(async move { tile_mesh(&field, tile, Tier::Fine) })
}

/// Uploads finished fine meshes, nearest first, up to the cap for a frame.
pub(super) fn upload(
    mut commands: Commands,
    config: Res<UploadConfig>,
    mut streaming: ResMut<Streaming>,
    mut chunks: Query<(&mut TerrainChunk, &mut Mesh3d)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut stats: ResMut<TerrainStats>,
) {
    let Streaming {
        chunks: entities,
        wanted,
        pending,
    } = &mut *streaming;
    let mut uploads = 0;
    for tile in wanted.iter() {
        if uploads == config.per_frame {
            break;
        }
        // A tile that is still building does not hold back the ones after it.
        let Some(data) = pending.get_mut(tile).and_then(check_ready) else {
            continue;
        };
        pending.remove(tile);
        let entity = entities[tile];
        let Ok((mut chunk, mut mesh)) = chunks.get_mut(entity) else {
            continue;
        };
        chunk.tier = Tier::Fine;
        mesh.0 = meshes.add(chunk_mesh(data));
        if config.casts_shadows {
            commands.entity(entity).remove::<NotShadowCaster>();
        }
        uploads += 1;
    }
    stats.set_if_neq(TerrainStats {
        fine_tiles: chunks
            .iter()
            .filter(|(chunk, _)| chunk.tier == Tier::Fine)
            .count(),
        fine_pending: pending.len(),
    });
}
