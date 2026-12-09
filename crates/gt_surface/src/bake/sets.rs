//! One recipe per surface set: what each point of its tile is made of, and the
//! maps baked from that.

use super::patterns::{
    Sample, Stone, Stones, crack_field, grass_micro, saturate, smoothstep, soil_micro, stones,
    tread_plate, trowel,
};
use super::torus::{Field, mix};

/// One point of a surface.
#[derive(Clone, Copy, Debug, Default)]
pub struct Texel {
    /// Linear colour, before the set's mean is matched.
    pub albedo: [f32; 3],
    pub height_m: f32,
    pub roughness: f32,
    /// The set's own fourth channel.
    pub extra: f32,
}

/// What a set is made of and how its maps are scaled: a game bakes its own by naming the fields
/// (`Recipe { name: "pale_concrete", albedo: [0.3; 3], ..CONCRETE }`), keeping a stock set's `texel`.
#[derive(Clone, Copy, Debug)]
pub struct Recipe {
    /// The maps' file names start with it.
    pub name: &'static str,
    /// The tile's side in metres: the maps repeat over it.
    pub tile_m: f32,
    /// Texels to a side of the baked maps.
    pub size: usize,
    /// The lowest and highest height: 0 and 1 in the height map.
    pub relief_m: [f32; 2],
    /// The mean linear colour the albedo is scaled to.
    pub albedo: [f32; 3],
    /// How far a point lies below its surroundings to be fully occluded.
    pub cavity_m: f32,
    /// The mean the occlusion map is scaled to, for a set that replaces maps whose lit ground is mostly
    /// occluded (about 0.45); the cavities alone leave 0.8 to 0.93. `None` keeps the cavities.
    pub occlusion_mean: Option<f32>,
    /// Spread `extra` evenly over 0 to 1, so the share of it under a
    /// threshold is the threshold.
    pub even_extra: bool,
    /// What each point of the tile is made of.
    pub texel: fn(&Sample) -> Texel,
}

/// The stock sets, in the order they were added.
pub const RECIPES: [Recipe; 7] = [
    STEEL_PLATE,
    PAINTED_STEEL,
    CONCRETE,
    SOIL,
    GRASS,
    MUD,
    ASPHALT,
];

/// A floor of diamond-tread steel plates. Extra: the raised tread.
pub const STEEL_PLATE: Recipe = Recipe {
    name: "steel_plate",
    tile_m: 3.0,
    size: 2048,
    relief_m: [-0.0045, 0.0065],
    albedo: [0.123, 0.102, 0.085],
    cavity_m: 0.002,
    occlusion_mean: None,
    even_extra: false,
    texel: steel_plate,
};

/// Painted steel, the paint only. Extra: the chip field: paint chips where a chance of chipping is above it.
pub const PAINTED_STEEL: Recipe = Recipe {
    name: "painted_steel",
    tile_m: 2.0,
    size: 2048,
    relief_m: [-0.0005, 0.0002],
    albedo: [0.20, 0.23, 0.25],
    cavity_m: 0.0002,
    occlusion_mean: None,
    even_extra: true,
    texel: painted_steel,
};

/// Cast concrete. Extra: the crack field (depth), shown only where a shader lets it.
pub const CONCRETE: Recipe = Recipe {
    name: "concrete",
    tile_m: 4.0,
    size: 2048,
    relief_m: [-0.002, 0.001],
    albedo: [0.165, 0.155, 0.14],
    cavity_m: 0.0008,
    occlusion_mean: None,
    even_extra: false,
    texel: concrete,
};

/// Bare soil with pebbles and grit. Extra: the share that is stone. Its occlusion mean is 0.45 and its
/// roughness the ground's scale (`ground_gloss`: 0 is 0.34, 1 is 0.98).
pub const SOIL: Recipe = Recipe {
    name: "soil",
    tile_m: 3.0,
    size: 2048,
    relief_m: [-0.0025, 0.0095],
    albedo: [0.0540, 0.0437, 0.0346],
    cavity_m: 0.002,
    occlusion_mean: Some(0.45),
    even_extra: false,
    texel: soil,
};

/// Short grass with litter and moss. Extra: the moss. R, G and B as for the soil.
pub const GRASS: Recipe = Recipe {
    name: "grass",
    tile_m: 3.0,
    size: 2048,
    relief_m: [-0.0015, 0.0075],
    albedo: [0.0460, 0.0379, 0.0257],
    cavity_m: 0.0012,
    occlusion_mean: Some(0.45),
    even_extra: false,
    texel: grass,
};

/// A roughness on the ground sets' scale: 0 is 0.34, 1 is 0.98.
fn ground_gloss(roughness: f32) -> f32 {
    saturate((roughness - 0.34) / 0.64)
}

/// Churned mud: clods, crumbs, smeared ridges and broad ruts, dark and wet; 3 mm a texel at 1024 px.
/// Extra: the water film in the troughs, which rain fills.
pub const MUD: Recipe = Recipe {
    name: "mud",
    tile_m: 3.0,
    size: 1024,
    relief_m: [-0.02, 0.04],
    albedo: [0.047, 0.047, 0.030],
    cavity_m: 0.01,
    occlusion_mean: None,
    even_extra: false,
    texel: mud,
};

