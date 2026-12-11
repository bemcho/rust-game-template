// The ground fog's march: from the camera to `end`, jumping toward the layer above the field's
// surface and stepping by the fog's mean free path inside it.

import gt_atmos::plugin::fog::light::{Direct, direct_light, light_fog};
import gt_atmos::plugin::fog::sample::sample_fog;
import gt_atmos::plugin::fog::types::{field_sampler, field_texture, ground};

const MAX_STEPS: u32 = 96u;
const FAR: f32 = 6000.0;
// Steepest terrain rise assumed when jumping toward the layer.
const SLOPE: f32 = 0.9;

// Distance along the ray over which one direct-light evaluation is reused, in
// the low layer's dense fog and in the settled fog's thin one.
const LIGHT_REUSE: vec2<f32> = vec2(3.0, 10.0);

// Ground fog light and transmittance along the ray, up to `end`.
fn march_ground_fog(camera: vec3<f32>, ray: vec3<f32>, end: f32, jitter: f32) -> vec4<f32> {
    var transmittance = 1.0;
    var scattered = vec3(0.0);
    // No fog tendency leaves nothing to march, unless dense sources give off.
    let sources_on = ground.source_look.x > 0.0;
    if ground.weather.y <= 0.0 || (ground.weather.x <= 0.0 && !sources_on) {
        return vec4(scattered, transmittance);
    }
    // Most clearance the ray can lose per meter over rising ground.
    let descent = SLOPE * length(ray.xz) - ray.y;
    var t = 0.0;
    var entered = false;
    var direct: Direct;
    var lit_at = -1.0e9;
    for (var i = 0u; i < MAX_STEPS; i += 1u) {
        if t >= end || transmittance < 0.01 {
            break;
        }
        let p = camera + ray * t;
        let uv = (p.xz - ground.field.xy) * ground.field.z;
        if any(uv < vec2(0.0)) || any(uv > vec2(1.0)) {
            break;
        }
        let cell = textureSampleLevel(field_texture, field_sampler, uv, 0.0);
        let h = p.y - (cell.r + cell.g);
        let ceiling = max(mix(ground.shape.y, ground.settled.y, cell.a), ground.source_look.x * 1.3) + 0.6;
        if h > ceiling {
            if descent <= 0.0 {
                break;
            }
            t += max((h - ceiling) / descent, 0.5);
            continue;
        }
        let fog = sample_fog(p, h, cell.ba);
        let above = h - fog.top;
        var step = clamp(0.9 / max(fog.extinction, 0.06), 0.3, 6.0);
        if above > 0.15 {
            // Clear air over the fog: drop to just above its top.
            if ray.y < -0.02 {
                step = clamp((above - 0.1) / -ray.y, 0.3, 6.0);
            }
        } else if above > -0.8 {
            // Cross the fog's soft top in short steps so it does not band;
            // the settled fog's thin one takes longer ones.
            step = min(step, max(mix(0.2, 1.0, cell.a) / max(abs(ray.y), 0.04), 0.3));
        }
        if !entered && above <= 0.15 {
            // Stagger the first sample in the fog per pixel so its top does not band.
            step *= jitter;
            entered = true;
        }
        let span = min(step, end - t);
        if fog.extinction > 1.0e-4 {
            if t - lit_at > mix(LIGHT_REUSE.x, LIGHT_REUSE.y, cell.a) {
                direct = direct_light(p, h, cell.ba, ray);
                lit_at = t;
            }
            let kept = exp(-fog.extinction * span);
            scattered += transmittance * (1.0 - kept) * light_fog(h, fog, direct);
            transmittance *= kept;
        }
        t += span;
    }
    return vec4(scattered, transmittance);
}
