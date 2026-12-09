//! Golden traces: an ignored test prints a recording, the controller commits it
//! as a fixture, and a test compares each run with it. The `assert_*` functions
//! and `read_fixture` panic, as `assert_eq!` does: they are for tests.

use std::fmt::Display;
use std::fs;
use std::path::Path;

/// The lines [`print_recording`] prints: an empty one first, then each of
/// `lines` marked with `tag`.
pub fn recording_lines<L: Display>(tag: &str, lines: impl IntoIterator<Item = L>) -> Vec<String> {
    // The test harness may have left its own words on the current line.
    let mut printed = vec![String::new()];
    printed.extend(lines.into_iter().map(|line| format!("TRACE {tag} {line}")));
    printed
}

/// Prints `lines`, each marked for the controller's `grep` and `cut`. Cut the
/// fixture out of the log with `grep -h '^TRACE <tag> ' <log> | cut -d' ' -f3-`.
pub fn print_recording<L: Display>(tag: &str, lines: impl IntoIterator<Item = L>) {
    for line in recording_lines(tag, lines) {
        println!("{line}");
    }
}

/// The text of the committed recording at `path`; the panic says how to record
/// it again (`record_with` is the command).
pub fn read_fixture(path: &Path, record_with: &str) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| {
        panic!(
            "no trace at {} ({error}). Record it with:\n{record_with}",
            path.display()
        )
    })
}

/// Every replayed line equals the recorded one, and there are as many.
pub fn assert_lines_match(name: &str, recorded: &str, replayed: &[String]) {
    for (line, (golden, new)) in recorded.lines().zip(replayed).enumerate() {
        assert_eq!(new, golden, "{name}, line {}", line + 1);
    }
    assert_eq!(
        replayed.len(),
        recorded.lines().count(),
        "the lines of {name}"
    );
}

/// The rows of a recording: lines that are empty after trimming are skipped,
/// the first must be `header`, and each later one must `parse`.
pub fn parse_rows<R>(
    name: &str,
    recorded: &str,
    header: &str,
    parse: impl Fn(&str) -> Option<R>,
) -> Vec<R> {
    let mut lines = recorded.lines().filter(|line| !line.trim().is_empty());
    assert_eq!(lines.next(), Some(header), "the header line of {name}");
    lines
        .map(|line| parse(line).unwrap_or_else(|| panic!("a malformed row of {name}: {line:?}")))
        .collect()
}

/// As many rows were replayed as recorded, and `compare` accepts each pair, with
/// the game's own tolerances. The first `Err` is the panic's message.
pub fn assert_rows_match<R>(
    name: &str,
    recorded: &[R],
    replayed: &[R],
    compare: impl Fn(&R, &R) -> Result<(), String>,
) {
    assert_eq!(
        recorded.len(),
        replayed.len(),
        "rows replayed against {name}"
    );
    for (golden, new) in recorded.iter().zip(replayed) {
        if let Err(difference) = compare(golden, new) {
            panic!("{name} differs: {difference}");
        }
    }
}

/// The offset basis of 64-bit FNV-1a.
pub const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a, 64 bit, carrying on from `hash` (start with [`FNV_OFFSET`]).
pub fn fnv1a_from(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// FNV-1a, 64 bit, of `bytes`.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    fnv1a_from(FNV_OFFSET, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| (*line).to_owned()).collect()
    }

    /// Without the leading empty line, the first recorded row would share the
    /// harness's line and the `grep '^TRACE'` would drop it.
    #[test]
    fn a_recording_marks_every_line_with_its_tag() {
        assert_eq!(
            recording_lines("clip", ["a,1", "b,2"]),
            ["", "TRACE clip a,1", "TRACE clip b,2"]
        );
        assert_eq!(recording_lines("clip", Vec::<String>::new()), [""]);
    }

    /// Without the `record_with` text in the panic, the failure would not say
    /// how to make the fixture.
    #[test]
    #[should_panic(expected = "Record it with:\npwq test record_x")]
    fn a_missing_fixture_says_how_to_record_it() {
        let none = std::env::temp_dir().join(format!(
            "gt-playtest-golden-none-{}.csv",
            std::process::id()
        ));
        read_fixture(&none, "pwq test record_x");
    }

    #[test]
    fn a_fixture_is_read_whole() {
        let path =
            std::env::temp_dir().join(format!("gt-playtest-golden-{}.csv", std::process::id()));
        fs::write(&path, "a\nb\n").unwrap();
        let text = read_fixture(&path, "unused");
        fs::remove_file(&path).unwrap();
        assert_eq!(text, "a\nb\n");
    }

    #[test]
    fn equal_lines_pass() {
        assert_lines_match("t.csv", "a\nb\n", &strings(&["a", "b"]));
    }

    /// Without the line number in the message, a drift names no row.
    #[test]
    #[should_panic(expected = "t.csv, line 2")]
    fn a_changed_line_is_named_by_its_number() {
        assert_lines_match("t.csv", "a\nb\n", &strings(&["a", "c"]));
    }

    /// Without the final count check, a replay that stops early would pass the
    /// zip over the lines it has.
    #[test]
    #[should_panic(expected = "the lines of t.csv")]
    fn a_replay_one_line_short_fails_on_the_count() {
        assert_lines_match("t.csv", "a\nb\n", &strings(&["a"]));
    }

    /// Without the blank-line filter, the empty and the spaces-only lines would
    /// reach `parse` and panic as malformed.
    #[test]
    fn rows_are_parsed_under_their_header() {
        let rows = parse_rows("t.csv", "h\n\n1\n  \n2\n", "h", |line| {
            line.parse::<u32>().ok()
        });
        assert_eq!(rows, [1, 2]);
    }

    #[test]
    #[should_panic(expected = "the header line of t.csv")]
    fn a_wrong_header_fails() {
        parse_rows("t.csv", "g\n1\n", "h", |line| line.parse::<u32>().ok());
    }

    #[test]
    #[should_panic(expected = "a malformed row of t.csv: \"x\"")]
    fn a_malformed_row_names_itself() {
        parse_rows("t.csv", "h\nx\n", "h", |line| line.parse::<u32>().ok());
    }

    fn same_number(a: &u32, b: &u32) -> Result<(), String> {
        if a == b {
            Ok(())
        } else {
            Err(format!("{a} is {b}"))
        }
    }

    /// Without the pairwise loop, matching counts alone would pass.
    #[test]
    #[should_panic(expected = "t.csv differs: 2 is 3")]
    fn the_first_difference_is_reported() {
        assert_rows_match("t.csv", &[1, 2, 4], &[1, 3, 5], same_number);
    }

    /// The compare must not run on a replay of another length: it would report
    /// a difference of values where the rows are simply missing.
    #[test]
    #[should_panic(expected = "rows replayed against t.csv")]
    fn a_row_count_mismatch_fails_before_any_compare() {
        assert_rows_match("t.csv", &[1, 2], &[9], same_number);
    }

    /// The constants and the fold are the standard ones: a wrong prime or
    /// offset changes every hash.
    #[test]
    fn fnv1a_is_the_64_bit_fnv_1a() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
        assert_eq!(fnv1a_from(fnv1a(b"foo"), b"bar"), fnv1a(b"foobar"));
    }
}