/// Asphalt in four maps. Extra: the polished tops of the aggregate, which rain turns to mirrors.
pub const ASPHALT: Recipe = Recipe {
    name: "asphalt",
    tile_m: 2.0,
    size: 2048,
    relief_m: [-0.0008, 0.006],
    albedo: [0.085; 3],
    cavity_m: 0.0015,
    occlusion_mean: None,
    even_extra: false,
    texel: asphalt,
};

fn shaded(color: [f32; 3], shade: f32) -> [f32; 3] {
    color.map(|channel| channel * shade.max(0.05))
}

fn steel_plate(sample: &Sample) -> Texel {
    let plate = tread_plate(sample);
    let grain = sample.fbm(0.012, 3, 0.6, 51);
    let mottle = sample.fbm(0.25, 4, 0.5, 53);
    let shade = 1.0 + 0.5 * grain + 0.35 * mottle + 0.35 * plate.tread + 0.25 * plate.bolt;
    Texel {
        albedo: shaded(STEEL_PLATE.albedo, mix(shade, 0.15, plate.gap)),
        height_m: plate.height_m + 0.0002 * grain,
        roughness: 0.55 + 0.1 * grain - 0.1 * plate.tread - 0.1 * plate.bolt + 0.3 * plate.gap,
        extra: plate.tread,
    }
}

fn painted_steel(sample: &Sample) -> Texel {
    let peel = sample.fbm(0.007, 2, 0.5, 61);
    let brush = sample.streaks(0.004, 0.15, 63);
    let pits = Stones {
        cell_m: 0.006,
        share: 0.18,
        radius: [0.15, 0.45],
    };
    let pit = stones(sample, pits, 67);
    let pitted = pit.cover * pit.rise;
    let shade = 1.0 + 0.08 * peel + 0.04 * brush - 0.2 * pitted;
    Texel {
        albedo: shaded(PAINTED_STEEL.albedo, shade),
        height_m: 0.00012 * peel + 0.00004 * brush - 0.00025 * pitted,
        roughness: 0.48 + 0.08 * peel + 0.04 * brush,
        extra: sample.fbm(0.15, 7, 0.65, 69),
    }
}

fn concrete(sample: &Sample) -> Texel {
    let layer = |cell_m, share, radius| Stones {
        cell_m,
        share,
        radius,
    };
    let aggregate = stones(sample, layer(0.028, 0.55, [0.18, 0.5]), 71);
    let fines = stones(sample, layer(0.009, 0.6, [0.2, 0.45]), 73);
    let pore = stones(sample, layer(0.022, 0.12, [0.05, 0.16]), 79);
    let pores = pore.cover * pore.rise;
    let grain = sample.fbm(0.008, 2, 0.5, 83);
    let mottle = sample.fbm(0.3, 4, 0.55, 89);
    let arcs = trowel(sample, 97);

    let mut shade = 1.0 + 0.35 * grain + 0.25 * mottle + 0.04 * arcs;
    shade *= mix(1.0, mix(0.55, 1.6, aggregate.tone), aggregate.cover * 0.75);
    shade *= mix(1.0, mix(0.7, 1.35, fines.tone), fines.cover * 0.6);
    shade *= 1.0 - 0.6 * pores;
    Texel {
        albedo: shaded(CONCRETE.albedo, shade),
        height_m: 0.0004 * aggregate.rise * aggregate.cover + 0.00015 * fines.rise * fines.cover
            - 0.0015 * pores
            + 0.00015 * grain
            + 0.0001 * arcs,
        roughness: saturate(0.83 + 0.18 * grain - 0.06 * arcs.abs() - 0.08 * aggregate.cover),
        extra: crack_field(sample, 101),
    }
}

/// The darkest a ground texel gets, as a share of its set's colour: with the
/// spans below, a deep cavity is near black otherwise.
const GROUND_SHADE_FLOOR: f32 = 0.12;

/// Clods, gravel patches and litter clumps: 6 to 18 cm things, one to a cell,
/// that a pixel of 12 mm still sees (the pebbles and blades alone average out
/// there).
fn ground_clods(sample: &Sample, cell_m: f32, share: f32, salt: u32) -> Stone {
    let layer = Stones {
        cell_m,
        share,
        radius: [0.3, 0.9],
    };
    stones(sample, layer, salt)
}

/// How much of a soil clod's cover shows toward its foot: 0 at the rim, 1 from
/// a fifth of the rise in, so a clod melts into the dirt round it instead of
/// ending in a hard edge (a texel's `cover` steps from 0 to 1 there).
const CLOD_RIM_RISE: f32 = 0.2;

