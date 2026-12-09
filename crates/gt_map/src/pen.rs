//! The pen: the colour chosen, the stroke being drawn, and the scales and hit
//! tests that tie its screen sizes to the map. Sizes are in logical pixels on
//! the full map's frame; world points are (x, z) metres.

use crate::area::MapArea;
use crate::strokes::{
    PEN_COLOURS, STROKE_POINTS, STROKE_TOTAL_POINTS, Stroke, Strokes, point_to_segment, simplify,
    spaced,
};
use crate::view::MapView;

/// The pointer must move this far on screen (logical pixels) before the pen
/// adds a point: the same step at every zoom, converted through the view.
pub(crate) const PEN_SPACING: f32 = 4.0;
/// A released stroke is simplified to within this many screen pixels, at the
/// zoom it was released at.
pub(crate) const PEN_SIMPLIFY: f32 = 1.5;
/// How close on screen the pointer must come to a stroke's line for a right
/// click to rub it out.
pub(crate) const STROKE_REACH: f32 = 8.0;
/// The swatches: side, gap and margin inside the frame's padding box.
pub(crate) const SWATCH: f32 = 24.0;
pub(crate) const SWATCH_GAP: f32 = 6.0;
pub(crate) const SWATCH_MARGIN: f32 = 8.0;
/// The frame's border, in pixels (`FullMapFrame`), between the frame's outer
/// edge - where the pointer's share is measured - and the swatches' box.
pub(crate) const FRAME_BORDER: f32 = 2.0;
/// A stroke's thickness on screen, keyline included, at the whole map's zoom
/// and at the closest zoom: it grows gently, so a zoomed-in stroke covers no
/// more map than a zoomed-out one. A pencil's line, not a marker: 3.2 px at
/// zoom 1 and 4 at the closest zoom, and the fill between the keylines - the
/// coloured ink - a third of a marker's width. 3.2 is the thinnest law that
/// keeps a pixel of fill at every zoom (see [`STROKE_KEYLINE`]): a bar under
/// 3 px can round to a 2 px row that a 1 px keyline on each side would eat
/// whole.
pub(crate) const STROKE_MIN: f32 = 3.2;
pub(crate) const STROKE_MAX: f32 = 4.0;
/// The near-black keyline around a stroke, in pixels: the fill is what reads on
/// the fog, the keyline what reads on the pale paper. It stays a whole pixel:
/// `bevy_ui` lays a border out from taffy's rounded layout, which rounds each
/// border edge to a whole physical pixel (`round(cum + edge) - round(cum)`), so
/// a half-pixel keyline would come and go, edge by edge and bar by bar, with
/// where the segment happens to sit. One pixel is the smallest that always
/// draws.
pub(crate) const STROKE_KEYLINE: f32 = 1.0;
/// A segment shorter than this on screen is not drawn: at the caps the sheet
/// holds at most 4096 points, so the most nodes it can ask for is one per
/// segment. The fewest strokes that can hold 4096 points is 16 (256 points a
/// stroke), so there are at most 4096 - 16 = 4080 segments, before this skip.
pub(crate) const MIN_SEGMENT: f32 = 1.0;
/// A pin's size on screen, in pixels, and how close the pointer must be to
/// count as on it.
pub(crate) const PIN: f32 = 22.0;
pub(crate) const PIN_REACH: f32 = 11.0;
/// The note's type, in pixels: bright, with a thick near-black keyline, so it
/// reads over pale paper and over black fog alike.
pub(crate) const NOTE_SIZE: f32 = 17.0;
/// Room for the keyline and rounding at the frame's edges.
pub(crate) const NOTE_EDGE: f32 = 4.0;

/// The pen's chosen colour and the stroke being drawn, if any. The colour is a
/// preference, kept across the map's open and close; the stroke in flight is
/// the player's hand, committed to the [`Strokes`] when it ends.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pen {
    colour: u8,
    stroke: Option<Stroke>,
}

