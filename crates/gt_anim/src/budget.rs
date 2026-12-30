//! Choose the visible characters that get detailed animation this frame.

/// Distances from the eye at which a character can take or retain a rig.
/// Use the same world units as the positions used to measure distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigRange {
    /// A character without a rig must be closer than this distance.
    pub enter: f32,
    /// A character with a rig must be closer than this distance. A wider
    /// range here avoids repeated switches near the cutoff.
    pub keep: f32,
    /// Multiplier from 0 through 1 on an existing rig's squared distance.
    /// At 1 all characters compete by distance. At 0 all existing rigs
    /// score zero and tie by ID, even with new characters at the eye.
    pub keep_weight: f32,
}

/// A character in range, ready to compete for a slot in [`select_rigs`].
#[derive(Clone, Copy, Debug)]
pub struct RigCandidate<Id> {
    id: Id,
    score: f32,
}

impl RigRange {
    /// Test the unweighted squared distance first, so an out-of-range rig
    /// cannot keep a slot through its ranking preference.
    ///
    /// Returns `None` for a negative or nonfinite squared distance, an
    /// inactive (nonpositive or nonfinite) range, or a retained rig whose
    /// weight is outside 0 through 1.
    pub fn candidate<Id>(
        self,
        id: Id,
        distance_squared: f32,
        has_rig: bool,
    ) -> Option<RigCandidate<Id>> {
        let (distance, weight) = if has_rig {
            (self.keep, self.keep_weight)
        } else {
            (self.enter, 1.0)
        };
        if !distance.is_finite()
            || distance <= 0.0
            || !(0.0..distance * distance).contains(&distance_squared)
            || !(0.0..=1.0).contains(&weight)
        {
            return None;
        }
        // Both signs of zero must tie under total_cmp.
        let score = (distance_squared * weight).abs();
        Some(RigCandidate { id, score })
    }
}

