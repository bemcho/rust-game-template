//! The settings file: one `key = value` per line, `#` starts a comment.

use std::io;
use std::path::Path;

const HEADER: &str = "# Written by the game; safe to edit while it is not running.";

/// The entries in file order, then one warning per line that is not one. A
/// repeated key keeps its first place and its last value. A byte order mark,
/// which some editors put first, is skipped.
pub(crate) fn parse(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut warnings = Vec::new();
    for (number, line) in (1..).zip(text.lines()) {
        let line = line.split_once('#').map_or(line, |(entry, _)| entry).trim();
        if line.is_empty() {
            continue;
        }
        let pair = line.split_once('=');
        match pair.map(|(key, value)| (key.trim(), value.trim())) {
            Some((key, value)) if !key.is_empty() => {
                match entries.iter_mut().find(|(known, _)| known == key) {
                    Some(entry) => entry.1 = value.into(),
                    None => entries.push((key.into(), value.into())),
                }
            }
            _ => warnings.push(format!(
                "settings.txt line {number}: ignored, not `key = value`: {line}"
            )),
        }
    }
    (entries, warnings)
}

/// The file's text for these entries.
pub(crate) fn render(entries: &[(String, String)]) -> String {
    let mut text = format!("{HEADER}\n");
    for (key, value) in entries {
        text.push_str(&format!("{key} = {value}\n"));
    }
    text
}

/// The file's text. Bytes that are not UTF-8, say from a hand edit, are
/// replaced, so the other lines are still read and are written back.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read(path: &Path) -> io::Result<String> {
    std::fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Writes the text to a `.tmp` file of the same name beside the file, then
/// swaps it in, so a failed write leaves the old text. Not synced to disk: a
/// lost settings change is harmless, and the game writes while it is running.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let fresh = path.with_extension("tmp");
    std::fs::write(&fresh, text)?;
    std::fs::rename(fresh, path)
}

/// The web build keeps no settings.
#[cfg(target_arch = "wasm32")]
pub(crate) fn read(_path: &Path) -> io::Result<String> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn write_atomic(_path: &Path, _text: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn entries(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|&(key, value)| (key.into(), value.into()))
            .collect()
    }

    /// An empty place for one test's files; the test removes it.
    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gt_settings-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn parse_reads_key_value_lines_and_strips_comments() {
        let text = "# head\nversion = 1\ndisplay.mode = borderless   # windowed | borderless\n\n";
        let (parsed, warnings) = parse(text);
        assert_eq!(
            parsed,
            entries(&[("version", "1"), ("display.mode", "borderless")])
        );
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn parse_warns_once_per_bad_line_and_keeps_the_rest() {
        let (parsed, warnings) = parse("a = 1\nnonsense\n = 2\nb=3");
        assert_eq!(parsed, entries(&[("a", "1"), ("b", "3")]));
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        for (warning, line) in warnings.iter().zip(["2", "3"]) {
            assert!(
                warning.contains(&format!("settings.txt line {line}")),
                "{warning}"
            );
        }
    }

    #[test]
    fn parse_keeps_the_last_of_a_repeated_key() {
        let (parsed, warnings) = parse("a = 1\na = 2");
        assert_eq!(parsed, entries(&[("a", "2")]));
        assert!(warnings.is_empty(), "{warnings:?}");
        // At the first one's place.
        let (parsed, _) = parse("a = 1\nb = 0\na = 2");
        assert_eq!(parsed, entries(&[("a", "2"), ("b", "0")]));
    }

    #[test]
    fn parse_ignores_a_byte_order_mark() {
        let (parsed, warnings) = parse("\u{feff}version = 1\n");
        assert_eq!(parsed, entries(&[("version", "1")]));
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn render_writes_the_header_then_each_entry() {
        assert_eq!(
            render(&entries(&[("a", "1"), ("b", "x y")])),
            "# Written by the game; safe to edit while it is not running.\na = 1\nb = x y\n"
        );
    }

    #[test]
    fn render_then_parse_round_trips() {
        let written = entries(&[
            ("version", "1"),
            ("keys.jump", "Space"),
            ("game.name", "a = b"),
        ]);
        assert_eq!(parse(&render(&written)), (written, Vec::new()));
    }

    #[test]
    fn write_atomic_creates_the_folder_and_leaves_no_tmp() {
        let dir = scratch("write_atomic_creates_the_folder_and_leaves_no_tmp");
        let path = dir.join("deep/settings.txt");
        write_atomic(&path, "a = 1\n").unwrap();
        assert_eq!(read(&path).unwrap(), "a = 1\n");
        let names: Vec<_> = fs::read_dir(dir.join("deep"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["settings.txt"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn write_atomic_names_the_temp_file_after_the_file() {
        let dir = scratch("write_atomic_names_the_temp_file_after_the_file");
        // A folder where the temp file would go makes the write fail.
        fs::create_dir_all(dir.join("mine.tmp")).unwrap();
        assert!(write_atomic(&dir.join("mine.txt"), "a = 1\n").is_err());
        write_atomic(&dir.join("settings.txt"), "a = 1\n").unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn write_atomic_replaces_an_existing_file() {
        let dir = scratch("write_atomic_replaces_an_existing_file");
        let path = dir.join("settings.txt");
        write_atomic(&path, "a = 1\n").unwrap();
        write_atomic(&path, "a = 2\n").unwrap();
        assert_eq!(read(&path).unwrap(), "a = 2\n");
        fs::remove_dir_all(dir).unwrap();
    }
}
