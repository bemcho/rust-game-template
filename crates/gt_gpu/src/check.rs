//! Refuses to run on the wrong GPU.
//!
//! On a hybrid laptop whose NVIDIA driver fails (say, kernel module and
//! userspace of different versions after an update), Vulkan lists only the
//! integrated GPU and wgpu picks it without a word: the game then crawls at
//! about 1 frame per second. The rule is deliberately simple:
//!
//! - a CPU rasterizer (llvmpipe) bails;
//! - a non-discrete adapter bails when the machine has an NVIDIA display
//!   device (read from sysfs, whatever the driver) that the adapter is not;
//! - a non-discrete adapter alone runs with a warning;
//! - a discrete adapter runs.
//!
//! Allowing a slow GPU turns a bail into a warning.

use std::path::Path;

const NVIDIA: u32 = 0x10de;

/// The adapter wgpu chose, without Bevy or wgpu types.
#[derive(Clone, Debug, PartialEq)]
pub struct Adapter {
    pub name: String,
    pub vendor: u32,
    /// The PCI device id, 0 where the backend does not report it.
    pub device: u32,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Discrete,
    Integrated,
    Cpu,
    Other,
}

/// A display-class PCI device the machine has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PciGpu {
    pub vendor: u32,
    pub device: u32,
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Run,
    RunWarn(String),
    Bail(String),
}

/// The player-facing texts. `{chosen}` stands for the adapter's name and, in
/// `unusable_nvidia`, `{installed}` for the NVIDIA device left unused.
#[derive(Clone, Debug)]
pub struct CheckMessages {
    pub cpu: String,
    pub unusable_nvidia: String,
    pub integrated: String,
    /// The title of the bail-out message and its desktop dialog.
    pub bail_title: String,
}

impl Default for CheckMessages {
    fn default() -> Self {
        Self {
            cpu: "The game found only a software renderer ({chosen}) and would run at about \
                  1 frame per second.\n\
                  Check the graphics driver (for NVIDIA: run nvidia-smi in a terminal; a \
                  \"version mismatch\" means reboot after a driver update).\n\
                  Start with --allow-slow-gpu to run anyway."
                .into(),
            unusable_nvidia: "The game would run on {chosen}, but this machine has an NVIDIA GPU \
                              ({installed}) that the game cannot use, so it would crawl at about \
                              1 frame per second.\n\
                              Try nvidia-smi in a terminal: a \"Driver/library version mismatch\" \
                              means reboot after a driver update.\n\
                              Start with --allow-slow-gpu to run anyway."
                .into(),
            integrated: "Running on {chosen}, not a discrete GPU: expect lower performance.".into(),
            bail_title: "The game cannot start".into(),
        }
    }
}

impl PciGpu {
    pub(crate) fn label(&self) -> String {
        let vendor = if self.vendor == NVIDIA {
            "NVIDIA GPU, "
        } else {
            ""
        };
        format!("{vendor}PCI {:04x}:{:04x}", self.vendor, self.device)
    }

    fn is_adapter(&self, adapter: &Adapter) -> bool {
        self.vendor == adapter.vendor && (adapter.device == 0 || self.device == adapter.device)
    }
}

/// Judges the chosen `adapter` against the display devices the `machine` has.
pub fn verdict(
    adapter: &Adapter,
    machine: &[PciGpu],
    allow_slow: bool,
    messages: &CheckMessages,
) -> Verdict {
    let chosen = adapter.name.as_str();
    let bail = match adapter.kind {
        Kind::Discrete => return Verdict::Run,
        Kind::Cpu => Some(messages.cpu.replace("{chosen}", chosen)),
        Kind::Integrated | Kind::Other => machine
            .iter()
            .find(|gpu| gpu.vendor == NVIDIA && !gpu.is_adapter(adapter))
            .map(|gpu| {
                messages
                    .unusable_nvidia
                    .replace("{chosen}", chosen)
                    .replace("{installed}", &gpu.label())
            }),
    };
    match bail {
        Some(message) if allow_slow => Verdict::RunWarn(message),
        Some(message) => Verdict::Bail(message),
        None => Verdict::RunWarn(messages.integrated.replace("{chosen}", chosen)),
    }
}

/// The display-class (PCI class `0x03....`) devices under `root`, whatever
/// their driver, sorted by id; unreadable entries are skipped. Empty where
/// there is no sysfs.
#[cfg(not(target_arch = "wasm32"))]
pub fn machine_gpus(root: &Path) -> Vec<PciGpu> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut gpus: Vec<PciGpu> = entries
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            let class = read_hex(&dir.join("class"))?;
            (class >> 16 == 0x03).then_some(())?;
            Some(PciGpu {
                vendor: read_hex(&dir.join("vendor"))?,
                device: read_hex(&dir.join("device"))?,
            })
        })
        .collect();
    gpus.sort_by_key(|gpu| (gpu.vendor, gpu.device));
    gpus
}

/// The web has no sysfs.
#[cfg(target_arch = "wasm32")]
pub fn machine_gpus(_root: &Path) -> Vec<PciGpu> {
    Vec::new()
}

