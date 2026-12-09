//! The surface maps' bake: periodic noise (`torus`), the patterns built on it
//! (`patterns`) and one recipe per set (`sets`), written as `.npy` arrays that a
//! game's encoder turns into its own textures. A bake is deterministic: one seed
//! gives the same maps, whatever the number of threads.
//!
//! For each set, `write_set` writes `<set>_albedo.npy` (size, size, 3: linear
//! colour), `<set>_{height,roughness,occlusion,extra}.npy` (size, size: 0 to 1)
//! and `<set>.json` with the tile's width and the height map's span in metres
//! (`{"tile_m": .., "height_m": ..}`). The stock sets, baked and written:
//!
//! ```no_run
//! # fn main() -> std::io::Result<()> {
//! # let (dir, seed) = (std::path::Path::new("maps"), 1972);
//! for recipe in gt_surface::bake::RECIPES {
//!     let maps = recipe.bake(recipe.size, seed);
//!     gt_surface::bake::write_set(dir, &recipe, &maps)?;
//! }
//! # Ok(())
//! # }
//! ```

pub mod npy;
pub mod patterns;
mod sets;
pub mod torus;

use std::io;
use std::path::Path;

pub use sets::{
    ASPHALT, CONCRETE, GRASS, MUD, Maps, PAINTED_STEEL, RECIPES, Recipe, SOIL, STEEL_PLATE, Texel,
};

/// Writes the set's five maps and its `.json` into `dir`, which must exist.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_set(dir: &Path, recipe: &Recipe, maps: &Maps) -> io::Result<()> {
    let square = [maps.size, maps.size];
    let path = |map: &str| dir.join(format!("{}_{map}.npy", recipe.name));
    npy::write(&path("albedo"), &[maps.size, maps.size, 3], &maps.albedo)?;
    npy::write(&path("height"), &square, &maps.height.data)?;
    npy::write(&path("roughness"), &square, &maps.roughness.data)?;
    npy::write(&path("occlusion"), &square, &maps.occlusion.data)?;
    npy::write(&path("extra"), &square, &maps.extra.data)?;
    let [low, high] = recipe.relief_m;
    std::fs::write(
        dir.join(format!("{}.json", recipe.name)),
        format!(
            "{{\"tile_m\": {}, \"height_m\": {}}}\n",
            recipe.tile_m,
            high - low
        ),
    )
}

/// Files are not written on the web: `Unsupported`.
#[cfg(target_arch = "wasm32")]
pub fn write_set(_dir: &Path, _recipe: &Recipe, _maps: &Maps) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_set_is_written_under_its_file_names() {
        let dir = std::env::temp_dir().join(format!("surface-bake-test-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("create the test directory");
        let recipe = RECIPES[0];
        write_set(&dir, &recipe, &recipe.bake(8, 1972)).expect("write the set");
        let length = |name: &str| {
            let file = dir.join(format!("{}{name}", recipe.name));
            fs::metadata(file).map(|m| m.len()).ok()
        };
        assert_eq!(length("_albedo.npy"), Some(128 + 8 * 8 * 3 * 4));
        for map in ["height", "roughness", "occlusion", "extra"] {
            assert_eq!(length(&format!("_{map}.npy")), Some(128 + 8 * 8 * 4));
        }
        assert!(length(".json").is_some());
        fs::remove_dir_all(&dir).expect("remove the test directory");
    }
}
