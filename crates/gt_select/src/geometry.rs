/// A drag starts when either axis moves strictly more than four logical pixels.
pub const DRAG_PIXELS: f32 = 4.0;

pub fn is_drag(start: [f32; 2], end: [f32; 2]) -> bool {
    (start[0] - end[0]).abs() > DRAG_PIXELS || (start[1] - end[1]).abs() > DRAG_PIXELS
}

/// Inclusive endpoint rectangle, regardless of drag direction.
pub fn in_box(point: [f32; 2], a: [f32; 2], b: [f32; 2]) -> bool {
    (0..2).all(|axis| (a[axis].min(b[axis])..=a[axis].max(b[axis])).contains(&point[axis]))
}

/// Test against the convex hull of projected mesh vertices.
pub fn hits_outline(cursor: [f32; 2], vertices: &[[f32; 2]], allowance_px: f32) -> bool {
    if !cursor.into_iter().all(f32::is_finite)
        || !allowance_px.is_finite()
        || allowance_px < 0.0
        || vertices.iter().flatten().any(|value| !value.is_finite())
    {
        return false;
    }
    let hull = convex_hull(vertices);
    if hull.len() < 3 {
        return false;
    }
    let inside = (0..hull.len()).all(|i| cross(hull[i], hull[(i + 1) % hull.len()], cursor) >= 0.0);
    inside
        || (0..hull.len()).any(|i| {
            segment_distance_squared(cursor, hull[i], hull[(i + 1) % hull.len()])
                <= allowance_px * allowance_px
        })
}

/// Choose an accepted candidate by finite nonnegative rank, then its stable key.
pub fn pick<K: Copy + Ord>(candidates: impl IntoIterator<Item = (K, f32)>) -> Option<K> {
    candidates
        .into_iter()
        .filter(|(_, rank)| rank.is_finite() && *rank >= 0.0)
        .min_by(|(key_a, rank_a), (key_b, rank_b)| {
            rank_a
                .partial_cmp(rank_b)
                .expect("ranks are finite")
                .then_with(|| key_a.cmp(key_b))
        })
        .map(|(key, _)| key)
}