/// What adding the pointer's position to the stroke did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PenStep {
    /// No stroke is being drawn.
    Idle,
    /// The point was not added (the pointer has not moved far enough).
    Held,
    /// The point was added and the stroke goes on.
    Added,
    /// The point was added and a cap ended the stroke: commit it now.
    Ended,
}

impl Pen {
    pub fn colour(&self) -> u8 {
        self.colour
    }

    pub fn stroke(&self) -> Option<&Stroke> {
        self.stroke.as_ref()
    }

    pub fn drawing(&self) -> bool {
        self.stroke.is_some()
    }

    /// Chooses a swatch's colour; a swatch the pen already wears changes
    /// nothing (so the stroke ink is not redrawn for a no-op click).
    pub fn choose(&mut self, colour: u8) -> bool {
        if usize::from(colour) >= PEN_COLOURS || colour == self.colour {
            return false;
        }
        self.colour = colour;
        true
    }

    /// Starts a stroke at `at` in the world's metres, unless the map's stroke
    /// room is already spent: at the stroke cap (64) or when the whole point
    /// budget has room for fewer than a stroke's two points, the player must
    /// undo or rub one out.
    pub fn begin(&mut self, at: [f32; 2], strokes: &Strokes) -> bool {
        if strokes.is_full()
            || strokes.points() + 2 > STROKE_TOTAL_POINTS
            || !at.iter().all(|v| v.is_finite())
        {
            return false;
        }
        self.stroke = Some(Stroke {
            colour: self.colour,
            points: vec![at],
        });
        true
    }

    /// Whether the pointer has moved far enough from the stroke's last point
    /// for another one (see [`spaced`]).
    pub fn needs_point(&self, at: [f32; 2], spacing: f32) -> bool {
        self.stroke
            .as_ref()
            .and_then(|stroke| stroke.points.last())
            .is_some_and(|last| spaced(*last, at, spacing))
    }

    /// Adds a point the stroke is due (the caller has checked
    /// [`Self::needs_point`]): `used` is the points the committed strokes hold.
    /// A stroke that reaches its own cap or the map's whole point budget ends
    /// here, at the cap.
    pub fn extend(&mut self, at: [f32; 2], used: usize) -> PenStep {
        let Some(stroke) = self.stroke.as_mut() else {
            return PenStep::Idle;
        };
        if !at.iter().all(|v| v.is_finite()) {
            return PenStep::Held;
        }
        stroke.points.push(at);
        if stroke.points.len() >= STROKE_POINTS || used + stroke.points.len() >= STROKE_TOTAL_POINTS
        {
            return PenStep::Ended;
        }
        PenStep::Added
    }

    /// Ends the stroke: simplified to within `tolerance` metres and kept if at
    /// least two points survive, dropped otherwise. Returns whether a stroke
    /// was kept.
    pub fn finish(&mut self, strokes: &mut Strokes, tolerance: f32) -> bool {
        let Some(stroke) = self.stroke.take() else {
            return false;
        };
        if stroke.points.len() < 2 {
            return false;
        }
        let points = simplify(&stroke.points, tolerance);
        if points.len() < 2 {
            return false;
        }
        strokes.place(stroke.colour, &points)
    }
}

/// The world's metres one screen pixel covers at a view and a frame `width`
/// pixels wide (logical, as the UI lays out). `across` is the metres the frame
/// spans at zoom 1 (the view's span times the area's side): that over the
/// frame's width, zoom included. A frame that is not laid out yet has no scale,
/// and answers zero.
pub(crate) fn metres_per_px(view: &MapView, across: f32, width: f32) -> f32 {
    if !width.is_finite() || width <= 0.0 || !view.zoom.is_finite() || view.zoom <= 0.0 {
        return 0.0;
    }
    across / (width * view.zoom)
}

/// The smallest step the pen's stroke takes, in metres at this view.
pub(crate) fn pen_spacing(view: &MapView, across: f32, width: f32) -> f32 {
    metres_per_px(view, across, width) * PEN_SPACING
}

/// The release's simplification tolerance, in metres at this view.
pub(crate) fn release_tolerance(view: &MapView, across: f32, width: f32) -> f32 {
    metres_per_px(view, across, width) * PEN_SIMPLIFY
}

