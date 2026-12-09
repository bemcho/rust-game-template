//! The player's own hand on the map: free strokes in five bright colours, for
//! ringing an anomaly or marking a route. They are the player's, not the map's
//! knowledge: a stroke may run over unsurveyed ground and reveals nothing. Each
//! is a polyline in the world's metres (x, z), so zooming and sliding the sheet
//! keep it aligned. A game saves them as lines under a key of its own
//! ([`Strokes::to_lines`], [`Strokes::from_lines`]).

use std::fmt;

use crate::area::distance;

/// How many strokes the map holds.
pub const STROKE_CAP: usize = 64;
/// The most points one stroke holds.
pub const STROKE_POINTS: usize = 256;
/// The most points all the strokes together hold.
pub const STROKE_TOTAL_POINTS: usize = 4096;
/// How many colours the pen has.
pub const PEN_COLOURS: usize = 5;

/// One stroke: which of the pen's [`PEN_COLOURS`], and where it runs, in the
/// world's metres (x, z).
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub colour: u8,
    pub points: Vec<[f32; 2]>,
}

/// The player's strokes, within every cap.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strokes(Vec<Stroke>);

/// Why [`Strokes::from_lines`] dropped a line; `Display` says it in words the
/// game may log as it is.
#[derive(Clone, Debug, PartialEq)]
pub enum BadStrokeLine {
    NoKey(String),
    NoColour(String),
    UnknownColour(u8),
    OddCount,
    NotFinite,
    TooFewPoints,
}

impl fmt::Display for BadStrokeLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoKey(line) => write!(f, "a stroke line without its key, dropped: {line:?}"),
            Self::NoColour(line) => {
                write!(f, "a stroke line without a colour, dropped: {line:?}")
            }
            Self::UnknownColour(colour) => {
                write!(f, "a stroke line in an unknown colour {colour}, dropped")
            }
            Self::OddCount => write!(f, "a stroke line with an odd count of coordinates, dropped"),
            Self::NotFinite => write!(
                f,
                "a stroke line with a coordinate that is not finite, dropped"
            ),
            Self::TooFewPoints => write!(f, "a stroke line with fewer than two points, dropped"),
        }
    }
}

impl Strokes {
    pub fn strokes(&self) -> &[Stroke] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn is_full(&self) -> bool {
        self.0.len() >= STROKE_CAP
    }

    /// The points every stroke together holds.
    pub fn points(&self) -> usize {
        self.0.iter().map(|stroke| stroke.points.len()).sum()
    }

    /// Adds a stroke, within every cap: a stroke over the per-stroke or the
    /// total budget has its tail cut here (the pen itself ends at the cap
    /// instead), a stroke with fewer than two sound points is dropped, and
    /// none goes past [`STROKE_CAP`]. Returns whether it was kept.
    pub fn place(&mut self, colour: u8, points: &[[f32; 2]]) -> bool {
        if self.is_full() || usize::from(colour) >= PEN_COLOURS {
            return false;
        }
        let room = STROKE_TOTAL_POINTS.saturating_sub(self.points());
        let keep = points.len().min(STROKE_POINTS).min(room);
        if keep < 2 {
            return false;
        }
        let points: Vec<[f32; 2]> = points[..keep]
            .iter()
            .copied()
            .filter(|point| point.iter().all(|v| v.is_finite()))
            .collect();
        if points.len() < 2 {
            return false;
        }
        self.0.push(Stroke { colour, points });
        true
    }

    pub fn remove(&mut self, index: usize) -> bool {
        if index < self.0.len() {
            self.0.remove(index);
            return true;
        }
        false
    }

    /// Removes the last stroke drawn; returns whether there was one.
    pub fn undo(&mut self) -> bool {
        self.0.pop().is_some()
    }

    /// The strokes as a save keeps them, a line each:
    /// `<key> <colour> <x> <z> <x> <z>...`.
    pub fn to_lines(&self, key: &str) -> String {
        use std::fmt::Write;

        let mut lines = String::new();
        for stroke in &self.0 {
            let _ = write!(lines, "{key} {}", stroke.colour);
            for point in &stroke.points {
                let _ = write!(lines, " {} {}", point[0], point[1]);
            }
            lines.push('\n');
        }
        lines
    }