/// Choose up to `limit` rigs by weighted squared distance, breaking ties by
/// smaller ID. Supply one candidate per eligible character, with a unique
/// stable ID. IDs may be sparse. The selected set is independent of input
/// order, and the order in which the IDs are returned is unspecified.
///
/// This partitions the candidates in place only when needed. It empties
/// the vector even if the iterator is dropped early, keeping its allocation
/// for the next frame.
///
/// ```
/// use gt_anim::{RigRange, select_rigs};
///
/// let range = RigRange { enter: 30.0, keep: 35.0, keep_weight: 0.8 };
/// let mut candidates = Vec::new();
/// candidates.extend(range.candidate("runner", 20.0_f32.powi(2), false));
/// candidates.extend(range.candidate("guard", 21.0_f32.powi(2), true));
/// assert_eq!(select_rigs(&mut candidates, 1).next(), Some("guard"));
/// assert!(candidates.is_empty());
/// ```
pub fn select_rigs<Id: Ord>(
    candidates: &mut Vec<RigCandidate<Id>>,
    limit: usize,
) -> impl ExactSizeIterator<Item = Id> {
    if limit > 0 && candidates.len() > limit {
        candidates.select_nth_unstable_by(limit, |a, b| {
            a.score.total_cmp(&b.score).then_with(|| a.id.cmp(&b.id))
        });
    }
    candidates.truncate(limit);
    candidates.drain(..).map(|candidate| candidate.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANGE: RigRange = RigRange {
        enter: 10.0,
        keep: 12.0,
        keep_weight: 0.8,
    };

    #[test]
    fn both_range_boundaries_are_exclusive_and_use_the_unweighted_distance() {
        let eligible = |squared, held| RANGE.candidate(1, squared, held).is_some();
        assert!(eligible(100.0_f32.next_down(), false));
        assert!(!eligible(100.0, false));
        assert!(eligible(100.0, true));
        assert!(eligible(144.0_f32.next_down(), true));
        assert!(!eligible(144.0, true));
    }

    #[test]
    fn small_changes_of_view_keep_a_rig_until_the_challenger_is_close_enough() {
        let mut candidates = Vec::new();
        let mut held = None;
        for (a, b, expected) in [(25., 26., 1), (26., 25., 1), (26., 20., 2), (25., 26., 2)] {
            for (id, squared) in [(1, a), (2, b)] {
                candidates.extend(RANGE.candidate(id, squared, held == Some(id)));
            }
            held = select_rigs(&mut candidates, 1).next();
            assert_eq!(held, Some(expected));
        }
    }

    #[test]
    fn the_weight_endpoints_choose_by_distance_or_by_id_among_existing_rigs() {
        for (keep_weight, expected) in [(1.0, 3), (0.0, 1)] {
            let range = RigRange {
                keep_weight,
                ..RANGE
            };
            let mut candidates = vec![
                range.candidate(3, 1.0, false).unwrap(),
                range.candidate(2, 4.0, true).unwrap(),
                range.candidate(1, 9.0, true).unwrap(),
            ];
            assert_eq!(select_rigs(&mut candidates, 1).next(), Some(expected));
        }
    }

    #[test]
    fn equal_ranks_prefer_the_smaller_id_even_when_it_arrives_last() {
        for (first, last) in [(80., 100.), (20., 25.), (-0., 0.)] {
            let mut candidates = vec![
                RANGE.candidate(u64::MAX, first, false).unwrap(),
                RANGE.candidate(2, last, true).unwrap(),
            ];
            assert_eq!(select_rigs(&mut candidates, 1).next(), Some(2));
        }
    }

    #[test]
    fn a_frame_consumes_every_request_and_reuses_the_buffer() {
        let mut candidates = Vec::with_capacity(3);
        let capacity = candidates.capacity();
        for limit in [0, 1, 2, 3, usize::MAX] {
            for id in 0..3 {
                candidates.extend(RANGE.candidate(id, 1., false));
            }
            {
                let mut selected = select_rigs(&mut candidates, limit);
                assert_eq!(selected.len(), limit.min(3));
                // A caller can stop early, even when more than one rig fits.
                assert_eq!(selected.next().is_some(), limit > 0);
            }
            assert!(candidates.is_empty());
            assert_eq!(candidates.capacity(), capacity);
            assert_eq!(select_rigs(&mut candidates, limit).count(), 0);
        }
    }

    #[test]
    fn the_selected_set_matches_a_full_sort_with_ties_and_sparse_ids() {
        let mut candidates = Vec::new();
        for count in [1, 9, 127, 2_000, 0] {
            for limit in [0, 1, 8, 24, 127, 2_001] {
                let mut reference = Vec::new();
                for i in (0..count).rev() {
                    let id = (i as u64 + 1) * 1_000_003;
                    let squared = (i * 43 % 173) as f32;
                    let held = i % 3 == 0;
                    candidates.extend(RANGE.candidate(id, squared, held));
                    let cutoff = if held { 144. } else { 100. };
                    if squared < cutoff {
                        reference.push((if held { squared * 0.8 } else { squared }, id));
                    }
                }
                reference.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());
                let mut expected: Vec<_> = reference.iter().take(limit).map(|p| p.1).collect();
                let mut selected: Vec<_> = select_rigs(&mut candidates, limit).collect();
                expected.sort_unstable();
                selected.sort_unstable();
                assert_eq!(selected, expected, "count {count}, limit {limit}");
            }
        }
    }

    #[test]
    fn invalid_distances_and_weights_do_not_take_slots() {
        for invalid in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(RANGE.candidate(1, invalid, false).is_none());
            assert!(RANGE.candidate(1, invalid, true).is_none());
            let range = RigRange {
                keep_weight: invalid,
                ..RANGE
            };
            assert!(range.candidate(1, 1., true).is_none());
        }
        let range = RigRange {
            keep_weight: 1.1,
            ..RANGE
        };
        assert!(range.candidate(1, 1., true).is_none());
    }

    #[test]
    fn an_inactive_radius_only_excludes_its_own_group() {
        for radius in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let no_entry = RigRange {
                enter: radius,
                ..RANGE
            };
            assert!(no_entry.candidate(1, 0., false).is_none());
            assert!(no_entry.candidate(1, 0., true).is_some());
            let no_retention = RigRange {
                keep: radius,
                ..RANGE
            };
            assert!(no_retention.candidate(1, 0., true).is_none());
            assert!(no_retention.candidate(1, 0., false).is_some());
        }
    }
}
