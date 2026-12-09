// What water does to a surface: porous ground darkens, smooth surfaces turn
// glossy, standing water fills the hollows and rain rings it. The weather's
// numbers come in as plain arguments (`wet`, `puddle`, `time`), so this
// module names no game. No derivative is taken here, so it may run in
// branches; `w` is the pixel's footprint in meters.
import gt_surface::plugin::filter::shows;
import gt_surface::plugin::noise::{fbm, hash2};

// A porous surface darkens as albedo^(1 + DARKENING * porosity * wet).
const DARKENING: f32 = 0.45;
// The roughness of a wet film on a surface with no pores, and the share of
// that film a fully porous one keeps (its water sinks in).
const FILM_ROUGHNESS: f32 = 0.1;
const POROUS_FILM: f32 = 0.45;
// Standing water: nearly a mirror, and a tint on what lies under it.
const PUDDLE_ROUGHNESS: f32 = 0.03;
const WATER_TINT: vec3<f32> = vec3<f32>(0.55, 0.62, 0.66);

struct Wetted {
    albedo: vec3<f32>,
    roughness: f32,
    normal: vec3<f32>,
}

// A surface of `porosity` (0 steel to 1 soil) as wet as `wet` (0 to 1), with
// `puddle` of it under standing water, which lies level whatever lies under it.
fn wet_surface(
    albedo: vec3<f32>, roughness: f32, normal: vec3<f32>, porosity: f32, wet: f32, puddle: f32,
) -> Wetted {
    let damp = saturate(wet);
    let standing = saturate(puddle);
    let film = damp * mix(1.0, POROUS_FILM, porosity);
    var wetted: Wetted;
    wetted.albedo = pow(max(albedo, vec3<f32>(0.0)), vec3<f32>(1.0 + DARKENING * porosity * damp))
        * mix(vec3<f32>(1.0), WATER_TINT, standing);
    wetted.roughness = mix(min(roughness, mix(roughness, FILM_ROUGHNESS, film)), PUDDLE_ROUGHNESS, standing);
    wetted.normal = normalize(mix(normal, vec3<f32>(0.0, 1.0, 0.0), standing));
    return wetted;
}

// How deep a hollow lies at a world point, for the ground rain collects in:
// from the broad low ground (a 7 m noise) and the 1-2 m dips in it. Positive
// is a hollow. The finer octaves would be sub-metre wrinkles, not puddles.
fn hollow_at(q: vec2<f32>, w: f32) -> f32 {
    let drained = 1.0 - smoothstep(-0.05, 0.2, fbm(q + 47.0, 7.0, 2, w).x);
    return -fbm(q + 91.0, 2.4, 2, w).x - 0.17 * drained;
}

// The hollow depth at which water of level `fill` (0 to 1) starts to stand:
// the fuller the hollows, the shallower the ground they take in.
fn puddle_edge(fill: f32) -> f32 {
    return mix(0.32, 0.14, saturate(fill));
}

// The share of a pixel under water, in a hollow `depth` deep (`hollow_at`).
fn puddle_cover(depth: f32, fill: f32) -> f32 {
    let edge = puddle_edge(fill);
    return smoothstep(edge, edge + 0.03, depth) * smoothstep(0.0, 0.1, fill);
}

// The wet rim round a puddle: the ground the water has just left or is about
// to cover, soaked a little beyond the puddle's edge.
fn puddle_rim(depth: f32, fill: f32) -> f32 {
    let edge = puddle_edge(fill);
    return smoothstep(edge - 0.09, edge, depth) * smoothstep(0.0, 0.1, fill);
}

// Raindrops ring the water: one drop per 0.25 m cell every second or so, each
// at its own place and moment, and its ring a short wave train spreading and
// fading. The rings reach the neighbouring cells, so they are summed over
// three by three.
const RIPPLE_CELL: f32 = 0.25;
const RIPPLE_LIFE: f32 = 1.2;
const RIPPLE_SPEED: f32 = 0.09;
const RIPPLE_WAVE: f32 = 0.025;
// The steepest a ring tilts the water.
const RIPPLE_SLOPE: f32 = 0.35;
const TAU: f32 = 6.2831855;

// The slope along x and z of the rings at a world point `p` at `time` seconds.
// They are animated, so they fade a full octave before static detail does.
fn ripples(p: vec2<f32>, time: f32, w: f32) -> vec2<f32> {
    let seen = shows(2.0 * RIPPLE_WAVE, 2.0 * w);
    if seen <= 0.0 {
        return vec2<f32>(0.0);
    }
    let home = floor(p / RIPPLE_CELL);
    var slope = vec2<f32>(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let cell = home + vec2<f32>(f32(i), f32(j));
            let place = hash2(cell);
            let timing = hash2(cell + 17.3);
            let period = RIPPLE_LIFE * (1.0 + 0.5 * timing.y);
            let age = fract(time / period + timing.x) * period;
            let away = p - (cell + 0.2 + 0.6 * place) * RIPPLE_CELL;
            let distance_to = max(length(away), 1.0e-4);
            // The ring's crest, in wavelengths from here, and its weight: a
            // window round the front that fades as the ring ages.
            let x = (distance_to - age * RIPPLE_SPEED) / RIPPLE_WAVE;
            let fade = 1.0 - age / period;
            let window = exp(-0.5 * x * x) * fade * fade;
            // d/dx of window * cos(2 pi x), per wavelength: up to about 2 pi,
            // so that dividing by it makes a ring's steepest slope 1.
            let rise = -window * (TAU * sin(TAU * x) + x * cos(TAU * x));
            slope += away / distance_to * rise / TAU;
        }
    }
    return slope * RIPPLE_SLOPE * seen;
}