/// How many metres a pin's reach covers at this zoom, for a frame `width`
/// pixels wide (at zoom 1 the frame spans `across` metres).
pub(crate) fn pin_reach(view: &MapView, across: f32, width: f32) -> f32 {
    PIN_REACH / (width * view.zoom) * across
}

/// A stroke's thickness on screen at a zoom, keyline included, in logical px
/// (`Val::Px`, which the display scale multiplies): [`STROKE_MIN`] at zoom 1
/// and [`STROKE_MAX`] at `zoom_max`, so it grows gently with the sheet. The
/// keyline takes a logical pixel a side, so the fill is 1 px at zoom 1 and 2
/// at the closest zoom; the law stays at or above 3 px down to `zoom_min`, so
/// the keyline never eats the fill whole.
pub(crate) fn stroke_px(zoom: f32, zoom_min: f32, zoom_max: f32) -> f32 {
    let zoom = zoom.clamp(zoom_min, zoom_max);
    STROKE_MIN + (STROKE_MAX - STROKE_MIN) * (zoom - 1.0) / (zoom_max - 1.0)
}

/// Whether a point of the map (a share of the sheet) lies on the sheet: zoomed
/// out, the frame's black bars beside it are not map.
pub(crate) fn on_sheet(share: [f32; 2]) -> bool {
    share.iter().all(|v| *v >= 0.0 && *v <= 1.0)
}

/// Whether a point of the frame (pixels from its outer top-left) lies on the
/// sheet's paper rather than on the frame's own border, which is chrome: a
/// press there starts no stroke.
pub(crate) fn on_paper(at: [f32; 2], size: [f32; 2]) -> bool {
    (0..2).all(|i| at[i] >= FRAME_BORDER && at[i] <= size[i] - FRAME_BORDER)
}

/// The swatch under a point of the frame (pixels from its outer top-left), if
/// any: five squares in a row along the frame's bottom-left, inside its
/// border's padding box. Pure, so the click and the drawn nodes agree.
pub(crate) fn swatch_at(at: [f32; 2], size: [f32; 2]) -> Option<u8> {
    let finite = |v: [f32; 2]| v.iter().all(|c| c.is_finite());
    if size[0].min(size[1]) <= 0.0 || !finite(at) || !finite(size) {
        return None;
    }
    let bottom = size[1] - FRAME_BORDER - SWATCH_MARGIN;
    if at[1] < bottom - SWATCH || at[1] > bottom {
        return None;
    }
    let along = at[0] - FRAME_BORDER - SWATCH_MARGIN;
    if along < 0.0 {
        return None;
    }
    let pitch = SWATCH + SWATCH_GAP;
    let index = (along / pitch) as usize;
    if index >= PEN_COLOURS || along - index as f32 * pitch > SWATCH {
        return None;
    }
    Some(index as u8)
}

