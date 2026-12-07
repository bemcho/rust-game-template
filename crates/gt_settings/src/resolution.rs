//! The sizes a player can pick for the display.

use crate::values::PixelSize;

/// The window sizes offered, smallest first.
pub const WINDOWED_SIZES: [PixelSize; 6] = [
    PixelSize {
        width: 1280,
        height: 720,
    },
    PixelSize {
        width: 1366,
        height: 768,
    },
    PixelSize {
        width: 1600,
        height: 900,
    },
    PixelSize {
        width: 1920,
        height: 1080,
    },
    PixelSize {
        width: 2560,
        height: 1440,
    },
    PixelSize {
        width: 3840,
        height: 2160,
    },
];

/// The fullscreen sizes to offer: each of the monitor's video mode sizes once,
/// and `current`, ordered by width then height.
pub fn resolution_choices(modes: &[PixelSize], current: PixelSize) -> Vec<PixelSize> {
    let mut sizes = modes.to_vec();
    sizes.push(current);
    sizes.sort_by_key(|size| (size.width, size.height));
    sizes.dedup();
    sizes
}

/// The window sizes to offer on this monitor, smallest first. A monitor too
/// small for all of `WINDOWED_SIZES` offers its own size.
pub fn windowed_size_choices(monitor: PixelSize) -> Vec<PixelSize> {
    let mut sizes: Vec<_> = WINDOWED_SIZES
        .into_iter()
        .filter(|size| size.fits(monitor))
        .collect();
    if sizes.is_empty() {
        sizes.push(monitor);
    }
    sizes
}

/// `wanted` if the monitor can show it, else the largest window size offered.
#[cfg_attr(not(test), allow(dead_code))] // Nothing applies a window size yet.
pub(crate) fn fit_windowed_size(wanted: PixelSize, monitor: PixelSize) -> PixelSize {
    if wanted.fits(monitor) {
        return wanted;
    }
    windowed_size_choices(monitor).pop().unwrap_or(monitor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: u32, height: u32) -> PixelSize {
        PixelSize { width, height }
    }

    #[test]
    fn resolution_choices_dedupe_sort_and_keep_current() {
        // A monitor lists a size once per refresh rate.
        let modes = [size(1920, 1080), size(1280, 720), size(1920, 1080)];
        assert_eq!(
            resolution_choices(&modes, size(1600, 900)),
            [size(1280, 720), size(1600, 900), size(1920, 1080)]
        );
    }

    #[test]
    fn resolution_choices_sort_by_width_then_height() {
        let modes = [size(1280, 1024), size(1920, 1080), size(1280, 720)];
        assert_eq!(
            resolution_choices(&modes, size(1280, 720)),
            [size(1280, 720), size(1280, 1024), size(1920, 1080)]
        );
    }

    #[test]
    fn windowed_choices_fit_the_monitor() {
        assert_eq!(
            windowed_size_choices(size(1920, 1080)),
            [
                size(1280, 720),
                size(1366, 768),
                size(1600, 900),
                size(1920, 1080)
            ]
        );
        assert_eq!(windowed_size_choices(size(1024, 768)), [size(1024, 768)]);
    }

    #[test]
    fn a_windowed_size_larger_than_the_monitor_falls_back() {
        let monitor = size(1920, 1080);
        assert_eq!(fit_windowed_size(size(2560, 1440), monitor), monitor);
        assert_eq!(fit_windowed_size(size(1600, 900), monitor), size(1600, 900));
        // Too tall alone is too large.
        assert_eq!(fit_windowed_size(size(1280, 1200), monitor), monitor);
        assert_eq!(
            fit_windowed_size(size(1280, 720), size(1024, 768)),
            size(1024, 768)
        );
    }
}
