//! The part of the map a panel shows: map shares to frame shares (0..1 of the
//! panel, y down). The wheel zooms around the pointer; a drag pans and the keys
//! slide.

/// How much one notch of the wheel zooms.
pub(crate) const ZOOM_STEP: f32 = 1.3;

/// What a panel shows of the map. A frame of another shape than the square map
/// shows, at zoom 1, the share `span` of it on each axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapView {
    /// How far in the view is: 1 shows `span` of the map.
    pub zoom: f32,
    /// The map share in the middle of the panel.
    pub centre: [f32; 2],
    pub(crate) span: [f32; 2],
}

impl Default for MapView {
    /// The whole map: frame shares are map shares.
    fn default() -> Self {
        Self::new([1.0, 1.0], 1.0, [0.5, 0.5])
    }
}

impl MapView {
    /// The view as given. Each `span` is above 0 and at most 1; any other
    /// value is taken as 1.
    pub fn new(span: [f32; 2], zoom: f32, centre: [f32; 2]) -> MapView {
        let span = span.map(|share| {
            if share > 0.0 && share <= 1.0 {
                share
            } else {
                1.0
            }
        });
        MapView { zoom, centre, span }
    }

    /// The share of the map the frame shows at zoom 1, on each axis.
    pub fn span(self) -> [f32; 2] {
        self.span
    }

    /// The least zoom: the whole map fits the frame.
    pub fn zoom_min(self) -> f32 {
        self.span[0].min(self.span[1])
    }