    /// Reads the lines under `key` back: every cap and the finite check applied
    /// again, and a line that is damaged (another key, an unknown colour, an
    /// odd count of coordinates, a coordinate that is not a number, fewer than
    /// two points) is dropped alone and named in the second value, never a
    /// panic.
    pub fn from_lines(key: &str, lines: &[&str]) -> (Strokes, Vec<BadStrokeLine>) {
        let mut strokes = Self::default();
        let mut bad = Vec::new();
        for line in lines {
            match read_line(key, line) {
                Ok((colour, points)) => {
                    strokes.place(colour, &points);
                }
                Err(why) => bad.push(why),
            }
        }
        (strokes, bad)
    }
}

/// One saved line: its colour and points, or why it is damaged.
fn read_line(key: &str, line: &str) -> Result<(u8, Vec<[f32; 2]>), BadStrokeLine> {
    let mut words = line.split_whitespace();
    if words.next() != Some(key) {
        return Err(BadStrokeLine::NoKey(line.to_string()));
    }
    let colour = words.next().and_then(|word| word.parse::<u8>().ok());
    let Some(colour) = colour else {
        return Err(BadStrokeLine::NoColour(line.to_string()));
    };
    if usize::from(colour) >= PEN_COLOURS {
        return Err(BadStrokeLine::UnknownColour(colour));
    }
    let values: Vec<&str> = words.collect();
    if !values.len().is_multiple_of(2) {
        return Err(BadStrokeLine::OddCount);
    }
    let mut points = Vec::with_capacity(values.len() / 2);
    for pair in values.as_chunks::<2>().0 {
        match (pair[0].parse::<f32>(), pair[1].parse::<f32>()) {
            (Ok(x), Ok(z)) if x.is_finite() && z.is_finite() => points.push([x, z]),
            _ => return Err(BadStrokeLine::NotFinite),
        }
    }
    if points.len() < 2 {
        return Err(BadStrokeLine::TooFewPoints);
    }
    Ok((colour, points))
}

/// Whether the pen has moved far enough from its last point to add `at`:
/// `spacing` is the smallest step on screen, converted to metres at the
/// current zoom. A still pointer never adds a point, whatever the spacing.
pub fn spaced(last: [f32; 2], at: [f32; 2], spacing: f32) -> bool {
    if !spacing.is_finite() {
        return false;
    }
    let moved = distance(last, at);
    moved > 0.0 && moved >= spacing.max(0.0)
}

/// The distance from `point` to the segment `from`-`to`, in the same units.
pub fn point_to_segment(point: [f32; 2], from: [f32; 2], to: [f32; 2]) -> f32 {
    let span = [to[0] - from[0], to[1] - from[1]];
    let length = span[0] * span[0] + span[1] * span[1];
    if length <= f32::EPSILON {
        return distance(point, from);
    }
    let along = (((point[0] - from[0]) * span[0] + (point[1] - from[1]) * span[1]) / length)
        .clamp(0.0, 1.0);
    distance(
        point,
        [from[0] + span[0] * along, from[1] + span[1] * along],
    )
}

