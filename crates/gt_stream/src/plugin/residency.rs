//! Which loaded models the render world has prepared: the back-channel from
//! the GPU to `StreamedModels`, and the size of a model before it gets there.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bevy::prelude::*;
use bevy::render::mesh::RenderMesh;
use bevy::render::render_asset::{RenderAsset, RenderAssets};
use bevy::render::texture::GpuImage;

/// The meshes and images one model uploads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelParts {
    pub meshes: Vec<AssetId<Mesh>>,
    pub images: Vec<AssetId<Image>>,
}

/// Models whose parts are on their way to the GPU, and those that arrived.
#[derive(Default)]
pub struct Residency {
    pub waiting: HashMap<&'static str, ModelParts>,
    pub ready: HashSet<&'static str>,
}

impl Residency {
    /// Forgets an evicted model, wherever it was.
    pub fn forget(&mut self, path: &'static str) {
        self.waiting.remove(path);
        self.ready.remove(path);
    }
}

/// `Residency`, shared by the main and render apps.
#[derive(Resource, Clone, Default)]
pub struct ModelResidency(pub Arc<Mutex<Residency>>);

impl ModelResidency {
    /// The shared state; a panic elsewhere while it was held leaves it usable.
    pub fn lock(&self) -> MutexGuard<'_, Residency> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The GPU bytes of a model's meshes (vertices and indices) and images
/// (texels, mips included), or `None` once any of them has moved to the GPU.
pub fn model_bytes(
    parts: &ModelParts,
    meshes: &Assets<Mesh>,
    images: &Assets<Image>,
) -> Option<u64> {
    let mut bytes = 0;
    for &id in &parts.meshes {
        let mesh = meshes.get(id)?;
        // `byte_len` panics on a mesh whose data went to the render world.
        if mesh.try_attributes().is_err() {
            return None;
        }
        bytes += RenderMesh::byte_len(mesh)? as u64;
    }
    for &id in &parts.images {
        bytes += GpuImage::byte_len(images.get(id)?)? as u64;
    }
    Some(bytes)
}

/// The model each image counts for: the first one measured with it. A map that many models wear is
/// on the GPU once.
#[derive(Default)]
pub struct ImageOwners(HashMap<AssetId<Image>, &'static str>);

impl ImageOwners {
    /// The bytes that `path` adds to the GPU: its `model_bytes` without the images that count for
    /// another model. Makes it the owner of the others, unless they cannot be measured.
    pub fn measure(
        &mut self,
        path: &'static str,
        parts: &ModelParts,
        meshes: &Assets<Mesh>,
        images: &Assets<Image>,
    ) -> Option<u64> {
        self.0.retain(|&id, _| images.contains(id));
        let counts_here = |id: &AssetId<Image>| self.0.get(id).is_none_or(|&owner| owner == path);
        let own = ModelParts {
            meshes: parts.meshes.clone(),
            images: parts.images.iter().copied().filter(counts_here).collect(),
        };
        let bytes = model_bytes(&own, meshes, images)?;
        self.0.extend(own.images.into_iter().map(|id| (id, path)));
        Some(bytes)
    }
}

/// Moves each waiting model whose meshes and images are all ready into `ready`.
pub fn settle(
    residency: &mut Residency,
    mesh_ready: impl Fn(AssetId<Mesh>) -> bool,
    image_ready: impl Fn(AssetId<Image>) -> bool,
) {
    let Residency { waiting, ready } = residency;
    waiting.retain(|&path, parts| {
        let on_gpu = parts.meshes.iter().all(|&id| mesh_ready(id))
            && parts.images.iter().all(|&id| image_ready(id));
        if on_gpu {
            ready.insert(path);
        }
        !on_gpu
    });
}

/// Render world: marks the models whose every part the render world has prepared.
pub fn publish_residency(
    residency: Res<ModelResidency>,
    meshes: Res<RenderAssets<RenderMesh>>,
    images: Res<RenderAssets<GpuImage>>,
) {
    let mut residency = residency.lock();
    if residency.waiting.is_empty() {
        return;
    }
    settle(
        &mut residency,
        |id| meshes.get(id).is_some(),
        |id| images.get(id).is_some(),
    );
}

#[cfg(test)]
mod tests {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

    use super::*;

    fn parts(meshes: &[AssetId<Mesh>], images: &[AssetId<Image>]) -> ModelParts {
        ModelParts {
            meshes: meshes.to_vec(),
            images: images.to_vec(),
        }
    }

    #[test]
    fn settle_moves_models_whose_parts_are_all_on_the_gpu() {
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let m1 = meshes.add(Mesh::from(Cuboid::default())).id();
        let m2 = meshes.add(Mesh::from(Cuboid::default())).id();
        let i1 = images.add(Image::default()).id();
        let i2 = images.add(Image::default()).id();
        let mut residency = Residency::default();
        residency.waiting.insert("a", parts(&[m1], &[i1, i2]));
        residency.waiting.insert("b", parts(&[m2], &[]));

        settle(&mut residency, |m| [m1, m2].contains(&m), |i| i == i1);

        assert_eq!(residency.ready, HashSet::from(["b"]));
        assert!(residency.waiting.contains_key("a"));
        assert!(!residency.waiting.contains_key("b"));
    }

    #[test]
    fn model_bytes_counts_vertices_indices_and_texels() {
        let mesh = Mesh::from(Cuboid::default());
        let image = Image::new_fill(
            Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[0; 4],
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        let expected = RenderMesh::byte_len(&mesh).unwrap_or(0) + 64;
        assert!(expected > 64, "the cube has vertices");
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let parts = parts(&[meshes.add(mesh).id()], &[images.add(image).id()]);

        assert_eq!(model_bytes(&parts, &meshes, &images), Some(expected as u64));
    }

    /// 64 bytes of texels.
    fn small_map() -> Image {
        Image::new_fill(
            Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[0; 4],
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        )
    }

    #[test]
    fn a_map_two_models_share_counts_for_the_first_alone() {
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let cube = Mesh::from(Cuboid::default());
        let cube_bytes = RenderMesh::byte_len(&cube).unwrap_or(0) as u64;
        let shared = images.add(small_map());
        let (one, two) = (meshes.add(cube.clone()), meshes.add(cube));
        let mut owners = ImageOwners::default();

        let first = parts(&[one.id()], &[shared.id()]);
        let second = parts(&[two.id()], &[shared.id()]);

        assert_eq!(
            owners.measure("first", &first, &meshes, &images),
            Some(cube_bytes + 64)
        );
        assert_eq!(
            owners.measure("second", &second, &meshes, &images),
            Some(cube_bytes)
        );
    }

    #[test]
    fn three_models_in_one_map_hold_it_once_and_not_three_times() {
        let meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let shared = images.add(small_map());
        let worn = parts(&[], &[shared.id()]);
        let mut owners = ImageOwners::default();

        let alone = model_bytes(&worn, &meshes, &images).unwrap_or(0);
        let together: u64 = ["first", "second", "third"]
            .into_iter()
            .filter_map(|path| owners.measure(path, &worn, &meshes, &images))
            .sum();

        assert_eq!(alone * 3, 192, "each measured alone, as the books once did");
        assert_eq!(together, 64);
    }

    #[test]
    fn a_model_in_a_map_already_on_the_gpu_is_still_measured() {
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let cube = Mesh::from(Cuboid::default());
        let cube_bytes = RenderMesh::byte_len(&cube).unwrap_or(0) as u64;
        let late = meshes.add(cube);
        let shared = images.add(small_map());
        let mut owners = ImageOwners::default();
        owners.measure("first", &parts(&[], &[shared.id()]), &meshes, &images);

        if let Some(mut map) = images.get_mut(&shared) {
            map.data = None;
        }

        let second = parts(&[late.id()], &[shared.id()]);
        assert_eq!(
            owners.measure("second", &second, &meshes, &images),
            Some(cube_bytes)
        );
    }

    #[test]
    fn a_map_its_last_wearer_dropped_counts_for_the_next_model_that_brings_it() {
        let meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut owners = ImageOwners::default();
        let gone = images.add(small_map());
        owners.measure("first", &parts(&[], &[gone.id()]), &meshes, &images);
        images.remove(&gone);

        let again = images.add(small_map());
        let second = parts(&[], &[again.id()]);
        assert_eq!(
            owners.measure("second", &second, &meshes, &images),
            Some(64)
        );
    }

    #[test]
    fn a_model_measured_again_keeps_the_maps_it_owned() {
        let meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let shared = images.add(small_map());
        let worn = parts(&[], &[shared.id()]);
        let mut owners = ImageOwners::default();

        owners.measure("first", &worn, &meshes, &images);
        owners.measure("second", &worn, &meshes, &images);

        assert_eq!(owners.measure("first", &worn, &meshes, &images), Some(64));
    }

    #[test]
    fn a_model_that_cannot_be_measured_owns_nothing() {
        let meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let shared = images.add(small_map());
        let moved = images.add(Image {
            data: None,
            ..default()
        });
        let mut owners = ImageOwners::default();

        let first = parts(&[], &[shared.id(), moved.id()]);
        assert_eq!(owners.measure("first", &first, &meshes, &images), None);

        let second = parts(&[], &[shared.id()]);
        assert_eq!(
            owners.measure("second", &second, &meshes, &images),
            Some(64)
        );
    }

    #[test]
    fn model_bytes_is_unknown_once_a_mesh_has_moved_to_the_gpu() {
        let mut mesh = Mesh::from(Cuboid::default());
        let _ = mesh.take_gpu_data();
        let mut meshes = Assets::<Mesh>::default();
        let images = Assets::<Image>::default();
        let parts = parts(&[meshes.add(mesh).id()], &[]);

        assert_eq!(model_bytes(&parts, &meshes, &images), None);
    }

    #[test]
    fn model_bytes_is_unknown_once_an_image_has_moved_to_the_gpu() {
        let meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let uploaded = Image {
            data: None,
            ..default()
        };
        let parts = parts(&[], &[images.add(uploaded).id()]);

        assert_eq!(model_bytes(&parts, &meshes, &images), None);
    }
}