fn soil(sample: &Sample) -> Texel {
    let soil = soil_micro(sample);
    let mottle = sample.fbm(0.4, 3, 0.5, 149);
    let clods = ground_clods(sample, 0.10, 0.65, 191);
    // Gravel patches: -1 where the dirt shows, 1 where the gravel does.
    let patches = (saturate(0.5 + 1.6 * sample.fbm(0.12, 3, 0.55, 193)) - 0.5) * 2.0;
    let body = clods.cover * smoothstep(0.0, CLOD_RIM_RISE, clods.rise);
    // The clods differ mostly in brightness (a wide span), and hardly in hue.
    let clod_shade = body * (mix(-0.85, 1.6, clods.tone) + 0.3 * clods.rise);
    let shade = 1.0 + 1.05 * soil.shade + 0.85 * mottle + clod_shade + 0.65 * patches;
    // Pebbles are a little greyer than the dirt round them, and each clod
    // leans a hair warm or cool: R and B move in opposite directions by a few
    // per cent, so the hue stays in the set's mean's family.
    let grey = (SOIL.albedo[0] + SOIL.albedo[1] + SOIL.albedo[2]) / 3.0;
    let lean = 0.07 * (clods.tone - 0.5) * body;
    let color: [f32; 3] = std::array::from_fn(|i| {
        let channel = mix(SOIL.albedo[i], grey, 0.3 * soil.stone);
        channel * (1.0 + lean * [1.0, 0.0, -1.0][i])
    });
    Texel {
        albedo: shaded(color, shade.max(GROUND_SHADE_FLOOR)),
        height_m: soil.height_m + 0.0015 * clods.rise * clods.cover,
        roughness: ground_gloss(0.57 - 0.12 * soil.stone + 0.04 * mottle),
        extra: soil.stone,
    }
}

fn grass(sample: &Sample) -> Texel {
    let grass = grass_micro(sample);
    let clumps = ground_clods(sample, 0.09, 0.6, 197);
    let patches = sample.fbm(0.14, 3, 0.55, 199);
    let clump_shade = clumps.cover * (mix(-0.6, 1.0, clumps.tone) + 0.25 * clumps.rise);
    let shade = 1.0 + 1.5 * grass.shade + clump_shade + 0.8 * patches;
    // Dead leaves are redder and the moss greener than the blades; the dark
    // clumps are dead leaves heaped.
    let litter = saturate(grass.litter + 0.5 * clumps.cover * (1.0 - clumps.tone));
    let tint = |channel, dead, moss| channel * mix(mix(1.0, dead, litter), moss, grass.moss);
    let color = [
        tint(GRASS.albedo[0], 1.3, 0.85),
        tint(GRASS.albedo[1], 0.95, 1.2),
        tint(GRASS.albedo[2], 0.7, 0.8),
    ];
    Texel {
        albedo: shaded(color, shade.max(GROUND_SHADE_FLOOR)),
        height_m: grass.height_m + 0.0012 * clumps.rise * clumps.cover,
        roughness: ground_gloss(0.6 + 0.2 * grass.litter - 0.12 * grass.blade),
        extra: grass.moss,
    }
}

/// `sample` moved by a smooth noise, up to about `amplitude_m` each way (x takes
/// two octaves from `salt`, y two from `salt + 2`). The noise tiles, so the
/// shifted pattern does.
fn warped(sample: &Sample, amplitude_m: f32, feature_m: f32, salt: u32) -> Sample {
    let shift = |salt| 1.6 * amplitude_m * sample.fbm(feature_m, 2, 0.5, salt);
    Sample {
        at: [sample.at[0] + shift(salt), sample.at[1] + shift(salt + 2)],
        ..*sample
    }
}

/// The churned ground's clods: two layers of cells (14 and 7 cm) whose points
/// are shifted by a warp, and each clod 0.2 to 0.8 of its cell in radius, so
/// the clods come in every size from 3 to 22 cm, in no lattice. (One layer of
/// 12 cm cells and radii 0.3 to 0.7 was a field of 7 to 17 cm discs.) The
/// higher clod of the two shows its tone and height; the cover is both's.
fn mud_clods(sample: &Sample) -> Stone {
    let layer = |cell_m| Stones {
        cell_m,
        share: 0.5,
        radius: [0.2, 0.8],
    };
    let big = stones(&warped(sample, 0.04, 0.2, 181), layer(0.14), 131);
    let small = stones(&warped(sample, 0.024, 0.12, 185), layer(0.07), 171);
    let top = if big.cover * big.rise >= small.cover * small.rise {
        big
    } else {
        small
    };
    Stone {
        cover: big.cover.max(small.cover),
        ..top
    }
}

