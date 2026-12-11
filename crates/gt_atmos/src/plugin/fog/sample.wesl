// The fog's density at a point: where it forms, how thick and how high, and where dense
// sources thicken it.

import gt_atmos::plugin::fog::noise::{noise2, noise3};
import gt_atmos::plugin::fog::types::ground;

struct FogSample {
    extinction: f32,
    top: f32,
}

// Thickens the fog to a dense one up to `top` over a source, by `k` (0-1).
fn thicken(fog: FogSample, k: f32, top_height: f32, h: f32, curl: f32) -> FogSample {
    var out = fog;
    if k <= 0.0 {
        return out;
    }
    let top = top_height * (0.8 + 0.4 * curl);
    let column = smoothstep(-1.6, -0.2, h) * (1.0 - smoothstep(top - 2.0, top, h));
    let dense = ground.source_look.y * column * (0.7 + 0.6 * curl);
    out.top = max(out.top, mix(out.top, top, k));
    out.extinction = max(out.extinction, mix(out.extinction, dense, k));
    return out;
}

// Over a dense source the fog is replaced by a denser one: it thickens and
// rises, and fades into the surrounding fog over the rim of the patch, so
// there is no clean fog line.
fn dense_over_sources(p: vec3<f32>, h: f32, curl: f32, fog: FogSample) -> FogSample {
    var sources = 0.0;
    for (var i = 0u; i < 4u; i += 1u) {
        let source = ground.sources[i];
        let across = distance(p.xz, source.xy);
        sources = max(sources, source.w * (1.0 - smoothstep(source.z * 0.45, source.z, across)));
    }
    return thicken(fog, sources, ground.source_look.x, h, curl);
}

// 0 inside the clear box, 1 outside it.
fn outside_clear_box(xz: vec2<f32>) -> f32 {
    let d = abs(xz - ground.clear_box.xy) - ground.clear_box.zw;
    return smoothstep(-1.0, 1.0, max(d.x, d.y));
}

// Fog at `p`, `h` meters above the surface, where the field holds `site`
// (affinity, the settled share). Fog forms only where the field allows it and
// only in moist air; drifting banks break it up and fray its edges, and
// billows roughen the top. The low layer opens in small clear
// patches; the settled fog is thinner and its top rises and falls.
fn sample_fog(p: vec3<f32>, h: f32, site: vec2<f32>) -> FogSample {
    let affinity = site.x;
    let settled = site.y;
    let w = p.xz + ground.wind.xy;
    let banks = noise2(w / 90.0) * 0.65 + noise2(w / 31.0) * 0.35;
    let clearing = noise2(w / 30.0 + 23.5) * 0.7 + noise2(w / 11.0 + 5.1) * 0.3;
    let gap = smoothstep(0.58, 0.70, clearing) * (1.0 - settled);
    let place = smoothstep(0.15, 0.55, affinity + 0.25 * (banks - 0.5)) * (1.0 - gap);
    // Water gets the thickest layer.
    let moist = ground.weather.x + 0.2 * (affinity - 0.5);
    let coverage = place * smoothstep(0.12, 0.5, moist + 0.4 * (banks - 0.5));
    // Even saturated air leaves thinner and thicker banks.
    let swell = noise2(w / 150.0 + 41.7);
    let thickness = clamp(0.3 + 0.45 * (moist - 0.6) + 1.1 * (swell - 0.5), 0.0, 1.0);
    let churn = vec3(0.0, ground.wind.z, 0.0);
    let curl = noise3(vec3(w.x, p.y * 1.7, w.y) / 3.2 + churn);
    let billow = (curl - 0.5) * 0.8 + (noise3(vec3(w.x, p.y, w.y) / 9.0 - churn) - 0.5) * 0.9;
    let rise = smoothstep(0.25, 0.75, noise2(w / 210.0 + 7.3));
    var out: FogSample;
    out.top = mix(
        mix(ground.shape.x, ground.shape.y, thickness),
        mix(ground.settled.x, ground.settled.y, rise),
        settled,
    ) + billow;
    // The settled fog is densest on the ground and thins out toward its top.
    let thinning = mix(1.0, 1.5 * clamp(1.0 - h / max(out.top, 0.5), 0.0, 1.0), settled);
    let soft = mix(0.6, 2.0, settled);
    let profile = smoothstep(-1.6, -0.2, h) * (1.0 - smoothstep(out.top - soft, out.top + 0.15, h))
        * thinning;
    let puffs = 0.55 + 0.9 * curl;
    let dense = clamp(thickness * 0.75 + (banks - 0.5) * 0.8, 0.0, 1.0);
    let density = mix(
        mix(ground.shape.z, ground.shape.w, dense),
        mix(ground.settled.z, ground.settled.w, banks),
        settled,
    );
    out.extinction = coverage * profile * density * puffs * outside_clear_box(p.xz) * ground.weather.y;
    return dense_over_sources(p, h, curl, out);
}
