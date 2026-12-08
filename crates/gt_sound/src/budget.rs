//! The voice budget: which of a frame's one-shot requests start a voice.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::Hash;

use crate::law::gain;

/// One request for a one-shot sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Request<K> {
    /// What to play; requests merge only with their own kind.
    pub clip: K,
    /// Where it sounds, in metres; `None` is a flat sound, heard everywhere.
    pub at: Option<[f32; 3]>,
    /// Metres at which a positional sound is silent.
    pub reach: f32,
    /// Higher starts first; 0 is the crowd, which may not use the reserve.
    pub priority: u8,
    /// Linear volume before the distance law.
    pub volume: f32,
}

/// The limits of the budget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Caps {
    /// Voices that may be alive at once.
    pub voices: usize,
    /// Voices of those that priority 0 may not use.
    pub reserve: usize,
    /// Side of the cell, in metres, within which the same clip merges.
    pub merge_radius: f32,
}

/// A request that starts a voice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Picked {
    /// Its place in the requests.
    pub index: usize,
    /// Its volume after the distance law.
    pub loudness: f32,
    /// Its merge cell, `None` when flat.
    pub cell: Option<[i32; 3]>,
}

/// The requests that start no voice, by reason.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    /// Not audible, or malformed.
    pub culled: usize,
    /// Folded into another request or a voice just started.
    pub merged: usize,
    /// No voice free.
    pub capped: usize,
}

/// A merged request, with what it is sorted by.
struct Survivor {
    priority: u8,
    distance: f32,
    picked: Picked,
}

/// The merge cell of a position: `floor(at / merge_radius)` per axis, `None` when flat.
pub(crate) fn cell(at: Option<[f32; 3]>, merge_radius: f32) -> Option<[i32; 3]> {
    at.map(|position| position.map(|axis| (axis / merge_radius).floor() as i32))
}

/// The distance and loudness of a request, `None` when it would not be heard.
/// A flat one is at distance 0.
fn heard<K>(request: &Request<K>, ears: Option<[f32; 3]>) -> Option<(f32, f32)> {
    if !request.volume.is_finite() || request.volume <= 0.0 {
        return None;
    }
    let Some(at) = request.at else {
        return Some((0.0, request.volume));
    };
    let ears = ears?;
    let squares: f32 = (0..3).map(|axis| (at[axis] - ears[axis]).powi(2)).sum();
    let distance = squares.sqrt();
    // A position or listener that is not finite gives such a distance, which the
    // law answers with silence, as it does a bad reach.
    let gain = gain(distance, request.reach);
    (gain > 0.0).then_some((distance, request.volume * gain))
}

