use std::path::Path;

use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::render::settings::{MemoryHints, WgpuFeatures, WgpuSettings};
use wgpu_types::DeviceType;

use crate::args::has_flag;
use crate::{Adapter, CheckMessages, Kind, PciGpu, Verdict, machine_gpus, verdict};

mod backlog;
mod finish;
mod gpu_time;
mod quality;

pub use backlog::{PipelineBacklog, PipelineBacklogPlugin};
pub use finish::finish_pipeline_builds;
pub use gpu_time::GpuFrameTime;
pub use quality::{
    GovernorSystems, GpuGovernorPlugin, GpuQuality, QualityCeiling, QualityPin, QualityStart,
    QualityStepped,
};

const SYSFS_PCI: &str = "/sys/bus/pci/devices";

/// Settings for `RenderPlugin` that favour reliable loading on 4 GB cards.
///
/// In wgpu 30, `wgpu-hal`'s `AllocationSizes::from_memory_hints` halves the
/// device range for host (upload) blocks, then clamps both to 4..256 MiB.
/// There is no separate host setting (wgpu issue 8625). Device blocks of
/// 32..128 MiB therefore give host blocks of 16..64 MiB.
///
/// Roadside (RTX 2060, 2026-12-01) crawled at ~620 ms/frame with the GPU
/// idle in 5 of 8 runs under `MemoryUsage` (device 8..64, host 4..32 MiB).
/// Paced 8–12 MB uploads kept allocating and freeing host blocks. At 32..128
/// MiB all 5 runs sustained normal speed for ~0.1 GB more. The default `Performance`
/// (128..256 MiB) left ~1.2 GB of 6 GB reserved but unused. Dropping a model freed
/// no VRAM while anything else shared its block.
///
/// Aetherfall (RTX 2060, 2026-12-18) sometimes loaded slowly when uploads
/// landed in the 246 MiB host-visible device-local window (BAR). If a block
/// won't fit, gpu-allocator retries without requiring device-local memory.
/// It can still select the same memory type and fail again. To keep uploads
/// out of the BAR, the minimum host block (half the requested device minimum,
/// rounded up to a multiple of 4 MiB) must exceed 246 MiB. Both device
/// endpoints then clamp to 256 MiB. On a 4 GB card a new block that large can fail
/// where a smaller one fits. Bevy quits on out-of-memory errors, so the
/// owner chose to accept occasional slow loads.
///
/// On supported GPUs, `RenderDiagnosticsPlugin` counts shader invocations
/// for up to 128 passes per frame. The governor ignores these counts.
/// Re-enable pipeline statistics only if the game reads them.
pub fn recommended_wgpu_settings() -> WgpuSettings {
    WgpuSettings {
        memory_hints: MemoryHints::Manual {
            suballocated_device_memory_block_size: (32 << 20)..(128 << 20),
        },
        disabled_features: Some(WgpuFeatures::PIPELINE_STATISTICS_QUERY),
        ..default()
    }
}

/// Logs the GPU wgpu chose and refuses to run on the wrong one (see
/// [`verdict`]): the message goes to the log, stderr and, on Linux, a desktop
/// dialog (zenity, else kdialog, else a `notify-send` notification), and the
/// app exits with an error. Add it after `DefaultPlugins`.
///
/// The machine's display devices are read on Linux only; elsewhere just the
/// adapter's type is judged. Without a renderer nothing is checked.
#[derive(Clone, Debug, Default)]
pub struct GpuCheckPlugin {
    /// Runs with a warning where the check would refuse.
    pub allow_slow: bool,
    pub messages: CheckMessages,
}

impl GpuCheckPlugin {
    /// Allows a slow GPU with `--allow-slow-gpu`; default messages.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let args: Vec<String> = args.into_iter().collect();
        Self {
            allow_slow: has_flag(&args, "--allow-slow-gpu"),
            ..default()
        }
    }
}

impl Plugin for GpuCheckPlugin {
    fn build(&self, app: &mut App) {
        let config = self.clone();
        app.add_systems(
            PreStartup,
            move |info: Option<Res<RenderAdapterInfo>>, exits: MessageWriter<AppExit>| {
                if let Some(info) = info {
                    check_gpu(&config, &info, exits);
                }
            },
        );
    }
}

