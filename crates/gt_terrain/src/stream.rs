//! Which tiles should have a fine mesh.

use std::collections::HashSet;

use crate::Layout;

/// A point `[x, z]` on the ground that wants fine tiles within `radius` metres.
pub(crate) struct Focus {
    pub at: [f32; 2],
    pub radius: f32,
}

/// The tiles (x and z index) that want a fine mesh, nearest to a focus first.
///
/// A tile is wanted when its square comes within a focus's radius. One in
/// `fine` (shown fine, or being built) is kept up to half a tile farther, so
/// that a focus resting on the line does not load and drop it over and over.
/// A radius that is not a positive, finite number wants nothing.
pub(crate) fn wanted_tiles(
    layout: &Layout,
    foci: &[Focus],
    fine: &HashSet<[u32; 2]>,
) -> Vec<[u32; 2]> {
    let foci: Vec<&Focus> = foci
        .iter()
        .filter(|focus| focus.radius.is_finite() && focus.radius > 0.0)
        .collect();
    let side = layout.tiles_per_side();
    let mut wanted: Vec<(f32, [u32; 2])> = (0..side)
        .flat_map(|z| (0..side).map(move |x| [x, z]))
        .filter_map(|tile| {
            let keep = if fine.contains(&tile) {
                layout.tile / 2.0
            } else {
                0.0
            };
            let mut nearest = f32::INFINITY;
            let mut within = false;
            for focus in &foci {
                let distance = distance_to_tile(layout, tile, focus.at);
                nearest = nearest.min(distance);
                within |= distance <= focus.radius + keep;
            }
            within.then_some((nearest, tile))
        })
        .collect();
    // The sort is stable, so equally near tiles stay in z then x order.
    wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
    wanted.into_iter().map(|(_, tile)| tile).collect()
}

/// How far `at` is from the square of `tile`: 0 on it, NaN for a NaN point.
fn distance_to_tile(layout: &Layout, tile: [u32; 2], at: [f32; 2]) -> f32 {
    let min = layout.tile_min(tile);
    let max = layout.tile_min(tile.map(|index| index + 1));
    // `clamp` keeps a NaN, which then is within no radius.
    let [dx, dz] = [0, 1].map(|axis| at[axis] - at[axis].clamp(min[axis], max[axis]));
    (dx * dx + dz * dz).sqrt()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::Layout;

    // On the default map, tile (16, 16) spans x and z in 0..128, centre [64, 64].

    fn wanted(at: [f32; 2], radius: f32, fine: &HashSet<[u32; 2]>) -> Vec<[u32; 2]> {
        wanted_tiles(&Layout::default(), &[Focus { at, radius }], fine)
    }

    #[test]
    fn radius_selects_tiles_whose_square_comes_within_it() {
        let none = HashSet::new();
        assert_eq!(wanted([64.0, 64.0], 63.0, &none), vec![[16, 16]]);
        // Nearest first, then by z, then by x.
        assert_eq!(
            wanted([64.0, 64.0], 65.0, &none),
            vec![[16, 16], [16, 15], [15, 16], [17, 16], [16, 17]]
        );
    }

    #[test]
    fn zero_negative_and_nan_radius_want_nothing() {
        // A tile that is already fine is not kept either.
        let fine = HashSet::from([[16, 16]]);
        for radius in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(wanted([64.0, 64.0], radius, &fine).is_empty(), "{radius}");
        }
        for at in [[f32::NAN, 64.0], [64.0, f32::INFINITY]] {
            assert!(wanted(at, 65.0, &fine).is_empty(), "{at:?}");
        }
    }

    #[test]
    fn several_foci_give_the_union_without_duplicates() {
        let foci = [
            Focus {
                at: [64.0, 64.0],
                radius: 63.0,
            },
            Focus {
                at: [192.0, 64.0],
                radius: 65.0,
            },
        ];
        assert_eq!(
            wanted_tiles(&Layout::default(), &foci, &HashSet::new()),
            vec![[16, 16], [17, 16], [17, 15], [18, 16], [17, 17]]
        );
    }

    #[test]
    fn the_map_edge_clips_the_ring() {
        let got = wanted([-2048.0, -2048.0], 200.0, &HashSet::new());
        assert_eq!(got, vec![[0, 0], [1, 0], [0, 1], [1, 1]]);
    }

    #[test]
    fn focus_on_the_boundary_does_not_flicker() {
        let mut fine = HashSet::new();
        let mut step = |x: f32| {
            let got = wanted([x, 64.0], 65.0, &fine);
            fine = got.iter().copied().collect();
            got.contains(&[17, 16])
        };
        assert!(step(64.0));
        // Tile (17, 16) comes within the radius at x = 63: jitter across that line.
        for i in 0..100 {
            let x = if i % 2 == 0 { 62.99 } else { 63.01 };
            assert!(step(x), "{i}");
        }
        // Well outside the radius, but within half a tile more: kept.
        assert!(step(64.0 - 10.0));
        assert!(!wanted([64.0 - 10.0, 64.0], 65.0, &HashSet::new()).contains(&[17, 16]));
        // Kept up to the radius plus half a tile, 129 m from the tile's edge at x = 128.
        assert!(step(-1.0));
        assert!(!step(-1.1));
    }

    #[test]
    fn a_one_tile_map_wants_its_tile() {
        let one = Layout {
            size: 128.0,
            ..Layout::default()
        };
        let focus = Focus {
            at: [0.0, 0.0],
            radius: 1.0,
        };
        assert_eq!(wanted_tiles(&one, &[focus], &HashSet::new()), vec![[0, 0]]);
    }
}
