// The default fragment of the ground fog and cloud pass: a fullscreen raymarch from the
// camera to the depth buffer through the ground fog and the clouds aloft, drawn over the
// opaque scene and the sky. A game's own fragment imports the same library, adds its terms
// through the overlay and the `extra` lanes, and composites them as it likes.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import bevy_pbr::render::mesh_view_bindings::{view, globals};
import bevy_pbr::render::utils::interleaved_gradient_noise;
import bevy_pbr::render::view_transformations::{position_ndc_to_world, uv_to_ndc};
import gt_atmos::plugin::fog::clouds::march_clouds;
import gt_atmos::plugin::fog::layer::{FAR, march_ground_fog};
import gt_atmos::plugin::fog::types::depth_texture;

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let frag = in.position.xy;
    let depth = textureLoad(depth_texture, vec2<i32>(frag), 0);
    // The main pass's own viewport: an upscaler (DLSS) renders it smaller
    // than the view, and the fog with it.
    let ndc = uv_to_ndc((frag - view.main_pass_viewport.xy) / view.main_pass_viewport.zw);
    let camera = view.world_position;
    let ray = normalize(position_ndc_to_world(vec3(ndc, 1.0)) - camera);
    var end = FAR;
    if depth > 0.0 {
        let hit = position_ndc_to_world(vec3(ndc, depth));
        end = min(distance(hit, camera), FAR);
    }
    let jitter = interleaved_gradient_noise(frag, globals.frame_count);
    let fog = march_ground_fog(camera, ray, end, jitter);
    let clouds = march_clouds(camera, ray, end, jitter);
    // The clouds float above the ground fog: a ray heading down meets them first.
    var near = fog;
    var far = clouds;
    if ray.y < 0.0 {
        near = clouds;
        far = fog;
    }
    let scattered = near.rgb + near.a * far.rgb;
    return vec4(scattered, 1.0 - near.a * far.a);
}
