//! Stable placement of projected labels in logical pixels.

use std::cmp::Ordering;

use bevy::math::{Rect, Vec2};

/// Distances in logical pixels.
#[derive(Clone, Copy, Debug)]
pub struct FanRules {
    /// Search step along the outward ray and on the fallback grid (at least one pixel).
    pub step_px: f32,
    pub edge_margin_px: f32,
    /// How far to follow an old offset or search along the ray.
    /// The fallback grid can place a label farther away.
    pub travel_cap_px: f32,
    pub dot_px: f32,
    /// Clearance from other labels and the label's own anchor dot.
    pub gap_px: f32,
}

impl Default for FanRules {
    fn default() -> Self {
        Self {
            step_px: 8.0,
            edge_margin_px: 8.0,
            travel_cap_px: 160.0,
            dot_px: 4.0,
            gap_px: 4.0,
        }
    }
}

/// Invalid dimensions supplied to [`fan`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FanError {
    Rules,
    Area,
    Label(usize),
}

impl std::fmt::Display for FanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rules => f.write_str(
                "label distances must be finite and nonnegative, with a step of at least one pixel",
            ),
            Self::Area => f.write_str("label area needs finite bounds"),
            Self::Label(index) => write!(
                f,
                "label {index} needs a finite anchor and positive finite size"
            ),
        }
    }
}

impl std::error::Error for FanError {}

/// One label to place. `anchor` is its point on screen.
#[derive(Clone, Copy, Debug)]
pub struct FanLabel {
    pub anchor: Vec2,
    pub size: Vec2,
    /// Where the last frame placed this chip.
    pub last: Option<Placed>,
}

/// Where chips may stand: inside `view`, clear of `blocked`. The blocked rectangles already
/// include their gap.
#[derive(Clone, Debug)]
pub struct FanArea {
    pub view: Rect,
    pub blocked: Vec<Rect>,
}

/// A placed chip: its top-left corner and its centre minus the anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub min: Vec2,
    pub offset: Vec2,
}

impl Placed {
    /// Rectangle for a chip of the given size.
    pub fn rect(self, size: Vec2) -> Rect {
        Rect::from_corners(self.min, self.min + size)
    }
}

/// Places every label, one entry per label in input order. `None` when the anchor lies outside
/// `area.view` (all of them in an empty view), or when no sampled spot fits. The labels nearest
/// the mean visible anchor go first. Ties keep input order. Feed each result
/// back as `last` on the next frame to avoid jumping during small camera moves.
pub fn fan(
    labels: &[FanLabel],
    area: &FanArea,
    rules: FanRules,
) -> Result<Vec<Option<Placed>>, FanError> {
    if rules.step_px < 1.0
        || ![
            rules.step_px,
            rules.gap_px,
            rules.edge_margin_px,
            rules.travel_cap_px,
            rules.dot_px,
        ]
        .into_iter()
        .all(|v| v.is_finite() && v >= 0.0)
    {
        return Err(FanError::Rules);
    }
    let finite = |rect: &Rect| rect.min.is_finite() && rect.max.is_finite();
    if !finite(&area.view) || !area.blocked.iter().all(finite) {
        return Err(FanError::Area);
    }
    if let Some(i) = labels
        .iter()
        .position(|l| !l.anchor.is_finite() || !l.size.is_finite() || l.size.min_element() <= 0.0)
    {
        return Err(FanError::Label(i));
    }
    // A minimised window has an empty view.
    if area.view.is_empty() {
        return Ok(vec![None; labels.len()]);
    }
    let free = shrink(area.view, rules.edge_margin_px);
    let middle = middle_of(labels, area.view);
    let mut placed = vec![None; labels.len()];
    let mut taken: Vec<Rect> = Vec::new();
    for index in placing_order(labels, middle) {
        let label = labels[index];
        if !area.view.contains(label.anchor) {
            continue;
        }
        let spot = Spot {
            label,
            free,
            blocked: &area.blocked,
            taken: &taken,
            rules,
        };
        if let Some(centre) = spot.find(middle) {
            let rect = Rect::from_center_size(centre, label.size);
            taken.push(rect.inflate(rules.gap_px));
            placed[index] = Some(Placed {
                min: rect.min,
                offset: centre - label.anchor,
            });
        }
    }
    Ok(placed)
}

/// The end of the leader line on the chip: the point of `chip` nearest to `anchor`.
pub fn leader_end(anchor: Vec2, chip: Rect) -> Vec2 {
    anchor.clamp(chip.min, chip.max)
}

/// The search for one chip's centre.
struct Spot<'a> {
    label: FanLabel,
    free: Rect,
    blocked: &'a [Rect],
    taken: &'a [Rect],
    rules: FanRules,
}

