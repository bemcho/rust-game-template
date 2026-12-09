//! Spreading a model's upload over frames. Bevy's mesh allocator writes every
//! mesh extracted in a frame at once, whatever `RenderAssetBytesPerFrame`
//! says, so a 30-80 mesh model stalled one frame for 115-200 ms. Models load
//! held back in the main world instead, and `release_parts` hands their
//! meshes and images to the render world a few per frame
//! (`StreamRules::upload_bytes_per_frame`).

use std::collections::VecDeque;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::mesh::RenderMesh;
use bevy::render::render_asset::RenderAsset;
use bevy::render::texture::GpuImage;

use super::StreamSettings;
use super::residency::ModelParts;

/// A mesh or image of a model, still held back in the main world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Part {
    Mesh(AssetId<Mesh>),
    Image(AssetId<Image>),
}

/// Parts of loaded models waiting for their turn to upload, oldest model first.
#[derive(Resource, Default)]
pub(crate) struct UploadQueue(VecDeque<(&'static str, Part)>);

impl UploadQueue {
    /// Queues a measured model's parts behind the models before it.
    pub(super) fn push(&mut self, path: &'static str, parts: &ModelParts) {
        let meshes = parts.meshes.iter().map(|&id| Part::Mesh(id));
        let images = parts.images.iter().map(|&id| Part::Image(id));
        self.0.extend(meshes.chain(images).map(|part| (path, part)));
    }

    /// Drops an evicted model's parts that never went.
    pub(super) fn forget(&mut self, path: &'static str) {
        self.0.retain(|&(queued, _)| queued != path);
    }

    /// Takes this frame's parts: in order while they fit `budget` bytes, and
    /// always at least one, so every model keeps moving. `size` is a part's upload in bytes.
    pub(super) fn take(&mut self, budget: u64, size: impl Fn(Part) -> u64) -> Vec<Part> {
        let mut taken = Vec::new();
        let mut spent = 0;
        while let Some(&(_, part)) = self.0.front() {
            let bytes = size(part);
            if !taken.is_empty() && spent + bytes > budget {
                break;
            }
            self.0.pop_front();
            spent += bytes;
            taken.push(part);
        }
        taken
    }
}

/// Hands this frame's share of held-back model parts to the render world:
/// marked render-only, each is extracted next and leaves the main world.
pub(super) fn release_parts(
    settings: Res<StreamSettings>,
    mut queue: ResMut<UploadQueue>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
) {
    let size = |part| match part {
        Part::Mesh(id) => meshes.get(id).and_then(RenderMesh::byte_len).unwrap_or(0) as u64,
        Part::Image(id) => images.get(id).and_then(GpuImage::byte_len).unwrap_or(0) as u64,
    };
    for part in queue.take(settings.upload_bytes_per_frame, size) {
        match part {
            Part::Mesh(id) => {
                if let Some(mut mesh) = meshes.get_mut(id) {
                    mesh.asset_usage = RenderAssetUsages::RENDER_WORLD;
                }
            }
            Part::Image(id) => {
                if let Some(mut image) = images.get_mut(id) {
                    image.asset_usage = RenderAssetUsages::RENDER_WORLD;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::asset::AssetPath;
    use bevy::asset::uuid::Uuid;
    use bevy::mesh::{Indices, PrimitiveTopology};

    use super::*;

    const MB: u64 = 1 << 20;

    fn mesh_parts(n: u32) -> ModelParts {
        ModelParts {
            meshes: (0..n)
                .map(|i| AssetId::Uuid {
                    uuid: Uuid::from_u128(i as u128 + 1),
                })
                .collect(),
            images: Vec::new(),
        }
    }

    #[test]
    fn a_frame_takes_parts_in_order_while_they_fit() {
        let mut queue = UploadQueue::default();
        queue.push("a", &mesh_parts(5));
        let frame = queue.take(12 * MB, |_| 5 * MB);
        assert_eq!(frame.len(), 2, "two 5 MB parts fit 12 MB, a third does not");
        assert_eq!(queue.take(12 * MB, |_| 5 * MB).len(), 2);
        assert_eq!(queue.take(12 * MB, |_| 5 * MB).len(), 1);
        assert!(queue.take(12 * MB, |_| 5 * MB).is_empty());
    }

    #[test]
    fn a_part_larger_than_the_budget_still_goes_alone() {
        let mut queue = UploadQueue::default();
        queue.push("a", &mesh_parts(2));
        assert_eq!(queue.take(12 * MB, |_| 40 * MB).len(), 1);
        assert_eq!(queue.take(12 * MB, |_| 40 * MB).len(), 1);
    }

    #[test]
    fn an_evicted_model_leaves_the_queue() {
        let mut queue = UploadQueue::default();
        queue.push("a", &mesh_parts(3));
        queue.push("b", &mesh_parts(1));
        queue.forget("a");
        assert_eq!(
            queue.take(u64::MAX, |_| 0),
            mesh_parts(1)
                .meshes
                .into_iter()
                .map(Part::Mesh)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn released_meshes_turn_render_only_a_budget_at_a_time() {
        // 200k-vertex triangle lists of positions: 2.4 MB each, five per 12 MB.
        let big = || {
            Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::MAIN_WORLD,
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 200_000])
            .with_inserted_indices(Indices::U32(Vec::new()))
        };
        let mut meshes = Assets::<Mesh>::default();
        let ids: Vec<_> = (0..8).map(|_| meshes.add(big()).id()).collect();
        let mut app = App::new();
        let mut queue = UploadQueue::default();
        queue.push(
            "a",
            &ModelParts {
                meshes: ids.clone(),
                images: Vec::new(),
            },
        );
        app.insert_resource(meshes)
            .insert_resource(Assets::<Image>::default())
            .insert_resource(queue)
            .insert_resource(StreamSettings {
                cap_gb: None,
                assumed_card_gb: 6.0,
                upload_bytes_per_frame: 12 * MB,
                asset_path: AssetPath::from,
                noun: "model",
                nouns: "models",
            })
            .add_systems(Update, release_parts);
        let released = |app: &App| {
            let meshes = app.world().resource::<Assets<Mesh>>();
            ids.iter()
                .filter(|&&id| {
                    meshes.get(id).map(|mesh| mesh.asset_usage)
                        == Some(RenderAssetUsages::RENDER_WORLD)
                })
                .count()
        };

        assert_eq!(released(&app), 0, "loaded meshes stay in the main world");
        app.update();
        assert_eq!(released(&app), 5);
        app.update();
        assert_eq!(released(&app), 8);
    }
}
