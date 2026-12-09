//! Big models on the GPU within the live VRAM budget: callers ask for a model each
//! frame by how far it is from showing, and one plan a frame loads the nearest that
//! fit and drops those shown least recently. The budget follows the driver's own
//! reading where it gives one.

mod budget;
mod ledger;
mod plugin;

pub use budget::{VramReading, fallback_budget, live_budget};
pub use ledger::{Admission, StreamRules};
pub use plugin::{
    RAM_SOURCE, RamFiles, StreamPlugin, StreamSystems, StreamTraffic, StreamedModels, from_ram,
    read_vram, recover_from_out_of_memory,
};
#[cfg(not(target_arch = "wasm32"))]
pub use plugin::{RamDir, RamFillPlugin};
