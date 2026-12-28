//! Whether a standing capsule has room in a mesh, measured in f64. Parry's own test takes a body beside
//! a wall that stands aslant for one in the wall up to 2.5 mm off it, the more often the larger the
//! triangles are.

use bevy::math::DVec3;
use parry3d::math::Vec3;
use parry3d::shape::{Shape, Triangle};

use super::{BodySize, SolidMesh, TOUCH_M};

impl SolidMesh {
    /// Whether no triangle reaches farther into the body than `TOUCH_M`.
    pub(super) fn has_room(&self, feet: Vec3, body: BodySize) -> bool {
        let capsule = body.capsule();
        let nearest = f64::from(capsule.radius) - f64::from(TOUCH_M);
        let [low, high] =
            [capsule.segment.a, capsule.segment.b].map(|end| feet.as_dvec3() + end.as_dvec3());
        // The box of the whole radius. It is wider than what is asked by more than its numbers round.
        let mut around = capsule.compute_local_aabb();
        around.mins += feet;
        around.maxs += feet;
        !self.mesh.bvh().intersect_aabb(&around).any(|triangle| {
            let corners = corners(&self.mesh.triangle(triangle));
            distance_squared(low, high, corners) < nearest * nearest
        })
    }
}

fn corners(triangle: &Triangle) -> [DVec3; 3] {
    [triangle.a, triangle.b, triangle.c].map(|corner| corner.as_dvec3())
}

/// Between the line from `low` to `high` and a triangle, which may be as thin as a line.
fn distance_squared(low: DVec3, high: DVec3, [a, b, c]: [DVec3; 3]) -> f64 {
    let normal = (b - a).cross(c - a);
    let sides = [(a, b), (b, c), (c, a)];
    let is_over_it = |at: DVec3| {
        normal != DVec3::ZERO
            && sides
                .iter()
                .all(|&(from, to)| (to - from).cross(at - from).dot(normal) >= 0.0)
    };
    // Times the length of the normal.
    let [low_height, high_height] = [low, high].map(|end| (end - a).dot(normal));
    if low_height * high_height < 0.0
        && is_over_it(low.lerp(high, low_height / (low_height - high_height)))
    {
        return 0.0;
    }
    let over_the_face = [(low, low_height), (high, high_height)]
        .into_iter()
        .filter(|&(end, _)| is_over_it(end))
        .map(|(_, height)| height * height / normal.length_squared());
    sides
        .into_iter()
        .map(|side| between_lines_squared((low, high), side))
        .chain(over_the_face)
        .fold(f64::INFINITY, f64::min)
}

