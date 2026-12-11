// A shader that exists only for the offline test: a vertex entry that calls the plants' wind
// bend, which a compile of the library alone would leave out.

import gt_atmos::plugin::fog::bend::bent;

@vertex
fn vertex(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    let world_from_local = mat4x4<f32>(
        vec4<f32>(1.0, 0.0, 0.0, 0.0),
        vec4<f32>(0.0, 1.0, 0.0, 0.0),
        vec4<f32>(0.0, 0.0, 1.0, 0.0),
        vec4<f32>(2.0, 0.0, 3.0, 1.0),
    );
    return bent(world_from_local, position, vec4<f32>(0.1, 0.2, 3.0, 0.5), vec3<f32>(0.0, 0.0, 0.0));
}
