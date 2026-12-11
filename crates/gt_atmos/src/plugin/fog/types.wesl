// The pass's bindings: the per-camera uniform in group 1, the depth buffer, the fog field
// and the game's overlay. A fragment imports these by name; the pass binds them in this
// order (`layout_entries` in `plugin/fog.rs`), and the layout test holds the struct to the
// Rust `GroundFog`.

struct GroundFog {
    // Field origin (x, z) and inverse extent.
    field: vec4<f32>,
    // Fog tendency (0-1) and overview fade.
    weather: vec4<f32>,
    // Layer top range (m) and extinction range (1/m), thin to dense.
    shape: vec4<f32>,
    // Wind drift (x, z) and churn phase.
    wind: vec4<f32>,
    // Exposed sky light.
    ambient: vec4<f32>,
    // Fog-free box: center (x, z) and half extents.
    clear_box: vec4<f32>,
    // Cloud cover (0-1) and how dark rain clouds grow (0-1).
    clouds: vec4<f32>,
    // The settled fog: top range (m) and extinction range (1/m), thin to dense.
    settled: vec4<f32>,
    // Dense sources' top (m above the ground, 0 while none gives off) and their
    // extinction (1/m).
    source_look: vec4<f32>,
    // Dense sources the fog thickens over: each (x, z, radius, strength), none
    // where the strength is 0.
    sources: array<vec4<f32>, 4>,
    // The game's lanes: the library never reads them.
    extra: array<vec4<f32>, 4>,
}

@group(1) @binding(0) var<uniform> ground: GroundFog;
@if(MULTISAMPLED)
@group(1) @binding(1) var depth_texture: texture_depth_multisampled_2d;
@else
@group(1) @binding(1) var depth_texture: texture_depth_2d;
// r + g: surface height; b: fog affinity; a: the settled share.
@group(1) @binding(2) var field_texture: texture_2d<f32>;
@group(1) @binding(3) var field_sampler: sampler;
// The game's overlay: its own fragment reads it; the library and the default fragment do not.
@group(1) @binding(4) var overlay: texture_2d<f32>;
@group(1) @binding(5) var overlay_sampler: sampler;