fn mud(sample: &Sample) -> Texel {
    let layer = |cell_m, share, radius| Stones {
        cell_m,
        share,
        radius,
    };
    let clods = mud_clods(sample);
    let crumbs = stones(sample, layer(0.03, 0.6, [0.25, 0.6]), 133);
    let clod_h = clods.cover * clods.rise * 0.02;
    let crumb_h = crumbs.cover * crumbs.rise * 0.004;
    let ridges = sample.streaks(0.045, 0.5, 137);
    let ruts = sample.streaks(0.35, 1.5, 139);
    let grain = sample.fbm(0.012, 3, 0.5, 141);
    let tone = sample.fbm(0.4, 4, 0.55, 143);
    let height_m = clod_h.max(crumb_h) + 0.006 * ridges + 0.01 * ruts + 0.0015 * grain;
    // The troughs: where the ground lies low in its ruts and between clods.
    let trough = (1.0 - clods.cover) * (0.2 + 0.8 * smoothstep(0.1, 0.9, 0.5 - ruts));

    let mut shade = 1.0 + 0.3 * tone + 0.25 * grain - 0.2 * ridges.abs();
    // A clod is lighter on its top than at its foot, not a flat disc.
    let clod_tone = mix(0.6, 1.5, clods.tone) * (0.8 + 0.4 * clods.rise);
    shade *= mix(1.0, clod_tone, clods.cover * 0.7);
    shade *= mix(1.0, mix(0.7, 1.3, crumbs.tone), crumbs.cover * 0.5);
    shade *= 1.0 - 0.3 * trough;
    Texel {
        albedo: shaded(MUD.albedo, shade),
        height_m,
        roughness: saturate(0.62 + 0.15 * grain - 0.1 * clods.cover - 0.25 * trough),
        extra: saturate(trough),
    }
}

fn asphalt(sample: &Sample) -> Texel {
    let layer = |cell_m, share, radius| Stones {
        cell_m,
        share,
        radius,
    };
    // Stones of 2 to 26 mm, packed close, from near-black to pale: a pixel of
    // 8 or 16 mm still sees the coarse ones as distinct stones.
    let coarse = stones(sample, layer(0.026, 0.8, [0.25, 0.5]), 151);
    let mid = stones(sample, layer(0.011, 0.85, [0.2, 0.5]), 153);
    let fines = stones(sample, layer(0.0035, 0.65, [0.2, 0.5]), 157);
    let binder = sample.fbm(0.02, 3, 0.55, 159);
    let mottle = sample.fbm(0.25, 4, 0.5, 161);
    // The aggregate's rounded tops, worn flat by tyres.
    let top = |stone: Stone| stone.cover * smoothstep(0.35, 0.7, stone.rise);
    let tops = top(coarse).max(top(mid));
    let stone_h = |stone: Stone, height_m: f32| stone.cover * stone.rise * height_m;

    let mut shade = 1.0 + 0.55 * binder + 0.8 * mottle;
    shade *= mix(1.0, mix(0.25, 2.8, coarse.tone), coarse.cover);
    shade *= mix(1.0, mix(0.35, 2.4, mid.tone), mid.cover);
    shade *= mix(1.0, mix(0.8, 1.2, fines.tone), fines.cover * 0.5);
    shade *= 1.0 + 0.3 * tops;
    Texel {
        albedo: shaded(ASPHALT.albedo, shade),
        height_m: stone_h(coarse, 0.0045)
            .max(stone_h(mid, 0.003))
            .max(stone_h(fines, 0.0012))
            + 0.0003 * binder,
        roughness: saturate(0.9 + 0.05 * binder - 0.08 * mid.cover - 0.45 * tops),
        extra: tops,
    }
}

/// A set's maps, each `size` x `size`, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Maps {
    pub size: usize,
    /// Linear, three values a texel.
    pub albedo: Vec<f32>,
    /// 0 to 1 over the recipe's relief.
    pub height: Field,
    pub roughness: Field,
    pub occlusion: Field,
    pub extra: Field,
}

impl Recipe {
    /// The recipe's value at a point of its tile.
    pub fn at(&self, at: [f32; 2], texel_m: f32, seed: u32) -> Texel {
        (self.texel)(&Sample {
            tile_m: self.tile_m,
            at,
            texel_m,
            seed,
        })
    }

    /// The set's maps, `size` texels to a side, from one seed: the same seed gives the same maps.
    pub fn bake(&self, size: usize, seed: u32) -> Maps {
        let texel_m = self.tile_m / size as f32;
        let texels = on_every_texel(size, threads(), |x, y| {
            let at = [x, y].map(|i| (i as f32 + 0.5) * texel_m);
            self.at(at, texel_m, seed)
        });
        let field = |read: &dyn Fn(&Texel) -> f32| Field {
            size,
            data: texels.iter().map(read).collect(),
        };
        let [low, high] = self.relief_m;
        let height = field(&|t| saturate((t.height_m - low) / (high - low)));
        let extra = field(&|t| t.extra);
        Maps {
            size,
            albedo: match_mean(&texels, self.albedo),
            occlusion: self.occlusion(&height),
            height,
            roughness: field(&|t| saturate(t.roughness)),
            extra: if self.even_extra {
                spread_evenly(extra)
            } else {
                extra
            },
        }
    }

