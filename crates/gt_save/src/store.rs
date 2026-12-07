#[cfg(not(target_arch = "wasm32"))]
use std::cmp::Reverse;
use std::io;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Write;
use std::path::PathBuf;
use std::time::SystemTime;

use crate::{Slot, data_folder};

/// A slot with a file in it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SlotEntry {
    pub slot: Slot,
    /// When the file was last written, if the system can tell.
    pub modified: Option<SystemTime>,
    /// `None` when the file can't be read (not UTF-8, no permission).
    pub text: Option<String>,
}

/// The folder of save files: the autosave and `player_slots` of the player's.
#[derive(Clone, Debug)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // The stubs read neither.
pub struct SaveStore {
    dir: PathBuf,
    player_slots: u8,
}

impl SaveStore {
    pub fn new(dir: impl Into<PathBuf>, player_slots: u8) -> Self {
        Self {
            dir: dir.into(),
            player_slots,
        }
    }

    /// The store in `saves/` inside the game's [`data_folder`].
    pub fn for_game(game_id: &str, player_slots: u8) -> io::Result<Self> {
        let dir = data_folder(game_id)?.join("saves");
        Ok(Self::new(dir, player_slots))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl SaveStore {
    /// Writes beside the slot's file, syncs that to disk, then swaps it in: a
    /// failed write, a crash or a power cut leaves the slot's old text or the
    /// new, never part of one. The folder is not synced, so a power cut just
    /// after saving may still bring back the old one.
    pub fn write(&self, slot: Slot, text: &str) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.path(slot);
        let fresh = path.with_extension("tmp");
        let mut file = std::fs::File::create(&fresh)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(fresh, path)
    }

    pub fn read(&self, slot: Slot) -> io::Result<String> {
        std::fs::read_to_string(self.path(slot))
    }

    pub fn delete(&self, slot: Slot) -> io::Result<()> {
        std::fs::remove_file(self.path(slot))
    }

    /// The slots that hold a file, newest first and unreadable ones last.
    pub fn list(&self) -> Vec<SlotEntry> {
        let mut entries: Vec<SlotEntry> = std::iter::once(Slot::Autosave)
            .chain((1..=self.player_slots).map(Slot::Player))
            .filter_map(|slot| self.entry(slot))
            .collect();
        entries.sort_by_key(|entry| Reverse((entry.text.is_some(), entry.modified)));
        entries
    }

    /// The slot's file, if it has one. One that can't be read is still listed,
    /// so the player sees it before saving over it.
    fn entry(&self, slot: Slot) -> Option<SlotEntry> {
        let text = match self.read(slot) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            read => read.ok(),
        };
        let modified = std::fs::metadata(self.path(slot))
            .and_then(|meta| meta.modified())
            .ok();
        Some(SlotEntry {
            slot,
            modified,
            text,
        })
    }

    fn path(&self, slot: Slot) -> PathBuf {
        self.dir.join(slot.file_name())
    }
}

