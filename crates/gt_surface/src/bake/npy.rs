//! NumPy's `.npy` format, version 1.0, for little-endian `f32` arrays: a text
//! header and the raw values, so an encoder needs no image crate on this side.

use std::io;

/// The magic, version and header length before the header text.
const PREFIX: usize = 10;

fn header(shape: &[usize]) -> Vec<u8> {
    // A trailing comma makes Python read a one-dimensional shape as a tuple.
    let sizes: String = shape.iter().map(|n| format!("{n}, ")).collect();
    let mut text = format!("{{'descr': '<f4', 'fortran_order': False, 'shape': ({sizes}), }}");
    // Spaces and a newline end it on a multiple of 64 bytes.
    let length = (PREFIX + text.len() + 1).next_multiple_of(64) - PREFIX;
    text.push_str(&" ".repeat(length - 1 - text.len()));
    text.push('\n');
    let mut bytes = b"\x93NUMPY\x01\x00".to_vec();
    bytes.extend((length as u16).to_le_bytes());
    bytes.extend(text.into_bytes());
    bytes
}

/// The file's bytes: `data`, row-major, as an array of `shape`. A shape that
/// does not hold exactly `data.len()` values is `InvalidInput`.
pub fn encode(shape: &[usize], data: &[f32]) -> io::Result<Vec<u8>> {
    if shape.iter().product::<usize>() != data.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("a shape of {shape:?} does not hold {} values", data.len()),
        ));
    }
    let mut bytes = header(shape);
    for value in data {
        bytes.extend(value.to_le_bytes());
    }
    Ok(bytes)
}

/// Writes `data`, row-major, as an array of `shape` to `path`.
#[cfg(not(target_arch = "wasm32"))]
pub fn write(path: &std::path::Path, shape: &[usize], data: &[f32]) -> io::Result<()> {
    std::fs::write(path, encode(shape, data)?)
}

/// Files are not written on the web: `Unsupported`.
#[cfg(target_arch = "wasm32")]
pub fn write(_path: &std::path::Path, _shape: &[usize], _data: &[f32]) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_names_the_shape_and_ends_on_a_64_byte_line() {
        let bytes = header(&[2048, 2048, 3]);
        assert_eq!(bytes.len(), 128);
        assert_eq!(&bytes[..8], b"\x93NUMPY\x01\x00");
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 118);
        let text = std::str::from_utf8(&bytes[PREFIX..]).expect("an ASCII header");
        assert!(
            text.starts_with(
                "{'descr': '<f4', 'fortran_order': False, 'shape': (2048, 2048, 3, ), }"
            )
        );
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn encode_is_the_bytes_write_writes() {
        let data = [0.0, 1.0, 2.5, -3.0, 0.125, 7.0];
        let path = std::env::temp_dir().join(format!("gt-surface-npy-{}.npy", std::process::id()));
        write(&path, &[3, 2], &data).expect("write the array");
        let written = std::fs::read(&path).expect("read it back");
        std::fs::remove_file(&path).expect("remove the file");
        assert_eq!(written, encode(&[3, 2], &data).expect("encode the array"));
        assert_eq!(written.len(), 128 + 24);
    }

    #[test]
    fn a_shape_that_does_not_fit_its_data_is_an_error() {
        let error = encode(&[3, 3], &[0.0; 8]).expect_err("nine values are not eight");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