/// Which requests start a voice, in play order, and what became of the rest.
///
/// Inaudible requests are culled. Requests with the same clip and cell merge
/// into the loudest, or all into a voice of that key in `recent`. The rest are
/// sorted by priority, then distance, and start while a voice is free beyond the
/// `in_use` ones.
pub(crate) fn pick<K: Copy + Eq + Hash>(
    requests: &[Request<K>],
    ears: Option<[f32; 3]>,
    recent: &[(K, Option<[i32; 3]>)],
    in_use: usize,
    caps: &Caps,
) -> (Vec<Picked>, Tally) {
    let mut tally = Tally::default();
    let mut loudest = HashMap::with_capacity(requests.len());
    for (index, request) in requests.iter().enumerate() {
        let Some((distance, loudness)) = heard(request, ears) else {
            tally.culled += 1;
            continue;
        };
        let cell = cell(request.at, caps.merge_radius);
        let key = (request.clip, cell);
        if recent.contains(&key) {
            tally.merged += 1;
            continue;
        }
        let survivor = Survivor {
            priority: request.priority,
            distance,
            picked: Picked {
                index,
                loudness,
                cell,
            },
        };
        match loudest.entry(key) {
            Entry::Vacant(slot) => {
                slot.insert(survivor);
            }
            Entry::Occupied(mut slot) => {
                tally.merged += 1;
                // Strictly louder, so a tie keeps the first.
                if loudness > slot.get().picked.loudness {
                    slot.insert(survivor);
                }
            }
        }
    }

    let mut survivors: Vec<Survivor> = loudest.into_values().collect();
    // The index makes the order total, whatever order the map gave.
    survivors.sort_unstable_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| a.distance.total_cmp(&b.distance))
            .then_with(|| a.picked.index.cmp(&b.picked.index))
    });

    let mut picked = Vec::new();
    for survivor in survivors {
        let limit = match survivor.priority {
            0 => caps.voices.saturating_sub(caps.reserve),
            _ => caps.voices,
        };
        if in_use + picked.len() < limit {
            picked.push(survivor.picked);
        } else {
            tally.capped += 1;
        }
    }
    (picked, tally)
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;
    use std::time::Instant;

    use super::*;

    const O: Option<[f32; 3]> = Some([0.0; 3]);

    fn caps() -> Caps {
        Caps {
            voices: 24,
            reserve: 8,
            merge_radius: 16.0,
        }
    }

    fn at(clip: usize, position: [f32; 3]) -> Request<usize> {
        Request {
            clip,
            at: Some(position),
            reach: 400.0,
            priority: 0,
            volume: 1.0,
        }
    }

    fn flat(clip: usize, volume: f32) -> Request<usize> {
        Request {
            clip,
            at: None,
            reach: 0.0,
            priority: 0,
            volume,
        }
    }

    fn indices(picked: &[Picked]) -> Vec<usize> {
        picked.iter().map(|p| p.index).collect()
    }

    /// 5,000 requests for one clip, 5 m apart, 71 to a row, around the origin.
    fn lattice() -> Vec<Request<usize>> {
        (0..5000)
            .map(|i| {
                let x = -175.0 + 5.0 * (i % 71) as f32;
                let z = -175.0 + 5.0 * (i / 71) as f32;
                at(1, [x, 0.0, z])
            })
            .collect()
    }

    #[test]
    fn cells_floor_each_axis() {
        assert_eq!(cell(None, 16.0), None);
        assert_eq!(cell(Some([-0.5, 0.0, 31.9]), 16.0), Some([-1, 0, 1]));
    }

    #[test]
    fn flat_identical_cues_merge_to_one() {
        let requests = [flat(1, 0.5), flat(1, 0.9), flat(1, 0.9)];
        let (p, t) = pick(&requests, None, &[], 0, &caps());
        assert_eq!(
            p,
            vec![Picked {
                index: 1,
                loudness: 0.9,
                cell: None
            }]
        );
        assert_eq!(
            t,
            Tally {
                culled: 0,
                merged: 2,
                capped: 0
            }
        );
    }

    #[test]
    fn different_clips_never_merge() {
        let (p, t) = pick(&[flat(1, 1.0), flat(2, 1.0)], None, &[], 0, &caps());
        assert_eq!(indices(&p), vec![0, 1]);
        assert_eq!(t, Tally::default());
    }

    #[test]
    fn requests_in_one_cell_merge_to_the_loudest() {
        let r = [
            at(1, [100.0, 0.0, 100.0]),
            at(1, [101.0, 0.0, 101.0]),
            at(1, [120.0, 0.0, 100.0]),
        ];
        let (p, t) = pick(&r, O, &[], 0, &caps());
        assert_eq!(indices(&p), vec![0, 2]); // index 0 is nearer than 1
        assert_eq!((p[0].cell, t.merged), (Some([6, 0, 6]), 1));
    }

    #[test]
    fn recent_voices_absorb_their_key() {
        let r = [at(1, [100.0, 0.0, 100.0]), at(2, [100.0, 0.0, 100.0])];
        let (p, t) = pick(&r, O, &[(1, Some([6, 0, 6]))], 1, &caps());
        assert_eq!((p.len(), p[0].index, t.merged), (1, 1, 1));
    }

    #[test]
    fn culls_out_of_reach_and_bad_input() {
        let bad = [
            at(1, [0.0, 0.0, 400.0]),
            at(2, [f32::NAN, 0.0, 0.0]),
            Request {
                reach: 0.0,
                ..at(3, [1.0; 3])
            },
            Request {
                reach: f32::INFINITY,
                ..at(4, [1.0; 3])
            },
            flat(5, 0.0),
            flat(6, f32::NAN),
        ];
        let (p, t) = pick(&bad, O, &[], 0, &caps());
        assert!(p.is_empty());
        assert_eq!(t.culled, 6);
        // no ears, or NaN ears: a positional request is culled, a flat one plays
        for ears in [None, Some([f32::NAN, 0.0, 0.0])] {
            let (p, t) = pick(&[at(1, [1.0; 3]), flat(2, 1.0)], ears, &[], 0, &caps());
            assert_eq!((p.len(), p[0].index, t.culled), (1, 1, 1));
        }
    }

    #[test]
    fn the_law_sets_the_loudness() {
        let request = Request {
            volume: 0.8,
            ..at(1, [0.0, 0.0, 100.0])
        };
        let (p, _) = pick(&[request], O, &[], 0, &caps());
        assert!((p[0].loudness - 0.4).abs() < 1e-6, "{}", p[0].loudness);
    }

    #[test]
    fn priority_first_then_distance() {
        let r = [
            at(1, [10.0, 0.0, 0.0]), // A: p0, 10 m
            Request {
                priority: 2,
                ..at(2, [300.0, 0.0, 0.0]) // B: p2, 300 m
            },
            Request {
                priority: 2,
                ..at(3, [100.0, 0.0, 0.0]) // C: p2, 100 m
            },
            Request {
                priority: 1,
                ..flat(4, 1.0) // D: p1, flat
            },
        ];
        let (p, _) = pick(&r, O, &[], 0, &caps());
        assert_eq!(indices(&p), vec![2, 1, 3, 0]);
    }

    #[test]
    fn the_reserve_keeps_voices_from_the_crowd() {
        // One clip, every request in a cell of its own.
        let row = |i: usize, priority| Request {
            priority,
            ..at(1, [20.0 * i as f32, 0.0, 0.0])
        };

        // The crowd is nearer, but only the priority 1 requests may pass 16.
        let mixed: Vec<_> = (0..10).map(|i| row(i, u8::from(i >= 5))).collect();
        let (p, t) = pick(&mixed, O, &[], 14, &caps());
        assert_eq!(indices(&p), vec![5, 6, 7, 8, 9]);
        assert_eq!(t.capped, 5);

        let crowd: Vec<_> = (0..10).map(|i| row(i, 0)).collect();
        let (p, t) = pick(&crowd, O, &[], 10, &caps());
        assert_eq!(indices(&p), vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(t.capped, 4);
    }

    #[test]
    fn a_full_crowd_leaves_the_reserve() {
        let cue = Request {
            priority: 1,
            ..flat(1, 1.0)
        };
        let (p, t) = pick(&[flat(2, 1.0), cue], None, &[], 16, &caps());
        assert_eq!((indices(&p), t.capped), (vec![1], 1));
    }

    #[test]
    fn five_thousand_identical_requests_start_sixteen() {
        let lattice = lattice();
        let (p, t) = pick(&lattice, O, &[], 0, &caps());
        assert_eq!(p.len(), 16);
        // 22 x 22 = 484 cells survive the merge.
        assert_eq!(
            t,
            Tally {
                culled: 0,
                merged: 4516,
                capped: 468
            }
        );
        assert_eq!((p[0].index, p[0].loudness), (2520, 1.0)); // the point at the origin
        let distances: Vec<f32> = p
            .iter()
            .map(|p| {
                let [x, _, z] = lattice[p.index].at.unwrap();
                x.hypot(z)
            })
            .collect();
        assert!(distances.is_sorted(), "{distances:?}");
    }

    #[test]
    #[ignore = "a benchmark: run it in release"]
    fn timing() {
        let distinct: Vec<_> = lattice()
            .into_iter()
            .enumerate()
            .map(|(clip, request)| Request { clip, ..request })
            .collect();
        for (case, requests) in [("lattice", lattice()), ("distinct clips", distinct)] {
            let best = (0..20)
                .map(|_| {
                    let started = Instant::now();
                    black_box(pick(black_box(&requests), O, &[], 0, &caps()));
                    started.elapsed()
                })
                .min()
                .unwrap();
            println!("pick, 5,000 requests, {case}: {} µs", best.as_micros());
        }
    }
}
