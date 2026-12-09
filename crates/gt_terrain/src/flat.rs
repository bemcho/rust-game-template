//! glam 0.33's operations written out in its order, so that code moved from `Vec2` and
//! `Vec3` gives the same `f32`s. `plugin/glam_order.rs` pins each against glam.

/// glam's `max` of two components: `if a > b`.
pub(crate) fn larger(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// `Vec2::abs().max_element()`: the larger of |x| and |z|.
pub(crate) fn chebyshev(at: [f32; 2]) -> f32 {
    larger(at[0].abs(), at[1].abs())
}

/// `Vec2::length`.
pub(crate) fn length2(v: [f32; 2]) -> f32 {
    ((v[0] * v[0]) + (v[1] * v[1])).sqrt()
}

/// `Vec3::normalize`: scaled by the reciprocal of the length.
///
/// Open ground's tile geometry builds the vertex normals with this.
// The tile geometry, with the fine-tile cache, is its only caller; the bit test here pins
// it now so that one test covers all of `flat.rs`.
#[allow(dead_code)]
pub(crate) fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let rcp = 1.0 / (((v[0] * v[0]) + (v[1] * v[1])) + (v[2] * v[2])).sqrt();
    [v[0] * rcp, v[1] * rcp, v[2] * rcp]
}

/// One component of `IVec2::clamp`: `max` then `min` (never panics, unlike `i32::clamp`).
pub(crate) fn clamp_index(v: i32, lo: i32, hi: i32) -> i32 {
    v.max(lo).min(hi)
}

/// The scalar lerp of the moved code: `a + (b - a) * t`.
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
