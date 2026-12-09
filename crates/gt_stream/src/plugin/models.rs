//! `StreamedModels`: the books (`Ledger`) and the handles that keep each admitted
//! model's GPU copy alive.

use std::collections::BTreeMap;

use bevy::asset::{AssetPath, RenderAssetUsages};
use bevy::gltf::{Gltf, GltfLoaderSettings};
use bevy::prelude::*;

use crate::budget::VramReading;
use crate::ledger::{Admission, Ledger, Note, RelocationEnd, StreamRules};

/// The strong handles that keep a model's GPU copy alive; dropping them frees it.
pub(crate) struct ModelHandles {
    pub(crate) gltf: Handle<Gltf>,
    /// The file's scene, known once the load finished.
    pub(crate) scene: Option<Handle<WorldAsset>>,
}

/// Which models may hold a copy on the GPU, within a byte budget, and their handles.
///
/// Callers `want` and `pin` models each frame and show a model's `scene` once it
/// is on the GPU. A model is off the GPU, loading (admitted, size not yet
/// measured) or loaded. Loading and loaded models both count in `used`. A loaded
/// model is resident once the render world has prepared all of it; only resident
/// models count in `resident_bytes`. A path is a model's name: the plugin's
/// `asset_path` says where it loads from.
#[derive(Resource, Default)]
pub struct StreamedModels {
    ledger: Ledger,
    handles: BTreeMap<&'static str, ModelHandles>,
}

impl StreamedModels {
    /// A budget in bytes and the default rules.
    pub fn new(budget: u64) -> Self {
        Self {
            ledger: Ledger::new(budget, StreamRules::default()),
            handles: BTreeMap::new(),
        }
    }

    /// For a run whose world still uploads behind a loading screen: until
    /// `entered`, every admission leaves `StreamRules::headroom_gb` free, as a
    /// prefill always does.
    pub fn entering(budget: u64) -> Self {
        Self {
            ledger: Ledger::entering(budget, StreamRules::default()),
            handles: BTreeMap::new(),
        }
    }

    /// Replaces the rules the books go by. `StreamPlugin` passes its own, and
    /// takes `upload_bytes_per_frame` from them when it is built.
    pub fn with_rules(mut self, rules: StreamRules) -> Self {
        self.ledger.set_rules(rules);
        self
    }

    /// The rules the books go by.
    pub fn rules(&self) -> StreamRules {
        self.ledger.rules()
    }

    /// The loading screen lifted: wanted and pinned models may fill the whole budget.
    pub fn entered(&mut self) {
        self.ledger.entered();
    }

    /// A relocation (the view is about to move somewhere else) started at `now`
    /// seconds. Reserve headroom and stop new admissions until it is applied
    /// (`relocated`). A new one starts the hold again.
    pub fn relocating(&mut self, now: f32) {
        self.ledger.relocating(now);
    }

    /// The relocation is still pending this frame, so the watchdog for a
    /// relocation never applied starts over.
    pub fn still_relocating(&mut self, now: f32) {
        self.ledger.still_relocating(now);
    }

    /// The relocation was applied: hold for the destination's uploads for
    /// `StreamRules::settle_seconds` more.
    pub fn relocated(&mut self, now: f32) {
        self.ledger.relocated(now);
    }

    /// Whether a relocation is under way, its settle included.
    pub fn is_relocating(&self) -> bool {
        self.ledger.is_relocating()
    }

    /// A new budget in bytes; the next `plan` evicts down to it if needed.
    pub fn set_budget(&mut self, budget: u64) {
        self.ledger.set_budget(budget);
    }

    /// Takes the budget from a driver reading at `now` seconds, capped at `cap`
    /// bytes, and says whether it did: while a model uploads, the last budget
    /// stays. The plugin does this with its own readings.
    pub fn apply_reading(&mut self, reading: VramReading, cap: Option<u64>, now: f32) -> bool {
        self.ledger.apply_reading(reading, cap, now)
    }