fn convex_hull(vertices: &[[f32; 2]]) -> Vec<[f32; 2]> {
    // Normalize signed zeros so total_cmp keeps equal vertices adjacent for deduplication.
    let mut points: Vec<_> = vertices.iter().map(|&[x, y]| [x + 0.0, y + 0.0]).collect();
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    points.dedup_by(|a, b| a == b);
    if points.len() < 3 {
        return points;
    }
    let mut lower = Vec::new();
    for &point in &points {
        while lower.len() >= 2
            && cross(lower[lower.len() - 2], lower[lower.len() - 1], point) <= 0.0
        {
            lower.pop();
        }
        lower.push(point);
    }
    let mut upper = Vec::new();
    for &point in points.iter().rev() {
        while upper.len() >= 2
            && cross(upper[upper.len() - 2], upper[upper.len() - 1], point) <= 0.0
        {
            upper.pop();
        }
        upper.push(point);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn cross(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn segment_distance_squared(point: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let length_squared = ab[0] * ab[0] + ab[1] * ab[1];
    if length_squared == 0.0 {
        return (point[0] - a[0]).powi(2) + (point[1] - a[1]).powi(2);
    }
    let t =
        (((point[0] - a[0]) * ab[0] + (point[1] - a[1]) * ab[1]) / length_squared).clamp(0.0, 1.0);
    (point[0] - (a[0] + t * ab[0])).powi(2) + (point[1] - (a[1] + t * ab[1])).powi(2)
}

#[cfg(test)]
mod select_geometry {
    use super::*;

    #[test]
    fn drag_threshold_and_box_are_inclusive_and_direction_independent() {
        assert!(!is_drag([0.0, 0.0], [4.0, 4.0]));
        assert!(is_drag([0.0, 0.0], [4.01, 0.0]));
        assert!(is_drag([0.0, 0.0], [0.0, -4.01]));
        assert!(in_box([0.0, 10.0], [10.0, 10.0], [0.0, 0.0]));
        assert!(in_box([5.0, 5.0], [0.0, 0.0], [10.0, 10.0]));
        assert!(!in_box([10.01, 5.0], [0.0, 0.0], [10.0, 10.0]));
    }

    #[test]
    fn outline_accepts_inside_edges_corners_and_exact_allowance() {
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        assert!(hits_outline([5.0, 5.0], &square, 0.0));
        assert!(hits_outline([10.0, 5.0], &square, 0.0));
        // The 3–4–5 triangle gives an exactly representable corner distance.
        assert!(hits_outline([13.0, 14.0], &square, 5.0));
        assert!(!hits_outline([13.015625, 14.0], &square, 5.0));
        assert!(hits_outline([10.0, 10.0], &square, 0.0));
        assert!(hits_outline([10.0, 10.0], &square, 4.0));
        assert!(!hits_outline([14.01, 10.0], &square, 4.0));
    }

    #[test]
    fn outline_accepts_a_repeated_corner_with_mixed_signed_zeros_on_x() {
        let vertices = [[-0.0, 1.0], [0.0, 0.0], [0.0, 1.0], [1.0, 0.0]];
        assert!(hits_outline([0.25, 0.25], &vertices, 0.0));
    }

    #[test]
    fn outline_normalizes_mixed_signed_zeros_on_y() {
        let vertices = [[1.0, -0.0], [0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        assert!(hits_outline([0.25, 0.25], &vertices, 0.0));
        assert!(
            convex_hull(&vertices)
                .iter()
                .all(|[_, y]| y.is_sign_positive())
        );
    }

    #[test]
    fn repeated_vertices_are_hulled_and_invalid_geometry_is_rejected() {
        let repeated = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [0.0, 0.0],
            [5.0, 5.0],
        ];
        assert!(hits_outline([5.0, 5.0], &repeated, 0.0));
        assert!(!hits_outline(
            [0.0, 0.0],
            &[[1.0, 1.0], [1.0, 1.0], [1.0, 1.0]],
            1.0
        ));
        assert!(!hits_outline(
            [0.0, 0.0],
            &[[0.0, 0.0], [1.0, f32::NAN], [1.0, 1.0]],
            1.0
        ));
    }

    #[test]
    fn signed_zero_ranks_share_the_stable_tie_break() {
        assert_eq!(pick([(1, 0.0), (2, -0.0)]), Some(1));
        assert_eq!(pick([(2, -0.0), (1, 0.0)]), Some(1));
    }

    #[test]
    fn picks_stably_when_candidate_order_is_reversed() {
        assert_eq!(pick([('b', 3.0), ('a', 3.0)]), Some('a'));
        assert_eq!(pick([('a', 3.0), ('b', 3.0)]), Some('a'));
        assert_eq!(pick([('a', f32::NAN), ('b', -1.0), ('c', 1.0)]), Some('c'));
    }

    #[test]
    fn allowance_is_measured_from_the_projected_edge_in_logical_pixels() {
        // The helper sees logical coordinates: changing output resolution or device scale
        // does not change the ten-pixel admission rule after the caller converts its cursor.
        let outline = [
            [100.0, 100.0],
            [200.0, 100.0],
            [200.0, 200.0],
            [100.0, 200.0],
        ];
        assert!(hits_outline([210.0, 150.0], &outline, 10.0));
        assert!(!hits_outline([210.01, 150.0], &outline, 10.0));
        // A 4K-sized viewport and a nonzero viewport origin are ordinary logical positions.
        let origin_shifted = outline.map(|[x, y]| [x + 320.0, y + 180.0]);
        assert!(hits_outline([530.0, 330.0], &origin_shifted, 10.0));
        assert!(hits_outline(
            [3760.0, 1080.0],
            &[
                [3700.0, 1000.0],
                [3750.0, 1000.0],
                [3750.0, 1100.0],
                [3700.0, 1100.0]
            ],
            10.0
        ));
    }
}
