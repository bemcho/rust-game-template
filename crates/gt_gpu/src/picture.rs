//! Supersampling dimensions for a window or a fixed-size offscreen view.

/// A requested render scale and the device's maximum 2D texture dimension.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderScaleRules {
    /// At least one. One draws directly at the output resolution.
    pub factor: f32,
    /// Set from the device before allocating images. Defaults to no cap.
    pub max_side: u32,
}

impl Default for RenderScaleRules {
    fn default() -> Self {
        Self {
            factor: 1.0,
            max_side: u32::MAX,
        }
    }
}

/// Physical dimensions and scale to use together on the render target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureSize {
    pub pixels: [u32; 2],
    /// Actual supersampling after applying the device limit.
    pub factor: f32,
    /// Pixels per logical unit, including supersampling.
    pub scale_factor: f32,
}

impl PictureSize {
    pub fn is_native(self) -> bool {
        self.factor == 1.0
    }
}

/// An invalid request or an output that cannot fit even at native size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureError {
    InvalidFactor,
    InvalidDpi,
    TooLarge { side: u32, limit: u32 },
}

impl std::fmt::Display for PictureError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidFactor => out.write_str("render scale must be finite and at least one"),
            Self::InvalidDpi => {
                out.write_str("pixels per logical unit must be positive and finite")
            }
            Self::TooLarge { side, limit } => write!(
                out,
                "output side of {side} pixels exceeds texture limit {limit}"
            ),
        }
    }
}

impl std::error::Error for PictureError {}

impl RenderScaleRules {
    /// Fit a physical output size to the device. Use the window's scale factor
    /// for `dpi`, or one for a capture measured in pixels. Keep the previous
    /// image on `Ok(None)` (a zero-sized output, e.g. a minimized window).
    ///
    /// Both axes use one factor. Rounding can move an edge by half a target pixel.
    pub fn fit(self, output: [u32; 2], dpi: f32) -> Result<Option<PictureSize>, PictureError> {
        if !self.factor.is_finite() || self.factor < 1.0 {
            return Err(PictureError::InvalidFactor);
        }
        if output.contains(&0) {
            return Ok(None);
        }
        let side = output[0].max(output[1]);
        if side > self.max_side {
            return Err(PictureError::TooLarge {
                side,
                limit: self.max_side,
            });
        }
        // In `f32`, as a capture sizes its picture: the two must agree to the pixel.
        let factor = self.factor.min(self.max_side as f32 / side as f32);
        let pixels = output.map(|n| (n as f32 * factor).round() as u32);
        let scale_factor = dpi * factor;
        if !scale_factor.is_finite() || scale_factor <= 0.0 {
            return Err(PictureError::InvalidDpi);
        }
        Ok(Some(PictureSize {
            pixels,
            factor,
            scale_factor,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_orientations_fit_the_limit_without_changing_logical_size() {
        let rules = RenderScaleRules {
            factor: 2.0,
            max_side: 2000,
        };
        for (window, expected) in [([1280, 720], [2000, 1125]), ([720, 1280], [1125, 2000])] {
            let size = rules.fit(window, 1.25).unwrap().unwrap();
            assert_eq!(size.pixels, expected);
            assert!(!size.is_native());
            assert!(size.factor < rules.factor);
            assert_eq!(
                size.pixels.map(|n| n as f32 / size.scale_factor),
                window.map(|n| n as f32 / 1.25)
            );
        }
    }

    #[test]
    fn dpi_changes_leave_the_image_alone_and_odd_sizes_round_to_nearest() {
        let rules = RenderScaleRules {
            factor: 1.5,
            ..Default::default()
        };
        let film = rules.fit([801, 601], 1.0).unwrap().unwrap();
        let screen = rules.fit([801, 601], 2.0).unwrap().unwrap();
        assert_eq!(film.pixels, [1202, 902]);
        assert_eq!(film.pixels, screen.pixels);
        assert_eq!(film.scale_factor * 2.0, screen.scale_factor);
    }

    #[test]
    fn a_fractional_scale_rounds_as_single_precision_does() {
        let rules = RenderScaleRules {
            factor: 1.3,
            ..Default::default()
        };
        let size = rules.fit([1025, 601], 1.0).unwrap().unwrap();
        assert_eq!(size.pixels, [1333, 781]);
    }

    #[test]
    fn a_minimized_window_waits_and_a_full_width_one_stays_native() {
        let rules = RenderScaleRules {
            factor: 2.0,
            max_side: 1280,
        };
        assert_eq!(rules.fit([0, 720], 1.0), Ok(None));
        let native = rules.fit([1280, 720], 1.0).unwrap().unwrap();
        assert!(native.is_native());
        assert_eq!(native.pixels, [1280, 720]);
        assert_eq!(
            rules.fit([1281, 720], 1.0),
            Err(PictureError::TooLarge {
                side: 1281,
                limit: 1280
            })
        );
    }

    #[test]
    fn invalid_scales_cannot_produce_a_target() {
        let rules = RenderScaleRules::default();
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(rules.fit([1, 1], bad), Err(PictureError::InvalidDpi));
            let bad_rules = RenderScaleRules {
                factor: bad,
                ..rules
            };
            assert_eq!(bad_rules.fit([1, 1], 1.0), Err(PictureError::InvalidFactor));
        }
    }
}