impl Spot<'_> {
    fn find(&self, middle: Vec2) -> Option<Vec2> {
        self.where_it_was()
            .or_else(|| Some(self.above()).filter(|&centre| self.fits(centre)))
            .or_else(|| self.along_the_ray(middle))
            .or_else(|| self.nearest_free())
    }

    /// The last offset, the same offset pushed back into the picture, or the last screen spot,
    /// while it stays within the travel cap: a chip the fallback took further keeps looking.
    fn where_it_was(&self) -> Option<Vec2> {
        let last = self.label.last?;
        let anchor = self.label.anchor;
        let followed = anchor + last.offset;
        let stayed = last.min + self.label.size / 2.0;
        [followed, self.clamped(followed), stayed]
            .into_iter()
            .filter(|&centre| centre.distance(anchor) <= self.rules.travel_cap_px)
            .find(|&centre| self.fits(centre))
    }

    /// Just above the anchor, the gap and the dot between them.
    fn above(&self) -> Vec2 {
        let lift = self.label.size.y / 2.0 + self.rules.gap_px + self.rules.dot_px;
        self.label.anchor - Vec2::Y * lift
    }

    fn along_the_ray(&self, middle: Vec2) -> Option<Vec2> {
        let outward = (self.label.anchor - middle)
            .try_normalize()
            .unwrap_or(-Vec2::Y);
        let reach = self
            .rules
            .travel_cap_px
            .min(self.free.size().length() + self.above().distance(self.label.anchor));
        let steps = (reach / self.rules.step_px).ceil() as u32;
        (1..=steps)
            .map(|step| self.clamped(self.above() + outward * (step as f32 * self.rules.step_px)))
            .filter(|&centre| centre.distance(self.label.anchor) <= self.rules.travel_cap_px)
            .find(|&centre| self.fits(centre))
    }

    fn nearest_free(&self) -> Option<Vec2> {
        let half = self.label.size / 2.0;
        let low = self.free.min + half;
        let high = self.free.max - half;
        if low.cmpgt(high).any() {
            return None;
        }
        let step = self.rules.step_px;
        let grid = ((high - low) / step).as_uvec2();
        (0..=grid.y)
            .flat_map(|row| {
                (0..=grid.x).map(move |column| low + Vec2::new(column as f32, row as f32) * step)
            })
            .filter(|&centre| self.fits(centre))
            .min_by(|a, b| by_distance(*a, *b, self.label.anchor))
    }

    /// The nearest centre whose chip lies inside the free area.
    fn clamped(&self, centre: Vec2) -> Vec2 {
        let half = self.label.size / 2.0;
        centre.clamp(
            self.free.min + half,
            (self.free.max - half).max(self.free.min + half),
        )
    }

    fn fits(&self, centre: Vec2) -> bool {
        let rect = Rect::from_center_size(centre, self.label.size);
        inside(rect, self.free)
            && !self.covers_own_dot(rect)
            && !self.blocked.iter().any(|other| overlaps(rect, *other))
            && !self.taken.iter().any(|other| overlaps(rect, *other))
    }

    fn covers_own_dot(&self, rect: Rect) -> bool {
        overlaps(
            rect.inflate(self.rules.gap_px),
            Rect::from_center_size(self.label.anchor, Vec2::splat(self.rules.dot_px)),
        )
    }
}

/// The middle of the anchors in the picture, or of the picture when none is.
fn middle_of(labels: &[FanLabel], view: Rect) -> Vec2 {
    let (sum, count) = labels
        .iter()
        .map(|label| label.anchor)
        .filter(|&anchor| view.contains(anchor))
        .fold((Vec2::ZERO, 0usize), |(sum, n), a| (sum + a, n + 1));
    if count == 0 {
        view.center()
    } else {
        sum / count as f32
    }
}

/// Nearest the middle first; equal distances keep input order.
fn placing_order(labels: &[FanLabel], middle: Vec2) -> Vec<usize> {
    let mut order: Vec<usize> = (0..labels.len()).collect();
    order.sort_by(|&a, &b| by_distance(labels[a].anchor, labels[b].anchor, middle).then(a.cmp(&b)));
    order
}

fn by_distance(a: Vec2, b: Vec2, from: Vec2) -> Ordering {
    a.distance_squared(from)
        .total_cmp(&b.distance_squared(from))
}

fn shrink(rect: Rect, margin: f32) -> Rect {
    let inner = rect.inflate(-margin);
    if inner.is_empty() { rect } else { inner }
}

fn inside(rect: Rect, outer: Rect) -> bool {
    rect.min.cmpge(outer.min).all() && rect.max.cmple(outer.max).all()
}

