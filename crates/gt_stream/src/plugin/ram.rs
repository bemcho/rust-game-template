//! Where big files load from: the `ram` asset source, which serves a file from
//! RAM when it was read there and from the disk otherwise, so no file is opened
//! during play. `RamFillPlugin` (native only; the web build loads from the
//! disk) registers the source and reads the listed files into RAM behind the
//! loading screen, as many as fit. `from_ram` and `RamFiles` exist on every
//! target.

#[cfg(not(target_arch = "wasm32"))]
mod reader;

#[cfg(not(target_arch = "wasm32"))]
use std::collections::VecDeque;
#[cfg(not(target_arch = "wasm32"))]
use std::error::Error;
#[cfg(not(target_arch = "wasm32"))]
use std::io::SeekFrom;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use bevy::asset::AssetPath;
#[cfg(not(target_arch = "wasm32"))]
use bevy::asset::io::AssetSourceId;
#[cfg(not(target_arch = "wasm32"))]
use bevy::asset::io::memory::Dir;
#[cfg(not(target_arch = "wasm32"))]
use bevy::asset::{AsyncReadExt, AsyncSeekExt};
#[cfg(not(target_arch = "wasm32"))]
use bevy::platform::time::Instant;
use bevy::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use bevy::tasks::futures::check_ready;
#[cfg(not(target_arch = "wasm32"))]
use bevy::tasks::{IoTaskPool, Task};

#[cfg(not(target_arch = "wasm32"))]
use crate::ram::{filled_line, fits_in_ram, stopped_line};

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

/// The default for `RamFillPlugin::reads_in_flight`: each open file holds an
/// 8 MiB read pipe.
#[cfg(not(target_arch = "wasm32"))]
const READS_IN_FLIGHT: usize = 4;

/// The default for `RamFillPlugin::headroom_bytes`: 4 GiB.
#[cfg(not(target_arch = "wasm32"))]
const RAM_HEADROOM: u64 = 4 << 30;

/// Registers the `ram` source over the folder Bevy's default source reads, and
/// reads the files of `RamFiles` into RAM behind the loading screen, as many as
/// fit in the machine's free RAM; the rest load from the disk through the same
/// source. It is the only plugin of the crates that goes **before**
/// `DefaultPlugins`: asset sources are built when `AssetPlugin` builds, and a
/// source registered after it is never built, so `build` panics if the asset
/// server already exists.
#[cfg(not(target_arch = "wasm32"))]
pub struct RamFillPlugin<S: States> {
    /// The state in which the fill is collected and waited for.
    pub loading: S,
    /// The folder Bevy's default source reads; the game's `AssetPlugin`
    /// `file_path`. Default `"assets"`.
    pub root: String,
    /// RAM the fill leaves free for the rest of the game and the machine.
    /// Default 4 GiB. One game's RAM grew up to 3.2 GiB after its fill while
    /// models streamed in and the world loaded around the player (peak 11.7 GiB
    /// after a fill that ended near 8.5 GiB), so less would push a tight host
    /// into swap or the OOM killer. Files that do not fit load from disk instead.
    pub headroom_bytes: u64,
    /// Files read at once: each open file holds an 8 MiB read pipe. Default 4;
    /// at least 1.
    pub reads_in_flight: usize,
    /// What the log lines call one file. Default "file".
    pub log_noun: &'static str,
    /// What the log lines call several files. Default "files".
    pub log_nouns: &'static str,
}

#[cfg(not(target_arch = "wasm32"))]
impl<S: States> RamFillPlugin<S> {
    /// Defaults: the `assets` folder, 4 GiB of headroom, 4 reads at once,
    /// "file"/"files".
    pub fn new(loading: S) -> Self {
        Self {
            loading,
            root: "assets".into(),
            headroom_bytes: RAM_HEADROOM,
            reads_in_flight: READS_IN_FLIGHT,
            log_noun: "file",
            log_nouns: "files",
        }
    }
}

