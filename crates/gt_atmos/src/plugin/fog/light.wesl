// The light in the fog and the clouds: the sun and the moon through the atmosphere and the
// shadow cascades, and the sky's own.

import bevy_pbr::atmosphere::{
    functions::{calculate_visible_sun_ratio, clamp_to_surface},
    bruneton_functions::transmittance_lut_r_mu_to_uv,
};
import bevy_pbr::render::mesh_view_bindings::{
    view, lights, atmosphere, atmosphere_transmittance_texture,
    atmosphere_transmittance_sampler,
};
import bevy_pbr::render::mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT;
import bevy_pbr::render::shadow_sampling::sample_shadow_map_hardware;
import bevy_pbr::render::shadows::{get_cascade_index, world_to_directional_light_local};
import bevy_pbr::render::view_transformations::position_world_to_view;
import gt_atmos::plugin::fog::noise::{PI, henyey_greenstein};
import gt_atmos::plugin::fog::sample::{FogSample, sample_fog};
import gt_atmos::plugin::fog::types::ground;

const ALBEDO: vec3<f32> = vec3(0.93, 0.95, 0.97);

@if(ATMOSPHERE)
fn sample_transmittance_lut(r: f32, mu: f32) -> vec3<f32> {
    let uv = transmittance_lut_r_mu_to_uv(atmosphere, r, mu);
    return textureSampleLevel(
        atmosphere_transmittance_texture, atmosphere_transmittance_sampler, uv, 0.0).rgb;
}

// Exposed radiance of directional light `i` (sun or moon) reaching `p`
// through the atmosphere.
fn light_radiance(i: u32, p: vec3<f32>) -> vec3<f32> {
    let light = &lights.directional_lights[i];
    var radiance = (*light).color.rgb * view.exposure;
@if(ATMOSPHERE) {
    let p_atmosphere = clamp_to_surface(
        atmosphere, (atmosphere.world_to_atmosphere * vec4(p, 1.0)).xyz);
    let r = length(p_atmosphere);
    let mu = dot((*light).direction_to_light.xyz, normalize(p_atmosphere));
    radiance *= sample_transmittance_lut(r, mu)
        * calculate_visible_sun_ratio(atmosphere, r, mu, (*light).sun_disk_angular_size);
}
    return radiance;
}

struct Direct {
    // Sun and moon light reaching the fog's top, scattered toward the camera.
    light: vec3<f32>,
    // Path length through the fog per meter of depth, toward the strongest light.
    slant: f32,
}

// Direct light at `p`: through the atmosphere, the shadow cascades, and the
// billow between `p` and the light, which shades the side of each billow
// facing away from it. Forward scattering brightens fog toward the light.
fn direct_light(p: vec3<f32>, h: f32, site: vec2<f32>, ray: vec3<f32>) -> Direct {
    var out: Direct;
    out.light = vec3(0.0);
    out.slant = 1.0;
    var strongest = 0.0;
    let view_z = position_world_to_view(p).z;
    for (var i = 0u; i < lights.n_directional_lights; i += 1u) {
        let light = &lights.directional_lights[i];
        let to_light = (*light).direction_to_light.xyz;
        let radiance = light_radiance(i, p);
        if all(radiance < vec3(1.0e-4)) {
            continue;
        }
        var lit = 1.0;
        if ((*light).flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            let cascade = get_cascade_index(i, view_z);
            let local = world_to_directional_light_local(
                i, cascade, vec4(p + (*light).shadow_depth_bias * to_light, 1.0));
            if local.w != 0.0 {
                lit = sample_shadow_map_hardware(
                    local.xy, local.z, i32((*light).depth_texture_base_index + cascade));
            }
        }
        let shoulder = sample_fog(p + to_light * 1.2, h + to_light.y * 1.2, site).extinction;
        let phase = 0.7 + 0.3 * 4.0 * PI * henyey_greenstein(dot(to_light, ray), 0.6);
        let reaching = radiance * (lit * phase / PI * exp(-shoulder * 0.36));
        out.light += reaching;
        let strength = dot(reaching, vec3(0.3, 0.6, 0.1));
        if strength > strongest {
            strongest = strength;
            out.slant = 1.0 / max(to_light.y, 0.12);
        }
    }
    return out;
}

// Radiance scattered toward the camera at height `h` in the fog. Light from
// above fades with depth; multiple scattering keeps a bank's inside from
// going dark.
fn light_fog(h: f32, fog: FogSample, direct: Direct) -> vec3<f32> {
    let buried = max(fog.top - h, 0.0);
    let sky = ground.ambient.rgb * (0.45 + 0.55 * exp(-fog.extinction * buried * 0.6));
    let sun = direct.light * exp(-fog.extinction * buried * direct.slant * 0.3);
    return (sky + sun) * ALBEDO;
}
