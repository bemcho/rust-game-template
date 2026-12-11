// The plants' wind bend: each vertex moves by its height above the plant's root (the
// instance origin), so roots stay put and tips move most. The wind `vec4` is
// `x, y`: the downwind bend in metres at a 1 m tip, `z`: seconds of wind, `w`: the
// gust (0-1): the crate's wind buffer holds the wind now and a frame ago.
//
// `fold` is how the ground pushes the stems aside, in metres (x, z) with the stems'
// shortening in y: the game's own, zero for none.

import bevy_pbr::render::mesh_functions;

fn bent(world_from_local: mat4x4<f32>, local: vec3<f32>, w: vec4<f32>, fold: vec3<f32>) -> vec4<f32> {
    var world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(local, 1.0),
    );
    let flex = max(world_position.y - world_from_local[3].y, 0.0);
    let phase = dot(world_from_local[3].xz, vec2<f32>(0.37, 0.23));
    let flutter = 0.65 + (0.25 + 0.15 * w.w) * sin(w.z * 2.1 + phase)
        + 0.1 * sin(w.z * 5.3 + phase * 1.9);
    // Tall stalks bend from the root, but not further than a 1 m blade per meter.
    let push = w.xy * flutter * flex * min(flex, 1.0) * (1.0 + fold.y);
    world_position.x += push.x;
    world_position.z += push.y;
    // Keep stalks about their length as they bend over.
    world_position.y -= 0.5 * dot(push, push) / max(flex, 0.05);
    return world_position + vec4<f32>(fold * flex, 0.0);
}
