//! Loading the models `StreamedModels` admits: held back in the main world until
//! measured, handed to the render world a few parts per frame (`upload`), and
//! confirmed resident by the render world (`residency`), within a budget that
//! follows the driver's VRAM reading (`vram`).

mod models;
mod ram;
mod recovery;
mod residency;
mod upload;
mod vram;

use std::collections::HashSet;

use bevy::asset::{AssetPath, LoadState, RecursiveDependencyLoadState};
use bevy::ecs::system::SystemParam;
use bevy::gltf::{Gltf, GltfMaterial, GltfMesh};
use bevy::prelude::*;
use bevy::render::{Render, RenderApp, RenderSystems};

use crate::budget::{fallback_budget, gb};
use crate::ledger::{Note, RelocationEnd, StreamRules};

pub use models::StreamedModels;
pub use ram::{RAM_SOURCE, RamFiles, from_ram};
#[cfg(not(target_arch = "wasm32"))]
pub use ram::{RamDir, RamFill, RamFillPlugin};
pub use recovery::recover_from_out_of_memory;
use residency::{ImageOwners, ModelParts, ModelResidency, publish_residency};
use upload::{UploadQueue, release_parts};
use vram::track_vram;
pub use vram::{read_metal_working_set, read_vram};

/// Loads the models `StreamedModels` admits, held back in the main world until
/// measured, hands them to the render world a few parts a frame, learns when they
/// are resident, and keeps the budget on the driver's live VRAM reading. Add it
/// after `DefaultPlugins` (it needs the render sub-app for residency).
pub struct StreamPlugin<S: States> {
    /// Readings, residency and admission run only in this state.
    pub run_in: S,
    pub rules: StreamRules,
    /// The card size the budget assumes until the driver reports one, and for good
    /// where it cannot. Default 6.
    pub assumed_card_gb: f32,
    /// What the rest of the game and the desktop hold, for that budget only (a live
    /// reading measures the game itself). Default 3.
    pub fallback_rest_gb: f32,
    /// The player's cap on the VRAM the game uses; `None` takes what the driver allows.
    pub vram_cap_gb: Option<f32>,
    /// The game starts behind a loading screen: every admission leaves
    /// `rules.headroom_gb` free until `StreamedModels::entered`.
    pub entering: bool,
    /// Where a model's path loads from (an asset source of the game's, say).
    pub asset_path: fn(&'static str) -> AssetPath<'static>,
    /// What the log lines call one model and several.
    pub log_noun: &'static str,
    pub log_nouns: &'static str,
}

impl<S: States> StreamPlugin<S> {
    /// Defaults: the default rules, a 6 GB card holding 3 GB of the rest, no cap,
    /// no loading screen, paths as given, "model"/"models".
    pub fn new(run_in: S) -> Self {
        Self {
            run_in,
            rules: StreamRules::default(),
            assumed_card_gb: 6.0,
            fallback_rest_gb: 3.0,
            vram_cap_gb: None,
            entering: false,
            asset_path: AssetPath::from,
            log_noun: "model",
            log_nouns: "models",
        }
    }
}

/// Every system of the plugin, in `First`, `Update` and `Last`: order yours before
/// or after it.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StreamSystems;

/// A model moving on or off the GPU.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub enum StreamTraffic {
    /// Admitted: its file starts loading, seconds before it lands.
    Loading(&'static str),
    /// Dropped from the GPU.
    Left(&'static str),
    /// First frame on the GPU: the frame before paid its upload.
    Landed(&'static str),
}

/// The plugin's settings the systems and the error handler read.
#[derive(Resource, Clone, Copy)]
pub(crate) struct StreamSettings {
    pub(crate) cap_gb: Option<f32>,
    pub(crate) assumed_card_gb: f32,
    /// From the plugin's rules, so `release_parts` need not read `StreamedModels`.
    pub(crate) upload_bytes_per_frame: u64,
    pub(crate) asset_path: fn(&'static str) -> AssetPath<'static>,
    pub(crate) noun: &'static str,
    pub(crate) nouns: &'static str,
}

impl<S: States> Plugin for StreamPlugin<S> {
    fn build(&self, app: &mut App) {
        // The budget until the first live reading, and for good where the
        // driver cannot report VRAM.
        let budget = fallback_budget(
            self.assumed_card_gb,
            self.fallback_rest_gb,
            self.rules.margin_gb,
        );
        let models = if self.entering {
            StreamedModels::entering(budget)
        } else {
            StreamedModels::new(budget)
        };
        let residency = ModelResidency::default();
        app.insert_resource(models.with_rules(self.rules))
            .insert_resource(StreamSettings {
                cap_gb: self.vram_cap_gb,
                assumed_card_gb: self.assumed_card_gb,
                upload_bytes_per_frame: self.rules.upload_bytes_per_frame,
                asset_path: self.asset_path,
                noun: self.log_noun,
                nouns: self.log_nouns,
            })
            .insert_resource(residency.clone())
            .init_resource::<UploadQueue>()
            .add_message::<StreamTraffic>()
            .add_systems(
                First,
                (track_vram, note_resident_models)
                    .in_set(StreamSystems)
                    .run_if(in_state(self.run_in.clone())),
            )
            .add_systems(
                Update,
                (measure_models, release_parts)
                    .chain()
                    .in_set(StreamSystems),
            )
            .add_systems(
                Last,
                admit_models
                    .in_set(StreamSystems)
                    .run_if(in_state(self.run_in.clone())),
            );
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(residency).add_systems(
                Render,
                publish_residency.in_set(RenderSystems::PrepareResources),
            );
        }
    }
}

/// Logs what the books noted since the last call.
fn log_notes(models: &mut StreamedModels, settings: &StreamSettings) {
    let (noun, nouns) = (settings.noun, settings.nouns);
    let free_wait_seconds = models.rules().free_wait_seconds;
    for note in models.take_notes() {
        match note {
            Note::Reading {
                usage,
                resident,
                rest,
                freeing,
                stuck,
                budget,
            } => debug!(
                "VRAM: usage {} MB, {nouns} {} MB, rest of the game {} MB at most, freeing {} MB ({} MB stuck); budget {} MB",
                usage >> 20,
                resident >> 20,
                rest >> 20,
                freeing >> 20,
                stuck >> 20,
                budget >> 20,
            ),
            Note::StuckFrees { bytes } => info!(
                "{nouns} dropped {free_wait_seconds} s ago or more still hold {} MB of the driver's usage; new ones no longer count on it",
                bytes >> 20
            ),
            Note::RelocationShort => {
                warn!("{nouns}: relocation headroom short, none unwanted on the GPU to evict");
            }
            Note::PinnedWaits {
                path,
                bytes,
                room,
                budget,
            } => warn!(
                "pinned {noun} {path} needs {} MB but {} of {} MB are free; it waits for room",
                bytes >> 20,
                room >> 20,
                budget >> 20,
            ),
        }
    }
}

/// Applies this frame's plan: evicted models drop their handles, which frees their
/// GPU copy, and admitted ones start loading. It runs only in `run_in`.
fn admit_models(
    mut models: ResMut<StreamedModels>,
    server: Res<AssetServer>,
    settings: Res<StreamSettings>,
    time: Res<Time<Real>>,
    (residency, mut uploads): (Res<ModelResidency>, ResMut<UploadQueue>),
    mut traffic: MessageWriter<StreamTraffic>,
) {
    let admission = models.plan(time.elapsed_secs());
    log_notes(&mut models, &settings);
    let nouns = settings.nouns;
    match models.take_relocation_ended() {
        Some(RelocationEnd::Settled) => info!("{nouns}: relocation reserve expired"),
        Some(RelocationEnd::Orphaned) => {
            let seconds = models.rules().orphaned_relocation_seconds;
            warn!(
                "{nouns}: a relocation was never applied within {seconds} s; releasing orphaned relocation reserve (bug)"
            );
        }
        None => {}
    }
    for path in admission.evict {
        models.unload(path);
        residency.lock().forget(path);
        uploads.forget(path);
        info!("{} {path} left the GPU", settings.noun);
        traffic.write(StreamTraffic::Left(path));
    }
    for path in admission.load {
        models.load(path, &server, settings.asset_path);
        traffic.write(StreamTraffic::Loading(path));
    }
}

/// The asset stores a finished model is measured from.
#[derive(SystemParam)]
struct ModelAssets<'w> {
    server: Res<'w, AssetServer>,
    gltfs: Res<'w, Assets<Gltf>>,
    gltf_meshes: Res<'w, Assets<GltfMesh>>,
    materials: Res<'w, Assets<GltfMaterial>>,
    meshes: Res<'w, Assets<Mesh>>,
    images: Res<'w, Assets<Image>>,
}

impl ModelAssets<'_> {
    /// The meshes and images of a loaded model: every primitive's mesh and
    /// every image its materials bind, each once.
    fn parts(&self, gltf: &Gltf) -> ModelParts {
        let meshes = gltf
            .meshes
            .iter()
            .filter_map(|mesh| self.gltf_meshes.get(mesh))
            .flat_map(|mesh| mesh.primitives.iter().map(|primitive| primitive.mesh.id()))
            .collect();
        let images: HashSet<_> = gltf
            .materials
            .iter()
            .filter_map(|material| self.materials.get(material))
            .flat_map(material_images)
            .collect();
        ModelParts {
            meshes,
            images: images.into_iter().collect(),
        }
    }
}

/// The images a glTF material binds: the five core PBR maps, all a build reads
/// that enables no `pbr_*_textures` feature.
fn material_images(material: &GltfMaterial) -> impl Iterator<Item = AssetId<Image>> + '_ {
    [
        &material.base_color_texture,
        &material.emissive_texture,
        &material.metallic_roughness_texture,
        &material.normal_map_texture,
        &material.occlusion_texture,
    ]
    .into_iter()
    .flatten()
    .map(Handle::id)
}