    /// Notes the game's VRAM use from a driver reading.
    pub fn note_usage(&mut self, usage: u64, driver_budget: u64) {
        self.ledger.note_usage(usage, driver_budget);
    }

    /// The first reading the budget was taken from.
    pub fn first_reading(&self) -> Option<VramReading> {
        self.ledger.first_reading()
    }

    /// Whether `StreamRules::relocation_free_gb` of the driver's budget showed
    /// free at the last reading; true where there is no reading to ask.
    pub fn relocation_room(&self) -> bool {
        self.ledger.relocation_room()
    }

    /// Whether an optional allocation of `bytes` fits the last reading, under the
    /// player's cap of `cap_gb`. False without a live reading.
    pub fn allocation_room(&self, bytes: u64, cap_gb: Option<f32>) -> bool {
        self.ledger.allocation_room(bytes, cap_gb)
    }

    /// Whether an extra allocation's reserve fits without taking room from
    /// already admitted models.
    pub fn extra_room(&self, bytes: u64, cap_gb: Option<f32>) -> bool {
        self.ledger.extra_room(bytes, cap_gb)
    }

    /// Holds room for an extra allocation, if it fits. Call it before the frame's
    /// admission (before `StreamSystems` in `Last`).
    pub fn reserve_extra(&mut self, bytes: u64, cap_gb: Option<f32>) -> bool {
        self.ledger.reserve_extra(bytes, cap_gb)
    }

    /// Whether an extra reserve is held. The driver is then read four times as often.
    pub fn extra_reserved(&self) -> bool {
        self.ledger.extra_reserved()
    }

    /// Lets the extra reserve go after the next reading: the old allocation may
    /// still be there until then.
    pub fn release_extra(&mut self) {
        self.ledger.release_extra();
    }

    /// The game's VRAM use at the last driver reading; `None` before one, and
    /// where the driver cannot report VRAM.
    pub fn driver_usage(&self) -> Option<u64> {
        self.ledger.driver_usage()
    }

    /// What models may fill, in bytes: the live budget less the extra reserve and
    /// the bytes of dropped models that may never come free.
    pub fn budget(&self) -> u64 {
        self.ledger.budget()
    }

    /// Bytes of the models the render world confirmed on the GPU.
    pub fn resident_bytes(&self) -> u64 {
        self.ledger.resident_bytes()
    }

    /// Bytes of the models loading or loaded.
    pub fn used(&self) -> u64 {
        self.ledger.used()
    }

    /// The model's scene, once every mesh and image of it is on the GPU.
    pub fn scene(&self, path: &'static str) -> Option<Handle<WorldAsset>> {
        if !self.ledger.is_resident(path) {
            return None;
        }
        self.handles.get(path)?.scene.clone()
    }

    /// No model loading or waiting for the render world to confirm it, and every
    /// pinned model that fits on the GPU.
    pub fn settled(&self) -> bool {
        self.ledger.settled()
    }

    /// Loads before every unpinned model and never leaves for one, but only
    /// within the budget. It does not evict others to load unless it is wanted.
    pub fn pin(&mut self, path: &'static str) {
        self.ledger.pin(path);
    }

    /// Asks for the model this frame. `distance` is how far, in metres, the
    /// asking anchor is from where the model would show: 0 or less means it shows
    /// now (and counts as shown), more means it is wanted ahead of showing. Every
    /// caller measures alike, as models queue to load and make way for each other
    /// by it: a wanted model may drop one wanted further from showing that does
    /// not show now and has not shown for `StreamRules::keep_seconds`. The
    /// smallest distance of several asks stands.
    pub fn want(&mut self, path: &'static str, distance: f32) {
        self.ledger.want(path, distance);
    }

    /// Proposes the model to the next `plan` as a speculative load. It queues
    /// after every ask, loads only into room that stays
    /// `StreamRules::headroom_gb` short of the budget, never makes another model
    /// leave, and is not stamped as shown: until it shows, it is the first to leave.
    pub fn prefill(&mut self, path: &'static str) {
        self.ledger.prefill(path);
    }

