//! glam 0.33's 2D operations written out in its order, so that moved code gives the same
//! `f32`s as code written with `Vec2`. `plugin/glam_order.rs` pins each against glam.

pub(crate) fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] * b[0]) + (a[1] * b[1])
}

pub(crate) fn length(a: [f32; 2]) -> f32 {
    dot(a, a).sqrt()
}

/// `Vec2::distance`: the length of `a - b`.
pub(crate) fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    length(sub(a, b))
}

/// `Vec2::lerp`: `a * (1 - s) + b * s`.
pub(crate) fn lerp(a: [f32; 2], b: [f32; 2], s: f32) -> [f32; 2] {
    [a[0] * (1.0 - s) + b[0] * s, a[1] * (1.0 - s) + b[1] * s]
}

/// `Vec2::normalize_or_zero`: scaled by the reciprocal length when that is finite and
/// positive.
pub(crate) fn normalize_or_zero(v: [f32; 2]) -> [f32; 2] {
    let rcp = 1.0 / length(v);
    if rcp.is_finite() && rcp > 0.0 {
        [v[0] * rcp, v[1] * rcp]
    } else {
        [0.0, 0.0]
    }
}

/// glam's per-component `min` (not `f32::min`).
pub(crate) fn smaller(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

/// glam's per-component `max` (not `f32::max`).
pub(crate) fn larger(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}