/// Measures each model whose load finished this frame, queues its parts for
/// upload and hands them to the render world to confirm. A failed load, or a
/// file without a scene, ends confirmed at 0 bytes.
fn measure_models(
    mut loads: MessageReader<AssetEvent<Gltf>>,
    assets: ModelAssets,
    settings: Res<StreamSettings>,
    mut models: ResMut<StreamedModels>,
    (residency, mut uploads): (Res<ModelResidency>, ResMut<UploadQueue>),
    mut image_owners: Local<ImageOwners>,
) {
    let noun = settings.noun;
    for event in loads.read() {
        let &AssetEvent::LoadedWithDependencies { id } = event else {
            continue;
        };
        let (Some(path), Some(gltf)) = (models.loading_path(id), assets.gltfs.get(id)) else {
            continue;
        };
        let Some(scene) = gltf
            .default_scene
            .clone()
            .or_else(|| gltf.scenes.first().cloned())
        else {
            error!("{noun} {path} has no scene to show");
            models.fail(path);
            continue;
        };
        let parts = assets.parts(gltf);
        let bytes = image_owners.measure(path, &parts, &assets.meshes, &assets.images);
        if bytes.is_none() {
            warn!(
                "{noun} {path} left for the GPU before it was measured; it counts at its estimate"
            );
        }
        models.loaded(path, scene, bytes);
        uploads.push(path, &parts);
        residency.lock().waiting.insert(path, parts);
    }
    for (path, id) in models.loading() {
        if let Some(
            (LoadState::Failed(err), _, _) | (_, _, RecursiveDependencyLoadState::Failed(err)),
        ) = assets.server.get_load_states(id)
        {
            error!("{noun} {path} failed to load: {err}");
            models.fail(path);
        }
    }
}

