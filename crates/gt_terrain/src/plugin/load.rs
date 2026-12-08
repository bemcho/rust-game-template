//! The load job: the heights and the coarse meshes, built in the background.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::light::NotShadowCaster;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};

use super::chunks::{CoarseMesh, Streaming, chunk_mesh};
use super::{TerrainChunk, TerrainHeights};
use crate::heightfield::{Repaired, row_chunks, sample_rows};
use crate::mesh::{MeshData, tile_mesh};
use crate::{Heightfield, Layout, Tier};

/// What the terrain is built from.
#[derive(Resource)]
pub(super) struct Source {
    pub layout: Layout,
    pub height: Arc<dyn Fn([f32; 2]) -> f32 + Send + Sync>,
}

/// The build in progress.
#[derive(Resource)]
pub(super) struct Load {
    task: Task<Built>,
    started: Instant,
}

struct Built {
    field: Heightfield,
    repaired: Repaired,
    coarse: Vec<([u32; 2], MeshData)>,
}

pub(super) fn start(mut commands: Commands, source: Res<Source>) {
    let started = Instant::now();
    let pool = AsyncComputeTaskPool::get();
    let layout = source.layout;
    // One task per tile row: every sample is independent of the others.
    let rows = row_chunks(&layout)
        .into_iter()
        .map(|rows| {
            let height = source.height.clone();
            pool.spawn(async move { sample_rows(&layout, &*height, rows) })
        })
        .collect();
    let task = pool.spawn(build(layout, rows));
    commands.insert_resource(Load { task, started });
}

/// Joins the sampled rows into the grid, then builds every coarse mesh.
async fn build(layout: Layout, rows: Vec<Task<Vec<f32>>>) -> Built {
    let side = layout.samples_per_side();
    let mut samples = Vec::with_capacity(side * side);
    for row in rows {
        samples.extend(row.await);
    }
    let (field, repaired) = Heightfield::from_samples(layout, samples);
    let tiles = layout.tiles_per_side();
    let coarse = (0..tiles)
        .flat_map(|z| (0..tiles).map(move |x| [x, z]))
        .map(|tile| (tile, tile_mesh(&field, tile, Tier::Coarse)))
        .collect();
    Built {
        field,
        repaired,
        coarse,
    }
}

/// Once the build is done, puts the ground into the world, all in one frame.
pub(super) fn finish(
    mut commands: Commands,
    mut load: ResMut<Load>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let Some(built) = check_ready(&mut load.task) else {
        return;
    };
    let layout = *built.field.layout();
    let mut chunks = HashMap::new();
    for (tile, data) in built.coarse {
        let mesh = meshes.add(chunk_mesh(data));
        let [x, z] = layout.tile_min(tile);
        let chunk = commands.spawn((
            TerrainChunk {
                tile,
                tier: Tier::Coarse,
            },
            Mesh3d(mesh.clone()),
            CoarseMesh(mesh),
            NotShadowCaster,
            Transform::from_xyz(x, 0.0, z),
        ));
        chunks.insert(tile, chunk.id());
    }

    let side = layout.samples_per_side();
    info!(
        "Terrain: {} samples built in {} ms",
        side * side,
        load.started.elapsed().as_millis()
    );
    if let Some([x, z]) = built.repaired.first {
        warn!(
            "Terrain: {} height samples were not finite and became 0 (first at x {x}, z {z})",
            built.repaired.count
        );
    }
    commands.insert_resource(Streaming::new(chunks));
    commands.insert_resource(TerrainHeights(built.field));
    commands.remove_resource::<Load>();
}
