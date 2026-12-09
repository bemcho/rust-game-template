//! Mesh wrecking, part one: the pure bends that wreck a mesh.
//!
//! Everything here is plain math over vertex data in the mesh owner's local space (+Z front, +Y
//! up): no ECS, no assets mutated. The primitives (`squash`, `twist`, `sag`, `scorch`) move or
//! tint one point; a [`Deformation`] holds one with its final shape and runs it at a progress
//! from 0 (intact) to 1 (wrecked), so an animation is the same call with a growing progress.
//! `VertexData::deformed` applies one to a whole mesh and rewrites normals and tangents to
//! follow, and `deformed_mesh` does so on a clone, never on a shared asset.
//!
//! A bend is deterministic: the same numbers (seed included) bend the same way every time, so a
//! save needs only them, not vertices.

use std::f32::consts::TAU;

use bevy::math::{IVec3, Quat, Vec2, Vec3};

use crate::deform::{BLOTCH, HOOK_REACH, PANCAKE, SAG_REACH, SOOT, ease, lerp};
use crate::hash::{mix, unit};

/// Presses a point under a gravity plane: whatever lies above `plane_y` is
/// squeezed toward it where the point is inside the footprint, and eases back
/// to its full height over `HOOK_REACH` beyond the edge (the hook). Points at
/// or below the plane, and beyond the hook, are returned unchanged.
///
/// `edge` is the point's signed distance from the footprint's edge on the
/// ground plane: negative inside, positive outside. (A bool `inside` would not
/// do: the hook needs the distance.)
pub fn squash(p: Vec3, plane_y: f32, edge: impl Fn(Vec3) -> f32) -> Vec3 {
    let past_edge = edge(p) / HOOK_REACH;
    if p.y <= plane_y || past_edge >= 1.0 {
        return p;
    }
    // PANCAKE of the height above the plane inside, all of it past the hook.
    let keep = 1.0 - (1.0 - PANCAKE) * (1.0 - ease(past_edge));
    Vec3::new(p.x, plane_y + (p.y - plane_y) * keep, p.z)
}

/// Wrings a point about an axis: no turn at `axis_origin`, `turns` full turns
/// `len` along `axis_dir`, held at that angle beyond. Points on the axis stay.
pub fn twist(p: Vec3, axis_origin: Vec3, axis_dir: Vec3, turns: f32, len: f32) -> Vec3 {
    let Some(axis) = axis_dir.try_normalize() else {
        return p;
    };
    let offset = p - axis_origin;
    let angle = TAU * turns * (offset.dot(axis) / len).clamp(0.0, 1.0);
    // Also keeps NaN out when `len` is 0, and leaves unturned points bit for bit.
    if len <= 0.0 || angle == 0.0 {
        return p;
    }
    axis_origin + Quat::from_axis_angle(axis, angle) * offset
}

/// Sinks a point by `depth` where it lies near `center`, fading out over `SAG_REACH`:
/// the point drops fully and its surroundings list after it.
pub fn sag(p: Vec3, center: Vec3, depth: f32) -> Vec3 {
    let follows = 1.0 - ease(p.distance(center) / SAG_REACH);
    p - Vec3::Y * (depth * follows)
}

/// The vertex colour of scorched paint at `p`: white at `amount` 0, soot-dark
/// at 1, in blotches that depend only on `p` and `seed`. Multiplies the
/// material's own colour.
pub fn scorch(p: Vec3, amount: f32, seed: u64) -> [f32; 4] {
    let burn = (amount * (0.4 + 0.6 * blotch(p, seed))).clamp(0.0, 1.0);
    let shade = 1.0 - SOOT * burn;
    [shade, shade, shade, 1.0]
}

/// A circle on the ground plane, in the mesh owner's local x and z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footprint {
    pub center: Vec2,
    pub radius: f32,
}

impl Footprint {
    /// Distance of `p` past the edge on the ground plane; negative inside.
    pub fn edge_distance(&self, p: Vec3) -> f32 {
        Vec2::new(p.x, p.z).distance(self.center) - self.radius
    }
}

/// A box in the mesh owner's local space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}

