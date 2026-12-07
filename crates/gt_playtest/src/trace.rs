//! The `--trace-frames` CSV: one row per frame, for hunting hitches without a
//! profiler build.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

/// The header line, newline included.
pub fn csv_header(columns: &[&str]) -> String {
    [&["frame_index", "elapsed_s"], columns].concat().join(",") + "\n"
}

/// One frame's row, newline included.
pub fn csv_row(index: u32, elapsed_s: f64, cells: &[String]) -> String {
    let leading = [index.to_string(), format!("{elapsed_s:.4}")];
    [&leading, cells].concat().join(",") + "\n"
}

#[cfg(not(target_arch = "wasm32"))]
pub fn create_trace(path: &Path) -> io::Result<BufWriter<File>> {
    File::create(path).map(BufWriter::new)
}

#[cfg(target_arch = "wasm32")]
pub fn create_trace(_path: &Path) -> io::Result<BufWriter<File>> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Appends a line, flushed at once so a killed run keeps its trace.
pub fn append(file: &mut impl Write, line: &str) -> io::Result<()> {
    file.write_all(line.as_bytes())?;
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_names_the_leading_and_the_game_columns() {
        assert_eq!(
            csv_header(&["gpu_ms", "units"]),
            "frame_index,elapsed_s,gpu_ms,units\n"
        );
        assert_eq!(csv_header(&[]), "frame_index,elapsed_s\n");
    }

    #[test]
    fn a_row_keeps_empty_cells_in_their_columns() {
        assert_eq!(
            csv_row(7, 12.34567, &["14.26".into(), String::new()]),
            "7,12.3457,14.26,\n"
        );
    }

    #[test]
    fn a_row_without_columns_has_only_the_leading_ones() {
        assert_eq!(csv_row(0, 0.0, &[]), "0,0.0000\n");
    }
}
