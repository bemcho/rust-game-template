//! Where big files load from: the `ram` asset source, which serves a file from
//! RAM when it was read there and from the disk otherwise, so no file is opened
//! during play. `RamFillPlugin` (native only; the web build loads from the
//! disk) registers the source. `from_ram` and `RamFiles` exist on every target.

#[cfg(not(target_arch = "wasm32"))]
mod reader;

use bevy::asset::AssetPath;
#[cfg(not(target_arch = "wasm32"))]
use bevy::asset::io::memory::Dir;
use bevy::prelude::*;

/// The source's name, as in `ram://models/big/one.glb`.
pub const RAM_SOURCE: &str = "ram";

/// Where a filled file loads from: RAM when the fill read it, else the disk.
/// Fits `StreamPlugin::asset_path`.
#[cfg(not(target_arch = "wasm32"))]
pub fn from_ram(path: &'static str) -> AssetPath<'static> {
    AssetPath::from(path).with_source(RAM_SOURCE)
}

/// Where a filled file loads from: the web build has no RAM level, so the
/// disk. Fits `StreamPlugin::asset_path`.
#[cfg(target_arch = "wasm32")]
pub fn from_ram(path: &'static str) -> AssetPath<'static> {
    AssetPath::from(path)
}

/// The files to read into RAM, in fill order (the nearest the start first).
/// Insert yours before `Startup`.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct RamFiles(pub Vec<&'static str>);

/// The in-memory folder behind the `ram` source, shared with its reader.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Resource, Clone)]
pub struct RamDir(pub Dir);

/// Registers the `ram` source over the folder Bevy's default source reads, and
/// the list of files to read into it. It is the only plugin of the crates that
/// goes **before** `DefaultPlugins`: asset sources are built when `AssetPlugin`
/// builds, and a source registered after it is never built, so `build` panics
/// if the asset server already exists.
#[cfg(not(target_arch = "wasm32"))]
pub struct RamFillPlugin<S: States> {
    /// The state in which the fill is read in and waited for.
    pub loading: S,
    /// The folder Bevy's default source reads; the game's `AssetPlugin`
    /// `file_path`. Default `"assets"`.
    pub root: String,
}

#[cfg(not(target_arch = "wasm32"))]
impl<S: States> RamFillPlugin<S> {
    /// Defaults: the `assets` folder.
    pub fn new(loading: S) -> Self {
        Self {
            loading,
            root: "assets".into(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<S: States> Plugin for RamFillPlugin<S> {
    fn build(&self, app: &mut App) {
        assert!(
            !app.world().contains_resource::<AssetServer>(),
            "RamFillPlugin: add it before DefaultPlugins: AssetPlugin builds the asset sources, and one registered after it is never built"
        );
        reader::register(app, &self.root);
        // The game's own list, inserted later, replaces this empty one.
        app.init_resource::<RamFiles>();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bevy::asset::AssetPlugin;
    use bevy::asset::io::{AssetSourceId, Reader};
    use bevy::state::app::StatesPlugin;

    use super::*;

    #[derive(States, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    enum TestState {
        #[default]
        Loading,
    }

    /// A new, empty folder for one test's asset root.
    fn fresh_dir() -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gt-stream-ram-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the test's asset folder");
        dir
    }

    /// An app with the fill plugin, the asset server and the `ram` source over
    /// a fresh root that holds `on_disk`.
    pub(super) fn asset_app(on_disk: &[(&str, &[u8])]) -> (App, RamDir) {
        let root = fresh_dir();
        for (path, bytes) in on_disk {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().expect("a file inside a folder"))
                .expect("create the file's folder");
            std::fs::write(file, bytes).expect("write the test file");
        }
        let root = root.to_string_lossy().into_owned();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            RamFillPlugin {
                root: root.clone(),
                ..RamFillPlugin::new(TestState::Loading)
            },
            AssetPlugin {
                file_path: root,
                ..default()
            },
            StatesPlugin,
        ))
        .init_state::<TestState>();
        let ram = app.world().resource::<RamDir>().clone();
        (app, ram)
    }

    /// Reads a file back through the asset server's `ram` source.
    pub(super) async fn read_ram(app: &App, path: &str) -> Vec<u8> {
        let server = app.world().resource::<AssetServer>();
        let source = server
            .get_source(RAM_SOURCE)
            .expect("the ram source is registered");
        let mut reader = source
            .reader()
            .read(Path::new(path))
            .await
            .expect("the ram source has the file");
        let mut bytes = Vec::new();
        Reader::read_to_end(&mut reader, &mut bytes)
            .await
            .expect("read the file from RAM");
        bytes
    }

    #[test]
    fn filled_paths_use_the_ram_source_on_native() {
        let path = from_ram("models/trees/big/tree.glb");
        assert_eq!(path.source(), &AssetSourceId::from(RAM_SOURCE));
        assert_eq!(path.path(), Path::new("models/trees/big/tree.glb"));
    }

    #[test]
    #[should_panic(expected = "RamFillPlugin: add it before DefaultPlugins")]
    fn added_after_the_asset_plugin_it_says_so() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            RamFillPlugin::new(TestState::Loading),
        ));
    }

    #[test]
    fn the_plugin_registers_the_source_and_an_empty_list() {
        let (app, ram) = asset_app(&[]);
        assert!(ram.0.get_asset(Path::new("anything")).is_none());
        assert_eq!(*app.world().resource::<RamFiles>(), RamFiles::default());
        let server = app.world().resource::<AssetServer>();
        assert!(server.get_source(RAM_SOURCE).is_ok());
    }
}