impl From<&RenderAdapterInfo> for Adapter {
    fn from(info: &RenderAdapterInfo) -> Self {
        Self {
            name: info.name.clone(),
            vendor: info.vendor,
            device: info.device,
            kind: match info.device_type {
                DeviceType::DiscreteGpu => Kind::Discrete,
                DeviceType::IntegratedGpu => Kind::Integrated,
                DeviceType::Cpu => Kind::Cpu,
                _ => Kind::Other,
            },
        }
    }
}

/// Logs the GPU chosen and the machine's display devices, then judges them.
fn check_gpu(config: &GpuCheckPlugin, info: &RenderAdapterInfo, mut exits: MessageWriter<AppExit>) {
    let adapter = Adapter::from(info);
    let machine = machine_gpus(Path::new(SYSFS_PCI));
    let devices: Vec<String> = machine.iter().map(PciGpu::label).collect();
    info!(
        "GPU: using {} ({:?}); the machine's display devices: {}",
        adapter.name,
        info.device_type,
        devices.join(", ")
    );
    match verdict(&adapter, &machine, config.allow_slow, &config.messages) {
        Verdict::Run => {}
        Verdict::RunWarn(message) => warn!("GPU: {message}"),
        Verdict::Bail(message) => {
            let title = &config.messages.bail_title;
            error!("GPU: {message}");
            eprintln!("{title}: {message}");
            #[cfg(target_os = "linux")]
            crate::dialog::show(title, &message);
            exits.write(AppExit::error());
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::render::renderer::RenderAdapterInfo;
    use wgpu_types::{AdapterInfo, Backend, DeviceType};

    use super::*;
    use crate::Kind;

    #[test]
    fn recommended_settings_limit_block_sizes_and_disable_pipeline_statistics() {
        let settings = recommended_wgpu_settings();
        let MemoryHints::Manual {
            suballocated_device_memory_block_size,
        } = settings.memory_hints
        else {
            panic!("expected manual memory hints");
        };
        assert_eq!(
            suballocated_device_memory_block_size,
            (32 << 20)..(128 << 20)
        );
        assert_eq!(
            settings.disabled_features,
            Some(WgpuFeatures::PIPELINE_STATISTICS_QUERY)
        );
    }

    fn info(device_type: DeviceType) -> RenderAdapterInfo {
        RenderAdapterInfo::new(AdapterInfo {
            name: "test adapter".into(),
            vendor: 0x10005,
            device: 7,
            ..AdapterInfo::new(device_type, Backend::Vulkan)
        })
    }

    /// The exit the first frame asked for, if any.
    fn exit_after_start(info: Option<RenderAdapterInfo>, allow_slow: bool) -> Option<AppExit> {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_plugins(GpuCheckPlugin {
            allow_slow,
            ..default()
        });
        if let Some(info) = info {
            app.insert_resource(info);
        }
        app.update();
        app.should_exit()
    }

    #[test]
    fn a_cpu_rasterizer_exits_with_an_error() {
        let exit = exit_after_start(Some(info(DeviceType::Cpu)), false);
        assert_eq!(exit, Some(AppExit::error()));
    }

    #[test]
    fn a_discrete_or_allowed_adapter_keeps_running() {
        let discrete = info(DeviceType::DiscreteGpu);
        assert_eq!(exit_after_start(Some(discrete), false), None);
        assert_eq!(exit_after_start(Some(info(DeviceType::Cpu)), true), None);
    }

    #[test]
    fn without_a_renderer_nothing_is_judged() {
        assert_eq!(exit_after_start(None, false), None);
    }

    #[test]
    fn the_adapter_keeps_its_ids_and_kind() {
        let adapter = crate::Adapter::from(&info(DeviceType::IntegratedGpu));
        assert_eq!(
            adapter,
            crate::Adapter {
                name: "test adapter".into(),
                vendor: 0x10005,
                device: 7,
                kind: Kind::Integrated,
            }
        );
        let virtual_gpu = crate::Adapter::from(&info(DeviceType::VirtualGpu));
        assert_eq!(virtual_gpu.kind, Kind::Other);
    }

    #[test]
    fn from_args_reads_only_its_flag() {
        let args = ["game", "--allow-slow-gpu", "--other"].map(String::from);
        assert!(GpuCheckPlugin::from_args(args).allow_slow);
        assert!(!GpuCheckPlugin::from_args([]).allow_slow);
    }
}