/// One kind of damage, with its final shape. [`apply`](Self::apply) runs it at a progress from 0
/// to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deformation {
    /// A plane descends from `top` to `ground` and presses what is above it.
    Squash {
        footprint: Footprint,
        top: f32,
        ground: f32,
    },
    /// Wrung about an axis, held at `origin`, `len` long.
    Twist {
        origin: Vec3,
        axis: Vec3,
        len: f32,
        turns: f32,
    },
    /// A point sinks `depth` and the surface lists after it.
    Sag { center: Vec3, depth: f32 },
    /// Paint scorched to `amount` (0 to 1).
    Scorch { amount: f32, seed: u64 },
}

impl Deformation {
    /// Where `p` lies once this deformation has run to `progress` (0 to 1).
    pub fn apply(&self, p: Vec3, progress: f32) -> Vec3 {
        let progress = progress.clamp(0.0, 1.0);
        match *self {
            Self::Squash {
                footprint,
                top,
                ground,
            } => squash(p, lerp(top, ground, progress), |q| {
                footprint.edge_distance(q)
            }),
            Self::Twist {
                origin,
                axis,
                len,
                turns,
            } => twist(p, origin, axis, turns * progress, len),
            Self::Sag { center, depth } => sag(p, center, depth * progress),
            Self::Scorch { .. } => p,
        }
    }

    /// Wrings the box about its long axis, held at the end farther from `toward` (x, z), so the
    /// part nearest it turns most.
    pub fn wring(bounds: Bounds, toward: Vec2, turns: f32) -> Self {
        let center = bounds.center();
        let size = bounds.max - bounds.min;
        let along_x = size.x > size.z;
        let (lo, hi, at) = if along_x {
            (bounds.min.x, bounds.max.x, toward.x)
        } else {
            (bounds.min.z, bounds.max.z, toward.y)
        };
        let (held, direction) = if (at - lo).abs() > (at - hi).abs() {
            (lo, 1.0)
        } else {
            (hi, -1.0)
        };
        let (origin, axis) = if along_x {
            (Vec3::new(held, center.y, center.z), Vec3::X * direction)
        } else {
            (Vec3::new(center.x, center.y, held), Vec3::Z * direction)
        };
        Self::Twist {
            origin,
            axis,
            len: hi - lo,
            turns,
        }
    }
}

/// Smooth value noise in `[0, 1)`: hashed lattice values, blended.
fn blotch(p: Vec3, seed: u64) -> f32 {
    let scaled = p / BLOTCH;
    let cell = scaled.floor();
    let (ex, ey, ez) = {
        let t = scaled - cell;
        (ease(t.x), ease(t.y), ease(t.z))
    };
    let base = cell.as_ivec3();
    let corner = |dx: i32, dy: i32, dz: i32| lattice_value(seed, base + IVec3::new(dx, dy, dz));
    let along_x = |dy: i32, dz: i32| lerp(corner(0, dy, dz), corner(1, dy, dz), ex);
    let along_y = |dz: i32| lerp(along_x(0, dz), along_x(1, dz), ey);
    lerp(along_y(0), along_y(1), ez)
}

/// A fixed value in `[0, 1)` for one lattice cell and seed.
fn lattice_value(seed: u64, cell: IVec3) -> f32 {
    let hashed = [cell.x, cell.y, cell.z]
        .into_iter()
        .fold(mix(seed), |h, c| mix(h ^ u64::from(c as u32)));
    unit(hashed)
}

#[cfg(test)]
mod tests {
    use crate::plugin::samples::{bounds, deformations};

    use super::*;

    fn assert_near(a: Vec3, b: Vec3, tolerance: f32) {
        assert!(a.distance(b) <= tolerance, "{a} is not near {b}");
    }

    fn bits(v: Vec3) -> [u32; 3] {
        v.to_array().map(f32::to_bits)
    }

    // --- squash ---

    #[test]
    fn squash_presses_a_point_inside_the_footprint_to_a_pancake() {
        let pressed = squash(Vec3::new(-1.0, 1.8, 0.5), 0.0, |p| p.x);
        assert_near(pressed, Vec3::new(-1.0, 1.8 * PANCAKE, 0.5), 1e-6);
    }

    #[test]
    fn squash_leaves_points_below_the_plane_and_beyond_the_hook_alone() {
        let below = Vec3::new(-1.0, 0.2, 0.0);
        assert_eq!(squash(below, 0.5, |p| p.x), below);
        let beyond = Vec3::new(HOOK_REACH + 0.5, 1.8, 0.0);
        assert_eq!(squash(beyond, 0.0, |p| p.x), beyond);
    }

