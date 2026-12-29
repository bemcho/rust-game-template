//! The driver's live VRAM budget (Vulkan's `VK_EXT_memory_budget`), and the
//! models' budget that follows it.

use bevy::prelude::*;
use bevy::render::renderer::RenderDevice;

use crate::budget::{MetalWorkingSet, VramReading, gb, gib, reading_due};

use super::models::StreamedModels;
use super::{StreamSettings, log_notes};

/// What `track_vram` has read and said so far.
#[derive(Default)]
pub(super) struct VramLog {
    /// When the driver was last read.
    last: Option<f32>,
    /// A reading came, and was logged.
    read: bool,
    /// A reading came back empty before any came, and was warned about.
    warned: bool,
}

/// About once a second (four times a second while an extra reserve is held),
/// sets the models' budget from the driver's live reading, capped by the
/// player's cap, unless a model is still uploading (`apply_reading`). Where the
/// driver cannot report one, the fallback `StreamPlugin` set stays. The first
/// reading taken in is logged whenever it comes; an empty one is warned about
/// once, and only while none has come. Without a render device (a headless app)
/// there is nothing to read.
pub(super) fn track_vram(
    mut models: ResMut<StreamedModels>,
    device: Option<Res<RenderDevice>>,
    settings: Res<StreamSettings>,
    time: Res<Time<Real>>,
    mut log: Local<VramLog>,
) {
    let Some(device) = device else {
        return;
    };
    let now = time.elapsed_secs();
    if !reading_due(now, log.last, models.extra_reserved()) {
        return;
    }
    log.last = Some(now);
    let nouns = settings.nouns;
    let Some(reading) = read_vram(&device) else {
        if !log.read && !log.warned {
            log.warned = true;
            let assumed = settings.assumed_card_gb;
            let s = gb(models.budget());
            if read_metal_working_set(&device).is_some() {
                info!("Metal: no live VRAM heap budget, {nouns} may use {s:.1} GB");
            } else {
                warn!(
                    "The driver cannot report VRAM; assuming {assumed} GB, so {nouns} may use {s:.1} GB"
                );
            }
        }
        return;
    };
    models.note_usage(reading.usage, reading.budget);
    if !models.apply_reading(reading, settings.cap_gb.map(gib), now) {
        return;
    }
    log_notes(&mut models, &settings);
    if !log.read {
        log.read = true;
        let (b, u, s) = (gb(reading.budget), gb(reading.usage), gb(models.budget()));
        info!("VRAM: driver budget {b:.1} GB, game using {u:.1} GB; {nouns} may use {s:.1} GB");
    }
}

/// The driver's reading for the game's render device, where it runs on Vulkan with
/// `VK_EXT_memory_budget`. wgpu enables it when the driver offers it, except on
/// Mesa's AMD driver (RADV), where wgpu-hal drops it: no reading there.
/// It is the query wgpu-hal's own `get_memory_properties` makes
/// (`vulkan/device.rs`), through the same `VK_KHR_get_physical_device_properties2`
/// entry point, which wgpu-hal enables on the instance whenever it is offered.
// The platforms where wgpu builds its Vulkan backend.
#[cfg(any(
    windows,
    target_os = "linux",
    target_os = "android",
    target_os = "freebsd"
))]
pub fn read_vram(device: &RenderDevice) -> Option<VramReading> {
    use crate::budget::heap_reading;
    use ash::khr::get_physical_device_properties2 as properties2;
    use ash::vk;
    use wgpu::hal::api::Vulkan;

    // SAFETY: `as_hal` asks that the hal device is not destroyed through the
    // guard and that wgpu-hal's rules hold. Only its instance and physical
    // device handles are read; nothing is created or destroyed, and the guard
    // drops at the end of this function.
    let hal = unsafe { device.wgpu_device().as_hal::<Vulkan>() }?;
    let instance = hal.shared_instance();
    let has_budget = hal
        .enabled_device_extensions()
        .contains(&ash::ext::memory_budget::NAME);
    if !has_budget || !instance.extensions().contains(&properties2::NAME) {
        return None;
    }
    let loader = properties2::Instance::new(instance.entry(), instance.raw_instance());
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
    // SAFETY: `vkGetPhysicalDeviceMemoryProperties2KHR` is loaded from this
    // instance, which enabled `VK_KHR_get_physical_device_properties2`
    // (checked above); the physical device was enumerated from it; the one
    // struct chained to `properties` belongs to `VK_EXT_memory_budget`, which
    // the device enabled (checked above); both structs outlive the call.
    unsafe {
        loader.get_physical_device_memory_properties2(hal.raw_physical_device(), &mut properties);
    }
    let memory = properties.memory_properties;
    let count = (memory.memory_heap_count as usize).min(vk::MAX_MEMORY_HEAPS);
    let heaps: Vec<_> = memory.memory_heaps[..count]
        .iter()
        .map(|heap| {
            let device_local = heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL);
            (device_local, heap.size)
        })
        .collect();
    heap_reading(
        &heaps,
        &budget.heap_budget[..count],
        &budget.heap_usage[..count],
    )
}

/// The working set of the Metal device that Bevy is actually using. Older devices
/// and proxy objects without all three selectors keep the caller's fallback.
#[cfg(target_os = "macos")]
pub fn read_metal_working_set(device: &RenderDevice) -> Option<MetalWorkingSet> {
    use objc2::{runtime::AnyObject, sel};
    use objc2_metal::MTLDevice;
    use wgpu::hal::api::Metal;

    // SAFETY: Only read properties of the borrowed native device while the
    // wgpu guard is alive. No handles escape and no resources are destroyed.
    let hal = unsafe { device.wgpu_device().as_hal::<Metal>() }?;
    let metal = &**hal.raw_device();
    let class = AnyObject::class(metal.as_ref());
    if !class.responds_to(sel!(hasUnifiedMemory))
        || !class.responds_to(sel!(recommendedMaxWorkingSetSize))
        || !class.responds_to(sel!(currentAllocatedSize))
    {
        return None;
    }
    let recommended = metal.recommendedMaxWorkingSetSize();
    (recommended > 0).then(|| MetalWorkingSet {
        recommended,
        allocated: metal.currentAllocatedSize() as u64,
        unified: metal.hasUnifiedMemory(),
    })
}

/// Metal working-set guidance is available on macOS only.
#[cfg(not(target_os = "macos"))]
pub fn read_metal_working_set(_device: &RenderDevice) -> Option<MetalWorkingSet> {
    None
}

/// No Vulkan backend here (the web, macOS): the fallback budget stays.
#[cfg(not(any(
    windows,
    target_os = "linux",
    target_os = "android",
    target_os = "freebsd"
)))]
pub fn read_vram(_device: &RenderDevice) -> Option<VramReading> {
    None
}