    /// Darker where a point lies below what surrounds it within 6 mm; and, where
    /// the set has an `occlusion_mean`, darker still in the lows, scaled to that
    /// mean.
    fn occlusion(&self, height: &Field) -> Field {
        let texel_m = self.tile_m / height.size as f32;
        let around = height.blurred((0.006 / texel_m).round().max(1.0) as usize);
        let span = self.relief_m[1] - self.relief_m[0];
        let mut data: Vec<f32> = around
            .data
            .iter()
            .zip(&height.data)
            .map(|(around, here)| 1.0 - 0.7 * saturate((around - here) * span / self.cavity_m))
            .collect();
        if let Some(mean) = self.occlusion_mean {
            // The cavities cannot reach it alone: a height is on average at
            // the mean of what surrounds it. Lows lie in the shade of the
            // highs, so the point's height weighs in, and a scale does the rest.
            for (occlusion, height) in data.iter_mut().zip(&height.data) {
                *occlusion *= 0.35 + 0.65 * height;
            }
            let scale = mean * data.len() as f32 / data.iter().sum::<f32>();
            data.iter_mut().for_each(|o| *o = saturate(*o * scale));
        }
        Field {
            size: height.size,
            data,
        }
    }
}

/// The threads the bake's rows are shared out among: the cores, or one where the platform has no threads.
#[cfg(not(target_arch = "wasm32"))]
fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

#[cfg(target_arch = "wasm32")]
fn threads() -> usize {
    1
}

/// `texel` of every (x, y), row by row, the rows shared out among `threads`: an
/// offline bake's, never a frame's. With one thread the rows are filled in order here.
pub(super) fn on_every_texel(
    size: usize,
    threads: usize,
    texel: impl Fn(usize, usize) -> Texel + Sync,
) -> Vec<Texel> {
    let mut texels = vec![Texel::default(); size * size];
    if threads <= 1 {
        for (i, slot) in texels.iter_mut().enumerate() {
            *slot = texel(i % size, i / size);
        }
        return texels;
    }
    let rows = size.div_ceil(threads);
    std::thread::scope(|scope| {
        for (band, chunk) in texels.chunks_mut(rows * size).enumerate() {
            let texel = &texel;
            scope.spawn(move || {
                for (i, slot) in chunk.iter_mut().enumerate() {
                    *slot = texel(i % size, band * rows + i / size);
                }
            });
        }
    });
    texels
}

/// The texels' colours, each channel scaled so that its mean is `target`.
fn match_mean(texels: &[Texel], target: [f32; 3]) -> Vec<f32> {
    let mut sum = [0.0_f64; 3];
    for texel in texels {
        for (sum, channel) in sum.iter_mut().zip(texel.albedo) {
            *sum += f64::from(channel);
        }
    }
    let scale: [f32; 3] =
        std::array::from_fn(|i| (f64::from(target[i]) * texels.len() as f64 / sum[i]) as f32);
    texels
        .iter()
        .flat_map(|t| std::array::from_fn::<_, 3, _>(|i| saturate(t.albedo[i] * scale[i])))
        .collect()
}

