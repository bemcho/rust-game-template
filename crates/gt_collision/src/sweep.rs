//! A standing capsule and a camera ball against a static, two-sided triangle mesh.

use std::fmt;

use parry3d::math::{Pose, Vec2, Vec3};
use parry3d::query::{self, Ray, RayCast, ShapeCastHit, ShapeCastOptions};
use parry3d::shape::{Ball, Capsule, Shape, TriMesh};

/// Leave half a millimetre at a wall so a cast along it can start clear.
const GAP: f32 = 0.0005;

/// Triangles in world metres, indexed once for all the queries.
#[derive(Debug)]
pub struct SolidMesh {
    mesh: TriMesh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolidMeshError {
    Empty,
    NotFinite { triangle: usize },
}

impl fmt::Display for SolidMeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a solid mesh needs at least one triangle"),
            Self::NotFinite { triangle } => {
                write!(f, "triangle {triangle} has a non-finite vertex")
            }
        }
    }
}

impl std::error::Error for SolidMeshError {}

/// An upright capsule. The height includes both round ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodySize {
    pub radius_m: f32,
    pub height_m: f32,
}

impl BodySize {
    fn capsule(self) -> Capsule {
        Capsule::new(
            Vec3::Y * self.radius_m,
            Vec3::Y * (self.height_m - self.radius_m),
            self.radius_m,
        )
    }
}

/// How far to step up or down, and the greatest slope from horizontal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepLimits {
    pub up_m: f32,
    pub down_m: f32,
    pub steepest_rad: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stepped {
    pub feet: Vec3,
    pub ground_normal: Vec3,
    /// A wall took away some of the motion or a piece had no walkable landing.
    pub blocked: bool,
}

impl SolidMesh {
    pub fn new(triangles: &[[Vec3; 3]]) -> Result<Self, SolidMeshError> {
        let mut indices = Vec::with_capacity(triangles.len());
        for (triangle, vertices) in triangles.iter().enumerate() {
            if vertices.iter().any(|v| !v.is_finite()) {
                return Err(SolidMeshError::NotFinite { triangle });
            }
            let i = (3 * triangle) as u32;
            indices.push([i, i + 1, i + 2]);
        }
        let mesh = TriMesh::new(triangles.as_flattened().to_vec(), indices)
            .map_err(|_| SolidMeshError::Empty)?;
        Ok(Self { mesh })
    }

    /// The highest floor under `at` from `up_m` above to `down_m` below, with its upward normal.
    pub fn floor(&self, at: Vec3, up_m: f32, down_m: f32) -> Option<(f32, Vec3)> {
        // Parry excludes the far end of a ray. Start just above the near end too,
        // so a triangle facing down is hit from above even at the upper limit.
        const EPS: f32 = 1e-5;
        let ray = Ray::new(at + Vec3::Y * (up_m + EPS), Vec3::NEG_Y);
        let hit =
            self.mesh
                .cast_local_ray_and_get_normal(&ray, up_m + down_m + 2.0 * EPS, false)?;
        Some((ray.origin.y - hit.time_of_impact, hit.normal))
    }

    /// How far a ball goes from `from` toward `to` before it touches, as a share of the way.
    pub fn ball_way(&self, from: Vec3, to: Vec3, radius_m: f32) -> f32 {
        self.cast(&Ball::new(radius_m), from, to - from, true)
            .map_or(1.0, |hit| hit.time_of_impact)
    }

    /// Whether the body fits here. Touching the floor is fine.
    pub fn is_clear(&self, feet: Vec3, body: BodySize) -> bool {
        let mut capsule = body.capsule();
        capsule.radius -= GAP;
        let pose = Pose::from_translation(feet);
        !query::intersection_test(&Pose::IDENTITY, &self.mesh, &pose, &capsule)
            .expect("Parry supports capsule against TriMesh")
            .intersecting
    }

    fn cast(
        &self,
        shape: &dyn Shape,
        from: Vec3,
        delta: Vec3,
        stop_at_penetration: bool,
    ) -> Option<ShapeCastHit> {
        query::cast_shapes(
            &Pose::IDENTITY,
            Vec3::ZERO,
            &self.mesh,
            &Pose::from_translation(from),
            delta,
            shape,
            ShapeCastOptions {
                max_time_of_impact: 1.0,
                stop_at_penetration,
                ..Default::default()
            },
        )
        .expect("Parry supports balls and capsules against TriMesh")
    }