    #[test]
    fn squash_droops_toward_the_edge_without_a_step() {
        let high = |x: f32| squash(Vec3::new(x, 1.8, 0.0), 0.0, |p| p.x).y;
        assert!((high(0.0) - high(-1.0)).abs() < 1e-6, "no step at the edge");
        let mut last = high(0.0);
        for step in 1..=20 {
            let y = high(HOOK_REACH * step as f32 / 20.0);
            assert!(y >= last, "the hook rises away from the edge");
            assert!((0.0..=1.8).contains(&y));
            last = y;
        }
        assert_eq!(last, 1.8, "whole again at the end of the hook");
    }

    #[test]
    fn squash_only_moves_points_straight_down() {
        let p = Vec3::new(0.3, 1.5, -0.7);
        let pressed = squash(p, 0.2, |q| q.x - 5.0);
        assert_eq!((pressed.x, pressed.z), (p.x, p.z));
        assert!(pressed.y < p.y && pressed.y >= 0.2);
    }

    // --- twist ---

    #[test]
    fn twist_is_zero_at_the_origin_and_full_at_len() {
        let (origin, len) = (Vec3::ZERO, 5.0);
        let at_origin = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(twist(at_origin, origin, Vec3::Z, 0.25, len), at_origin);
        // a quarter turn takes +X to +Y
        let at_len = twist(Vec3::new(1.0, 0.0, len), origin, Vec3::Z, 0.25, len);
        assert_near(at_len, Vec3::new(0.0, 1.0, len), 1e-5);
        let halfway = twist(Vec3::new(1.0, 0.0, 2.5), origin, Vec3::Z, 0.25, len);
        let eighth = std::f32::consts::FRAC_PI_4;
        assert_near(halfway, Vec3::new(eighth.cos(), eighth.sin(), 2.5), 1e-5);
    }

    #[test]
    fn twist_holds_its_angle_beyond_the_ends() {
        let before = Vec3::new(1.0, 0.0, -3.0);
        assert_eq!(twist(before, Vec3::ZERO, Vec3::Z, 0.25, 5.0), before);
        let past = twist(Vec3::new(1.0, 0.0, 7.5), Vec3::ZERO, Vec3::Z, 0.25, 5.0);
        assert_near(past, Vec3::new(0.0, 1.0, 7.5), 1e-5);
    }

    #[test]
    fn twist_keeps_the_axis_and_every_radius() {
        let (origin, axis) = (Vec3::new(0.0, 0.9, -2.5), Vec3::Z);
        let on_axis = Vec3::new(0.0, 0.9, 1.0);
        assert_near(twist(on_axis, origin, axis, 1.3, 5.0), on_axis, 1e-6);
        for along in [-1.0_f32, 0.5, 2.0, 4.9, 6.0] {
            let p = Vec3::new(0.8, 1.5, -2.5 + along);
            let wrung = twist(p, origin, axis, 1.3, 5.0);
            let radius = |q: Vec3| Vec2::new(q.x, q.y - 0.9).length();
            assert!((radius(wrung) - radius(p)).abs() < 1e-5);
            assert!((wrung.z - p.z).abs() < 1e-6);
        }
    }

    #[test]
    fn the_far_end_of_a_wrung_box_has_turned_the_whole_twist() {
        for turns in [1.0, 1.25, 1.5] {
            let wring = Deformation::Twist {
                origin: Vec3::new(0.0, 0.9, -2.5),
                axis: Vec3::Z,
                len: 5.0,
                turns,
            };
            let end = Vec3::new(1.0, 0.9, 2.5);
            let turned = Quat::from_axis_angle(Vec3::Z, turns * TAU) * Vec3::X;
            assert_near(
                wring.apply(end, 1.0),
                Vec3::new(turned.x, 0.9 + turned.y, 2.5),
                1e-5,
            );
            assert_near(wring.apply(end, 0.0), end, 1e-6);
        }
    }

    #[test]
    fn a_twist_without_an_axis_or_a_length_returns_the_point() {
        let (p, origin) = (Vec3::new(0.7, 1.1, 2.0), Vec3::new(0.0, 0.5, -1.0));
        assert_eq!(bits(twist(p, origin, Vec3::ZERO, 1.0, 5.0)), bits(p));
        assert_eq!(bits(twist(p, origin, Vec3::Z, 1.0, 0.0)), bits(p));
    }

