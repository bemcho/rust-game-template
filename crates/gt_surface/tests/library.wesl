// Test only (tests/library_shader.rs), never loaded by a game: calls every function of the library so each is
// type-checked in each variant, even before a material uses it.
import gt_surface::plugin::filter::{
    band, dome, grating, groove, inside, line_cover, roughen, shows, specular_aa, stripes,
};
import gt_surface::plugin::layers::{map_mean, stochastic, stochastic_turned};
import gt_surface::plugin::noise::{fbm, gnoise, hash2, patch_hash, pcg2d, worley};
import gt_surface::plugin::wet::{
    hollow_at, puddle_cover, puddle_edge, puddle_rim, ripples, wet_surface,
};

@group(0) @binding(0) var map: texture_2d<f32>;
@group(0) @binding(1) var map_sampler: sampler;

@fragment
fn fragment(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    let w = length(fwidth(uv));
    let normal_dx = dpdx(vec3<f32>(uv, 1.0));
    let normal_dy = dpdy(vec3<f32>(uv, 1.0));
    var sum = band(uv.x, 0.1) + stripes(uv.x) + grating(uv, 0.1, 0.01);
    sum += shows(0.1, w) + inside(uv.x, w) + line_cover(uv.x, 0.1, w);
    sum += groove(uv.x, 0.1, 0.01, w).y + dome(uv.x, 0.1).x;
    sum += roughen(uv.x, w) + specular_aa(uv.x, normal_dx, normal_dy);
    sum += patch_hash(uv) + f32(pcg2d(vec2<u32>(uv)).x) + hash2(uv).x + gnoise(uv).x;
    sum += fbm(uv, 1.0, 3, w).x + worley(uv).near;
    let mean = map_mean(map, map_sampler);
    sum += stochastic(map, map_sampler, uv, dpdx(uv), dpdy(uv), mean).x;
    sum += stochastic_turned(map, map_sampler, uv, dpdx(uv), dpdy(uv), mean, true).x;
    let wetted = wet_surface(mean.rgb, uv.x, vec3<f32>(0.0, 1.0, 0.0), 0.5, uv.y, uv.x);
    sum += wetted.roughness + wetted.albedo.x + wetted.normal.y + ripples(uv, 1.0, w).x;
    let depth = hollow_at(uv, w);
    sum += puddle_edge(uv.x) + puddle_cover(depth, uv.y) + puddle_rim(depth, uv.y);
    return vec4<f32>(sum);
}