#[cfg(not(target_arch = "wasm32"))]
fn read_hex(path: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(path).ok()?;
    u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn adapter(name: &str, vendor: u32, device: u32, kind: Kind) -> Adapter {
        Adapter {
            name: name.into(),
            vendor,
            device,
            kind,
        }
    }
    fn intel() -> Adapter {
        adapter("Intel UHD 630", 0x8086, 0x3e9b, Kind::Integrated)
    }
    fn nvidia() -> Adapter {
        adapter("NVIDIA GeForce RTX 2060", NVIDIA, 0x1f12, Kind::Discrete)
    }
    fn llvmpipe() -> Adapter {
        adapter("llvmpipe", 0x10005, 0, Kind::Cpu)
    }
    const INTEL_PCI: PciGpu = PciGpu {
        vendor: 0x8086,
        device: 0x3e9b,
    };
    const NVIDIA_PCI: PciGpu = PciGpu {
        vendor: NVIDIA,
        device: 0x1f12,
    };

    fn messages() -> CheckMessages {
        CheckMessages {
            cpu: "cpu: {chosen}".into(),
            unusable_nvidia: "unused: {chosen}, {installed}".into(),
            integrated: "slow: {chosen}".into(),
            bail_title: "No start".into(),
        }
    }

    fn judge(adapter: &Adapter, machine: &[PciGpu], allow_slow: bool) -> Verdict {
        verdict(adapter, machine, allow_slow, &messages())
    }

    #[test]
    fn a_discrete_adapter_runs() {
        assert_eq!(
            judge(&nvidia(), &[INTEL_PCI, NVIDIA_PCI], false),
            Verdict::Run
        );
    }

    #[test]
    fn a_cpu_rasterizer_bails_naming_it() {
        for machine in [&[][..], &[INTEL_PCI][..]] {
            assert_eq!(
                judge(&llvmpipe(), machine, false),
                Verdict::Bail("cpu: llvmpipe".into())
            );
        }
    }

    #[test]
    fn an_integrated_adapter_with_an_unusable_nvidia_bails_naming_both() {
        assert_eq!(
            judge(&intel(), &[INTEL_PCI, NVIDIA_PCI], false),
            Verdict::Bail("unused: Intel UHD 630, NVIDIA GPU, PCI 10de:1f12".into())
        );
    }

    #[test]
    fn the_nvidia_label_keeps_its_comma() {
        assert_eq!(NVIDIA_PCI.label(), "NVIDIA GPU, PCI 10de:1f12");
        assert_eq!(INTEL_PCI.label(), "PCI 8086:3e9b");
    }

    #[test]
    fn an_integrated_adapter_alone_runs_with_a_warning() {
        for machine in [&[][..], &[INTEL_PCI][..]] {
            assert_eq!(
                judge(&intel(), machine, false),
                Verdict::RunWarn("slow: Intel UHD 630".into())
            );
        }
    }

    #[test]
    fn allowing_a_slow_gpu_turns_every_bail_into_its_warning() {
        for (adapter, machine) in [
            (intel(), vec![INTEL_PCI, NVIDIA_PCI]),
            (llvmpipe(), vec![]),
            (llvmpipe(), vec![NVIDIA_PCI]),
        ] {
            let Verdict::Bail(message) = judge(&adapter, &machine, false) else {
                panic!("{adapter:?} should bail");
            };
            assert_eq!(judge(&adapter, &machine, true), Verdict::RunWarn(message));
        }
    }

    #[test]
    fn an_nvidia_device_matching_the_adapter_does_not_bail() {
        let machine = [PciGpu {
            vendor: NVIDIA,
            device: 0x1d10,
        }];
        let weak_nvidia = adapter("NVIDIA MX150", NVIDIA, 0x1d10, Kind::Integrated);
        // An adapter that does not report its PCI id matches by vendor.
        let unknown_id = adapter("NVIDIA", NVIDIA, 0, Kind::Other);
        for adapter in [weak_nvidia, unknown_id] {
            assert!(matches!(
                judge(&adapter, &machine, false),
                Verdict::RunWarn(_)
            ));
        }
    }

    #[test]
    fn the_default_messages_fill_in_and_name_the_override() {
        let defaults = CheckMessages::default();
        assert!(!defaults.bail_title.is_empty());
        for (adapter, machine) in [(llvmpipe(), vec![]), (intel(), vec![NVIDIA_PCI])] {
            let Verdict::Bail(message) = verdict(&adapter, &machine, false, &defaults) else {
                panic!("{adapter:?} should bail");
            };
            assert!(message.contains(&adapter.name), "{message}");
            assert!(message.contains("--allow-slow-gpu"), "{message}");
            assert!(!message.contains('{'), "{message}");
        }
        let Verdict::RunWarn(message) = verdict(&intel(), &[], false, &defaults) else {
            panic!("should warn");
        };
        assert!(message.contains(&intel().name), "{message}");
        assert!(!message.contains('{'), "{message}");
    }

    #[test]
    fn sysfs_parses_to_exactly_the_display_devices() {
        let root = std::env::temp_dir().join(format!("gt-sysfs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let device = |name: &str, class: &str, vendor: &str, id: &str| {
            let dir = root.join(name);
            fs::create_dir_all(&dir).expect("temp dir");
            fs::write(dir.join("class"), format!("{class}\n")).expect("class");
            fs::write(dir.join("vendor"), format!("{vendor}\n")).expect("vendor");
            fs::write(dir.join("device"), format!("{id}\n")).expect("device");
        };
        device("0000:00:02.0", "0x030000", "0x8086", "0x3e9b");
        device("0000:01:00.0", "0x030200", "0x10de", "0x1f12");
        device("0000:01:00.1", "0x040300", "0x10de", "0x10f9"); // audio function
        device("0000:00:01.0", "0x060400", "0x8086", "0x1901"); // bridge
        // Unreadable: a display class without vendor or device files.
        let broken = root.join("0000:02:00.0");
        fs::create_dir_all(&broken).expect("temp dir");
        fs::write(broken.join("class"), "0x030000\n").expect("class");
        // A stray file, not a device directory.
        fs::write(root.join("stray"), "x").expect("stray");

        // Sorted by vendor id.
        assert_eq!(machine_gpus(&root), vec![NVIDIA_PCI, INTEL_PCI]);
        let _ = fs::remove_dir_all(&root);
        assert!(machine_gpus(&root).is_empty());
    }
}
