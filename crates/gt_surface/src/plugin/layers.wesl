// Sampling the tiled maps that surfaces are layered from.
import gt_surface::plugin::noise::patch_hash;

// The weights of the four lattice points around a pixel (bottom-left, bottom-right, top-left,
// top-right) from the pixel's smoothed fraction `w` of its cell. Classic: bilinear. Procedural:
// each raised to the fourth power and renormalised, so one copy dominates and the blend zone is
// narrow: a map of sparse features (clods, aggregate) otherwise shows
// up to four half-contrast ghosts of each feature where the copies cross.
@if(SURFACE_PROCEDURAL)
fn lattice_weights(w: vec2<f32>) -> vec4<f32> {
    let bilinear = vec4<f32>(
        (1.0 - w.x) * (1.0 - w.y), w.x * (1.0 - w.y), (1.0 - w.x) * w.y, w.x * w.y,
    );
    let squares = bilinear * bilinear;
    let sharp = squares * squares;
    return sharp / dot(sharp, vec4<f32>(1.0));
}
@else
fn lattice_weights(w: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(
        (1.0 - w.x) * (1.0 - w.y), w.x * (1.0 - w.y), (1.0 - w.x) * w.y, w.x * w.y,
    );
}

// The random offset into the map of a lattice point.
fn lattice_offset(lattice: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(
        patch_hash(lattice + vec2<f32>(7.0, 19.0)), patch_hash(lattice + vec2<f32>(31.0, 2.0)),
    );
}

// A tiling map without a visible lattice: every lattice point of the tiling has its own random
// offset into the map, and the four around the pixel blend (`lattice_weights`). Independent
// copies lose contrast where they blend, so the blend is rescaled from the map's average (`mean`)
// by the weights' energy. The offsets are hashed per pixel because they follow the world
// position: a baked offset map would be larger than the grain maps themselves.
fn stochastic(
    tex: texture_2d<f32>, samp: sampler, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, mean: vec4<f32>,
) -> vec4<f32> {
    let cell = floor(uv);
    let t = fract(uv);
    let w = t * t * (3.0 - 2.0 * t);
    let weights = lattice_weights(w);
    var blend = vec4<f32>(0.0);
    var energy = 0.0;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let lattice = cell + vec2<f32>(f32(i), f32(j));
            let weight = weights[j * 2 + i];
            blend += textureSampleGrad(tex, samp, uv + lattice_offset(lattice), dx, dy) * weight;
            energy += weight * weight;
        }
    }
    return mean + (blend - mean) / sqrt(energy);
}

// `stochastic` for a map of directional features (ridges, ruts): every lattice point also turns
// the map by its own angle about the origin, so no direction runs the same way across the ground.
// A tangent normal is turned back to the ground's frame (`unturn`: its xy are stored as 0 to 1;
// its mean, flat, is the same in any frame). The baked normals are stored y UP the texture (against v,
// as a caller that flips its normals' y reads them), so the turn is undone in the y-down frame: flip y,
// apply the transposed turn, flip y back. Procedural only: it is not used by classic.
fn stochastic_turned(
    tex: texture_2d<f32>, samp: sampler, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, mean: vec4<f32>,
    unturn: bool,
) -> vec4<f32> {
    let cell = floor(uv);
    let t = fract(uv);
    let w = t * t * (3.0 - 2.0 * t);
    let weights = lattice_weights(w);
    var blend = vec4<f32>(0.0);
    var energy = 0.0;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let lattice = cell + vec2<f32>(f32(i), f32(j));
            let weight = weights[j * 2 + i];
            let angle = 6.2831855 * patch_hash(lattice + vec2<f32>(13.0, 47.0));
            let turn = mat2x2<f32>(
                vec2<f32>(cos(angle), sin(angle)), vec2<f32>(-sin(angle), cos(angle)),
            );
            var texel = textureSampleGrad(
                tex, samp, turn * uv + lattice_offset(lattice), turn * dx, turn * dy,
            );
            if unturn {
                let down = (texel.xy * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
                let back = transpose(turn) * down;
                texel = vec4<f32>(vec2<f32>(back.x, -back.y) * 0.5 + 0.5, texel.zw);
            }
            blend += texel * weight;
            energy += weight * weight;
        }
    }
    return mean + (blend - mean) / sqrt(energy);
}

// The averages of the grain maps, from the last mip level. They are not computed here: a map with a full
// mip chain carries its average as its 1 x 1 level, so this is one texel fetch,
// and no per-map constant has to be kept in step with the bake (Precalculate once).
fn map_mean(tex: texture_2d<f32>, samp: sampler) -> vec4<f32> {
    return textureSampleLevel(tex, samp, vec2<f32>(0.5), 16.0);
}
