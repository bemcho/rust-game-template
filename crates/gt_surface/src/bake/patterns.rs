//! The fine detail surfaces are made of: stones, tread plates, grain, paint
//! marks, trowel arcs and cracks. Each is a function of one point of a square
//! tile, in meters, and repeats with the tile.

use std::f32::consts::{FRAC_PI_4, TAU};

use super::torus::{self, Cells, mix};

/// A point of a tile being baked.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    /// The tile's width and height.
    pub tile_m: f32,
    /// Where on it: x across the map, y down it.
    pub at: [f32; 2],
    /// A texel's width: edges are smoothed over it.
    pub texel_m: f32,
    pub seed: u32,
}

pub fn saturate(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

pub fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = saturate((x - from) / (to - from));
    t * t * (3.0 - 2.0 * t)
}

impl Sample {
    /// A texel's share inside a shape, from its signed distance (negative
    /// inside).
    pub fn inside(&self, distance_m: f32) -> f32 {
        saturate(0.5 - distance_m / self.texel_m)
    }

    /// The point in a lattice of cells about `cell_m` (x, y) wide, a whole
    /// number of them to the tile, and that number.
    fn lattice(&self, cell_m: [f32; 2]) -> ([f32; 2], [u32; 2]) {
        let period = cell_m.map(|cell| (self.tile_m / cell).round().max(1.0) as u32);
        let p = [
            self.at[0] / self.tile_m * period[0] as f32,
            self.at[1] / self.tile_m * period[1] as f32,
        ];
        (p, period)
    }

    /// Fractal noise, its widest features about `feature_m`; within -1 to 1.
    pub fn fbm(&self, feature_m: f32, octaves: u32, gain: f32, salt: u32) -> f32 {
        let (p, period) = self.lattice([feature_m; 2]);
        torus::fbm(p, period, octaves, gain, self.seed.wrapping_add(salt))
    }

    /// Brush marks: value noise narrow across and long down, from -1 to 1.
    pub fn streaks(&self, across_m: f32, along_m: f32, salt: u32) -> f32 {
        let (p, period) = self.lattice([across_m, along_m]);
        torus::value(p, period, self.seed.wrapping_add(salt)) * 2.0 - 1.0
    }

    /// Worley noise with cells about `cell_m` wide, and their true width.
    fn worley(&self, cell_m: f32, salt: u32) -> (Cells, f32) {
        let (p, period) = self.lattice([cell_m; 2]);
        let cells = torus::worley(p, period, self.seed.wrapping_add(salt));
        (cells, self.tile_m / period[0] as f32)
    }
}