/// Each value replaced by its rank, from 0 to 1.
fn spread_evenly(mut field: Field) -> Field {
    let mut order: Vec<usize> = (0..field.data.len()).collect();
    order.sort_unstable_by(|&a, &b| field.data[a].total_cmp(&field.data[b]));
    let last = (order.len() - 1).max(1) as f32;
    for (rank, index) in order.into_iter().enumerate() {
        field.data[index] = rank as f32 / last;
    }
    field
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: usize = 64;

    /// Points all over a tile.
    fn points(tile_m: f32) -> impl Iterator<Item = [f32; 2]> {
        (0..2000).map(move |k| {
            let k = k as f32;
            [(k * 0.618_034).fract(), (k * 0.414_214).fract()].map(|v| v * tile_m)
        })
    }

    #[test]
    fn every_set_repeats_with_its_tile() {
        for recipe in RECIPES {
            let tile = recipe.tile_m;
            let at = |p| recipe.at(p, tile / recipe.size as f32, 9);
            let span = recipe.relief_m[1] - recipe.relief_m[0];
            // A stone's edge can land either side of a tile's border by a
            // rounding error: a few steps may differ, a seam makes most.
            let (mut steps, mut seams) = (0, 0);
            for [x, y] in points(tile).take(150) {
                for shifted in [[x + tile, y], [x, y + tile]] {
                    let (here, there) = (at([x, y]), at(shifted));
                    let differences = [
                        here.albedo[0] - there.albedo[0],
                        (here.height_m - there.height_m) / span,
                        here.roughness - there.roughness,
                        here.extra - there.extra,
                    ];
                    steps += 1;
                    seams += usize::from(differences.iter().any(|d| d.abs() > 0.01));
                }
            }
            assert!(seams * 50 <= steps, "{}: {seams} of {steps}", recipe.name);
        }
    }

    #[test]
    fn the_relief_holds_every_height() {
        for recipe in RECIPES {
            let [low, high] = recipe.relief_m;
            for p in points(recipe.tile_m) {
                let height = recipe.at(p, recipe.tile_m / recipe.size as f32, 9).height_m;
                assert!(
                    (low..=high).contains(&height),
                    "{}: {height} at {p:?}",
                    recipe.name
                );
            }
        }
    }

    #[test]
    fn the_same_seed_bakes_the_same_maps() {
        for recipe in RECIPES {
            let first = recipe.bake(SIZE, 9);
            assert_eq!(first, recipe.bake(SIZE, 9), "{}", recipe.name);
            assert_ne!(first, recipe.bake(SIZE, 10), "{}", recipe.name);
        }
    }

    #[test]
    fn every_map_is_in_range() {
        for recipe in RECIPES {
            let maps = recipe.bake(SIZE, 9);
            assert_eq!(maps.albedo.len(), SIZE * SIZE * 3);
            for (map, values) in [
                ("albedo", &maps.albedo),
                ("height", &maps.height.data),
                ("roughness", &maps.roughness.data),
                ("occlusion", &maps.occlusion.data),
                ("extra", &maps.extra.data),
            ] {
                assert!(
                    values.iter().all(|v| (0.0..=1.0).contains(v)),
                    "{} {map}",
                    recipe.name
                );
            }
        }
    }

    #[test]
    fn each_sets_mean_colour_is_its_target() {
        for recipe in RECIPES {
            let maps = recipe.bake(SIZE, 9);
            for (channel, target) in recipe.albedo.into_iter().enumerate() {
                let mean =
                    maps.albedo.iter().skip(channel).step_by(3).sum::<f32>() / (SIZE * SIZE) as f32;
                assert!(
                    (mean / target - 1.0).abs() < 0.02,
                    "{} channel {channel}: {mean} for {target}",
                    recipe.name
                );
            }
        }
    }

    /// The mean of one map of a recipe's 64 x 64 bake.
    fn mean_of(recipe: &Recipe, map: impl Fn(&Maps) -> &Field) -> f32 {
        let field = map(&recipe.bake(SIZE, 9)).data.clone();
        field.iter().sum::<f32>() / field.len() as f32
    }

    #[test]
    fn the_ground_sets_keep_their_gloss_and_height_means() {
        // A shader reads the roughness (G), the height blend (B) and the patches
        // of these maps by their means, so a set that drifted would change the
        // ground's gloss and its share of soil and grass. The bake at 64 texels
        // is a coarse sample.
        for (recipe, gloss) in [(&SOIL, 0.29), (&GRASS, 0.38)] {
            let g = mean_of(recipe, |maps| &maps.roughness);
            assert!((g - gloss).abs() < 0.12, "{} gloss {g}", recipe.name);
            let height = mean_of(recipe, |maps| &maps.height);
            assert!(
                (0.2..0.55).contains(&height),
                "{} height {height}",
                recipe.name
            );
        }
    }

    #[test]
    fn the_ground_sets_are_baked_at_a_texel_of_one_and_a_half_millimetres() {
        for recipe in [SOIL, GRASS] {
            assert_eq!(recipe.tile_m, 3.0, "{}", recipe.name);
            let texel_mm = recipe.tile_m / recipe.size as f32 * 1000.0;
            assert!((texel_mm - 1.46).abs() < 0.01, "{} {texel_mm}", recipe.name);
        }
    }

    /// The coefficient of variation of a set's luminance (linear, Rec. 709)
    /// after averaging squares of `block` x `block` texels: what a pixel that
    /// wide sees.
    fn luminance_cv(maps: &Maps, block: usize) -> f32 {
        let squares = maps.size / block;
        let luminance = |x: usize, y: usize| {
            let at = (y * maps.size + x) * 3;
            0.2126 * maps.albedo[at] + 0.7152 * maps.albedo[at + 1] + 0.0722 * maps.albedo[at + 2]
        };
        let means: Vec<f64> = (0..squares * squares)
            .map(|square| {
                let (x0, y0) = (square % squares * block, square / squares * block);
                let sum: f32 = (0..block * block)
                    .map(|i| luminance(x0 + i % block, y0 + i / block))
                    .sum();
                f64::from(sum) / (block * block) as f64
            })
            .collect();
        let mean = means.iter().sum::<f64>() / means.len() as f64;
        let variance = means.iter().map(|m| (m - mean).powi(2)).sum::<f64>() / means.len() as f64;
        (variance.sqrt() / mean) as f32
    }

    #[test]
    fn the_ground_sets_keep_their_contrast_at_a_pixel_of_twelve_millimeters() {
        // A 4K view reads the ground at its 12 mm mip, where the pebbles and
        // blades have averaged out: the 6 to 18 cm clods, patches and clumps
        // carry the contrast, as a photographed ground's (0.6 to 0.8) does. 512
        // texels over 3 m are 5.9 mm each, so two are a pixel of 11.7 mm. The
        // soil and grass had 0.12 before the layer.
        for recipe in [SOIL, GRASS] {
            let cv = luminance_cv(&recipe.bake(512, 9), 2);
            assert!(cv >= 0.4, "{} {cv}", recipe.name);
        }
    }

    #[test]
    fn the_ground_sets_keep_their_stock_mean_colours() {
        // The contrast is added around the mean, never by shifting it.
        let stock = [
            (SOIL, [0.0540, 0.0437, 0.0346]),
            (GRASS, [0.0460, 0.0379, 0.0257]),
        ];
        for (recipe, means) in stock {
            assert_eq!(recipe.albedo, means, "{}", recipe.name);
            let maps = recipe.bake(512, 9);
            for (channel, mean) in means.into_iter().enumerate() {
                let baked =
                    maps.albedo.iter().skip(channel).step_by(3).sum::<f32>() / (512 * 512) as f32;
                assert!(
                    (baked / mean - 1.0).abs() < 0.01,
                    "{} channel {channel}: {baked} for {mean}",
                    recipe.name
                );
            }
        }
    }

    #[test]
    fn the_ground_sets_occlusion_has_its_stock_mean() {
        // The stock mean is about 0.45 (0.41 for soil and 0.46 for grass in the maps
        // these replace); the cavities alone left 0.93 and 0.80, which a shader's
        // `mix(1, r, 0.6)` turns into +48 % ambient light.
        for size in [SIZE, 256] {
            for recipe in [SOIL, GRASS] {
                let maps = recipe.bake(size, 9);
                let mean =
                    maps.occlusion.data.iter().sum::<f32>() / maps.occlusion.data.len() as f32;
                assert!(
                    (mean - 0.45).abs() < 0.03,
                    "{} at {size}: {mean}",
                    recipe.name
                );
                // Still a map: cavities well under the mean, tops over it.
                let (low, high) = maps
                    .occlusion
                    .data
                    .iter()
                    .fold((1.0_f32, 0.0_f32), |(l, h), &o| (l.min(o), h.max(o)));
                assert!(low < 0.25 && high > 0.6, "{} {low} {high}", recipe.name);
            }
        }
    }

    #[test]
    fn the_asphalts_tar_is_neutral() {
        assert_eq!(ASPHALT.albedo, [0.085; 3]);
    }

    #[test]
    fn the_ground_sets_differ_and_carry_their_own_extra() {
        let soil = SOIL.bake(SIZE, 9);
        let grass = GRASS.bake(SIZE, 9);
        assert_ne!(soil.albedo, grass.albedo);
        // Stones in the soil, moss in the grass: both sparse and both there.
        for (name, extra) in [("soil", &soil.extra), ("grass", &grass.extra)] {
            let share =
                extra.data.iter().filter(|&&v| v > 0.5).count() as f32 / extra.data.len() as f32;
            assert!((0.02..0.9).contains(&share), "{name} extra {share}");
        }
    }

    #[test]
    fn the_sets_are_baked_at_the_texel_sizes_the_design_names() {
        let texel_mm = |recipe: Recipe| recipe.tile_m / recipe.size as f32 * 1000.0;
        // Asphalt 1.0 mm over 2 m, the mud 3 mm over 3 m at 1024 px.
        assert!(
            (texel_mm(ASPHALT) - 1.0).abs() < 0.05,
            "{}",
            texel_mm(ASPHALT)
        );
        assert!((texel_mm(MUD) - 3.0).abs() < 0.1, "{}", texel_mm(MUD));
        assert_eq!((ASPHALT.tile_m, MUD.tile_m), (2.0, 3.0));
        for recipe in RECIPES {
            // The encoder wants a multiple of 4 (BC7 blocks).
            assert_eq!(recipe.size % 4, 0, "{}", recipe.name);
        }
    }

    /// The mean of `read` over the texels where `extra` is above `level`
    /// (`above`), or at and below it.
    fn mean_where(maps: &Maps, read: &Field, above: bool, level: f32) -> f32 {
        let picked: Vec<f32> = maps
            .extra
            .data
            .iter()
            .zip(&read.data)
            .filter(|(extra, _)| (**extra > level) == above)
            .map(|(_, value)| *value)
            .collect();
        picked.iter().sum::<f32>() / picked.len().max(1) as f32
    }

    #[test]
    fn the_asphalts_polished_aggregate_is_smoother_and_higher_than_its_binder() {
        let maps = ASPHALT.bake(256, 9);
        let tops = maps.extra.data.iter().filter(|&&v| v > 0.5).count();
        assert!(tops * 50 > maps.extra.data.len(), "tops are a few percent");
        assert!(tops * 2 < maps.extra.data.len());
        let smooth = mean_where(&maps, &maps.roughness, true, 0.5);
        let binder = mean_where(&maps, &maps.roughness, false, 0.5);
        assert!(smooth < binder - 0.15, "{smooth} against {binder}");
        let high = mean_where(&maps, &maps.height, true, 0.5);
        let low = mean_where(&maps, &maps.height, false, 0.5);
        assert!(high > low + 0.2, "{high} against {low}");
    }

    #[test]
    fn the_asphalts_aggregate_stays_distinct_at_a_pixel_of_8_and_16_millimeters() {
        // 512 texels over 2 m are 3.9 mm each: two make a pixel of 7.8 mm and
        // four of 15.6 mm. A photographed tar has 0.97 and 0.71 at its 6.5 and
        // 26 mm; the bake had 0.13 and 0.09 at 8 and 16 mm.
        let maps = ASPHALT.bake(512, 9);
        let (at_8, at_16) = (luminance_cv(&maps, 2), luminance_cv(&maps, 4));
        assert!(at_8 >= 0.4, "8 mm: {at_8}");
        assert!(at_16 >= 0.3, "16 mm: {at_16}");
    }

    #[test]
    fn the_muds_troughs_lie_low_and_wet() {
        let maps = MUD.bake(256, 9);
        let wet = maps.extra.data.iter().filter(|&&v| v > 0.5).count();
        assert!(
            wet * 20 > maps.extra.data.len(),
            "troughs are a share of it"
        );
        assert!(wet * 2 < maps.extra.data.len());
        let trough = mean_where(&maps, &maps.height, true, 0.5);
        let ridge = mean_where(&maps, &maps.height, false, 0.5);
        assert!(trough < ridge - 0.05, "{trough} against {ridge}");
        let slick = mean_where(&maps, &maps.roughness, true, 0.5);
        let dull = mean_where(&maps, &maps.roughness, false, 0.5);
        assert!(slick < dull - 0.05, "{slick} against {dull}");
    }

    #[test]
    fn the_muds_clods_come_in_every_size_and_not_in_a_lattice() {
        // The lengths of the runs of clod along each row of a 256 texel map:
        // discs of one size make runs of one size. Their spread (the
        // coefficient of variation) was 0.57 with the single layer of 12 cm
        // cells, 0.82 with the warped layers.
        const SIZE: usize = 256;
        let texel_m = MUD.tile_m / SIZE as f32;
        let covered = |x: usize, y: usize| {
            let at = [x, y].map(|i| (i as f32 + 0.5) * texel_m);
            x < SIZE
                && mud_clods(&Sample {
                    tile_m: MUD.tile_m,
                    at,
                    texel_m,
                    seed: 9,
                })
                .cover
                    > 0.5
        };
        let mut runs = Vec::new();
        for y in 0..SIZE {
            let mut run = 0;
            for x in 0..=SIZE {
                if covered(x, y) {
                    run += 1;
                } else if run > 0 {
                    runs.push(run as f32);
                    run = 0;
                }
            }
        }
        let mean = runs.iter().sum::<f32>() / runs.len() as f32;
        let spread = (runs.iter().map(|r| (r - mean).powi(2)).sum::<f32>() / runs.len() as f32)
            .sqrt()
            / mean;
        assert!(spread >= 0.7, "{spread} over {} runs", runs.len());
    }

    #[test]
    fn the_muds_clod_cells_are_warped_by_centimeters_and_the_warp_tiles() {
        let sample = |at| Sample {
            tile_m: MUD.tile_m,
            at,
            texel_m: MUD.tile_m / MUD.size as f32,
            seed: 9,
        };
        let moved = |p: [f32; 2]| {
            let shifted = warped(&sample(p), 0.04, 0.2, 181);
            (shifted.at[0] - p[0]).hypot(shifted.at[1] - p[1])
        };
        let furthest = points(MUD.tile_m).map(moved).fold(0.0, f32::max);
        assert!((0.02..0.07).contains(&furthest), "{furthest}");
        for [x, y] in points(MUD.tile_m).take(100) {
            assert!((moved([x, y]) - moved([x + MUD.tile_m, y])).abs() < 1.0e-4);
        }
    }

    #[test]
    fn a_chip_chance_is_the_share_of_paint_it_takes() {
        let chips = PAINTED_STEEL.bake(SIZE, 9).extra;
        for chance in [0.05, 0.25, 0.7] {
            let taken = chips.data.iter().filter(|&&v| v < chance).count();
            assert!((taken as f32 / chips.data.len() as f32 - chance).abs() < 0.01);
        }
    }
    #[test]
    fn one_thread_bakes_what_many_do() {
        // The split is by rows and the texels are independent, so the web's one thread
        // gives the native threads' texels to the bit.
        let texel = |x: usize, y: usize| Texel {
            albedo: [x as f32, y as f32, 0.5],
            height_m: (x * 31 + y) as f32,
            roughness: 0.25,
            extra: 0.0,
        };
        let bits = |texels: Vec<Texel>| {
            texels
                .iter()
                .flat_map(|t| [t.albedo[0], t.albedo[1], t.height_m].map(f32::to_bits))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            bits(on_every_texel(17, 1, texel)),
            bits(on_every_texel(17, 4, texel))
        );
        assert_eq!(
            bits(on_every_texel(17, 1, texel)),
            bits(on_every_texel(17, 64, texel))
        );
    }

    #[test]
    fn a_games_own_recipe_bakes_from_the_stock_ones() {
        let pale = Recipe {
            name: "pale_concrete",
            albedo: [0.3, 0.3, 0.3],
            ..CONCRETE
        };
        let (own, stock) = (pale.bake(64, 9), CONCRETE.bake(64, 9));
        for channel in 0..3 {
            let mean = own.albedo.iter().skip(channel).step_by(3).sum::<f32>() / (64 * 64) as f32;
            assert!((mean / 0.3 - 1.0).abs() < 0.02, "channel {channel}: {mean}");
        }
        assert_ne!(own.albedo, stock.albedo);
        // Only the colour is the recipe's own: the stock texel function made the rest.
        assert_eq!(own.height, stock.height);
        assert_eq!(own.roughness, stock.roughness);
        assert_eq!(own.occlusion, stock.occlusion);
        assert_eq!(own.extra, stock.extra);
    }
}