/// Ramer-Douglas-Peucker: the polyline thinned to within `tolerance` of the
/// points it drops, its two ends always kept. A tolerance that is not a
/// positive number simplifies nothing.
pub fn simplify(points: &[[f32; 2]], tolerance: f32) -> Vec<[f32; 2]> {
    if points.len() <= 2 || tolerance <= 0.0 || !tolerance.is_finite() {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut pending = vec![(0_usize, points.len() - 1)];
    while let Some((first, last)) = pending.pop() {
        let (from, to) = (points[first], points[last]);
        let mut worst = (0.0_f32, first);
        for (index, point) in points.iter().enumerate().take(last).skip(first + 1) {
            let distance = point_to_segment(*point, from, to);
            if distance > worst.0 {
                worst = (distance, index);
            }
        }
        if worst.0 > tolerance {
            keep[worst.1] = true;
            pending.push((first, worst.1));
            pending.push((worst.1, last));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(point, kept)| kept.then_some(*point))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(count: usize, step: f32) -> Vec<[f32; 2]> {
        (0..count).map(|index| [index as f32 * step, 0.0]).collect()
    }

    #[test]
    fn strokes_round_trip_through_their_lines_and_keep_every_colour() {
        let mut strokes = Strokes::default();
        assert_eq!(strokes.to_lines("stroke"), "", "none written for none");
        for colour in 0..PEN_COLOURS as u8 {
            assert!(strokes.place(colour, &[[-512.5, 80.25], [colour as f32 * 1.5, -7.0]]));
        }
        let text = strokes.to_lines("stroke");
        assert_eq!(text.lines().count(), 5);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(Strokes::from_lines("stroke", &lines).0, strokes);
    }

    #[test]
    fn damaged_stroke_lines_are_dropped_alone_and_caps_reapplied() {
        let long = vec![[3.0, 3.0]; STROKE_POINTS + 30];
        let mut strokes = Strokes::default();
        strokes.place(0, &line(4, 2.0));
        let good = strokes.to_lines("stroke");
        let lines = [
            good.as_str(),
            "stroke 9 1 2 3 4",
            "stroke 1 1 2 3",
            "stroke 1 1 2 nan 4",
            "stroke x 1 2 3 4",
            "stroke 1 5 6",
            "stroke 2 7 8 9 10 11 12",
        ];
        let (read, bad) = Strokes::from_lines("stroke", &lines);
        assert_eq!(read.strokes().len(), 2, "the sound line and the last one");
        assert_eq!(bad.len(), 5, "the five damaged lines");
        assert_eq!(read.strokes()[0], strokes.strokes()[0]);
        // A stroke over the per-stroke cap is cut to it, and the total budget
        // applies to a save that holds more than the map ever writes.
        let mut many = Strokes::default();
        for index in 0..40u8 {
            many.place(index % 5, &long[..]);
        }
        assert_eq!(many.points(), STROKE_TOTAL_POINTS, "the whole budget");
        assert_eq!(many.strokes().len(), STROKE_TOTAL_POINTS / STROKE_POINTS);
        assert!(
            many.strokes()
                .iter()
                .all(|stroke| stroke.points.len() <= STROKE_POINTS)
        );
    }

    #[test]
    fn the_stroke_and_point_caps_stop_at_the_cap_without_panicking() {
        let mut strokes = Strokes::default();
        for index in 0..STROKE_CAP + 5 {
            let placed = strokes.place(0, &[[0.0, 0.0], [index as f32; 2]]);
            assert_eq!(placed, index < STROKE_CAP, "stroke {index}");
        }
        assert!(strokes.is_full());
        assert_eq!(strokes.strokes().len(), STROKE_CAP);
        // Every stroke fits the budget the map set aside.
        assert_eq!(strokes.points(), STROKE_CAP * 2);
        // A stroke with too few sound points, or a colour the pen does not
        // know, is refused, as is one that is not finite.
        let mut fresh = Strokes::default();
        assert!(!fresh.place(0, &[[1.0, 1.0]]));
        assert!(!fresh.place(7, &[[0.0, 0.0], [1.0, 1.0]]));
        assert!(!fresh.place(0, &[[0.0, 0.0], [f32::NAN, 1.0]]));
        assert!(fresh.place(4, &[[0.0, 0.0], [1.0, 1.0]]));
        // Undo takes the last one back and erase takes one by index.
        assert!(fresh.undo());
        assert!(fresh.is_empty());
        fresh.place(1, &[[0.0, 0.0], [1.0, 1.0]]);
        fresh.place(2, &[[0.0, 0.0], [2.0, 2.0]]);
        assert!(fresh.remove(0));
        assert_eq!(fresh.strokes().len(), 1);
        assert_eq!(fresh.strokes()[0].colour, 2);
    }

    #[test]
    fn a_pen_adds_a_point_only_after_its_screen_step_at_each_zoom() {
        // The same world move is a step at zoom 1 and a fraction of one at
        // zoom 4, where a screen pixel is a quarter of the world distance.
        let last = [0.0, 0.0];
        let moved = [6.0, 0.0];
        assert!(spaced(last, moved, 4.0));
        assert!(!spaced(last, [3.9, 0.0], 4.0));
        assert!(spaced(last, [1.1, 0.0], 1.0));
        // A still pointer adds nothing, even with no measurable spacing.
        assert!(!spaced(last, last, 0.0));
        assert!(!spaced(last, last, 4.0));
        assert!(!spaced(last, [1.0, 0.0], f32::NAN), "a bad step");
    }

    #[test]
    fn a_simplification_keeps_the_ends_and_stays_within_its_tolerance() {
        let straight = line(40, 1.0);
        let simple = simplify(&straight, 0.5);
        assert_eq!(simple, vec![straight[0], straight[39]]);
        // A wobble a quarter of a pixel high is dropped; one above is kept.
        let mut wobbly = straight.clone();
        wobbly[20][1] = 0.25;
        assert_eq!(simplify(&wobbly, 0.5).len(), 2);
        wobbly[20][1] = 1.5;
        let kept = simplify(&wobbly, 0.5);
        assert!(kept.contains(&wobbly[20]), "the corner is kept");
        assert!(kept.len() < wobbly.len());
        // The ends are always there, short lines are untouched, and a zero or
        // bad tolerance simplifies nothing.
        assert_eq!(simplify(&[[0.0, 0.0], [1.0, 1.0]], 10.0).len(), 2);
        assert_eq!(simplify(&straight, 0.0), straight);
        assert_eq!(simplify(&straight, f32::NAN), straight);
        assert_eq!(simplify(&[], 1.0), Vec::<[f32; 2]>::new());
        assert_eq!(simplify(&[[1.0, 1.0]], 1.0), vec![[1.0, 1.0]]);
    }

    #[test]
    fn the_distance_to_a_segment_is_across_it_and_past_its_ends() {
        let (from, to) = ([0.0, 0.0], [10.0, 0.0]);
        assert!((point_to_segment([5.0, 3.0], from, to) - 3.0).abs() < 1e-6);
        // Past an end it is the distance to that end, not to the line.
        assert!((point_to_segment([13.0, 4.0], from, to) - 5.0).abs() < 1e-6);
        assert!((point_to_segment([-3.0, 4.0], from, to) - 5.0).abs() < 1e-6);
        // A segment with no length is a point.
        assert!((point_to_segment([3.0, 4.0], from, from) - 5.0).abs() < 1e-6);
    }

    #[test]
    fn strokes_write_todays_lines() {
        let mut strokes = Strokes::default();
        strokes.place(0, &[[-512.5, 80.25], [-500.0, 90.0]]);
        assert_eq!(
            strokes.to_lines("stroke"),
            "stroke 0 -512.5 80.25 -500 90\n"
        );
    }

    #[test]
    fn every_bad_line_says_what_today_says() {
        let lines = [
            "stroke 9 1 2 3 4",
            "stroke 1 1 2 3",
            "stroke 1 1 2 nan 4",
            "stroke x 1 2 3 4",
            "stroke 1 5 6",
            "mark 1 2 3 4",
        ];
        let (strokes, bad) = Strokes::from_lines("stroke", &lines);
        assert!(strokes.is_empty());
        assert_eq!(
            bad,
            [
                BadStrokeLine::UnknownColour(9),
                BadStrokeLine::OddCount,
                BadStrokeLine::NotFinite,
                BadStrokeLine::NoColour("stroke x 1 2 3 4".into()),
                BadStrokeLine::TooFewPoints,
                BadStrokeLine::NoKey("mark 1 2 3 4".into()),
            ]
        );
        let words: Vec<String> = bad.iter().map(ToString::to_string).collect();
        assert_eq!(
            words,
            [
                "a stroke line in an unknown colour 9, dropped",
                "a stroke line with an odd count of coordinates, dropped",
                "a stroke line with a coordinate that is not finite, dropped",
                "a stroke line without a colour, dropped: \"stroke x 1 2 3 4\"",
                "a stroke line with fewer than two points, dropped",
                "a stroke line without its key, dropped: \"mark 1 2 3 4\"",
            ]
        );
    }
}