    /// Moves a standing body level by `along` on (x, z) and sets its feet on the floor it reaches.
    pub fn step(&self, feet: Vec3, along: Vec2, body: BodySize, limits: StepLimits) -> Stepped {
        let mut result = Stepped {
            feet,
            ground_normal: Vec3::Y,
            blocked: false,
        };
        let pieces = (along.length() / (body.radius_m * 0.5)).ceil();
        if !pieces.is_finite() || body.radius_m <= 0.0 {
            result.blocked = true;
            return result;
        }
        let pieces = (pieces as u32).max(1);
        let motion = Vec3::new(along.x, 0.0, along.y) / pieces as f32;
        let capsule = body.capsule();
        let min_y = limits.steepest_rad.cos();
        for _ in 0..pieces {
            let raised = self.raise(result.feet, &capsule, limits.up_m);
            let (across, blocked) = self.slide(raised, motion, &capsule);
            let Some((next, normal)) = self.land(across, result.feet.y, &capsule, limits, min_y)
            else {
                result.blocked = true;
                break;
            };
            result.blocked |= blocked;
            if blocked && next == result.feet {
                break;
            }
            result.feet = next;
            result.ground_normal = normal;
        }
        result
    }

    fn raise(&self, feet: Vec3, capsule: &Capsule, up: f32) -> Vec3 {
        // Only the top cap enters new space on the way up.
        let head = feet + capsule.segment.b;
        let hit = self.cast(&Ball::new(capsule.radius), head, Vec3::Y * up, false);
        let rise = hit.map_or(up, |hit| (up * hit.time_of_impact - GAP).max(0.0));
        feet + Vec3::Y * rise
    }

    fn slide(&self, mut at: Vec3, mut motion: Vec3, capsule: &Capsule) -> (Vec3, bool) {
        let mut blocked = false;
        for _ in 0..4 {
            let Some(hit) = self.cast(capsule, at, motion, false) else {
                return (at + motion, blocked);
            };
            blocked = true;
            let fraction = (hit.time_of_impact - GAP / motion.length()).max(0.0);
            at += motion * fraction;
            let wall = Vec3::new(hit.normal1.x, 0.0, hit.normal1.z);
            let Some(normal) = wall.try_normalize() else {
                break;
            };
            motion *= 1.0 - fraction;
            motion -= normal * motion.dot(normal);
            if motion.length_squared() < GAP * GAP {
                break;
            }
        }
        (at, blocked)
    }

