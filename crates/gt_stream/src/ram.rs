//! The rules and the words of the RAM fill: whether a file fits beside what is
//! free, what the machine has free, and the two log lines. Plain Rust; the
//! fill itself is in `plugin::ram`.

/// Bytes per GB in the log; GB here are GiB, as in the VRAM budget.
const GIB: f64 = (1u64 << 30) as f64;

/// Whether a file of `next` bytes fits in the `available` RAM beside the reads
/// `in_flight`, with `headroom` to spare.
pub(crate) fn fits_in_ram(available: u64, in_flight: u64, next: u64, headroom: u64) -> bool {
    available.saturating_sub(in_flight).saturating_sub(next) >= headroom
}

/// `MemAvailable` in bytes, from the text of `/proc/meminfo`.
#[cfg(target_os = "linux")]
pub(crate) fn mem_available(meminfo: &str) -> Option<u64> {
    let line = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    kib.checked_mul(1024)
}

/// The line logged once every file is in RAM or left on disk.
pub(crate) fn filled_line(n: usize, bytes: u64, seconds: f64, nouns: &str) -> String {
    let gb = bytes as f64 / GIB;
    format!("Read {n} {nouns} ({gb:.1} GB) into RAM in {seconds:.1} s")
}

/// The line logged when the first file that does not fit ends the fill: `n` of
/// `total` files are in RAM, with `bytes`, and `available` bytes are free.
pub(crate) fn stopped_line(
    n: usize,
    total: usize,
    bytes: u64,
    available: u64,
    nouns: &str,
) -> String {
    let gb = bytes as f64 / GIB;
    let free = available as f64 / GIB;
    format!(
        "RAM fill stopped at {n} of {total} {nouns} ({gb:.1} GB): {free:.1} GB free; the rest load from disk"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADROOM: u64 = 4 << 30;

    #[test]
    fn a_file_fits_only_with_the_headroom_to_spare() {
        assert!(fits_in_ram(HEADROOM + 100, 0, 100, HEADROOM));
        assert!(
            !fits_in_ram(HEADROOM + 99, 0, 100, HEADROOM),
            "one byte short"
        );
        assert!(
            !fits_in_ram(HEADROOM + 100, 1, 100, HEADROOM),
            "reads in flight count"
        );
        assert!(fits_in_ram(HEADROOM + 150, 50, 100, HEADROOM));
        assert!(
            !fits_in_ram(10, 20, 30, HEADROOM),
            "less free than the reads"
        );
    }

    #[test]
    fn the_fill_leaves_room_for_what_the_game_grows_after_it() {
        // One game's peak memory reached 11.7 GiB after a fill that ended near
        // 8.5 GiB: it grew by about a tenth of a 32 GiB machine.
        let file = 100 << 20;
        let grows_after_the_fill = (32 << 30) / 10;
        assert!(!fits_in_ram(grows_after_the_fill + file, 0, file, HEADROOM));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn mem_available_is_read_in_bytes() {
        let meminfo = "MemTotal:       31728204 kB\n\
                       MemFree:         9409400 kB\n\
                       MemAvailable:   14940608 kB\n\
                       Buffers:          123456 kB\n";
        assert_eq!(mem_available(meminfo), Some(14_940_608 * 1024));
        assert_eq!(mem_available("MemTotal: 1 kB\n"), None);
        assert_eq!(mem_available("MemAvailable: lots kB\n"), None);
    }

    #[test]
    fn the_fill_lines_are_todays_with_the_games_nouns() {
        // The words a game gives for its files are the only change.
        assert_eq!(
            filled_line(12, 3_650_722_201, 5.64, "big files"),
            "Read 12 big files (3.4 GB) into RAM in 5.6 s"
        );
        assert_eq!(
            stopped_line(3, 10, 2 << 30, 5 << 30, "big files"),
            "RAM fill stopped at 3 of 10 big files (2.0 GB): 5.0 GB free; the rest load from disk"
        );
    }
}
