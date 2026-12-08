//! The part of the map a panel shows: map shares to frame shares (0..1 of the
//! panel, y down). The wheel zooms around the pointer and a drag pans.

/// How much one notch of the wheel zooms.
pub(crate) const ZOOM_STEP: f32 = 1.3;

/// What a panel shows of the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    /// How far in the view is: at least 1, the whole map.
    pub zoom: f32,
    /// The map share in the middle of the panel.
    pub centre: [f32; 2],
}

impl Default for View {
    /// The whole map: frame shares are map shares.
    fn default() -> Self {
        Self {
            zoom: 1.0,
            centre: [0.5, 0.5],
        }
    }
}

impl View {
    /// Where a map share lies in the panel, as a frame share.
    pub fn to_frame(self, share: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| (share[i] - self.centre[i]) * self.zoom + 0.5)
    }

    /// The map share at a frame share: the inverse of [`Self::to_frame`].
    pub fn to_map(self, frame: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| (frame[i] - 0.5) / self.zoom + self.centre[i])
    }

    /// Zoomed by `lines` of the wheel, up to `zoom_max` (at least 1), the map
    /// point under the frame share `around` staying there unless an edge of the
    /// map stops it.
    pub fn zoomed(self, lines: f32, around: [f32; 2], zoom_max: f32) -> View {
        if !(lines.is_finite() && around.iter().all(|v| v.is_finite())) {
            return self;
        }
        let kept = self.to_map(around);
        let zoom = (self.zoom * ZOOM_STEP.powf(lines)).clamp(1.0, zoom_max);
        View {
            zoom,
            centre: std::array::from_fn(|i| kept[i] - (around[i] - 0.5) / zoom),
        }
        .on_map()
    }

    /// Panned so the map follows a pointer that moved by `frame_delta`.
    pub fn panned(self, frame_delta: [f32; 2]) -> View {
        if !frame_delta.iter().all(|v| v.is_finite()) {
            return self;
        }
        View {
            centre: std::array::from_fn(|i| self.centre[i] - frame_delta[i] / self.zoom),
            ..self
        }
        .on_map()
    }

    /// The centre kept where the panel shows nothing off the map.
    fn on_map(self) -> View {
        let half = 0.5 / self.zoom;
        View {
            centre: self.centre.map(|c| c.clamp(half, 1.0 - half)),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5
    }

    #[test]
    fn the_default_view_is_the_identity() {
        let v = View::default();
        for p in [[0.0, 0.0], [1.0, 1.0], [0.3, 0.8]] {
            assert!(close(v.to_frame(p), p) && close(v.to_map(p), p), "{p:?}");
        }
    }

    #[test]
    fn to_map_undoes_to_frame() {
        let v = View {
            zoom: 3.0,
            centre: [0.3, 0.7],
        };
        for p in [[0.0, 0.0], [1.0, 1.0], [0.3, 0.8]] {
            assert!(close(v.to_map(v.to_frame(p)), p), "{p:?}");
        }
        assert!(close(v.to_frame(v.centre), [0.5, 0.5]));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let v = View::default().zoomed(2.0, [0.3, 0.6], 4.0);
        assert!((v.zoom - 1.69).abs() < 1e-5);
        let under = View::default().to_map([0.3, 0.6]);
        assert!(close(v.to_map([0.3, 0.6]), under));
    }

    #[test]
    fn zoom_and_centre_clamp() {
        let out = View::default().zoomed(-5.0, [0.9, 0.1], 4.0);
        assert_eq!(out, View::default()); // zoom 1 is always centred
        let max = View::default().zoomed(50.0, [1.0, 1.0], 4.0);
        assert_eq!(max.zoom, 4.0);
        assert!(close(max.centre, [0.875, 0.875])); // h = 0.125
    }

    #[test]
    fn panning_follows_the_pointer_exactly() {
        let v = View {
            zoom: 2.0,
            centre: [0.5, 0.5],
        };
        let p = v.to_map([0.4, 0.5]);
        let moved = v.panned([0.1, 0.0]);
        // The point dragged from 0.4 now sits at 0.5.
        assert!(close(moved.to_map([0.5, 0.5]), p));
        // Nothing to pan at zoom 1.
        assert_eq!(View::default().panned([0.3, 0.3]), View::default());
    }

    #[test]
    fn non_finite_input_leaves_the_view() {
        let v = View {
            zoom: 2.0,
            centre: [0.4, 0.6],
        };
        assert_eq!(v.zoomed(f32::NAN, [0.5, 0.5], 4.0), v);
        assert_eq!(v.zoomed(1.0, [f32::NAN, 0.5], 4.0), v);
        assert_eq!(v.panned([f32::INFINITY, 0.0]), v);
    }
}