    /// Where a map share lies in the panel, as a frame share.
    pub fn to_frame(self, share: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| (share[i] - self.centre[i]) * self.zoom / self.span[i] + 0.5)
    }

    /// The map share at a frame share: the inverse of [`Self::to_frame`].
    pub fn to_map(self, frame: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| (frame[i] - 0.5) * self.span[i] / self.zoom + self.centre[i])
    }

    /// Zoomed by `lines` of the wheel, from [`Self::zoom_min`] up to `zoom_max`
    /// (at least 1), the map point under the frame share `around` staying there
    /// unless an edge of the map stops it.
    pub fn zoomed(self, lines: f32, around: [f32; 2], zoom_max: f32) -> MapView {
        if !(lines.is_finite() && around.iter().all(|v| v.is_finite())) {
            return self;
        }
        let kept = self.to_map(around);
        let zoom = (self.zoom * ZOOM_STEP.powf(lines)).clamp(self.zoom_min(), zoom_max);
        MapView {
            zoom,
            centre: std::array::from_fn(|i| kept[i] - (around[i] - 0.5) * self.span[i] / zoom),
            ..self
        }
        .on_map()
    }

    /// Panned so the map follows a pointer that moved by `frame_delta`.
    pub fn panned(self, frame_delta: [f32; 2]) -> MapView {
        if !frame_delta.iter().all(|v| v.is_finite()) {
            return self;
        }
        MapView {
            centre: std::array::from_fn(|i| {
                self.centre[i] - frame_delta[i] * self.span[i] / self.zoom
            }),
            ..self
        }
        .on_map()
    }

    /// Slid `by` map shares (right and down positive).
    pub fn slid(self, by: [f32; 2]) -> MapView {
        if !by.iter().all(|v| v.is_finite()) {
            return self;
        }
        MapView {
            centre: std::array::from_fn(|i| self.centre[i] + by[i]),
            ..self
        }
        .on_map()
    }

    /// How far held keys slide in `seconds`, in map shares: `held` is +1 for
    /// right and down, -1 for left and up, and `pace` is in visible frames a
    /// second. A diagonal is no faster than a straight slide, and one call is
    /// never more than `max_step` seconds' worth, so a hitch does not throw the
    /// view across the map. A clock that is not a number slides nothing.
    pub fn slide_step(self, held: [f32; 2], pace: f32, seconds: f32, max_step: f32) -> [f32; 2] {
        if held == [0.0, 0.0] || !seconds.is_finite() {
            return [0.0, 0.0];
        }
        let normal = (held[0] * held[0] + held[1] * held[1]).sqrt().recip();
        let step = seconds.clamp(0.0, max_step);
        std::array::from_fn(|i| held[i] * normal * self.span[i] / self.zoom * pace * step)
    }

    /// The centre kept where the panel shows nothing off the map; an axis the
    /// map does not fill is centred.
    pub fn on_map(self) -> MapView {
        let centre = std::array::from_fn(|i| {
            let half = 0.5 * self.span[i] / self.zoom;
            if half >= 0.5 {
                0.5
            } else {
                self.centre[i].clamp(half, 1.0 - half)
            }
        });
        MapView { centre, ..self }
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
        let v = MapView::default();
        for p in [[0.0, 0.0], [1.0, 1.0], [0.3, 0.8]] {
            assert!(close(v.to_frame(p), p) && close(v.to_map(p), p), "{p:?}");
        }
    }

    #[test]
    fn to_map_undoes_to_frame() {
        let v = MapView {
            zoom: 3.0,
            centre: [0.3, 0.7],
            ..MapView::default()
        };
        for p in [[0.0, 0.0], [1.0, 1.0], [0.3, 0.8]] {
            assert!(close(v.to_map(v.to_frame(p)), p), "{p:?}");
        }
        assert!(close(v.to_frame(v.centre), [0.5, 0.5]));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let v = MapView::default().zoomed(2.0, [0.3, 0.6], 4.0);
        assert!((v.zoom - 1.69).abs() < 1e-5);
        let under = MapView::default().to_map([0.3, 0.6]);
        assert!(close(v.to_map([0.3, 0.6]), under));
    }

    #[test]
    fn zoom_and_centre_clamp() {
        let out = MapView::default().zoomed(-5.0, [0.9, 0.1], 4.0);
        assert_eq!(out, MapView::default()); // zoom 1 is always centred
        let max = MapView::default().zoomed(50.0, [1.0, 1.0], 4.0);
        assert_eq!(max.zoom, 4.0);
        assert!(close(max.centre, [0.875, 0.875])); // h = 0.125
    }

    #[test]
    fn panning_follows_the_pointer_exactly() {
        let v = MapView {
            zoom: 2.0,
            centre: [0.5, 0.5],
            ..MapView::default()
        };
        let p = v.to_map([0.4, 0.5]);
        let moved = v.panned([0.1, 0.0]);
        // The point dragged from 0.4 now sits at 0.5.
        assert!(close(moved.to_map([0.5, 0.5]), p));
        // Nothing to pan at zoom 1.
        assert_eq!(MapView::default().panned([0.3, 0.3]), MapView::default());
    }

    #[test]
    fn an_unusable_span_is_taken_as_one() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.5, 2.0] {
            let view = MapView::new([bad; 2], 1.0, [0.5, 0.5]);
            assert_eq!(view, MapView::default(), "{bad}");
            assert_eq!(view.zoomed(1.0, [0.5, 0.5], 4.0).span(), [1.0; 2]);
        }
        let half = MapView::new([f32::NAN, 0.5], 1.0, [0.5, 0.5]);
        assert_eq!(half.span(), [1.0, 0.5]);
    }

    #[test]
    fn non_finite_input_leaves_the_view() {
        let v = MapView {
            zoom: 2.0,
            centre: [0.4, 0.6],
            ..MapView::default()
        };
        assert_eq!(v.zoomed(f32::NAN, [0.5, 0.5], 4.0), v);
        assert_eq!(v.zoomed(1.0, [f32::NAN, 0.5], 4.0), v);
        assert_eq!(v.panned([f32::INFINITY, 0.0]), v);
    }

    /// A game's painted map in a wider sheet: 1408 x 768 of 1440 x 1440.
    const SPAN: [f32; 2] = [1408.0 / 1440.0, 768.0 / 1440.0];
    const EDGE: [f32; 2] = [0.9, 0.2];

    /// The painted map's middle, filling the frame.
    fn home() -> MapView {
        MapView::new(SPAN, 1.0, [719.0 / 1440.0, 721.0 / 1440.0])
    }

    /// Zoomed in, centred.
    fn zoomed_in(zoom: f32) -> MapView {
        MapView::new(SPAN, zoom, [0.5, 0.5])
    }

    /// A slide as a share of the frame, which is what moves on screen.
    fn on_screen(view: MapView, by: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| by[i] * view.zoom / SPAN[i])
    }

    #[test]
    fn a_span_of_one_is_todays_view_exactly() {
        let bits = |v: [f32; 2]| v.map(f32::to_bits);
        let kept_on = |centre: [f32; 2], zoom: f32| {
            let half = 0.5 / zoom;
            centre.map(|c| c.clamp(half, 1.0 - half))
        };
        for zoom in [1.0f32, 1.69, 4.0] {
            for centre in [[0.5f32, 0.5], [0.3, 0.7]] {
                let view = MapView::new([1.0, 1.0], zoom, centre);
                assert_eq!(bits(view.on_map().centre), bits(kept_on(centre, zoom)));
                for p in [[0.0f32, 0.0], [1.0, 1.0], [0.3, 0.8], [0.123, 0.987]] {
                    let frame = std::array::from_fn(|i| (p[i] - centre[i]) * zoom + 0.5);
                    assert_eq!(bits(view.to_frame(p)), bits(frame));
                    let map = std::array::from_fn(|i| (p[i] - 0.5) / zoom + centre[i]);
                    assert_eq!(bits(view.to_map(p)), bits(map));

                    for lines in [-1.0f32, 0.5, 2.0] {
                        let next = (zoom * ZOOM_STEP.powf(lines)).clamp(1.0, 4.0);
                        let under: [f32; 2] = std::array::from_fn(|i| map[i] - (p[i] - 0.5) / next);
                        let zoomed = view.zoomed(lines, p, 4.0);
                        assert_eq!(zoomed.zoom.to_bits(), next.to_bits());
                        assert_eq!(bits(zoomed.centre), bits(kept_on(under, next)));
                    }

                    let moved = std::array::from_fn(|i| centre[i] - p[i] / zoom);
                    assert_eq!(bits(view.panned(p).centre), bits(kept_on(moved, zoom)));
                }
            }
        }
    }

    #[test]
    fn zoom_min_is_the_smaller_span() {
        assert_eq!(zoomed_in(1.0).zoom_min(), SPAN[1]);
        assert_eq!(zoomed_in(1.0).span(), SPAN);
        assert_eq!(MapView::default().zoom_min(), 1.0);
    }

    #[test]
    fn the_widest_view_fits_the_whole_map_and_centres_the_axis_it_cannot_fill() {
        let mut view = home().zoomed(-50.0, EDGE, 4.0);
        assert_eq!(view.zoom, SPAN[1]);
        let (low, high) = (view.to_frame([0.0; 2]), view.to_frame([1.0; 2]));
        assert!(low[1].abs() < 1e-4 && (high[1] - 1.0).abs() < 1e-4);
        assert!(low[0] > 0.0 && high[0] < 1.0);
        assert!((low[0] + high[0] - 1.0).abs() < 1e-4);
        for _ in 0..50 {
            view = view.zoomed(1.0, EDGE, 4.0);
        }
        assert_eq!(view.zoom, 4.0);
        let (low, high) = (view.to_map([0.0; 2]), view.to_map([1.0; 2]));
        assert!(close(
            [high[0] - low[0], high[1] - low[1]],
            SPAN.map(|s| s / 4.0)
        ));
        assert!(low.iter().all(|&v| v >= -1e-5) && high.iter().all(|&v| v <= 1.0 + 1e-5));
    }

    #[test]
    fn notches_step_out_from_the_home_view_to_the_whole_map() {
        let one = home().zoomed(-1.0, [0.5, 0.5], 4.0);
        assert!((one.zoom - 1.0 / 1.3).abs() < 1e-5);
        let two = one.zoomed(-1.0, [0.5, 0.5], 4.0);
        assert!((two.zoom - 1.0 / 1.69).abs() < 1e-5);
        assert!(two.zoom > two.zoom_min());
        assert_eq!(two.zoomed(-1.0, [0.5, 0.5], 4.0).zoom, two.zoom_min());
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer_with_a_span() {
        let view = home().zoomed(3.0, [0.3, 0.6], 4.0);
        for p in [[0.3, 0.4], [0.8, 0.9], [0.5, 0.5]] {
            assert!(close(view.to_map(view.to_frame(p)), p), "{p:?}");
        }
        let before = home().zoomed(2.0, [0.5, 0.5], 4.0);
        let around = [0.6, 0.45];
        let after = before.zoomed(1.0, around, 4.0);
        assert!(after.zoom > before.zoom);
        assert!(close(after.to_map(around), before.to_map(around)));
        // Zoomed out, the map is narrower than the frame and stays centred
        // sideways, so only the vertical point is kept.
        let out = home().zoomed(-1.0, around, 4.0);
        assert!((out.to_map(around)[1] - home().to_map(around)[1]).abs() < 1e-5);
    }

    #[test]
    fn a_slide_moves_the_centre_and_stops_at_the_sheets_edges() {
        let view = MapView::new(SPAN, 2.5, [0.3, 0.7]);
        let moved = view.slid([0.1, -0.05]);
        assert!(close(moved.centre, [0.4, 0.65]));
        assert_eq!(moved.zoom, view.zoom);
        assert!(close(view.slid([50.0, 50.0]).to_map([1.0; 2]), [1.0; 2]));
        assert!(close(view.slid([-50.0, -50.0]).to_map([0.0; 2]), [0.0; 2]));
        assert_eq!(view.slid([f32::NAN, 0.0]), view);

        for held in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
            let view = zoomed_in(4.0);
            let mut slid = view;
            for _ in 0..200 {
                slid = slid.slid(slid.slide_step(held, 1.5, 0.1, 0.1));
            }
            let axis = usize::from(held[0] == 0.0);
            let reached = if held[axis] > 0.0 {
                slid.to_map([1.0; 2])[axis]
            } else {
                slid.to_map([0.0; 2])[axis]
            };
            let wanted = if held[axis] > 0.0 { 1.0 } else { 0.0 };
            assert!((reached - wanted).abs() < 1e-5, "{held:?}: {reached}");
            assert!((slid.centre[1 - axis] - 0.5).abs() < 1e-5, "{held:?}");
        }
    }

    #[test]
    fn slide_step_is_half_the_visible_sheet_a_second() {
        for zoom in [2.0, 4.0] {
            let view = zoomed_in(zoom);
            for held in [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]] {
                let tenth = view.slide_step(held, 0.5, 0.1, 0.1);
                let wanted = std::array::from_fn(|i| 0.05 * SPAN[i] / zoom * held[i]);
                assert!(close(tenth, wanted), "{tenth:?} at {zoom}, {held:?}");
                // The same share of the frame whichever way it goes.
                let across = on_screen(view, tenth);
                assert!((across[0].hypot(across[1]) - 0.05).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn a_fast_slide_is_its_pace_and_a_diagonal_no_faster() {
        let view = zoomed_in(4.0);
        let plain = view.slide_step([1.0, 0.0], 0.5, 0.5, 0.1);
        let hurried = view.slide_step([1.0, 0.0], 1.5, 0.5, 0.1);
        assert!(close(hurried, plain.map(|v| 3.0 * v)));
        let straight = on_screen(view, plain);
        let diagonal = on_screen(view, view.slide_step([1.0, -1.0], 0.5, 0.5, 0.1));
        let share = std::f32::consts::FRAC_1_SQRT_2;
        assert!(close(diagonal, [straight[0] * share, -straight[0] * share]));
    }

    #[test]
    fn a_hitch_or_a_bad_clock_slides_no_further_than_max_step() {
        let view = zoomed_in(2.0);
        let step = |seconds| view.slide_step([1.0, 0.0], 0.5, seconds, 0.1);
        assert_eq!(step(1.0), step(0.1));
        assert_eq!(step(60.0), step(0.1));
        for seconds in [0.0, -0.5, f32::NAN, f32::INFINITY] {
            assert_eq!(step(seconds), [0.0, 0.0], "{seconds}");
        }
        assert_eq!(view.slide_step([0.0, 0.0], 0.5, 0.1, 0.1), [0.0, 0.0]);
    }

    #[test]
    fn nothing_slides_while_the_whole_map_is_in_view() {
        let wide = home().zoomed(-50.0, EDGE, 4.0);
        for held in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0], [1.0, 1.0]] {
            assert_eq!(wide.slid(wide.slide_step(held, 1.5, 0.1, 0.1)), wide);
        }
    }

    #[test]
    fn a_drag_pan_with_a_span_follows_the_pointer() {
        let view = zoomed_in(2.0);
        let held = view.to_map([0.4, 0.5]);
        assert!(close(view.panned([0.1, 0.0]).to_map([0.5, 0.5]), held));
    }
}