    /// Notes how far, in metres, the stream anchor is from where the model would
    /// show, for a model not yet wanted: within `StreamRules::prefill_lead`,
    /// prefill takes the nearest such model before the fill order. Callers say it
    /// each frame; a distance past the lead (or infinite) forgets it.
    pub fn near(&mut self, path: &'static str, distance: f32) {
        self.ledger.near(path, distance);
    }

    /// Sizes the model from its file's length until it is measured.
    pub fn estimate(&mut self, path: &'static str, file_len: u64) {
        self.ledger.estimate(path, file_len);
    }

    /// The load finished. `bytes` replaces the estimate and stays the size for
    /// any later reload; `None` keeps the estimate. The plugin calls it when a
    /// load finishes; call it yourself only in tests.
    pub fn measured(&mut self, path: &'static str, bytes: Option<u64>) {
        self.ledger.measured(path, bytes);
    }

    /// Decides what to load and what to drop at `now` seconds, and clears this
    /// frame's wants and prefills. The plugin plans once a frame in `Last`; call
    /// it yourself only in tests.
    pub fn plan(&mut self, now: f32) -> Admission {
        self.ledger.plan(now)
    }

    /// The model to `prefill` next: the nearest one `near` spoke of, else the
    /// first of `order`, of those that are off and fit; `None` while a model
    /// loads or a wanted one waits.
    pub fn next_prefill(&self, order: &[&'static str]) -> Option<&'static str> {
        self.ledger.next_prefill(order)
    }

    /// When the model last showed, as `plan` stamped it; `None` if never.
    pub fn last_shown(&self, path: &'static str) -> Option<f32> {
        self.ledger.last_shown(path)
    }

    /// Puts a model on the GPU as a load and the render world's confirmation
    /// would leave it, for tests of the systems that show it.
    pub fn insert_resident(&mut self, path: &'static str, scene: Handle<WorldAsset>) {
        self.ledger.insert_resident(path);
        self.handles.insert(
            path,
            ModelHandles {
                gltf: Handle::default(),
                scene: Some(scene),
            },
        );
    }

    /// Starts loading an admitted model from `asset_path(path)`, held back in the
    /// main world: `release_parts` sends its meshes and images on, after which
    /// they live on the GPU only. The file loads once; its scene comes from the
    /// loaded glTF.
    pub(crate) fn load(
        &mut self,
        path: &'static str,
        server: &AssetServer,
        asset_path: fn(&'static str) -> AssetPath<'static>,
    ) {
        let gltf = server
            .load_builder()
            .with_settings(held_back)
            .load(asset_path(path));
        self.handles
            .insert(path, ModelHandles { gltf, scene: None });
        self.ledger.begin_load(path);
    }

    /// Drops an evicted model's handles; Bevy then frees its GPU copy.
    pub(crate) fn unload(&mut self, path: &'static str) {
        self.handles.remove(path);
        self.ledger.unload(path);
    }

    /// The loading models and their glTF assets.
    pub(crate) fn loading(&self) -> Vec<(&'static str, AssetId<Gltf>)> {
        self.ledger
            .loading()
            .into_iter()
            .filter_map(|path| Some((path, self.handles.get(path)?.gltf.id())))
            .collect()
    }

    /// The loading model whose glTF asset this is.
    pub(crate) fn loading_path(&self, id: AssetId<Gltf>) -> Option<&'static str> {
        self.loading()
            .into_iter()
            .find_map(|(path, gltf)| (gltf == id).then_some(path))
    }

    /// The load finished: keeps the scene to show once the model is resident,
    /// and its size (`None` keeps the estimate).
    pub(crate) fn loaded(
        &mut self,
        path: &'static str,
        scene: Handle<WorldAsset>,
        bytes: Option<u64>,
    ) {
        if let Some(handles) = self.handles.get_mut(path) {
            handles.scene = Some(scene);
        }
        self.ledger.measured(path, bytes);
    }

    /// The load failed: nothing of it goes to the GPU (see `Ledger::fail`).
    pub(crate) fn fail(&mut self, path: &'static str) {
        self.ledger.fail(path);
        self.handles.remove(path);
    }

    /// Marks a loaded model resident; its bytes the first time, `None` after.
    pub(crate) fn mark_resident(&mut self, path: &'static str) -> Option<u64> {
        let held = self.handles.contains_key(path);
        self.ledger.mark_resident(path, held)
    }

    /// The GPU ran out of memory at `now`: returns every model on the GPU or on
    /// its way there, which the caller `unload`s, and squeezes the budget.
    pub(crate) fn out_of_memory(&mut self, now: f32) -> Vec<&'static str> {
        self.ledger.out_of_memory(now)
    }

    pub(crate) fn take_notes(&mut self) -> Vec<Note> {
        self.ledger.take_notes()
    }

    pub(crate) fn take_relocation_ended(&mut self) -> Option<RelocationEnd> {
        self.ledger.take_relocation_ended()
    }
}

/// Keeps a model's meshes and images out of the render world until released.
fn held_back(settings: &mut GltfLoaderSettings) {
    settings.load_meshes = RenderAssetUsages::MAIN_WORLD;
    settings.load_materials = RenderAssetUsages::MAIN_WORLD;
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    /// Gives a model the handles `load` would, without an asset server.
    fn fake_handles(models: &mut StreamedModels, path: &'static str) {
        models.handles.insert(
            path,
            ModelHandles {
                gltf: Handle::default(),
                scene: None,
            },
        );
    }

    #[test]
    fn a_scene_shows_only_once_all_of_it_is_on_the_gpu() {
        let mut models = StreamedModels::new(100 * MB);
        models.ledger.estimate_exact("a", 10 * MB);
        models.want("a", 0.0);
        assert_eq!(models.plan(0.0).load, ["a"]);
        fake_handles(&mut models, "a");
        assert_eq!(models.scene("a"), None, "loading");
        assert_eq!(models.mark_resident("a"), None, "not loaded yet");

        models.loaded("a", Handle::default(), Some(12 * MB));
        assert_eq!(models.scene("a"), None, "loaded, still uploading");
        assert_eq!(models.mark_resident("a"), Some(12 * MB));
        assert_eq!(models.scene("a"), Some(Handle::default()));
        assert_eq!(models.mark_resident("a"), None, "reported once");

        models.unload("a");
        assert_eq!(models.scene("a"), None, "evicted");
    }

    #[test]
    fn settled_waits_for_loads_confirmations_and_pinned_models() {
        let mut models = StreamedModels::new(100 * MB);
        assert!(models.settled(), "nothing asked for");
        models.ledger.estimate_exact("tree", 10 * MB);
        models.pin("tree");
        assert!(!models.settled(), "a pinned model that fits is off the GPU");

        assert_eq!(models.plan(0.0).load, ["tree"]);
        fake_handles(&mut models, "tree");
        assert!(!models.settled(), "loading");
        models.loaded("tree", Handle::default(), Some(10 * MB));
        assert!(!models.settled(), "waiting for the render world");
        models.mark_resident("tree");
        assert!(models.settled());
    }

    #[test]
    fn a_failed_load_holds_neither_settled_nor_room() {
        let mut models = StreamedModels::new(100 * MB);
        models.ledger.estimate_exact("site", 60 * MB);
        models.want("site", 0.0);
        assert_eq!(models.plan(0.0).load, ["site"]);
        fake_handles(&mut models, "site");
        assert!(!models.settled(), "loading");

        models.fail("site");
        assert!(models.settled());
        assert_eq!(models.scene("site"), None);
        assert_eq!((models.used(), models.resident_bytes()), (0, 0));
        models.ledger.estimate_exact("other", 60 * MB);
        models.want("site", 0.0);
        models.want("other", 1.0);
        assert_eq!(models.plan(1.0).load, ["other"], "its room is free");
    }
}