    // --- wring ---

    #[test]
    fn wring_holds_the_end_farther_from_the_point() {
        let anchor = |toward: Vec2, bounds: Bounds| match Deformation::wring(bounds, toward, 1.25) {
            Deformation::Twist {
                origin,
                axis,
                len,
                turns,
            } => {
                assert_eq!(turns, 1.25, "the turns are passed through");
                (origin, axis, len)
            }
            other => panic!("expected a twist, got {other:?}"),
        };
        let (origin, axis, len) = anchor(Vec2::new(0.0, 2.0), bounds());
        assert_eq!(
            (origin, axis, len),
            (Vec3::new(0.0, 0.9, -2.5), Vec3::Z, 5.0)
        );
        let (origin, axis, _) = anchor(Vec2::new(0.0, -2.0), bounds());
        assert_eq!((origin, axis), (Vec3::new(0.0, 0.9, 2.5), Vec3::NEG_Z));
        let wide = Bounds {
            min: Vec3::new(-3.0, 0.0, -1.0),
            max: Vec3::new(3.0, 1.0, 1.0),
        };
        let (origin, axis, len) = anchor(Vec2::new(2.0, 0.0), wide);
        assert_eq!(
            (origin, axis, len),
            (Vec3::new(-3.0, 0.5, 0.0), Vec3::X, 6.0)
        );
    }

    // --- apply ---

    #[test]
    fn apply_clamps_its_progress() {
        let points = [
            Vec3::new(0.3, 1.5, -0.7),
            Vec3::new(-0.9, 0.4, 2.2),
            Vec3::new(1.0, 1.8, 2.5),
            Vec3::new(0.9, 0.35, 1.6),
        ];
        for deformation in deformations() {
            for p in points {
                assert_eq!(
                    bits(deformation.apply(p, 1.5)),
                    bits(deformation.apply(p, 1.0)),
                    "{deformation:?} past 1"
                );
                assert_eq!(
                    bits(deformation.apply(p, -1.0)),
                    bits(deformation.apply(p, 0.0)),
                    "{deformation:?} below 0"
                );
            }
        }
    }

    // --- sag ---

    #[test]
    fn sag_drops_the_center_fully_and_fades_with_distance() {
        let center = Vec3::new(0.9, 0.35, 1.6);
        assert_near(sag(center, center, 0.5), center - Vec3::Y * 0.5, 1e-6);
        let far = center + Vec3::new(0.0, 0.0, SAG_REACH);
        assert_eq!(sag(far, center, 0.5), far);
        let mut last = 0.5;
        for step in 1..=10 {
            let p = center + Vec3::new(0.0, 0.0, SAG_REACH * step as f32 / 10.0);
            let dropped = p.y - sag(p, center, 0.5).y;
            assert!(
                dropped <= last,
                "the surface follows the center less far out"
            );
            last = dropped;
        }
        assert_eq!(sag(center, center, 0.0), center);
    }

    // --- scorch ---

    #[test]
    fn scorch_darkens_with_amount_in_blotches() {
        assert_eq!(scorch(Vec3::new(1.0, 2.0, 3.0), 0.0, 5), [1.0; 4]);
        let mut shades = Vec::new();
        for i in 0..40 {
            let p = Vec3::new(i as f32 * 0.37, 0.5, i as f32 * -0.21);
            let (light, dark) = (scorch(p, 0.4, 5), scorch(p, 1.0, 5));
            assert!(dark[0] <= light[0] && light[0] <= 1.0 && dark[0] >= 0.0);
            assert_eq!(dark[3], 1.0, "scorch never makes paint see-through");
            assert_eq!(scorch(p, 1.0, 5), dark, "deterministic");
            shades.push(dark[0]);
        }
        let (least, most) = shades
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &s| (lo.min(s), hi.max(s)));
        assert!(most - least > 0.1, "blotchy, not one flat tone");
        let other = (0..40)
            .filter(|&i| {
                let p = Vec3::new(i as f32 * 0.37, 0.5, i as f32 * -0.21);
                scorch(p, 1.0, 5) != scorch(p, 1.0, 6)
            })
            .count();
        assert!(other > 20, "the seed moves the blotches");
    }
}