    fn land(
        &self,
        mut at: Vec3,
        start_y: f32,
        capsule: &Capsule,
        limits: StepLimits,
        min_y: f32,
    ) -> Option<(Vec3, Vec3)> {
        // The rim of the capsule can still touch a ledge when its centre is over empty air.
        let (floor, normal) = self.floor(at, 0.0, at.y - start_y + limits.down_m)?;
        if normal.y < min_y {
            return None;
        }
        let down = Vec3::Y * (floor - at.y);
        if let Some(hit) = self.cast(capsule, at, down, false) {
            // A rounded toe must not ratchet up the edge of a step higher than the limit.
            if hit.witness1.y > start_y + limits.up_m + GAP {
                return None;
            }
            at += down * hit.time_of_impact;
        } else {
            at.y = floor;
        }
        Some((at, normal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_4;

    const BODY: BodySize = BodySize {
        radius_m: 0.3,
        height_m: 1.74,
    };
    const LIMITS: StepLimits = StepLimits {
        up_m: 0.35,
        down_m: 0.40,
        steepest_rad: FRAC_PI_4,
    };

    fn quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> [[Vec3; 3]; 2] {
        [[a, b, c], [a, c, d]]
    }

    // Extrude an (x, y) profile from z = -5 to z = 5.
    fn strip(x: f32, y: f32, end_x: f32, end_y: f32) -> [[Vec3; 3]; 2] {
        quad(
            Vec3::new(x, y, -5.0),
            Vec3::new(end_x, end_y, -5.0),
            Vec3::new(end_x, end_y, 5.0),
            Vec3::new(x, y, 5.0),
        )
    }

    fn level() -> [[Vec3; 3]; 2] {
        strip(-5.0, 0.0, 5.0, 0.0)
    }

    fn wall() -> SolidMesh {
        SolidMesh::new(&[level(), strip(1.0, 0.0, 1.0, 3.0)].concat()).unwrap()
    }

    fn stair(height: f32) -> SolidMesh {
        SolidMesh::new(
            &[
                strip(-5.0, 0.0, 1.0, 0.0),
                strip(1.0, 0.0, 1.0, height),
                strip(1.0, height, 5.0, height),
            ]
            .concat(),
        )
        .unwrap()
    }

    #[test]
    fn refuses_empty_and_non_finite_triangles() {
        assert_eq!(SolidMesh::new(&[]).unwrap_err(), SolidMeshError::Empty);
        for bad in [f32::NAN, f32::INFINITY] {
            let mut triangles = level();
            triangles[1][2].z = bad;
            assert_eq!(
                SolidMesh::new(&triangles).unwrap_err(),
                SolidMeshError::NotFinite { triangle: 1 }
            );
        }
    }

    #[test]
    fn a_level_floor_is_walked_in_full() {
        let mesh = SolidMesh::new(&level()).unwrap();
        let moved = mesh.step(Vec3::ZERO, Vec2::X * 0.07, BODY, LIMITS);
        assert!(moved.feet.distance(Vec3::X * 0.07) < 0.001, "{moved:?}");
        assert_eq!(moved.ground_normal, Vec3::Y);
        assert!(!moved.blocked);
    }

    #[test]
    fn a_wall_stops_the_body_at_its_radius_even_in_one_long_step() {
        let moved = wall().step(Vec3::ZERO, Vec2::X * 5.0, BODY, LIMITS);
        assert!((moved.feet.x - 0.70).abs() < 0.01, "{moved:?}");
        assert!(moved.blocked);
    }

    #[test]
    fn a_slanting_way_slides_along_the_wall() {
        let moved = wall().step(Vec3::ZERO, Vec2::ONE, BODY, LIMITS);
        assert!((0.69..=0.71).contains(&moved.feet.x), "{moved:?}");
        assert!(moved.feet.z >= 0.95, "{moved:?}");
    }

    #[test]
    fn steps_of_18_and_32_cm_are_climbed_and_descended() {
        for height in [0.18, 0.32] {
            let mesh = stair(height);
            let up = mesh.step(Vec3::ZERO, Vec2::X * 2.0, BODY, LIMITS);
            assert!(
                up.feet.distance(Vec3::new(2.0, height, 0.0)) < 0.001,
                "{up:?}"
            );
            assert!(!up.blocked);
            let down = mesh.step(up.feet, -Vec2::X * 2.0, BODY, LIMITS);
            assert!(down.feet.length() < 0.001, "{down:?}");
            assert!(!down.blocked);
        }
    }

    #[test]
    fn a_step_of_40_cm_is_a_wall() {
        let moved = stair(0.40).step(Vec3::ZERO, Vec2::X * 2.0, BODY, LIMITS);
        assert!(moved.blocked && moved.feet.x < 1.0, "{moved:?}");
        assert!(moved.feet.y.abs() < 0.001);
    }

    #[test]
    fn an_edge_without_floor_is_not_left() {
        let mesh = SolidMesh::new(&level()).unwrap();
        let moved = mesh.step(Vec3::ZERO, Vec2::X * 7.0, BODY, LIMITS);
        assert!((4.85..=5.0).contains(&moved.feet.x), "{moved:?}");
        assert!(moved.blocked);
    }

    #[test]
    fn under_a_low_arch_the_body_stops() {
        let mesh = SolidMesh::new(&[level(), strip(1.0, 1.6, 4.0, 1.6)].concat()).unwrap();
        let moved = mesh.step(Vec3::ZERO, Vec2::X * 2.0, BODY, LIMITS);
        assert!(moved.blocked && moved.feet.x < 1.0, "{moved:?}");
        assert!(mesh.is_clear(moved.feet, BODY));
        assert!(!mesh.is_clear(Vec3::X * 2.0, BODY));
    }

    #[test]
    fn a_floor_above_is_not_taken() {
        let mesh = SolidMesh::new(&[level(), strip(-5.0, 3.0, 5.0, 3.0)].concat()).unwrap();
        let moved = mesh.step(Vec3::ZERO, Vec2::X, BODY, LIMITS);
        assert!(moved.feet.distance(Vec3::X) < 0.001, "{moved:?}");
        assert!(!moved.blocked);
    }

    #[test]
    fn floor_respects_both_limits_and_either_winding() {
        for triangles in [level(), strip(5.0, 0.0, -5.0, 0.0)] {
            let mesh = SolidMesh::new(&triangles).unwrap();
            for y in [-0.25, 0.0, 0.25] {
                let (height, normal) = mesh.floor(Vec3::Y * y, 0.25, 0.25).unwrap();
                assert!(height.abs() < 0.001);
                assert_eq!(normal, Vec3::Y);
            }
            assert!(mesh.floor(Vec3::Y * 0.26, 0.25, 0.25).is_none());
            assert!(mesh.floor(Vec3::Y * -0.26, 0.25, 0.25).is_none());
        }
    }

    #[test]
    fn a_drop_beyond_the_limit_is_refused() {
        let moved = stair(0.41).step(Vec3::new(2.0, 0.41, 0.0), -Vec2::X * 2.0, BODY, LIMITS);
        assert!(moved.blocked && moved.feet.x >= 1.0, "{moved:?}");
        assert!((moved.feet.y - 0.41).abs() < 0.001);
    }

    #[test]
    fn the_slope_limit_uses_the_ground_normal() {
        for (rise, passable) in [(0.5, true), (1.5, false)] {
            let ramp = strip(1.0, 0.0, 3.0, 2.0 * rise);
            let mesh = SolidMesh::new(&[strip(-5.0, 0.0, 1.0, 0.0), ramp].concat()).unwrap();
            let moved = mesh.step(Vec3::ZERO, Vec2::X * 2.0, BODY, LIMITS);
            if passable {
                assert!(
                    !moved.blocked && (moved.feet.x - 2.0).abs() < 0.001,
                    "{moved:?}"
                );
                let normal = Vec3::new(-0.5, 1.0, 0.0).normalize();
                assert!(moved.ground_normal.distance(normal) < 0.001);
            } else {
                assert!(moved.blocked && moved.feet.x <= 1.0, "{moved:?}");
            }
        }
    }

    #[test]
    fn ball_way_stops_before_a_wall_seen_from_behind_too() {
        let mesh = wall();
        let a = Vec3::Y;
        let b = Vec3::new(2.0, 1.0, 0.0);
        for (from, to) in [(a, b), (b, a)] {
            let fraction = mesh.ball_way(from, to, 0.1);
            assert!((fraction - 0.45).abs() < 0.001, "{fraction}");
        }
        assert_eq!(mesh.ball_way(a, a + Vec3::Z, 0.1), 1.0);
    }

    #[test]
    #[ignore = "times step and ball_way over a million triangles"]
    fn timings_on_a_bumpy_floor() {
        use std::{hint::black_box, time::Instant};

        fn point(i: usize, j: usize) -> Vec3 {
            let (x, z) = (i as f32 * 0.2, j as f32 * 0.2);
            Vec3::new(x, 0.05 * (2.0 * x).sin() * (3.0 * z).cos(), z)
        }

        let mut triangles = Vec::with_capacity(1_000_000);
        for j in 0..500 {
            for i in 0..1000 {
                triangles.extend(quad(
                    point(i, j),
                    point(i + 1, j),
                    point(i + 1, j + 1),
                    point(i, j + 1),
                ));
            }
        }
        let mesh = SolidMesh::new(&triangles).unwrap();
        drop(triangles);
        let mut path = Vec::with_capacity(20_000);
        let start = Instant::now();
        for row in 1..=10 {
            let mut feet = point(50, row * 45) + Vec3::Z * 0.07;
            for _ in 0..2000 {
                let moved = mesh.step(feet, Vec2::X * 0.07, BODY, LIMITS);
                assert!(!moved.blocked, "{moved:?}");
                feet = moved.feet;
                path.push(feet);
            }
            assert!((feet.x - 150.0).abs() < 0.01, "{feet:?}");
        }
        let step_us = start.elapsed().as_secs_f64() * 1e6 / path.len() as f64;
        let start = Instant::now();
        for &feet in &path {
            let eye = feet + Vec3::Y * 1.6;
            black_box(mesh.ball_way(eye, eye + Vec3::new(-3.0, -2.0, 0.0), 0.1));
        }
        let ball_us = start.elapsed().as_secs_f64() * 1e6 / path.len() as f64;
        println!(
            "1,000,000 triangles, 20,000 calls each: {step_us:.2} µs/step, {ball_us:.2} µs/ball_way"
        );
    }
}
