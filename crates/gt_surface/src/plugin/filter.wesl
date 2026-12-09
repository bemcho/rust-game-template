// Anti-aliasing where the detail is made: coverage over the pixel's footprint
// instead of hard edges, features that fade before they are finer than a pixel,
// and the highlight widened by what the fade takes away.
//
// `w` is the pixel's footprint in meters. `band`, `stripes` and `grating` take
// derivatives, so call them in uniform control flow; the rest may run in
// branches.

// Coverage of |d| < half, antialiased over the pixel's footprint.
fn band(d: f32, half: f32) -> f32 {
    let blur = max(fwidth(d), 1.0e-4);
    return 1.0 - smoothstep(half - blur, half + blur, abs(d));
}

// Alternating stripes, one per unit of t: 1 on one half, 0 on the other,
// fading to their average where they get finer than a pixel.
fn stripes(t: f32) -> f32 {
    let blur = max(fwidth(t), 1.0e-4);
    let wave = abs(fract(t) - 0.5) * 2.0;
    let sharp = smoothstep(0.5 - 2.0 * blur, 0.5 + 2.0 * blur, wave);
    return mix(sharp, 0.5, saturate(blur * 4.0 - 1.0));
}

// The bars of a square grating, likewise fading to their average.
fn grating(p: vec2<f32>, period: f32, half: f32) -> f32 {
    let d = abs(fract(p / period + 0.5) - 0.5) * period;
    let blur = max(fwidth(p), vec2<f32>(1.0e-4));
    let bars = vec2<f32>(1.0) - smoothstep(vec2<f32>(half) - blur, vec2<f32>(half) + blur, d);
    let open = 1.0 - 2.0 * half / period;
    return mix(max(bars.x, bars.y), 1.0 - open * open, saturate(max(blur.x, blur.y) / period * 2.0 - 1.0));
}

// How much of a feature `period` meters wide still shows to a pixel `w` wide.
// The unfiltered control keeps everything, for the shimmer measurement.
@if(SURFACE_UNFILTERED)
fn shows(period: f32, w: f32) -> f32 {
    return 1.0;
}
@else
fn shows(period: f32, w: f32) -> f32 {
    return 1.0 - smoothstep(0.25, 0.5, w / period);
}

// A pixel's share inside a shape, from its signed distance (negative inside).
fn inside(distance_to: f32, w: f32) -> f32 {
    return saturate(0.5 - distance_to / max(w, 1.0e-5));
}

// A pixel's share of a line `half` wide either side, `d` meters from its middle.
fn line_cover(d: f32, half: f32, w: f32) -> f32 {
    let blur = max(w, 1.0e-5);
    return saturate((half - abs(d)) / blur + 0.5) - saturate((-half - abs(d)) / blur + 0.5);
}

// A groove `half` wide either side and `depth` deep, `d` meters from its
// middle: x the height, y its slope along d. It widens and shallows with the
// pixel instead of getting finer than it.
fn groove(d: f32, half: f32, depth: f32, w: f32) -> vec2<f32> {
    let wide = max(half, w);
    let deep = depth * half / wide;
    let t = saturate(abs(d) / wide);
    return vec2<f32>(-deep * (1.0 - t * t * (3.0 - 2.0 * t)), deep * 6.0 * t * (1.0 - t) / wide * sign(d));
}

// A flat-topped bump at radius `r` (1 at its foot): x its height, y dh/dr.
fn dome(r: f32, height: f32) -> vec2<f32> {
    let t = saturate(2.0 * (1.0 - r));
    return vec2<f32>(height * t * t * (3.0 - 2.0 * t), -height * 12.0 * t * (1.0 - t));
}

// Toksvig: the normals' variance a faded feature or a mip loses widens the
// highlight. Roughness is perceptual in and out.
fn roughen(roughness: f32, variance: f32) -> f32 {
    return sqrt(clamp(roughness * roughness + variance, 0.0, 1.0));
}

// Geometric specular anti-aliasing (Tokuyoshi and Kaplanyan 2019): a normal
// that turns within a pixel widens the highlight. `dx` and `dy` are the final
// normal's screen derivatives; roughness is perceptual in and out.
fn specular_aa(roughness: f32, dx: vec3<f32>, dy: vec3<f32>) -> f32 {
    let variance = 0.15915494 * (dot(dx, dx) + dot(dy, dy));
    let alpha = roughness * roughness;
    return sqrt(sqrt(saturate(alpha * alpha + min(2.0 * variance, 0.18))));
}
