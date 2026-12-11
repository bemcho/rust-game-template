// A shader that exists only for the offline test: it calls every function of the fog library
// (WESL leaves out what nothing calls, so a compile of the default fragment would check only
// part of it) and reads every binding of the pass, with the library's own parameters, so naga
// checks each one.

import gt_atmos::plugin::fog::{
    clouds::{cloud_density, cloud_layer, light_cloud, march_clouds},
    layer::{FAR, march_ground_fog},
    light::{direct_light, light_fog, light_radiance},
    noise::{hash2, hash3, henyey_greenstein, noise2, noise3},
    sample::{dense_over_sources, outside_clear_box, sample_fog, thicken},
    types::{depth_texture, field_sampler, field_texture, ground, overlay, overlay_sampler},
};

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = position.xyz;
    let ray = normalize(vec3<f32>(0.3, -0.5, 0.8));
    let site = vec2<f32>(0.5, 0.0);
    let here = sample_fog(p, 1.0, site);
    let thick = thicken(here, 0.5, 7.0, 1.0, 0.5);
    let dense = dense_over_sources(p, 1.0, 0.5, thick);
    let direct = direct_light(p, 1.0, site, ray);
    let lit = light_fog(1.0, dense, direct) + light_radiance(0u, p);
    let layer = cloud_layer(1u);
    let shape = cloud_density(p, layer) + outside_clear_box(p.xz) + henyey_greenstein(0.5, 0.6);
    let noise = hash2(p.xz) + hash3(p) + noise2(p.xz) + noise3(p);
    let cloud = light_cloud(p, 0.5, layer, ray);
    let fog = march_ground_fog(p, ray, FAR, 0.5);
    let clouds = march_clouds(p, ray, FAR, 0.5);
    let depth = textureLoad(depth_texture, vec2<i32>(position.xy), 0);
    let field = textureSampleLevel(field_texture, field_sampler, position.xy, 0.0);
    let over = textureSampleLevel(overlay, overlay_sampler, position.xy, 0.0);
    let spare = ground.extra[0].x + ground.extra[3].w;
    return vec4<f32>(
        lit + cloud + fog.rgb + clouds.rgb + field.rgb + over.rgb,
        shape + noise + depth + spare,
    );
}