/// Copies the render world's confirmations into `StreamedModels` and logs each
/// model's first frame on the GPU.
fn note_resident_models(
    mut models: ResMut<StreamedModels>,
    residency: Res<ModelResidency>,
    settings: Res<StreamSettings>,
    mut traffic: MessageWriter<StreamTraffic>,
) {
    let residency = residency.lock();
    for &path in &residency.ready {
        if let Some(bytes) = models.mark_resident(path) {
            let (used, budget) = (gb(models.used()), gb(models.budget()));
            info!(
                "{} {path} on the GPU ({} MB); {used:.1} of {budget:.1} GB",
                settings.noun,
                bytes >> 20
            );
            traffic.write(StreamTraffic::Landed(path));
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::*;

    #[derive(States, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    enum Phase {
        #[default]
        Menu,
        Play,
    }

    /// The plugin in a headless app: no render device and no render app.
    fn app(plugin: StreamPlugin<Phase>) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<Image>()
            .init_asset::<Gltf>()
            .init_asset::<GltfMesh>()
            .init_asset::<GltfMaterial>()
            .init_asset::<WorldAsset>()
            .init_state::<Phase>()
            .add_plugins(plugin);
        app
    }

    fn play(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<Phase>>()
            .set(Phase::Play);
    }

    fn models(app: &mut App) -> Mut<'_, StreamedModels> {
        app.world_mut().resource_mut::<StreamedModels>()
    }

    /// Wants the model, runs a frame and returns that frame's traffic.
    fn frame_wanting(app: &mut App, path: &'static str) -> Vec<StreamTraffic> {
        models(app).want(path, 0.0);
        app.update();
        app.world_mut()
            .resource_mut::<Messages<StreamTraffic>>()
            .drain()
            .collect()
    }

    #[test]
    fn the_plugin_starts_on_the_fallback_budget() {
        let mut app = app(StreamPlugin {
            assumed_card_gb: 6.0,
            fallback_rest_gb: 3.0,
            entering: true,
            ..StreamPlugin::new(Phase::Play)
        });
        play(&mut app);
        app.update();
        assert_eq!(models(&mut app).budget(), fallback_budget(6.0, 3.0, 0.5));

        // About 2.3 GiB: within the 2.5 GiB budget, but not beside 0.5 GiB of headroom.
        models(&mut app).estimate("a", 1400 << 20);
        assert!(frame_wanting(&mut app, "a").is_empty());
        models(&mut app).entered();
        assert_eq!(frame_wanting(&mut app, "a"), [StreamTraffic::Loading("a")]);
    }

    #[test]
    fn the_upload_cap_comes_from_the_rules() {
        let app = app(StreamPlugin {
            rules: StreamRules {
                upload_bytes_per_frame: 1 << 20,
                ..StreamRules::default()
            },
            ..StreamPlugin::new(Phase::Play)
        });
        let settings = app.world().resource::<StreamSettings>();
        assert_eq!(settings.upload_bytes_per_frame, 1 << 20);
    }

    #[test]
    fn models_are_admitted_only_in_run_in() {
        let mut app = app(StreamPlugin::new(Phase::Play));
        models(&mut app).estimate("a", 100 << 20);
        assert!(frame_wanting(&mut app, "a").is_empty(), "in the menu");
        assert_eq!(models(&mut app).used(), 0);

        play(&mut app);
        assert_eq!(frame_wanting(&mut app, "a"), [StreamTraffic::Loading("a")]);
        assert!(models(&mut app).used() > 0);
    }

    #[test]
    fn no_render_device_reads_nothing() {
        let mut app = app(StreamPlugin::new(Phase::Play));
        play(&mut app);
        app.update();
        app.update();
        assert_eq!(models(&mut app).driver_usage(), None);
        assert_eq!(models(&mut app).budget(), fallback_budget(6.0, 3.0, 0.5));
    }
}
