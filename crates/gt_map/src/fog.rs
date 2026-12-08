//! The fog of war's image: one texel per survey cell across the map, two-tone
//! smoke over what has not been seen and nothing over what has.

use crate::area::MapArea;
use crate::survey::Survey;

/// What the fog of war looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FogStyle {
    /// The smoke's dark sRGB colour.
    pub dark: [u8; 3],
    /// Its light patches.
    pub light: [u8; 3],
    /// Which patches.
    pub seed: u32,
}

/// The texels across the fog image of a map `size` metres wide with cells of
/// `cell` metres. The small step back keeps a map that is a whole number of
/// cells, but rounds a hair above it, from gaining a texel, which would shrink
/// every one and drift a cell at the far edge.
pub(crate) fn fog_side(size: f32, cell: f32) -> u32 {
    (size / cell - 1e-3).ceil().clamp(1.0, 4096.0) as u32
}

/// A deterministic integer-lattice hash in 0..=1.
pub(crate) fn hash01(ix: i32, iz: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x8da6_b343)
        ^ (iz as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h as f32 / u32::MAX as f32
}

/// Paints every texel of a `side` x `side` RGBA image of the map: clear where
/// the ground under its middle has been seen, smoke elsewhere.
pub(crate) fn paint_fog(
    data: &mut [u8],
    side: u32,
    area: &MapArea,
    survey: &Survey,
    style: &FogStyle,
) {
    for (index, texel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (index as u32 % side, index as u32 / side);
        let share = [x, y].map(|v| (v as f32 + 0.5) / side as f32);
        let patch = hash01(x as i32, y as i32, style.seed);
        let shade = |channel: usize| {
            let (dark, light) = (style.dark[channel] as f32, style.light[channel] as f32);
            (dark + (light - dark) * patch * patch) as u8
        };
        let alpha = if survey.contains(area.to_world(share)) {
            0
        } else {
            255
        };
        *texel = [shade(0), shade(1), shade(2), alpha];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLE: FogStyle = FogStyle {
        dark: [10, 20, 30],
        light: [110, 140, 230],
        seed: 0x3F09,
    };

    /// The fog of a 256 m map with 32 m cells, one of them seen.
    fn fog(turned: bool, seen: (usize, usize)) -> Vec<u8> {
        let area = MapArea {
            turned,
            ..MapArea::centred(256.0)
        };
        let mut survey = Survey::new(area.min, 32.0, 8).unwrap();
        survey.reveal_cell(seen.0, seen.1);
        let mut data = vec![0; 8 * 8 * 4];
        paint_fog(&mut data, 8, &area, &survey, &STYLE);
        data
    }

    fn texel(data: &[u8], x: usize, y: usize) -> [u8; 4] {
        let at = (y * 8 + x) * 4;
        data[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn the_fog_has_one_texel_per_cell_across_the_sheet() {
        // The product rounds a hair above 3456.
        assert_eq!(fog_side(1440.0 * 2.4, 32.0), 108);
        assert_eq!(fog_side(256.0, 32.0), 8);
        assert_eq!(fog_side(250.0, 32.0), 8);
    }

    #[test]
    fn a_texel_is_clear_over_seen_ground_and_dark_over_the_rest() {
        let data = fog(false, (0, 0));
        assert_eq!(texel(&data, 0, 0)[3], 0);
        assert_eq!(texel(&data, 1, 0)[3], 255);
    }

    #[test]
    fn the_smoke_mixes_dark_and_light_by_the_hash_squared() {
        let h = hash01(3, 5, STYLE.seed);
        let expected: [u8; 3] = std::array::from_fn(|c| {
            let (dark, light) = (STYLE.dark[c] as f32, STYLE.light[c] as f32);
            (dark + (light - dark) * h * h) as u8
        });
        assert_eq!(texel(&fog(false, (0, 0)), 3, 5)[..3], expected);
    }

    #[test]
    fn a_turned_area_samples_the_turned_world() {
        // The top-left texel is over the world's greatest corner.
        let data = fog(true, (7, 7));
        assert_eq!(texel(&data, 0, 0)[3], 0);
        assert_eq!(texel(&data, 7, 7)[3], 255);
    }

    #[test]
    fn hash01_stays_within_zero_and_one() {
        for seed in [0, STYLE.seed] {
            for (x, z) in (0..100).flat_map(|x| (0..100).map(move |z| (x, z))) {
                assert!((0.0..=1.0).contains(&hash01(x, z, seed)), "{x}, {z}");
            }
        }
    }

    #[test]
    fn hash01_gives_the_same_smoke_as_ever() {
        for ((x, z, seed), bits) in [
            ((0, 0, 0x3f09), 0x90cc0d96u32),
            ((3, 5, 0x3f09), 0xfce61b49u32),
            ((107, 107, 0x3f09), 0x4de19672u32),
            ((-4, 9, 0x0001), 0xb78ebf36u32),
        ] {
            assert_eq!(hash01(x, z, seed), bits as f32 / u32::MAX as f32);
        }
    }
}