/// One layer of rounded things scattered one to a cell: pebbles, grit,
/// aggregate, and (read downward) pores and pits.
#[derive(Clone, Copy, Debug)]
pub struct Stones {
    pub cell_m: f32,
    /// The share of cells that hold one.
    pub share: f32,
    /// The smallest and largest radius, in cells.
    pub radius: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stone {
    /// The texel's share covered.
    pub cover: f32,
    /// The rounded top: 0 at the foot, 1 in the middle.
    pub rise: f32,
    /// The stone's own random shade, 0 to 1.
    pub tone: f32,
    /// The dark seat round its foot.
    pub bed: f32,
}

pub fn stones(sample: &Sample, layer: Stones, salt: u32) -> Stone {
    let (cells, cell_m) = sample.worley(layer.cell_m, salt);
    let seed = sample.seed.wrapping_add(salt);
    if torus::random(cells.cell, seed ^ 1) >= layer.share {
        return Stone::default();
    }
    let [size, tone] = torus::random2(cells.cell, seed ^ 2);
    let radius = mix(layer.radius[0], layer.radius[1], size);
    let edge_m = (cells.near - radius) * cell_m;
    let r = cells.near / radius;
    let cover = sample.inside(edge_m);
    Stone {
        cover,
        rise: (1.0 - r * r).max(0.0),
        tone,
        bed: (1.0 - smoothstep(0.0, 0.005, (edge_m - 0.003).abs())) * (1.0 - cover),
    }
}

/// Bare soil: pebbles in a dark bed, grit between them, soil grain.
#[derive(Clone, Copy, Debug)]
pub struct Soil {
    /// How much lighter (above 0) or darker than the ground's mean.
    pub shade: f32,
    pub height_m: f32,
    /// The share that is stone.
    pub stone: f32,
}

pub fn soil_micro(sample: &Sample) -> Soil {
    let layer = |cell_m, share| Stones {
        cell_m,
        share,
        radius: [0.22, 0.62],
    };
    let pebbles = stones(sample, layer(0.055, 0.45), 11);
    let grit = stones(sample, layer(0.016, 0.7), 23);
    let grain = sample.fbm(0.03, 4, 0.5, 37);
    let shade = |stone: Stone| stone.cover * mix(-0.3, 1.1, stone.tone) - 0.35 * stone.bed;
    let under = 1.0 - pebbles.cover;
    Soil {
        shade: shade(pebbles) + shade(grit) * 0.7 * under + grain * 0.9,
        height_m: pebbles.rise * 0.007 + (grit.rise * 0.0025 + grain * 0.002) * under,
        stone: pebbles.cover.max(grit.cover * under),
    }
}

/// Half the width of a blade of grass lying in the map, at its middle: a blade
/// is 3.6 mm wide, 2.5 texels of a 3 m tile baked at 2048.
pub const BLADE_HALF_WIDTH_M: f32 = 0.0018;
const BLADE_HALF_LONG_M: f32 = 0.012;
const LITTER_HALF_WIDTH_M: f32 = 0.006;
const LITTER_HALF_LONG_M: f32 = 0.022;

/// One layer of flat things lying every which way, one to a cell: blades of
/// grass and fallen leaves.
#[derive(Clone, Copy, Debug, Default)]
struct Flat {
    /// The texel's share covered.
    cover: f32,
    /// The rounded back: 0 at the edge, 1 along the middle.
    rise: f32,
    /// The thing's own random shade, 0 to 1.
    tone: f32,
}

/// Capsules about `cell_m` apart, each turned its own way and narrowing toward
/// its ends, in `share` of the cells. A capsule cut by its cell's border ends
/// there, as a blade under another does.
fn flat_things(
    sample: &Sample,
    cell_m: f32,
    share: f32,
    [half_long_m, half_wide_m]: [f32; 2],
    salt: u32,
) -> Flat {
    let (cells, cell_m) = sample.worley(cell_m, salt);
    let seed = sample.seed.wrapping_add(salt);
    if torus::random(cells.cell, seed ^ 1) >= share {
        return Flat::default();
    }
    let [turn, tone] = torus::random2(cells.cell, seed ^ 2);
    let (sin, cos) = (turn * TAU).sin_cos();
    let [x, y] = cells.offset.map(|v| v * cell_m);
    let (along, across) = (x * cos + y * sin, y * cos - x * sin);
    let beyond = (along.abs() - half_long_m).max(0.0);
    let wide = half_wide_m * (1.0 - 0.6 * saturate(along.abs() / half_long_m));
    let distance_m = beyond.hypot(across) - wide;
    let back = saturate(1.0 - (across / wide) * (across / wide));
    let cover = sample.inside(distance_m);
    Flat {
        cover,
        rise: back * cover,
        tone,
    }
}

/// Short grass lying in a mossy bed: blades flattened into the map, fallen
/// leaves among them, moss in patches.
#[derive(Clone, Copy, Debug)]
pub struct Grass {
    /// How much lighter (above 0) or darker than the ground's mean.
    pub shade: f32,
    pub height_m: f32,
    /// The share of the point that is dead leaf, not green.
    pub litter: f32,
    /// Moss, as a share of the point.
    pub moss: f32,
    /// The blades' share of it, for the tests: they must resolve at a texel.
    pub blade: f32,
}

pub fn grass_micro(sample: &Sample) -> Grass {
    let blades = flat_things(
        sample,
        0.014,
        0.9,
        [BLADE_HALF_LONG_M, BLADE_HALF_WIDTH_M],
        113,
    );
    let leaves = flat_things(
        sample,
        0.06,
        0.5,
        [LITTER_HALF_LONG_M, LITTER_HALF_WIDTH_M],
        127,
    );
    let moss = saturate(0.5 + 0.8 * sample.fbm(0.15, 3, 0.5, 131));
    let bed = 1.0 - blades.cover;
    let litter = leaves.cover * (1.0 - blades.cover * 0.5);
    Grass {
        shade: 0.6 * (blades.tone - 0.5) * blades.cover
            + 0.8 * (leaves.tone - 0.5) * leaves.cover
            + 0.5 * (moss - 0.5)
            - 0.35 * bed * (1.0 - litter),
        height_m: 0.004 * blades.rise + 0.002 * leaves.rise + 0.0008 * moss * bed,
        litter,
        moss: moss * bed * (1.0 - litter),
        blade: blades.cover,
    }
}

/// A floor plate across and along. A shader that hashes plates over the same tile reads this layout:
/// keep the two together.
pub const PLATE_M: [f32; 2] = [1.0, 1.5];
/// How far each of a tile's three columns of plates is shifted along y.
pub const PLATE_STAGGER_M: [f32; 3] = [0.0, 0.75, 0.0];
const TREAD_PITCH_M: f32 = 0.08;
/// Half a lozenge's length, width and its height.
const TREAD_LONG_M: f32 = 0.033;
const TREAD_WIDE_M: f32 = 0.0085;
const TREAD_HEIGHT_M: f32 = 0.0022;

#[derive(Clone, Copy, Debug)]
pub struct Plate {
    pub height_m: f32,
    /// The raised tread's flat top.
    pub tread: f32,
    /// The gap between two plates.
    pub gap: f32,
    /// A bolt head or its washer.
    pub bolt: f32,
}

/// Diamond-tread steel plates, staggered column by column, bolted at their
/// corners; each lozenge a little off in length, lean and height. Its tile is
/// 3 m: three columns of two plates.
pub fn tread_plate(sample: &Sample) -> Plate {
    let [x, y] = sample.at;
    let column = (x / PLATE_M[0]).floor() as i32;
    let shifted = y + PLATE_STAGGER_M[column.rem_euclid(3) as usize];
    let row = (shifted / PLATE_M[1]).floor() as i32;
    // From the plate's corner, and in from its nearest edges.
    let local = [
        x - column as f32 * PLATE_M[0],
        shifted - row as f32 * PLATE_M[1],
    ];
    let edge = [
        local[0].min(PLATE_M[0] - local[0]),
        local[1].min(PLATE_M[1] - local[1]),
    ];

    let seam = edge[0].min(edge[1]);
    let groove = -0.003 * (1.0 - smoothstep(0.002, 0.005, seam))
        - 0.001 * (1.0 - smoothstep(0.003, 0.012, seam));

    let from_bolt = (edge[0] - 0.055).hypot(edge[1] - 0.055);
    let washer = sample.inside(from_bolt - 0.021);
    let head = smoothstep(0.0, 1.0, 2.0 * (1.0 - from_bolt / 0.017));

    // The lozenge of this cell of the plate; none cut by the plate's edge.
    let cell = local.map(|v| (v / TREAD_PITCH_M).floor());
    let middle = cell.map(|v| (v + 0.5) * TREAD_PITCH_M);
    let whole = (0..2).all(|i| middle[i] > 0.07 && middle[i] < PLATE_M[i] - 0.07);
    let (mut rise, mut tread) = (0.0, 0.0);
    if whole {
        let id = [
            column.rem_euclid(3) * 64 + cell[0] as i32,
            row.rem_euclid(2) * 64 + cell[1] as i32,
        ];
        let [lean, length] = torus::random2(id, sample.seed.wrapping_add(41));
        let tall = torus::random(id, sample.seed.wrapping_add(43));
        let turn = if (cell[0] + cell[1]) as i32 & 1 == 0 {
            -1.0
        } else {
            1.0
        };
        let (sin, cos) = (turn * FRAC_PI_4 + (lean - 0.5) * 0.1).sin_cos();
        let d = [local[0] - middle[0], local[1] - middle[1]];
        let long = TREAD_LONG_M * (1.0 + (length - 0.5) * 0.1);
        let r = ((d[0] * cos + d[1] * sin) / long).hypot((d[1] * cos - d[0] * sin) / TREAD_WIDE_M);
        // A flat-topped bump.
        rise = TREAD_HEIGHT_M * (1.0 + (tall - 0.5) * 0.2) * smoothstep(0.0, 1.0, 2.0 * (1.0 - r));
        tread = sample.inside((r - 0.72) * TREAD_WIDE_M);
    }

    Plate {
        height_m: groove + rise + 0.001 * washer + 0.005 * head,
        tread,
        gap: sample.inside(seam - 0.0035),
        bolt: washer,
    }
}

/// The faint arcs a trowel leaves: rings about scattered centres, each on one
/// side of its centre and fading out within a cell; from -1 to 1.
pub fn trowel(sample: &Sample, salt: u32) -> f32 {
    const CELL_M: f32 = 0.7;
    const RING_M: f32 = 0.025;
    let (p, period) = sample.lattice([CELL_M; 2]);
    let cell_m = sample.tile_m / period[0] as f32;
    let seed = sample.seed.wrapping_add(salt);
    let mut sum = 0.0;
    for y in -1..=1 {
        for x in -1..=1 {
            let cell = [p[0].floor() as i32 + x, p[1].floor() as i32 + y];
            let wrapped = torus::wrap(cell, period);
            let centre = torus::random2(wrapped, seed);
            let from = [
                p[0] - cell[0] as f32 - centre[0],
                p[1] - cell[1] as f32 - centre[1],
            ];
            let d = from[0].hypot(from[1]);
            if d >= 1.0 {
                continue;
            }
            let (sin, cos) = (torus::random(wrapped, seed ^ 3) * TAU).sin_cos();
            let facing = smoothstep(0.2, 0.9, (from[0] * cos + from[1] * sin) / d.max(1.0e-4));
            let weight = facing * (1.0 - d * d).powi(2) * smoothstep(0.2, 0.4, d);
            sum += weight * (d * cell_m / RING_M * TAU).cos();
        }
    }
    sum.clamp(-1.0, 1.0)
}

/// Jagged cracks along the borders of slabs about 1.4 m wide: 1 along a
/// crack's middle, falling to 0 `CRACK_HALF_M` to either side.
pub fn crack_field(sample: &Sample, salt: u32) -> f32 {
    const CRACK_HALF_M: f32 = 0.003;
    let wander = |axis| {
        sample.fbm(0.35, 3, 0.5, salt + 1 + axis) * 0.3
            + sample.fbm(0.04, 3, 0.5, salt + 3 + axis) * 0.02
    };
    let warped = Sample {
        at: [sample.at[0] + wander(0), sample.at[1] + wander(1)],
        ..*sample
    };
    let (cells, cell_m) = warped.worley(1.4, salt);
    // The distance to the line halfway between the two nearest points.
    let apart = (cells.offset[0] - cells.next_offset[0])
        .hypot(cells.offset[1] - cells.next_offset[1])
        .max(1.0e-4);
    let distance_m = (cells.next.powi(2) - cells.near.powi(2)) / (2.0 * apart) * cell_m;
    1.0 - saturate(distance_m / CRACK_HALF_M)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TILE_M: f32 = 3.0;

    fn sample(at: [f32; 2]) -> Sample {
        Sample {
            tile_m: TILE_M,
            at,
            texel_m: TILE_M / 2048.0,
            seed: 5,
        }
    }

    /// Points all over the tile.
    fn points() -> impl Iterator<Item = [f32; 2]> {
        (0..2000).map(|k| {
            let k = k as f32;
            [(k * 0.618_034).fract(), (k * 0.414_214).fract()].map(|v| v * TILE_M)
        })
    }

    #[test]
    fn every_pattern_repeats_with_its_tile() {
        let patterns: [fn(&Sample) -> f32; 5] = [
            |s| {
                let plate = tread_plate(s);
                plate.height_m * 100.0 + plate.tread + plate.gap + plate.bolt
            },
            |s| {
                let soil = soil_micro(s);
                soil.shade + soil.stone + soil.height_m * 100.0
            },
            |s| trowel(s, 1),
            |s| crack_field(s, 1),
            |s| s.streaks(0.004, 0.15, 1) + s.fbm(0.15, 7, 0.65, 1),
        ];
        for (index, pattern) in patterns.into_iter().enumerate() {
            // A stone's edge can land either side of a tile's border by a
            // rounding error: a few steps may differ, a seam makes most.
            let (mut steps, mut seams) = (0, 0);
            for [x, y] in points().take(150) {
                for shifted in [[x + TILE_M, y], [x, y + TILE_M]] {
                    let (here, there) = (pattern(&sample([x, y])), pattern(&sample(shifted)));
                    steps += 1;
                    seams += usize::from((here - there).abs() > 0.01);
                }
            }
            assert!(seams * 50 <= steps, "pattern {index}: {seams} of {steps}");
        }
    }

    #[test]
    fn tread_lozenges_differ_from_one_another() {
        // The middles of neighbouring lozenges turned the same way.
        let heights: Vec<f32> = (1..5)
            .map(|i| {
                let middle = (2 * i) as f32 * TREAD_PITCH_M + 0.5 * TREAD_PITCH_M;
                tread_plate(&sample([middle, middle])).height_m
            })
            .collect();
        assert!(
            heights
                .iter()
                .all(|h| (h / TREAD_HEIGHT_M - 1.0).abs() <= 0.11)
        );
        assert!(heights.windows(2).any(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn plates_have_gaps_and_bolts() {
        assert_eq!(tread_plate(&sample([1.0, 0.5])).gap, 1.0);
        assert_eq!(tread_plate(&sample([0.055, 0.055])).bolt, 1.0);
        // Column 0 has a seam across it at y = 1.5; the middle column, shifted
        // by 0.75, at y = 0.75.
        assert_eq!(tread_plate(&sample([0.5, 0.75])).gap, 0.0);
        assert_eq!(tread_plate(&sample([1.5, 0.75])).gap, 1.0);
    }

    #[test]
    fn grass_repeats_with_its_tile() {
        let read = |s: &Sample| {
            let grass = grass_micro(s);
            grass.shade + grass.litter + grass.moss + grass.blade + grass.height_m * 100.0
        };
        let (mut steps, mut seams) = (0, 0);
        for [x, y] in points().take(150) {
            for shifted in [[x + TILE_M, y], [x, y + TILE_M]] {
                steps += 1;
                seams += usize::from((read(&sample([x, y])) - read(&sample(shifted))).abs() > 0.01);
            }
        }
        assert!(seams * 50 <= steps, "{seams} of {steps}");
    }

    #[test]
    fn a_blade_of_grass_resolves_at_the_bake_texel() {
        // A blade's middle is covered whole where a texel (3 m over 2048) is
        // narrower than the blade: a thinner one would never show at full
        // strength in the baked map.
        let bake_texel_m = TILE_M / 2048.0;
        assert!(2.0 * BLADE_HALF_WIDTH_M >= 2.0 * bake_texel_m);
        let whole = points()
            .map(|p| grass_micro(&sample(p)).blade)
            .filter(|&cover| cover > 0.99)
            .count();
        let thin = points()
            .map(|p| grass_micro(&sample(p)).blade)
            .filter(|&cover| cover > 0.0 && cover < 0.99)
            .count();
        assert!(whole > 20, "{whole} whole texels");
        assert!(thin > 0, "an edge is smoothed over a texel");
    }

    #[test]
    fn grass_is_blades_leaves_and_moss_in_range() {
        let count = points().count() as f32;
        let blades: f32 = points().map(|p| grass_micro(&sample(p)).blade).sum();
        let litter: f32 = points().map(|p| grass_micro(&sample(p)).litter).sum();
        // Blades cover a good part of the ground, leaves a lesser one.
        assert!(
            (0.05..0.8).contains(&(blades / count)),
            "{}",
            blades / count
        );
        assert!(
            (0.01..0.4).contains(&(litter / count)),
            "{}",
            litter / count
        );
        for p in points() {
            let grass = grass_micro(&sample(p));
            assert!((0.0..=1.0).contains(&grass.moss) && (0.0..=1.0).contains(&grass.litter));
            assert!(grass.height_m >= 0.0);
        }
    }

    #[test]
    fn soil_and_cracks_are_sparse_features_in_range() {
        let count = points().count() as f32;
        let stone: f32 = points().map(|p| soil_micro(&sample(p)).stone).sum();
        assert!((0.1..0.9).contains(&(stone / count)));
        let cracked = points()
            .map(|p| crack_field(&sample(p), 1))
            .inspect(|c| assert!((0.0..=1.0).contains(c)))
            .filter(|&c| c > 0.0)
            .count() as f32;
        assert!(cracked / count < 0.05);
    }

    #[test]
    fn the_plates_fill_their_tile_in_three_staggered_columns() {
        // A shader that lays the plates out reads PLATE_M and PLATE_STAGGER_M (they are public for it):
        // three columns of plates 1.0 m across fill the 3 m tile, two plates 1.5 m long fill it down,
        // and only the middle column is shifted, by half a plate.
        assert_eq!(PLATE_M[0] * PLATE_STAGGER_M.len() as f32, TILE_M);
        assert_eq!(PLATE_M[1] * 2.0, TILE_M);
        assert_eq!(PLATE_STAGGER_M, [0.0, PLATE_M[1] / 2.0, 0.0]);
    }
}