// The web build keeps no saves.
#[cfg(target_arch = "wasm32")]
impl SaveStore {
    pub fn write(&self, _slot: Slot, _text: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn read(&self, _slot: Slot) -> io::Result<String> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn delete(&self, _slot: Slot) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn list(&self) -> Vec<SlotEntry> {
        Vec::new()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    /// A folder of the test's own, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("gt-save-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn store(&self) -> SaveStore {
            SaveStore::new(&self.0, 6)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn set_modified(path: &Path, seconds: u64) {
        fs::File::options()
            .write(true)
            .open(path)
            .and_then(|file| file.set_modified(at(seconds)))
            .expect("dated");
    }

    fn slots(store: &SaveStore) -> Vec<Slot> {
        store.list().into_iter().map(|entry| entry.slot).collect()
    }

    #[test]
    fn write_then_read_round_trips() {
        let scratch = Scratch::new("round-trip");
        let store = scratch.store();
        store.write(Slot::Player(1), "first").expect("written");
        store.write(Slot::Player(1), "second").expect("overwritten");
        assert_eq!(store.read(Slot::Player(1)).expect("read"), "second");
        let missing = store.read(Slot::Autosave).expect_err("no file");
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn write_leaves_no_tmp_file_behind() {
        let scratch = Scratch::new("no-tmp");
        let store = scratch.store();
        store.write(Slot::Autosave, "text").expect("written");
        let files: Vec<_> = fs::read_dir(&scratch.0)
            .expect("the folder")
            .map(|file| file.expect("a file").file_name())
            .collect();
        assert_eq!(files, ["autosave.txt"]);
    }

    #[test]
    fn a_failed_write_reports_an_error() {
        let scratch = Scratch::new("blocked");
        let store = scratch.store();
        // A folder where the slot's file should be.
        fs::create_dir_all(scratch.0.join("autosave.txt")).expect("made");
        assert!(store.write(Slot::Autosave, "text").is_err());
    }

    #[test]
    fn a_write_that_cannot_start_keeps_the_old_save() {
        let scratch = Scratch::new("kept");
        let store = scratch.store();
        store.write(Slot::Autosave, "old").expect("written");
        // A folder where the new text is written before it is swapped in.
        fs::create_dir(scratch.0.join("autosave.tmp")).expect("made");
        assert!(store.write(Slot::Autosave, "new").is_err());
        assert_eq!(store.read(Slot::Autosave).expect("read"), "old");
    }

    #[test]
    fn list_is_newest_first_and_unreadable_last() {
        let scratch = Scratch::new("list");
        let store = scratch.store();
        for (slot, seconds) in [
            (Slot::Player(2), 10),
            (Slot::Autosave, 30),
            (Slot::Player(1), 20),
        ] {
            store.write(slot, "text").expect("written");
            set_modified(&scratch.0.join(slot.file_name()), seconds);
        }
        // Not UTF-8, though the newest of all.
        let damaged = scratch.0.join("save-3.txt");
        fs::write(&damaged, [0xff, 0xfe, 0x00]).expect("written");
        set_modified(&damaged, 40);

        let entry = |slot, seconds, text: Option<&str>| SlotEntry {
            slot,
            modified: Some(at(seconds)),
            text: text.map(String::from),
        };
        assert_eq!(
            store.list(),
            [
                entry(Slot::Autosave, 30, Some("text")),
                entry(Slot::Player(1), 20, Some("text")),
                entry(Slot::Player(2), 10, Some("text")),
                entry(Slot::Player(3), 40, None),
            ]
        );
    }

    #[test]
    fn list_ignores_unknown_files_and_slots_beyond_player_slots() {
        let scratch = Scratch::new("unknown");
        let store = SaveStore::new(&scratch.0, 2);
        assert_eq!(store.list(), [], "no folder yet");
        store.write(Slot::Player(2), "text").expect("written");
        for name in ["save-0.txt", "save-3.txt", "save-1.tmp", "notes.txt"] {
            fs::write(scratch.0.join(name), "text").expect("written");
        }
        assert_eq!(slots(&store), [Slot::Player(2)]);
    }

    #[test]
    fn delete_removes_only_its_slot() {
        let scratch = Scratch::new("delete");
        let store = scratch.store();
        store.write(Slot::Player(1), "text").expect("written");
        store.write(Slot::Player(2), "text").expect("written");
        store.delete(Slot::Player(1)).expect("deleted");
        assert_eq!(slots(&store), [Slot::Player(2)]);
    }

    #[test]
    fn a_games_store_is_the_saves_folder_in_its_data_folder() {
        let store = SaveStore::for_game("some-game", 3).expect("a data folder");
        let data = data_folder("some-game").expect("a data folder");
        assert!(data.ends_with("some-game"), "{data:?}");
        assert_eq!(store.dir, data.join("saves"));
        assert_eq!(store.player_slots, 3);
    }
}