/// The plugin's settings the fill reads.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Resource, Clone, Copy)]
struct FillSettings {
    headroom: u64,
    reads: usize,
    noun: &'static str,
    nouns: &'static str,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for FillSettings {
    /// The plugin's defaults, for the fills a game's tests make.
    fn default() -> Self {
        Self {
            headroom: RAM_HEADROOM,
            reads: READS_IN_FLIGHT,
            noun: "file",
            nouns: "files",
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
        assert!(
            self.reads_in_flight >= 1,
            "RamFillPlugin.reads_in_flight must be at least 1, not 0"
        );
        reader::register(app, &self.root);
        // The game's own list, inserted later, replaces this empty one.
        app.init_resource::<RamFiles>()
            .insert_resource(FillSettings {
                headroom: self.headroom_bytes,
                reads: self.reads_in_flight,
                noun: self.log_noun,
                nouns: self.log_nouns,
            })
            .add_systems(Startup, start_ram_fill)
            .add_systems(
                Update,
                collect_ram_files.run_if(in_state(self.loading.clone())),
            );
    }
}

/// A file that could not be opened or read: its path and why.
#[cfg(not(target_arch = "wasm32"))]
type FileError = (&'static str, String);

/// Every listed file's length in list order, or the first that would not open.
#[cfg(not(target_arch = "wasm32"))]
type Measured = Result<Vec<(&'static str, u64)>, FileError>;

/// How far the RAM fill has come: the files being measured, their lengths,
/// the files still to read, the reads running, the files left on disk and the
/// first file that could not be read.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Resource)]
pub struct RamFill {
    settings: FillSettings,
    measuring: Option<Task<Measured>>,
    waiting: VecDeque<(&'static str, u64)>,
    /// Each read running, with its file's length.
    reads: Vec<(u64, Task<Result<(), FileError>>)>,
    file_lens: Vec<(&'static str, u64)>,
    skipped: Vec<&'static str>,
    failed: Option<&'static str>,
    started: Instant,
}

#[cfg(not(target_arch = "wasm32"))]
impl RamFill {
    fn new(settings: FillSettings, measuring: Option<Task<Measured>>) -> Self {
        Self {
            settings,
            measuring,
            waiting: VecDeque::new(),
            reads: Vec::new(),
            file_lens: Vec::new(),
            skipped: Vec::new(),
            failed: None,
            started: Instant::now(),
        }
    }

    /// Measures the listed files on the IO pool; reads start once every
    /// length is known.
    fn start(server: &AssetServer, paths: Vec<&'static str>, settings: FillSettings) -> Self {
        let server = server.clone();
        let measuring = IoTaskPool::get().spawn(async move { measure_files(&server, paths).await });
        Self::new(settings, Some(measuring))
    }

    /// Every listed file is in RAM or left on disk.
    pub fn is_full(&self) -> bool {
        self.measuring.is_none()
            && self.waiting.is_empty()
            && self.reads.is_empty()
            && self.failed.is_none()
    }

    /// Takes the measured lengths and the finished reads.
    fn collect(&mut self) {
        if let Some(measured) = self.measuring.as_mut().and_then(check_ready) {
            self.measuring = None;
            match measured {
                Ok(lens) => {
                    self.waiting = lens.iter().copied().collect();
                    self.file_lens = lens;
                }
                Err(err) => fail(&mut self.failed, err),
            }
        }
        let failed = &mut self.failed;
        self.reads.retain_mut(|(_, read)| match check_ready(read) {
            None => true,
            Some(Ok(())) => false,
            Some(Err(err)) => {
                fail(failed, err);
                false
            }
        });
    }

    /// Starts the next files in list order, up to `reads_in_flight` at once,
    /// while each fits in the `available` RAM (`None`: no limit); none after
    /// a failure. The first file that does not fit ends the fill.
    fn start_reads(&mut self, server: &AssetServer, ram: &Dir, available: Option<u64>) {
        let pool = IoTaskPool::get();
        while self.can_start() {
            let Some(&(path, len)) = self.waiting.front() else {
                break;
            };
            if let Some(available) = available
                && !fits_in_ram(available, self.in_flight(), len, self.settings.headroom)
            {
                self.leave_rest_on_disk(available);
                break;
            }
            self.waiting.pop_front();
            let server = server.clone();
            let ram = ram.clone();
            let read = pool.spawn(async move { read_into_ram(&server, &ram, path).await });
            self.reads.push((len, read));
        }
    }

    /// A file waits and a read slot is free, and nothing has failed.
    fn can_start(&self) -> bool {
        !self.waiting.is_empty() && self.reads.len() < self.settings.reads && self.failed.is_none()
    }

    /// Bytes of the reads running: a read's buffer is not committed until it
    /// is filled, so the free RAM does not count them yet.
    fn in_flight(&self) -> u64 {
        self.reads.iter().map(|(len, _)| len).sum()
    }

    /// Leaves every file not yet started on disk.
    fn leave_rest_on_disk(&mut self, available: u64) {
        self.skipped
            .extend(self.waiting.drain(..).map(|(path, _)| path));
        let (n, bytes) = self.in_ram();
        let total = self.file_lens.len();
        info!(
            "{}",
            stopped_line(n, total, bytes, available, self.settings.nouns)
        );
    }

    /// How many files the fill reads into RAM (read or reading), and their bytes.
    fn in_ram(&self) -> (usize, u64) {
        let skipped = self.skipped();
        let kept = self
            .file_lens()
            .iter()
            .filter(|(path, _)| !skipped.contains(path));
        kept.fold((0, 0), |(n, bytes), (_, len)| (n + 1, bytes + len))
    }

    /// The first file that could not be read.
    pub fn failed(&self) -> Option<&str> {
        self.failed
    }

    /// Every listed file's length in bytes, in RAM or left on disk; all of
    /// them once the fill is full.
    pub fn file_lens(&self) -> &[(&'static str, u64)] {
        &self.file_lens
    }

    /// The files left on disk because RAM ran short, in list order.
    pub fn skipped(&self) -> &[&'static str] {
        &self.skipped
    }

    /// A fill whose one read never finishes, for tests of a loading screen.
    pub fn test_pending() -> Self {
        let pool = IoTaskPool::get_or_init(bevy::tasks::TaskPool::new);
        Self {
            reads: vec![(0, pool.spawn(std::future::pending()))],
            ..Self::new(FillSettings::default(), None)
        }
    }

    /// A finished fill, failed on `failed` if given, for tests of a loading
    /// screen.
    pub fn test_done(failed: Option<&'static str>) -> Self {
        Self {
            failed,
            ..Self::new(FillSettings::default(), None)
        }
    }
}

/// Logs why a file could not be read; the first such file fails the fill.
#[cfg(not(target_arch = "wasm32"))]
fn fail(failed: &mut Option<&'static str>, (path, err): FileError) {
    error!("Reading {path} failed: {err}");
    failed.get_or_insert(path);
}

/// Starts measuring the listed files for the RAM fill on the IO pool.
#[cfg(not(target_arch = "wasm32"))]
fn start_ram_fill(
    mut commands: Commands,
    server: Res<AssetServer>,
    files: Res<RamFiles>,
    settings: Res<FillSettings>,
) {
    commands.insert_resource(RamFill::start(&server, files.0.clone(), *settings));
}

/// Collects the lengths and the finished reads, starts the next files that
/// fit in RAM and logs the total once the fill is full.
#[cfg(not(target_arch = "wasm32"))]
fn collect_ram_files(mut fill: ResMut<RamFill>, server: Res<AssetServer>, ram: Res<RamDir>) {
    if fill.measuring.is_none() && fill.reads.is_empty() {
        return;
    }
    fill.collect();
    // `/proc/meminfo` is read only when a file can start.
    if fill.can_start() {
        let available = available_ram(fill.settings.noun);
        fill.start_reads(&server, &ram.0, available);
    }
    if fill.is_full() {
        let (n, bytes) = fill.in_ram();
        let seconds = fill.started.elapsed().as_secs_f64();
        info!("{}", filled_line(n, bytes, seconds, fill.settings.nouns));
    }
}

/// The RAM the machine has free, in bytes; `None` reads every file. Linux
/// kills a process that runs out of memory, so the fill keeps within
/// `MemAvailable` there.
#[cfg(target_os = "linux")]
fn available_ram(noun: &str) -> Option<u64> {
    // A platform read: this whole module is native only.
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok();
    let available = meminfo.as_deref().and_then(crate::ram::mem_available);
    if available.is_none() {
        warn_once!("No MemAvailable in /proc/meminfo; reading every {noun} into RAM");
    }
    available
}

/// Windows and macOS page memory out instead of killing the game, so the
/// fill reads every file.
#[cfg(all(not(target_os = "linux"), not(target_arch = "wasm32")))]
fn available_ram(_noun: &str) -> Option<u64> {
    None
}

/// Opens each listed file in turn for its length, without reading it.
#[cfg(not(target_arch = "wasm32"))]
async fn measure_files(server: &AssetServer, paths: Vec<&'static str>) -> Measured {
    let mut lens = Vec::with_capacity(paths.len());
    for path in paths {
        let len = file_len(server, path)
            .await
            .map_err(|err| (path, err.to_string()))?;
        lens.push((path, len));
    }
    Ok(lens)
}

/// Reads one file from the disk into the RAM folder; its bytes move in uncopied.
#[cfg(not(target_arch = "wasm32"))]
async fn read_into_ram(
    server: &AssetServer,
    ram: &Dir,
    path: &'static str,
) -> Result<(), FileError> {
    let bytes = read_file(server, path)
        .await
        .map_err(|err| (path, err.to_string()))?;
    ram.insert_asset(Path::new(path), bytes);
    Ok(())
}

/// A file's length through Bevy's default (disk) source, from a seek to its end.
#[cfg(not(target_arch = "wasm32"))]
async fn file_len(server: &AssetServer, path: &str) -> Result<u64, Box<dyn Error + Send + Sync>> {
    let source = server.get_source(AssetSourceId::Default)?;
    let mut reader = source.reader().read(Path::new(path)).await?;
    Ok(reader.seekable()?.seek(SeekFrom::End(0)).await?)
}

/// Reads a whole file through Bevy's default (disk) source into a buffer of
/// exactly its size: `read_to_end` grows its buffer while reading and would
/// keep up to twice the file's size in RAM.
#[cfg(not(target_arch = "wasm32"))]
async fn read_file(
    server: &AssetServer,
    path: &str,
) -> Result<Vec<u8>, Box<dyn Error + Send + Sync>> {
    let source = server.get_source(AssetSourceId::Default)?;
    let mut reader = source.reader().read(Path::new(path)).await?;
    let file = reader.seekable()?;
    let len = file.seek(SeekFrom::End(0)).await?;
    file.seek(SeekFrom::Start(0)).await?;
    let mut bytes = vec![0; usize::try_from(len)?];
    file.read_exact(&mut bytes).await?;
    Ok(bytes)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use bevy::asset::AssetPlugin;
    use bevy::asset::io::{AssetSourceId, Reader};
    use bevy::state::app::StatesPlugin;
    use bevy::tasks::block_on;

    use super::*;

    #[derive(States, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    enum TestState {
        #[default]
        Loading,
        Playing,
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

    /// An app with the fill plugin made by `plugin` from the asset root, the
    /// asset server and the `ram` source over a fresh root that holds `on_disk`.
    fn asset_app_with(
        on_disk: &[(&str, &[u8])],
        plugin: impl FnOnce(String) -> RamFillPlugin<TestState>,
    ) -> (App, RamDir) {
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
            plugin(root.clone()),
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

    /// The same with the plugin's defaults, but no headroom: the tests'
    /// files are a few bytes, and the host's free RAM must not decide whether
    /// they are read.
    pub(super) fn asset_app(on_disk: &[(&str, &[u8])]) -> (App, RamDir) {
        asset_app_with(on_disk, |root| RamFillPlugin {
            root,
            headroom_bytes: 0,
            ..RamFillPlugin::new(TestState::Loading)
        })
    }

    /// An app that fills `listed`, a list inserted after the plugin as a game does.
    fn filling_app(on_disk: &[(&str, &[u8])], listed: &[&'static str]) -> (App, RamDir) {
        let (mut app, ram) = asset_app(on_disk);
        app.insert_resource(RamFiles(listed.to_vec()));
        (app, ram)
    }

    /// Updates until `done`, pausing briefly so the IO pool can read.
    fn update_until(app: &mut App, done: impl Fn(&App) -> bool) {
        for _ in 0..500 {
            app.update();
            if done(app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("still not done after 500 updates");
    }

    /// Names `count` files `models/n/big/<i>.glb`, leaked to be `'static`.
    fn listed_files(count: usize) -> Vec<&'static str> {
        (0..count)
            .map(|i| &*Box::leak(format!("models/n/big/{i}.glb").into_boxed_str()))
            .collect()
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
        // `asset_app` already looked up the `RamDir` the source registers.
        let (app, _) = asset_app(&[]);
        assert_eq!(*app.world().resource::<RamFiles>(), RamFiles::default());
        let server = app.world().resource::<AssetServer>();
        assert!(server.get_source(RAM_SOURCE).is_ok());
    }

    #[test]
    fn filling_reads_every_listed_file_into_ram() {
        let (mut app, ram) = filling_app(
            &[
                ("models/a/big/one.glb", b"one"),
                ("models/b/big/two.glb", b"two"),
            ],
            &["models/a/big/one.glb", "models/b/big/two.glb"],
        );
        update_until(&mut app, |app| app.world().resource::<RamFill>().is_full());
        assert_eq!(
            ram.0
                .get_asset(Path::new("models/a/big/one.glb"))
                .map(|d| d.value().to_vec()),
            Some(b"one".to_vec())
        );
        let read = block_on(read_ram(&app, "models/b/big/two.glb"));
        assert_eq!(read, b"two");
    }

    #[test]
    fn the_fill_reads_a_few_files_at_a_time_in_list_order() {
        let listed = listed_files(10);
        let on_disk: Vec<(&str, &[u8])> = listed.iter().map(|&path| (path, &b"x"[..])).collect();
        let (mut app, _) = asset_app_with(&on_disk, |root| RamFillPlugin {
            root,
            headroom_bytes: 0,
            reads_in_flight: 2,
            ..RamFillPlugin::new(TestState::Loading)
        });
        app.insert_resource(RamFiles(listed.clone()));
        update_until(&mut app, |app| {
            let fill = app.world().resource::<RamFill>();
            assert!(fill.reads.len() <= 2, "too many reads at once");
            assert!(
                fill.waiting
                    .iter()
                    .map(|(path, _)| path)
                    .eq(&listed[listed.len() - fill.waiting.len()..]),
                "files start out of list order"
            );
            fill.is_full()
        });
        assert_eq!(app.world().resource::<RamFill>().file_lens().len(), 10);
    }

    #[test]
    fn the_fill_stops_at_the_first_file_that_does_not_fit() {
        let (app, ram) = asset_app(&[
            ("models/a/big/one.glb", &[1; 10]),
            ("models/b/big/two.glb", &[2; 20]),
            ("models/c/big/three.glb", &[3; 30]),
        ]);
        let server = app.world().resource::<AssetServer>().clone();
        let listed = vec![
            "models/a/big/one.glb",
            "models/b/big/two.glb",
            "models/c/big/three.glb",
        ];
        let settings = FillSettings::default();
        let mut fill = RamFill::start(&server, listed, settings);
        // Room for the first two files only, both in flight at once.
        let available = settings.headroom + 30;
        for _ in 0..500 {
            fill.collect();
            fill.start_reads(&server, &ram.0, Some(available));
            if fill.is_full() || fill.failed().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(fill.is_full());
        assert_eq!(fill.failed(), None);
        assert!(ram.0.get_asset(Path::new("models/a/big/one.glb")).is_some());
        assert!(ram.0.get_asset(Path::new("models/b/big/two.glb")).is_some());
        assert!(
            ram.0
                .get_asset(Path::new("models/c/big/three.glb"))
                .is_none()
        );
        assert_eq!(fill.skipped(), &["models/c/big/three.glb"]);
        assert_eq!(
            fill.file_lens(),
            &[
                ("models/a/big/one.glb", 10),
                ("models/b/big/two.glb", 20),
                ("models/c/big/three.glb", 30),
            ]
        );
        // The skipped file still loads through the `ram` source, from disk.
        assert_eq!(block_on(read_ram(&app, "models/c/big/three.glb")), [3; 30]);
    }

    #[test]
    fn a_missing_file_fails_the_fill() {
        let (mut app, _) = filling_app(&[], &["models/x/big/missing.glb"]);
        update_until(&mut app, |app| {
            app.world().resource::<RamFill>().failed().is_some()
        });
        assert_eq!(
            app.world().resource::<RamFill>().failed(),
            Some("models/x/big/missing.glb")
        );
        assert!(!app.world().resource::<RamFill>().is_full());
    }

    #[test]
    fn an_empty_list_is_full_at_once() {
        let (mut app, ram) = asset_app(&[("models/a/big/one.glb", b"one")]);
        update_until(&mut app, |app| app.world().resource::<RamFill>().is_full());
        let fill = app.world().resource::<RamFill>();
        assert!(fill.file_lens().is_empty());
        assert!(fill.skipped().is_empty());
        assert!(ram.0.get_asset(Path::new("models/a/big/one.glb")).is_none());
    }

    #[test]
    fn a_list_inserted_after_the_plugin_is_the_one_filled() {
        // The plugin starts with an empty list; the game's, inserted later, wins.
        let (mut app, ram) = filling_app(
            &[
                ("models/a/big/one.glb", b"one"),
                ("models/b/big/two.glb", b"two"),
            ],
            &["models/b/big/two.glb"],
        );
        update_until(&mut app, |app| app.world().resource::<RamFill>().is_full());
        assert!(ram.0.get_asset(Path::new("models/b/big/two.glb")).is_some());
        assert!(ram.0.get_asset(Path::new("models/a/big/one.glb")).is_none());
    }

    #[test]
    fn outside_its_state_the_fill_collects_nothing() {
        let (mut app, ram) = filling_app(
            &[("models/a/big/one.glb", b"one")],
            &["models/a/big/one.glb"],
        );
        app.world_mut()
            .resource_mut::<NextState<TestState>>()
            .set(TestState::Playing);
        for _ in 0..50 {
            app.update();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!app.world().resource::<RamFill>().is_full());
        assert!(ram.0.get_asset(Path::new("models/a/big/one.glb")).is_none());
        app.world_mut()
            .resource_mut::<NextState<TestState>>()
            .set(TestState::Loading);
        update_until(&mut app, |app| app.world().resource::<RamFill>().is_full());
        assert!(ram.0.get_asset(Path::new("models/a/big/one.glb")).is_some());
    }

    #[test]
    #[should_panic(expected = "RamFillPlugin.reads_in_flight must be at least 1, not 0")]
    fn no_reads_in_flight_is_refused() {
        let _ = asset_app_with(&[], |root| RamFillPlugin {
            root,
            reads_in_flight: 0,
            ..RamFillPlugin::new(TestState::Loading)
        });
    }

    #[test]
    fn the_test_fills_answer_as_a_loading_screen_reads_them() {
        let pending = RamFill::test_pending();
        assert!(!pending.is_full());
        assert_eq!(pending.failed(), None);
        assert!(RamFill::test_done(None).is_full());
        let failed = RamFill::test_done(Some("models/x/big/bad.glb"));
        assert!(!failed.is_full());
        assert_eq!(failed.failed(), Some("models/x/big/bad.glb"));
    }

    #[test]
    fn the_defaults_are_four_gib_four_reads_and_files() {
        let plugin = RamFillPlugin::new(TestState::Loading);
        assert_eq!(plugin.root, "assets");
        assert_eq!(plugin.headroom_bytes, 4 << 30);
        assert_eq!(plugin.reads_in_flight, 4);
        assert_eq!((plugin.log_noun, plugin.log_nouns), ("file", "files"));
    }
}