/// The stroke under a point of the frame (pixels from its outer top-left),
/// within `reach` pixels of one of its segments: the nearest stroke, the
/// newest when two lie equally close (it is drawn on top). `None` when the
/// point is not on a stroke.
pub(crate) fn stroke_near(
    strokes: &Strokes,
    view: &MapView,
    area: &MapArea,
    frame: [f32; 2],
    at: [f32; 2],
    reach: f32,
) -> Option<usize> {
    if frame[0].min(frame[1]) <= 0.0 || !at.iter().all(|v| v.is_finite()) {
        return None;
    }
    let screen = |point: [f32; 2]| {
        let on_frame = view.to_frame(area.to_share(point));
        [on_frame[0] * frame[0], on_frame[1] * frame[1]]
    };
    let mut nearest: Option<(f32, usize)> = None;
    for (index, stroke) in strokes.strokes().iter().enumerate() {
        let points: Vec<[f32; 2]> = stroke.points.iter().map(|point| screen(*point)).collect();
        let mut away = f32::INFINITY;
        for pair in points.windows(2) {
            away = away.min(point_to_segment(at, pair[0], pair[1]));
        }
        if away <= reach {
            let better = nearest.is_none_or(|(best, _)| away <= best);
            if better {
                nearest = Some((away, index));
            }
        }
    }
    nearest.map(|(_, index)| index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strokes::STROKE_CAP;

    /// The share of the sheet the full map's frame shows at zoom 1, and the
    /// closest zoom: the numbers of the game the pen was made for.
    const SPAN: [f32; 2] = [1408.0 / 1440.0, 768.0 / 1440.0];
    const ZOOM_MIN: f32 = SPAN[1];
    const ZOOM_MAX: f32 = 4.0;
    /// The metres the frame spans at zoom 1: 1408 map pixels of 2.4 m.
    const ACROSS: f32 = 1408.0 * 2.4;

    /// The area of that game's sheet: 1440 pixels of 2.4 m, turned half round.
    /// Its map pixel `(px, py)` is the world point `((705 - px) * 2.4, (383 -
    /// py) * 2.4)`, so pixel (600, 383) is [252, 0] and (800, 383) is [-228, 0].
    fn area() -> MapArea {
        MapArea {
            turned: true,
            ..MapArea::centred(1440.0 * 2.4)
        }
    }

    /// A view at `zoom`, the sheet centred.
    fn view(zoom: f32) -> MapView {
        MapView::new(SPAN, zoom, [0.5; 2])
    }

    /// Where the view puts a world point in a frame, in pixels.
    fn screen(view: &MapView, frame: [f32; 2], world: [f32; 2]) -> [f32; 2] {
        let on_frame = view.to_frame(area().to_share(world));
        [on_frame[0] * frame[0], on_frame[1] * frame[1]]
    }

    #[test]
    fn the_frames_own_border_is_chrome_and_not_paper() {
        let size = [1000.0, 600.0];
        assert!(on_paper([2.0, 2.0], size), "the inner edge");
        assert!(on_paper([500.0, 300.0], size));
        assert!(!on_paper([1.0, 300.0], size), "the left border");
        assert!(!on_paper([500.0, 599.0], size), "the bottom border");
        assert!(!on_paper([1000.0, 300.0], size), "outside");
        assert!(!on_paper([500.0, 300.0], [0.0, 0.0]), "no frame");
    }

    #[test]
    fn the_swatch_under_the_pointer_is_the_one_the_frame_draws_there() {
        let size = [1000.0, 600.0];
        for index in 0..PEN_COLOURS {
            let middle = [
                FRAME_BORDER + SWATCH_MARGIN + index as f32 * (SWATCH + SWATCH_GAP) + SWATCH / 2.0,
                size[1] - FRAME_BORDER - SWATCH_MARGIN - SWATCH / 2.0,
            ];
            assert_eq!(swatch_at(middle, size), Some(index as u8), "swatch {index}");
        }
        // The gaps and everything around the row take no click.
        let row_y = size[1] - FRAME_BORDER - SWATCH_MARGIN - SWATCH / 2.0;
        assert_eq!(
            swatch_at([FRAME_BORDER + SWATCH_MARGIN + SWATCH + 2.0, row_y], size),
            None,
            "a gap"
        );
        assert_eq!(swatch_at([4.0, row_y], size), None, "left of the row");
        assert_eq!(
            swatch_at([4.0 + SWATCH_MARGIN + 5.0 * 30.0, row_y], size),
            None,
            "past the row"
        );
        assert_eq!(swatch_at([500.0, 100.0], size), None, "above it");
        assert_eq!(
            swatch_at([500.0, size[1] + 10.0], size),
            None,
            "below the frame"
        );
        assert_eq!(swatch_at([1.0, 1.0], [0.0, 0.0]), None, "no frame");
    }

    #[test]
    fn a_swatch_click_chooses_its_colour_and_a_repeat_changes_nothing() {
        let mut pen = Pen::default();
        assert_eq!(pen.colour(), 0, "orange, the default");
        assert!(pen.choose(3));
        assert_eq!(pen.colour(), 3);
        assert!(!pen.choose(3), "a repeat is no change");
        assert!(!pen.choose(9), "no such swatch");
        assert_eq!(pen.colour(), 3);
    }

    #[test]
    fn the_pen_steps_a_screen_distance_at_every_zoom_and_ends_at_the_caps() {
        // The pen's step is four logical pixels on screen at every zoom, so the
        // world step it takes shrinks as the sheet is magnified: a move that is
        // four pixels at zoom 1 is sixteen at zoom 4, and one that is four at
        // zoom 4 is a quarter of the world distance it would be at zoom 1. The
        // spacing rule is right and this test's old arithmetic was wrong: the
        // same world move that is accepted at 1x is more than enough at 4x.
        let width = 1000.0;
        let one = view(1.0);
        let four = view(4.0);
        let step = metres_per_px(&one, ACROSS, width) * PEN_SPACING;
        assert!((pen_spacing(&one, ACROSS, width) - step).abs() < 1e-6);
        assert!((pen_spacing(&four, ACROSS, width) - step / 4.0).abs() < 1e-5);
        assert!(spaced(
            [0.0, 0.0],
            [step, 0.0],
            pen_spacing(&one, ACROSS, width)
        ));
        assert!(
            spaced([0.0, 0.0], [step, 0.0], pen_spacing(&four, ACROSS, width)),
            "four screen pixels at 1x are sixteen at 4x: still a point"
        );
        // Four pixels at 4x is a quarter of that world step; anything shorter
        // is a still pointer to the pen at 4x, though it moved at 1x.
        let four_px_at_four = pen_spacing(&four, ACROSS, width);
        assert!(!spaced(
            [0.0, 0.0],
            [four_px_at_four * 0.9, 0.0],
            four_px_at_four
        ));
        assert!(!spaced(
            [0.0, 0.0],
            [four_px_at_four, 0.0],
            pen_spacing(&one, ACROSS, width)
        ));
        // An unmeasurable frame adds a point on any move but never on a still
        // pointer, and simplifies nothing on release.
        assert_eq!(metres_per_px(&one, ACROSS, 0.0), 0.0);
        assert_eq!(release_tolerance(&one, ACROSS, 0.0), 0.0);
        let mut pen = Pen::default();
        let mut strokes = Strokes::default();
        assert!(pen.begin([0.0, 0.0], &strokes));
        let mut at = [0.0, 0.0];
        let mut ended = false;
        for _ in 0..STROKE_POINTS - 1 {
            at[0] += 1.0;
            ended |= pen.extend(at, strokes.points()) == PenStep::Ended;
        }
        assert!(ended, "the per-stroke cap ends it");
        assert_eq!(
            pen.stroke().map(|stroke| stroke.points.len()),
            Some(STROKE_POINTS)
        );
        assert!(pen.finish(&mut strokes, 0.0));
        assert_eq!(strokes.points(), STROKE_POINTS);
        // The whole budget ends the next stroke early too: once it is spent,
        // no new stroke starts at all.
        let mut pen = Pen::default();
        while strokes.points() + STROKE_POINTS <= STROKE_TOTAL_POINTS {
            assert!(pen.begin([0.0, 0.0], &strokes));
            for index in 0..STROKE_POINTS {
                if pen.extend([index as f32, 0.0], strokes.points()) == PenStep::Ended {
                    break;
                }
            }
            pen.finish(&mut strokes, 0.0);
            if strokes.is_empty() || strokes.points() >= STROKE_TOTAL_POINTS {
                break;
            }
        }
        assert_eq!(strokes.points(), STROKE_TOTAL_POINTS);
        assert!(!pen.begin([0.0, 0.0], &strokes), "no room for another");
    }

    #[test]
    fn the_pen_starts_no_stroke_once_the_map_holds_its_sixty_four() {
        let mut pen = Pen::default();
        let mut strokes = Strokes::default();
        for _ in 0..STROKE_CAP {
            assert!(strokes.place(0, &[[0.0, 0.0], [1.0, 1.0]]));
        }
        assert!(!pen.begin([0.0, 0.0], &strokes), "the stroke cap");
        assert!(!pen.drawing());
    }

    #[test]
    fn a_stroke_is_dropped_unless_two_points_survive_simplification() {
        let mut pen = Pen::default();
        let mut strokes = Strokes::default();
        assert!(pen.begin([0.0, 0.0], &strokes));
        assert!(!pen.finish(&mut strokes, 0.0), "one point is no line");
        assert!(strokes.is_empty());
        // A release with the button held still: two points at the same spot
        // simplify to two, and a zero-length line is still a line.
        assert!(pen.begin([0.0, 0.0], &strokes));
        pen.extend([1.0, 0.0], 0);
        assert!(pen.finish(&mut strokes, 0.0));
        assert_eq!(strokes.strokes().len(), 1);
        // A simplify tolerance that flattens every point but one's own line
        // still keeps the ends, so a drawn line is never lost.
        assert!(pen.begin([0.0, 0.0], &strokes));
        pen.extend([1.0, 0.0], 1);
        assert!(pen.finish(&mut strokes, 1000.0));
        assert_eq!(strokes.strokes().len(), 2);
    }

    #[test]
    fn the_stroke_under_the_pointer_is_found_in_screen_pixels() {
        let view = view(1.0);
        let area = area();
        let frame = [1000.0, 600.0];
        let mut strokes = Strokes::default();
        // A line across the painted map's middle, in world metres.
        let left = [252.0, 0.0];
        let right = [-228.0, 0.0];
        strokes.place(0, &[left, right]);
        let middle = screen(
            &view,
            frame,
            [(left[0] + right[0]) / 2.0, (left[1] + right[1]) / 2.0],
        );
        let near = |strokes: &Strokes, frame, at| {
            stroke_near(strokes, &view, &area, frame, at, STROKE_REACH)
        };
        assert_eq!(near(&strokes, frame, middle), Some(0));
        assert_eq!(
            near(&strokes, frame, [middle[0], middle[1] + STROKE_REACH - 0.5]),
            Some(0),
            "just within reach"
        );
        assert_eq!(
            near(&strokes, frame, [middle[0], middle[1] + STROKE_REACH + 2.0]),
            None,
            "out of reach"
        );
        // The newest of two equally near strokes wins.
        strokes.place(1, &[left, right]);
        assert_eq!(near(&strokes, frame, middle), Some(1));
        // A stroke that is one point has no segment but is still found at it.
        let mut dot = Strokes::default();
        let here = middle_world(&view, frame, middle);
        dot.place(2, &[here, here]);
        assert_eq!(near(&dot, frame, middle), Some(0));
        assert_eq!(near(&dot, [0.0, 0.0], middle), None);
    }

    /// The world position under a point of the frame, for a test's stroke.
    fn middle_world(view: &MapView, frame: [f32; 2], at: [f32; 2]) -> [f32; 2] {
        area().to_world(view.to_map([at[0] / frame[0], at[1] / frame[1]]))
    }

    #[test]
    fn a_stroke_grows_gently_with_the_zoom() {
        let px = |zoom| stroke_px(zoom, ZOOM_MIN, ZOOM_MAX);
        assert_eq!(px(1.0), STROKE_MIN);
        assert_eq!(px(ZOOM_MAX), STROKE_MAX);
        assert!(px(2.0) > px(1.0) && px(2.0) < px(ZOOM_MAX));
        assert_eq!(px(100.0), STROKE_MAX, "never past its widest");
        assert_eq!(px(-3.0), px(ZOOM_MIN));
    }

    #[test]
    fn the_ink_keeps_a_pixel_of_fill_at_every_zoom() {
        // The pen is a pencil, not a marker (5 px at zoom 1, 8 at the closest
        // zoom). The keyline stays a whole pixel - taffy rounds each border
        // edge to a physical pixel, so a half-pixel keyline would drop off
        // some bars - which leaves the fill two pixels narrower than the bar,
        // and no thinner than a pixel: a bar under 3 px can round to 2 px and
        // lose its fill to the keyline entirely. The law's own value at the
        // whole-world zoom has to clear 3 px too, which is what makes the line
        // at zoom 1 3.2 rather than 3.
        for step in 0..=1000 {
            let zoom = ZOOM_MIN + (ZOOM_MAX - ZOOM_MIN) * step as f32 / 1000.0;
            let thickness = stroke_px(zoom, ZOOM_MIN, ZOOM_MAX);
            assert!(
                thickness - 2.0 * STROKE_KEYLINE >= 1.0,
                "the fill thins to {} px at zoom {zoom}",
                thickness - 2.0 * STROKE_KEYLINE
            );
            assert!(
                thickness >= 3.0,
                "{thickness} px at zoom {zoom} can round to a bar whose keyline eats the fill"
            );
            assert!(
                thickness <= STROKE_MAX,
                "{thickness} px at zoom {zoom} is a marker again"
            );
        }
        assert_eq!(
            stroke_px(1.0, ZOOM_MIN, ZOOM_MAX),
            3.2,
            "the whole map's half-marker line"
        );
        assert_eq!(
            stroke_px(ZOOM_MAX, ZOOM_MIN, ZOOM_MAX),
            4.0,
            "the closest zoom's"
        );
        let painted_fill = stroke_px(1.0, ZOOM_MIN, ZOOM_MAX) - 2.0 * STROKE_KEYLINE;
        let closest_fill = stroke_px(ZOOM_MAX, ZOOM_MIN, ZOOM_MAX) - 2.0 * STROKE_KEYLINE;
        assert!((painted_fill - 1.2).abs() < 1e-6, "a pixel of ink at 1x");
        assert!((closest_fill - 2.0).abs() < 1e-6, "two at the closest zoom");
    }

    #[test]
    fn a_right_click_on_a_pointer_dot_finds_its_stroke() {
        // One point next to the pointer in world metres, at the middle of the
        // frame: the dot's screen position is where the pen drew it. The view
        // is the one the map opens on, over the painted map's middle: the
        // world point [2.4, -2.4], about pixel (719, 721) of the sheet.
        let area = area();
        let view = MapView::new(SPAN, 1.0, area.to_share([2.4, -2.4])).on_map();
        let frame = [1029.6, 561.6];
        let world = [0.0, 0.0];
        let mut strokes = Strokes::default();
        strokes.place(3, &[world, [world[0] + 1.0, world[1]]]);
        let across = screen(&view, frame, world);
        assert_eq!(
            stroke_near(&strokes, &view, &area, frame, across, STROKE_REACH),
            Some(0)
        );
        assert_eq!(
            stroke_near(
                &strokes,
                &view,
                &area,
                frame,
                [across[0] + 9.0, across[1]],
                STROKE_REACH
            ),
            None
        );
    }

    #[test]
    fn the_pin_reach_and_the_pens_step_are_screen_pixels() {
        let width = 1000.0;
        for (zoom, shrink) in [(1.0, 1.0), (4.0, 4.0)] {
            let view = view(zoom);
            let reach = pin_reach(&view, ACROSS, width);
            let eleven_px = PIN_REACH * metres_per_px(&view, ACROSS, width);
            assert!(
                (reach - eleven_px).abs() < 1e-4,
                "{reach} m is 11 px at zoom {zoom}: {eleven_px}"
            );
            assert!(
                (reach - PIN_REACH * ACROSS / width / shrink).abs() < 1e-4,
                "a quarter of the metres at 4, the same px"
            );
        }
        let (one, four) = (view(1.0), view(4.0));
        assert!(
            (pin_reach(&four, ACROSS, width) * 4.0 - pin_reach(&one, ACROSS, width)).abs() < 1e-4
        );
    }

    #[test]
    fn the_sheet_is_the_share_zero_to_one() {
        assert!(on_sheet([0.0, 1.0]));
        assert!(on_sheet([0.5, 0.5]));
        assert!(!on_sheet([-0.01, 0.5]));
        assert!(!on_sheet([0.5, 1.01]));
        assert!(!on_sheet([f32::NAN, 0.5]));
    }
}
