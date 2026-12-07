// The ground, coloured by height and slope and mottled by noise, with no
// textures, then lit, shadowed and fogged as any standard material.

import bevy_pbr::{
    decal::clustered::apply_decals,
    render::{
        forward_io::{VertexOutput, FragmentOutput},
        pbr_fragment::pbr_input_from_standard_material,
        pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    },
};

// `GroundParams` of ground.rs.
struct GroundParams {
    low: vec4<f32>,
    high: vec4<f32>,
    steep: vec4<f32>,
    // low_height, high_height, steep_from, steep_full
    ranges: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> ground: GroundParams;

// Metres across the broad and the fine patches.
const BROAD_PATCH: f32 = 40.0;
const FINE_PATCH: f32 = 6.0;
// How far the noise shifts the brightness, up or down.
const MOTTLE: f32 = 0.15;

// A value in [0, 1) that is always the same for a lattice point.
fn hash(cell: vec2<f32>) -> f32 {
    let p = fract(vec3<f32>(cell.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    let q = p + dot(p, p.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Smooth noise in [-1, 1], with one random value per unit cell.
fn value_noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let t = fract(p);
    let w = t * t * (3.0 - 2.0 * t);
    let value = mix(
        mix(hash(cell), hash(cell + vec2<f32>(1.0, 0.0)), w.x),
        mix(hash(cell + vec2<f32>(0.0, 1.0)), hash(cell + 1.0), w.x),
        w.y,
    );
    return value * 2.0 - 1.0;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let at = in.world_position.xyz;

    let height = smoothstep(ground.ranges.x, ground.ranges.y, at.y);
    // The angle from level, in radians.
    let slope = acos(clamp(normalize(in.world_normal).y, 0.0, 1.0));
    let steep = smoothstep(ground.ranges.z, ground.ranges.w, slope);
    let base = mix(mix(ground.low.rgb, ground.high.rgb, height), ground.steep.rgb, steep);

    let noise = 0.6 * value_noise(at.xz / BROAD_PATCH) + 0.4 * value_noise(at.xz / FINE_PATCH);
    pbr_input.material.base_color = vec4<f32>(base * (1.0 + MOTTLE * noise), 1.0);
    // Over the ground's colour, which would otherwise paint them out.
    apply_decals(&pbr_input);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
