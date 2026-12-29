//! Big models on the GPU within the live VRAM budget: callers ask for a model each
//! frame by how far it is from showing, and one plan a frame loads the nearest that
//! fit and drops those shown least recently. The budget follows the driver's own
//! reading where it gives one. `RamFillPlugin` (native) reads big files into RAM behind
//! the loading screen, within the free RAM, for `from_ram` to load them from.

mod budget;
mod ledger;
mod plugin;
#[cfg(not(target_arch = "wasm32"))]
mod ram;

pub use budget::{MetalWorkingSet, VramReading, fallback_budget, live_budget};
pub use ledger::{Admission, StreamRules};
pub use plugin::{
    RAM_SOURCE, RamFiles, StreamPlugin, StreamSystems, StreamTraffic, StreamedModels, from_ram,
    read_metal_working_set, read_vram, recover_from_out_of_memory,
};
#[cfg(not(target_arch = "wasm32"))]
pub use plugin::{RamDir, RamFill, RamFillPlugin};