/// Between two lines from one end to the other, which may be as short as a point.
fn between_lines_squared((a, a_end): (DVec3, DVec3), (b, b_end): (DVec3, DVec3)) -> f64 {
    let (along_a, along_b, apart) = (a_end - a, b_end - b, a - b);
    let (aa, bb, ab) = (
        along_a.length_squared(),
        along_b.length_squared(),
        along_a.dot(along_b),
    );
    let share = |part: f64, whole: f64| {
        if whole > 0.0 {
            (part / whole).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    // Lines side by side are as near at any place, so there the first end will do.
    let on_a = share(
        ab * along_b.dot(apart) - bb * along_a.dot(apart),
        aa * bb - ab * ab,
    );
    let on_b = share(ab * on_a + along_b.dot(apart), bb);
    let on_a = share(ab * on_b - along_a.dot(apart), aa);
    (apart + along_a * on_a - along_b * on_b).length_squared()
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;
    use std::time::Instant;

    use parry3d::bounding_volume::Aabb;
    use parry3d::math::Pose;
    use parry3d::query;

    use super::super::tests::BODY;
    use super::*;

    /// What `is_clear` asked before.
    fn has_room_by_parry(solid: &SolidMesh, feet: Vec3, body: BodySize) -> bool {
        let mut capsule = body.capsule();
        capsule.radius -= TOUCH_M;
        let pose = Pose::from_translation(feet);
        !query::intersection_test(&Pose::IDENTITY, &solid.mesh, &pose, &capsule)
            .unwrap()
            .intersecting
    }

    /// A wall through `middle`, `size` long and high, in squares of `size / squares`.
    fn wall(middle: Vec3, along: Vec3, size: f32, squares: u8) -> SolidMesh {
        let at = |i: u8, k: u8| {
            let of = |n: u8| (f32::from(n) / f32::from(squares) - 0.5) * size;
            middle + along * of(i) + Vec3::Y * of(k)
        };
        let faces: Vec<_> = (0..squares)
            .flat_map(|i| (0..squares).map(move |k| (i, k)))
            .flat_map(|(i, k)| {
                let (a, b, c, d) = (at(i, k), at(i + 1, k), at(i + 1, k + 1), at(i, k + 1));
                [[a, b, c], [a, c, d]]
            })
            .collect();
        SolidMesh::new(&faces).unwrap()
    }

    /// One wall and a body beside it.
    struct Case {
        solid: SolidMesh,
        feet: Vec3,
        /// How far the planes of the triangles beside the body are outside of what it may press into,
        /// in metres: the least and the most. Rounded corners make them differ.
        spare: [f64; 2],
        name: String,
    }

    fn spare_beside(solid: &SolidMesh, feet: Vec3) -> [f64; 2] {
        let ends = [BODY.radius_m, BODY.height_m - BODY.radius_m]
            .map(|height| feet.as_dvec3() + DVec3::Y * f64::from(height));
        let reach = Vec3::new(BODY.radius_m, 0.0, BODY.radius_m) * 1.1;
        let around = Aabb::new(feet - reach, feet + reach + Vec3::Y * BODY.height_m);
        let spares = solid
            .mesh
            .bvh()
            .intersect_aabb(&around)
            .flat_map(|triangle| {
                let [a, b, c] = corners(&solid.mesh.triangle(triangle));
                let normal = (b - a).cross(c - a).normalize();
                ends.map(|end| {
                    (end - a).dot(normal).abs() - f64::from(BODY.radius_m) + f64::from(TOUCH_M)
                })
            });
        spares.fold(
            [f64::INFINITY, f64::NEG_INFINITY],
            |[least, most], spare| [least.min(spare), most.max(spare)],
        )
    }

    fn cases_beside_walls() -> Vec<Case> {
        let mut cases = Vec::new();
        for far in [Vec3::ZERO, Vec3::new(3000.0, 1600.0, -3000.0)] {
            for (size, squares) in [(3.0, 1), (3.0, 12), (30.0, 1), (100.0, 1), (100.0, 40)] {
                for degrees in 0_u8..=90 {
                    let (sin, cos) = f32::from(degrees).to_radians().sin_cos();
                    let (along, out) = (Vec3::new(cos, 0.0, sin), Vec3::new(-sin, 0.0, cos));
                    for tenths in -5_i8..=25 {
                        let off = BODY.radius_m - TOUCH_M + f32::from(tenths) * 0.0001;
                        // The middle of the wall is a corner or the line between two triangles.
                        let beside = along * f32::from(tenths) * 0.013;
                        let feet = far + out * off + beside - Vec3::Y * 0.87;
                        let solid = wall(far, along, size, squares);
                        cases.push(Case {
                            spare: spare_beside(&solid, feet),
                            solid,
                            feet,
                            name: format!("{far}, {size} m in {squares}, {degrees} degrees"),
                        });
                    }
                }
            }
        }
        cases
    }

    #[test]
    fn a_wall_at_any_angle_is_as_near_as_it_is() {
        const ROUNDING_M: f64 = 0.00005;
        let (mut clear, mut held) = (0, 0);
        for Case {
            solid,
            feet,
            spare: [least, most],
            name,
        } in cases_beside_walls()
        {
            let has_room = solid.has_room(feet, BODY);
            if least > ROUNDING_M {
                assert!(has_room, "{name}: {least} m to spare");
                clear += 1;
            } else if most < -ROUNDING_M {
                assert!(!has_room, "{name}: {most} m to spare");
                held += 1;
            }
        }
        assert!(clear > 20_000 && held > 3_000, "{clear} clear, {held} held");
    }

    /// Numbers from 0 to 1 that look like chance and are the same in every run.
    fn scattered(count: usize) -> impl Iterator<Item = f64> {
        (1..=count).map(|n| (n as f64 * 0.754_877_666_246_692_7).fract())
    }

    #[test]
    fn a_triangle_is_as_near_as_the_nearest_of_its_places() {
        const STEPS: u32 = 60;
        let (low, high) = (DVec3::Y * -0.7, DVec3::Y * 0.7);
        let shares = || (0..=STEPS).map(|n| f64::from(n) / f64::from(STEPS));
        let numbers: Vec<_> = scattered(9 * 150).collect();
        for (case, of) in numbers.chunks_exact(9).enumerate() {
            let corner = |n: usize| DVec3::new(of[n], of[n + 1], of[n + 2]) * 3.0 - 1.5;
            let [a, b, mut c] = [corner(0), corner(3), corner(6)];
            if case % 5 == 0 {
                c = a.lerp(b, 0.3);
            }
            let distance = distance_squared(low, high, [a, b, c]).sqrt();
            let places = shares().flat_map(|u| shares().map(move |v| a.lerp(b, u).lerp(c, v)));
            let nearest = places
                .map(|at| at.distance(at.clamp(low, high)))
                .fold(f64::INFINITY, f64::min);
            let widest = a.distance(b).max(a.distance(c)).max(b.distance(c));
            assert!(
                (-1e-9..widest / f64::from(STEPS)).contains(&(nearest - distance)),
                "{a} {b} {c}: {distance}, by its places {nearest}"
            );
        }
    }

    #[test]
    fn what_lies_across_the_body_or_inside_it_leaves_no_room() {
        let faces = [
            [
                Vec3::new(-9.0, 0.9, -9.0),
                Vec3::new(9.0, 0.9, -9.0),
                Vec3::new(0.0, 0.9, 20.0),
            ],
            [
                Vec3::new(0.1, 0.9, 0.1),
                Vec3::new(0.12, 0.9, 0.1),
                Vec3::new(0.1, 0.92, 0.1),
            ],
        ];
        for face in faces {
            let solid = SolidMesh::new(&[face]).unwrap();
            assert!(!solid.has_room(Vec3::ZERO, BODY), "{face:?}");
            assert!(solid.has_room(Vec3::Y * 1.0, BODY), "{face:?}");
        }
    }

    /// Prints how often each answer is wrong and how long it takes. Times need a release build and a
    /// computer that does nothing else.
    #[test]
    #[ignore = "a measurement"]
    fn beside_what_parry_answers() {
        let cases = cases_beside_walls();
        let clear: Vec<_> = cases
            .iter()
            .filter(|case| case.spare[0] > 0.00005)
            .collect();
        let ask: [(&str, fn(&SolidMesh, Vec3, BodySize) -> bool); 2] =
            [("parry", has_room_by_parry), ("ours", SolidMesh::has_room)];
        for (name, has_room) in ask {
            let wrong = clear
                .iter()
                .filter(|case| !has_room(&case.solid, case.feet, BODY))
                .count();
            let start = Instant::now();
            for _ in 0..20 {
                for case in &cases {
                    black_box(has_room(&case.solid, case.feet, BODY));
                }
            }
            let each_ns = start.elapsed().as_nanos() / (20 * cases.len() as u128);
            println!(
                "{name}: {wrong} of {} wrongly refused, {each_ns} ns each",
                clear.len()
            );
        }
    }
}