/// Open rectangles: shared edges do not overlap.
fn overlaps(a: Rect, b: Rect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> FanArea {
        FanArea {
            view: Rect::from_corners(Vec2::new(10.0, 20.0), Vec2::new(330.0, 260.0)),
            blocked: vec![],
        }
    }

    fn label(x: f32, y: f32) -> FanLabel {
        FanLabel {
            anchor: Vec2::new(x, y),
            size: Vec2::new(40.0, 16.0),
            last: None,
        }
    }

    /// Twelve names close together in the middle of a screen.
    fn crowd() -> Vec<FanLabel> {
        (0..12)
            .map(|i| FanLabel {
                anchor: Vec2::new(260.0 + 40.0 * (i % 4) as f32, 170.0 + 20.0 * (i / 4) as f32),
                size: Vec2::new(70.0, 24.0),
                last: None,
            })
            .collect()
    }

    fn screen(blocked: Vec<Rect>) -> FanArea {
        FanArea {
            view: Rect::from_corners(Vec2::ZERO, Vec2::new(640.0, 360.0)),
            blocked,
        }
    }

    /// Every label shows, inside the picture, clear of windows, other labels and its own dot.
    fn assert_all_clear(labels: &[FanLabel], placed: &[Option<Placed>], area: &FanArea) {
        let rules = FanRules::default();
        let free = shrink(area.view, rules.edge_margin_px);
        let spots: Vec<Placed> = placed
            .iter()
            .map(|spot| spot.expect("there is room"))
            .collect();
        let chips: Vec<Rect> = labels
            .iter()
            .zip(&spots)
            .map(|(label, spot)| spot.rect(label.size))
            .collect();
        for (i, (label, &chip)) in labels.iter().zip(&chips).enumerate() {
            assert!(inside(chip, free), "label {i} leaves the picture");
            assert!(
                !area.blocked.iter().any(|window| overlaps(chip, *window)),
                "label {i} is on a window"
            );
            let dot = Rect::from_center_size(label.anchor, Vec2::splat(rules.dot_px));
            let padded = chip.inflate(rules.gap_px);
            assert!(!overlaps(padded, dot), "label {i} is on its dot");
            assert!(
                !chips[..i].iter().any(|&other| overlaps(padded, other)),
                "label {i} touches another"
            );
            assert!((label.anchor + spots[i].offset).distance(chip.center()) < 1e-3);
        }
    }

    #[test]
    fn a_minimised_window_shows_no_label_and_is_no_error() {
        let label = FanLabel {
            anchor: Vec2::ZERO,
            size: Vec2::new(80.0, 20.0),
            last: None,
        };
        let minimised = FanArea {
            view: Rect::from_corners(Vec2::ZERO, Vec2::ZERO),
            blocked: Vec::new(),
        };
        assert_eq!(
            fan(&[label], &minimised, FanRules::default()),
            Ok(vec![None])
        );
    }

    #[test]
    fn a_crowd_between_windows_shows_every_label_clear_of_the_others() {
        let labels = crowd();
        let area = screen(vec![
            Rect::from_corners(Vec2::ZERO, Vec2::new(200.0, 80.0)),
            Rect::from_corners(Vec2::new(440.0, 0.0), Vec2::new(640.0, 80.0)),
            Rect::from_corners(Vec2::new(250.0, 110.0), Vec2::new(390.0, 150.0)),
        ]);
        let placed = fan(&labels, &area, FanRules::default()).unwrap();
        assert_all_clear(&labels, &placed, &area);
    }

    #[test]
    fn a_pile_of_names_on_one_anchor_all_show() {
        let labels = [FanLabel {
            anchor: Vec2::new(320.0, 200.0),
            ..crowd()[0]
        }; 9];
        let area = screen(vec![]);
        let placed = fan(&labels, &area, FanRules::default()).unwrap();
        assert_all_clear(&labels, &placed, &area);
    }

    #[test]
    fn a_small_camera_move_keeps_every_label_in_place() {
        let mut labels = crowd();
        let area = screen(vec![]);
        let before = fan(&labels, &area, FanRules::default()).unwrap();
        let shift = Vec2::new(1.5, -1.0);
        for (label, last) in labels.iter_mut().zip(&before) {
            label.anchor += shift;
            label.last = *last;
        }
        let after = fan(&labels, &area, FanRules::default()).unwrap();
        for (before, after) in before.iter().zip(&after) {
            let step = after.unwrap().min - before.unwrap().min;
            assert!(step.distance(shift) < 1e-3, "{before:?} -> {after:?}");
        }
    }

    #[test]
    fn a_last_spot_past_the_travel_cap_is_let_go() {
        let rules = FanRules::default();
        let mut strayed = label(80.0, 140.0);
        let offset = Vec2::X * (rules.travel_cap_px + rules.step_px);
        strayed.last = Some(Placed {
            min: strayed.anchor + offset - strayed.size / 2.0,
            offset,
        });
        let placed = fan(&[strayed], &area(), rules).unwrap()[0].unwrap();
        assert_eq!(placed.offset, Vec2::new(0.0, -16.0));
    }

    #[test]
    fn outer_labels_fan_out_to_their_own_side_without_crossing_lines() {
        let labels = [150.0, 160.0, 170.0].map(|x| label(x, 140.0));
        let placed = fan(&labels, &area(), FanRules::default()).unwrap();
        let spots: Vec<Placed> = placed.into_iter().flatten().collect();
        assert_eq!(spots.len(), labels.len());
        assert!(spots[0].offset.x < 0.0);
        assert_eq!(spots[1].offset.x, 0.0);
        assert!(spots[2].offset.x > 0.0);
        // The anchors run left to right on one line, so ends in the same order cannot cross.
        let ends: Vec<f32> = labels
            .iter()
            .zip(&spots)
            .map(|(label, spot)| leader_end(label.anchor, spot.rect(label.size)).x)
            .collect();
        assert!(ends.windows(2).all(|pair| pair[0] < pair[1]), "{ends:?}");
    }

    #[test]
    fn coincident_anchors_keep_input_order_and_clear_each_other_and_the_dot() {
        let labels = [label(120.0, 120.0); 3];
        let rules = FanRules::default();
        let result = fan(&labels, &area(), rules).unwrap();
        let first = result[0].unwrap();
        assert_eq!(first.offset, Vec2::new(0.0, -16.0));
        for pair in result.windows(2) {
            assert!(pair[1].unwrap().offset.length() > pair[0].unwrap().offset.length());
        }
        let top = first.rect(labels[0].size);
        let end = leader_end(labels[0].anchor, top);
        assert_eq!(end, Vec2::new(120.0, top.max.y));
        assert!(end.y < labels[0].anchor.y);
        let dot = Rect::from_center_size(labels[0].anchor, Vec2::splat(rules.dot_px));
        for (i, placed) in result.iter().enumerate() {
            let padded = placed.unwrap().rect(labels[i].size).inflate(rules.gap_px);
            assert!(padded.intersect(dot).is_empty());
            for other in &result[..i] {
                assert!(
                    padded
                        .intersect(other.unwrap().rect(labels[i].size))
                        .is_empty()
                );
            }
        }
    }

    #[test]
    fn a_blocked_ray_finds_the_nearest_free_grid_point_beside_a_panel() {
        let mut area = area();
        area.blocked
            .push(Rect::from_corners(area.view.min, Vec2::new(170.0, 260.0)));
        let rules = FanRules {
            travel_cap_px: 24.0,
            ..Default::default()
        };
        let label = label(80.0, 140.0);
        let placed = fan(&[label], &area, rules).unwrap()[0].unwrap();
        assert_eq!(placed.min, Vec2::new(170.0, 132.0));
        assert!(placed.offset.length() > rules.travel_cap_px);
        area.blocked.clear();
        let retry = FanLabel {
            last: Some(placed),
            ..label
        };
        let near = fan(&[retry], &area, rules).unwrap()[0].unwrap();
        assert!(near.offset.length() <= rules.travel_cap_px);
    }

    #[test]
    fn a_moving_anchor_keeps_its_offset_then_clamps_to_the_viewport() {
        let mut label = label(180.0, 90.0);
        let offset = Vec2::new(70.0, 10.0);
        label.last = Some(Placed {
            min: label.anchor + offset - label.size / 2.0,
            offset,
        });
        label.anchor += Vec2::ONE;
        let rules = FanRules::default();
        let placed = fan(&[label], &area(), rules).unwrap()[0].unwrap();
        assert_eq!(placed.offset, offset);
        label.last = Some(placed);
        label.anchor.x = 270.0;
        let right = fan(&[label], &area(), rules).unwrap()[0].unwrap();
        assert_eq!(
            right.rect(label.size).max.x,
            area().view.max.x - rules.edge_margin_px
        );
    }

    #[test]
    fn out_of_view_anchors_and_full_panels_leave_empty_slots() {
        let mut area = area();
        let labels = [label(0.0, 40.0), label(100.0, 100.0)];
        let rules = FanRules::default();
        let result = fan(&labels, &area, rules).unwrap();
        assert!(result[0].is_none() && result[1].is_some());
        area.blocked.push(area.view);
        assert_eq!(fan(&labels, &area, rules).unwrap(), [None, None]);
    }

    #[test]
    fn invalid_inputs_report_the_bad_label_or_search_rule() {
        let labels = [label(20.0, 20.0), label(f32::NAN, 100.0)];
        assert_eq!(
            fan(&labels, &area(), FanRules::default()),
            Err(FanError::Label(1))
        );
        let rules = FanRules {
            step_px: 0.0,
            ..Default::default()
        };
        assert_eq!(fan(&[], &area(), rules), Err(FanError::Rules));
    }
}
