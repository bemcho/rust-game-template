//! Duplicated from `gt_save` on purpose: no `gt_*` crate depends on another.

use std::io;
use std::path::PathBuf;

/// The game's data folder: `game_id` in `$XDG_DATA_HOME` (or `~/.local/share`)
/// on Linux, `%APPDATA%` on Windows and `~/Library/Application Support` on
/// macOS.
#[cfg(not(target_arch = "wasm32"))]
pub fn data_folder(game_id: &str) -> io::Result<PathBuf> {
    data_root(|name| std::env::var_os(name).map(PathBuf::from))
        .map(|root| root.join(game_id))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no data folder"))
}

/// The web build keeps no saves.
#[cfg(target_arch = "wasm32")]
pub fn data_folder(_game_id: &str) -> io::Result<PathBuf> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Where this system keeps programs' data, from the environment `var` reads.
#[cfg(not(target_arch = "wasm32"))]
fn data_root(var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        // The XDG specification says to ignore a relative path.
        var("XDG_DATA_HOME")
            .filter(|path| path.is_absolute())
            .or_else(|| var("HOME").map(|home| home.join(".local/share")))
    }
}

// The environment these set is the Linux (and BSD) one.
#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::*;

    fn root(xdg: Option<&str>) -> Option<PathBuf> {
        data_root(|name| match name {
            "XDG_DATA_HOME" => xdg.map(PathBuf::from),
            "HOME" => Some("/home/player".into()),
            _ => None,
        })
    }

    #[test]
    fn xdg_data_home_wins_only_when_absolute() {
        let fallback = Some(PathBuf::from("/home/player/.local/share"));
        assert_eq!(root(Some("/data")), Some("/data".into()));
        assert_eq!(root(Some("relative/data")), fallback);
        assert_eq!(root(None), fallback);
    }

    #[test]
    fn without_an_environment_there_is_no_data_root() {
        assert_eq!(data_root(|_| None), None);
    }
}
