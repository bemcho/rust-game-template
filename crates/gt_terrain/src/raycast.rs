//! Casting a ray at the ground: a walk over the cells it crosses on (x, z), with
//! a test against the two triangles of each, so that no ridge is stepped over.

use crate::Heightfield;

/// How far outside a triangle, in cells, a hit still counts, so that rounding
/// loses none on the line between two triangles.
const EDGE_TOLERANCE: f64 = 1e-6;

/// A ray over the grid, in `f64`. Distances along it are in metres.
struct Ray {
    /// The origin on x and z, in cells from the map's min corner.
    start: [f64; 2],
    /// Cells travelled on x and z per metre.
    speed: [f64; 2],
    /// The height of the origin.
    y: f64,
    /// Metres climbed per metre.
    rise: f64,
}

impl Heightfield {
    /// The first point where the ray from `origin` along `dir` (of any length)
    /// goes into the ground from above, no farther than `max_distance` metres,
    /// which may be infinite. Only the ground over the map counts.
    ///
    /// `None` also for a zero direction or a value that is not a number.
    pub fn raycast(&self, origin: [f32; 3], dir: [f32; 3], max_distance: f32) -> Option<[f32; 3]> {
        if !origin.iter().chain(&dir).all(|value| value.is_finite()) || max_distance.is_nan() {
            return None;
        }
        let origin = origin.map(f64::from);
        let dir = dir.map(f64::from);
        let length = dir.iter().map(|d| d * d).sum::<f64>().sqrt();
        if length == 0.0 {
            return None;
        }
        let dir = dir.map(|d| d / length);

        let reach = f64::from(max_distance);
        let (enter, leave) = self.over_map(origin, dir, reach)?;
        let min = self.layout().min_corner().map(f64::from);
        let cell = self.spacing();
        let ray = Ray {
            start: [(origin[0] - min[0]) / cell, (origin[2] - min[1]) / cell],
            speed: [dir[0] / cell, dir[2] / cell],
            y: origin[1],
            rise: dir[1],
        };
        let distance = self.walk(&ray, enter, leave)?;
        Some([0, 1, 2].map(|i| (origin[i] + distance * dir[i]) as f32))
    }

    /// The stretch of `0..=reach` metres over which the ray is above the map.
    fn over_map(&self, origin: [f64; 3], dir: [f64; 3], reach: f64) -> Option<(f64, f64)> {
        let (min, max) = self.bounds();
        let (mut enter, mut leave) = (0.0_f64, reach);
        for (axis, world) in [(0, 0), (1, 2)] {
            let (low, high) = (f64::from(min[axis]), f64::from(max[axis]));
            if dir[world] != 0.0 {
                let a = (low - origin[world]) / dir[world];
                let b = (high - origin[world]) / dir[world];
                enter = enter.max(a.min(b));
                leave = leave.min(a.max(b));
            } else if !(low..=high).contains(&origin[world]) {
                return None;
            }
        }
        (enter <= leave).then_some((enter, leave))
    }

    /// The distance of the first hit, from the cells the ray crosses between
    /// `enter` and `leave`, in order.
    fn walk(&self, ray: &Ray, enter: f64, leave: f64) -> Option<f64> {
        let last = self.layout().samples_per_side() - 2;
        let mut cell = [0, 1].map(|axis| {
            let at = ray.start[axis] + enter * ray.speed[axis];
            (at.max(0.0) as usize).min(last)
        });
        loop {
            if let Some(distance) = self.hit_in_cell(cell, ray, enter, leave) {
                return Some(distance);
            }
            // The distance at which the ray crosses into the next cell, per axis.
            let crossing = [0, 1].map(|axis| {
                let speed = ray.speed[axis];
                if speed == 0.0 {
                    return f64::INFINITY;
                }
                let line = cell[axis] + usize::from(speed > 0.0);
                (line as f64 - ray.start[axis]) / speed
            });
            let axis = usize::from(crossing[1] < crossing[0]);
            // `>=` also ends a vertical ray, which never crosses.
            if crossing[axis] >= leave {
                return None;
            }
            cell[axis] = if ray.speed[axis] > 0.0 {
                cell[axis] + 1
            } else {
                cell[axis].checked_sub(1)?
            };
            if cell[axis] > last {
                return None;
            }
        }
    }

    /// The nearest distance at which the ray goes down through a triangle of `cell`.
    fn hit_in_cell(&self, [ix, iz]: [usize; 2], ray: &Ray, enter: f64, leave: f64) -> Option<f64> {
        let (u, v) = (ray.start[0] - ix as f64, ray.start[1] - iz as f64);
        let [su, sv] = ray.speed;
        [false, true]
            .into_iter()
            .filter_map(|upper| {
                let triangle = self.triangle(ix, iz, upper);
                // The ray's height over the triangle's plane, and its change per metre.
                let above = ray.y - triangle.height(u, v);
                let change = ray.rise - triangle.du * su - triangle.dv * sv;
                if change >= 0.0 {
                    return None;
                }
                let distance = -above / change;
                let inside = triangle.covers(u + distance * su, v + distance * sv, EDGE_TOLERANCE);
                (inside && (enter..=leave).contains(&distance)).then_some(distance)
            })
            .min_by(f64::total_cmp)
    }
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;
    use std::time::Instant;

    use crate::testing::*;
    use crate::{Heightfield, Layout, noise};

    fn plane_field() -> Heightfield {
        Heightfield::build(small(), &plane)
    }

    #[test]
    fn a_grazing_ray_cannot_hit_beyond_the_map_exit() {
        let field = Heightfield::build(small(), &|_| 0.0);
        // The plane hit is a fraction of the triangle tolerance past x = 128.
        assert_eq!(
            field.raycast([127.0, 1.000001, 0.0], [1.0, -1.0, 0.0], 10.0),
            None
        );
        assert!(
            field
                .raycast([127.0, 1.0, 0.0], [1.0, -1.0, 0.0], 10.0)
                .is_some()
        );
    }

    #[test]
    fn a_ray_down_hits_under_its_origin() {
        let hit = plane_field()
            .raycast([10.0, 100.0, -20.0], [0.0, -1.0, 0.0], 500.0)
            .unwrap();
        assert!(close3(hit, [10.0, plane([10.0, -20.0]), -20.0], 1e-3));
    }

    #[test]
    fn a_slanted_ray_hits_on_the_surface_and_on_the_ray() {
        let origin = [-50.0, 80.0, 0.0];
        let dir = normalize([1.0, -1.0, 0.5]);
        let hit = plane_field().raycast(origin, dir, 500.0).unwrap();
        assert!((hit[1] - plane([hit[0], hit[2]])).abs() < 1e-3);
        let to_hit = [0, 1, 2].map(|i| hit[i] - origin[i]);
        assert!(close3(normalize(to_hit), dir, 1e-3));
    }

    #[test]
    fn a_grazing_ray_does_not_tunnel_through_a_one_cell_ridge() {
        // Flat but for the column ix = 70 (x = 12, not a tile edge).
        let mut samples = vec![0.0; 129 * 129];
        for row in samples.chunks_mut(129) {
            row[70] = 10.0;
        }
        let (f, _) = Heightfield::from_samples(small(), samples);
        let hit = f
            .raycast([-100.0, 1.0, 3.0], normalize([1.0, -0.001, 0.0]), 1000.0)
            .unwrap();
        assert!(hit[0] > 10.0 && hit[0] <= 12.0 && hit[1] <= 10.0, "{hit:?}");
    }

    #[test]
    fn rays_that_miss() {
        let f = plane_field();
        // Upwards.
        assert_eq!(f.raycast([0.0, 10.0, 0.0], [0.0, 1.0, 0.0], 500.0), None);
        // Level, above the highest sample (99).
        assert_eq!(
            f.raycast([-128.0, 100.0, 0.0], [1.0, 0.0, 0.0], 1000.0),
            None
        );
        // The ground is 300 m down.
        let down = [0.0, -1.0, 0.0];
        assert_eq!(f.raycast([0.0, 303.0, 0.0], down, 100.0), None);
        assert!(f.raycast([0.0, 303.0, 0.0], down, 500.0).is_some());
        // Under the ground, going up.
        assert_eq!(f.raycast([0.0, -5.0, 0.0], [0.0, 1.0, 0.0], 500.0), None);
        // Past the map's edge, without ever being over it.
        assert_eq!(f.raycast([200.0, 100.0, 0.0], down, 500.0), None);
        assert_eq!(
            f.raycast([200.0, 100.0, 0.0], [1.0, -1.0, 0.0], 500.0),
            None
        );
    }

    #[test]
    fn a_ray_from_outside_the_map_enters_and_hits() {
        let hit = plane_field()
            .raycast([-500.0, 50.0, 0.0], normalize([1.0, -0.1, 0.0]), 1000.0)
            .unwrap();
        assert!((-128.0..=128.0).contains(&hit[0]), "{hit:?}");
    }

    #[test]
    fn vertical_horizontal_and_zero_rays() {
        let f = plane_field();
        let from = [0.0, 10.0, 0.0];
        let down = [0.0, -1.0, 0.0];
        assert_eq!(f.raycast(from, [0.0; 3], 100.0), None);
        assert_eq!(f.raycast(from, [f32::NAN, -1.0, 0.0], 100.0), None);
        assert_eq!(f.raycast([f32::NAN, 10.0, 0.0], down, 100.0), None);
        assert_eq!(f.raycast(from, down, f32::NAN), None);
        assert_eq!(f.raycast(from, down, -1.0), None);
        // No limit.
        let unlimited = f.raycast(from, down, f32::INFINITY);
        assert_eq!(unlimited.map(|h| h[0]), Some(0.0));
        assert_eq!(f.raycast(from, [0.0, 1.0, 0.0], f32::INFINITY), None);
        // Horizontal, the plane rises across it.
        assert!(
            f.raycast([-128.0, 2.0, 0.0], [1.0, 0.0, 0.0], 1000.0)
                .is_some()
        );
        // The max corner.
        assert!(f.raycast([128.0, 100.0, 128.0], down, 500.0).is_some());
        // Along the max edge.
        let along = normalize([0.0, -1.0, 1.0]);
        let hit = f.raycast([128.0, 100.0, -100.0], along, 500.0).unwrap();
        assert_eq!(hit[0], 128.0);
        assert!((hit[1] - plane([hit[0], hit[2]])).abs() < 1e-3);
    }

    /// Against a brute-force march, in every direction over rough ground.
    #[test]
    fn the_first_crossing_is_found_in_every_direction() {
        const STEP: f32 = 0.05;
        let f = Heightfield::build(small(), &bumpy);
        let points = pseudo_random_points(400, small());
        let mut hits = 0;
        for pair in points.chunks(2) {
            let (from, to) = (pair[0], pair[1]);
            let origin = [from[0], 12.0, from[1]];
            let dir = normalize([to[0] - from[0], -10.0, to[1] - from[1]]);
            let at = |t: f32| [0, 1, 2].map(|i| origin[i] + dir[i] * t);
            let over_map = |p: [f32; 3]| p[0].abs() <= 128.0 && p[2].abs() <= 128.0;
            let marched = (0..)
                .map(|i| i as f32 * STEP)
                .take_while(|&t| over_map(at(t)))
                .find(|&t| at(t)[1] < f.height_at([at(t)[0], at(t)[2]]));

            let hit = f.raycast(origin, dir, 1000.0);
            // Also a hit that the march stepped over must be on the ground.
            if let Some(hit) = hit {
                assert!(over_map(hit), "off the map from {origin:?}");
                assert!((hit[1] - f.height_at([hit[0], hit[2]])).abs() < 1e-3);
            }
            let Some(marched) = marched else { continue };
            let hit = hit.unwrap_or_else(|| panic!("missed from {origin:?} along {dir:?}"));
            let distance = (0..3).map(|i| (hit[i] - origin[i]) * dir[i]).sum::<f32>();
            assert!(distance <= marched + 1e-3, "late from {origin:?}");
            hits += 1;
        }
        assert!(hits > 150, "{hits}");
    }

    /// `cargo test -p gt_terrain --release -- --ignored timing --nocapture`
    #[test]
    #[ignore = "prints timings"]
    fn timing() {
        let layout = Layout::default();
        let hills = |p: [f32; 2]| 100.0 * noise::fbm([p[0] / 400.0, p[1] / 400.0], 1, 6);

        let start = Instant::now();
        let f = Heightfield::build(layout, &hills);
        println!("build 4096 m: {} ms", start.elapsed().as_millis());

        let points = pseudo_random_points(1_000_000, layout);
        let start = Instant::now();
        for &p in &points {
            black_box(f.height_at(black_box(p)));
        }
        let each = start.elapsed().as_nanos() as f64 / points.len() as f64;
        println!("height_at: {each:.1} ns");

        let (down, along) = 55f32.to_radians().sin_cos();
        let rays: Vec<_> = points[..10_000]
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let (z, x) = (i as f32).sin_cos();
                let origin = [p[0], f.height_at(p) + 200.0, p[1]];
                (origin, [along * x, -down, along * z])
            })
            .collect();
        let start = Instant::now();
        let hits = rays
            .iter()
            .filter(|(origin, dir)| black_box(f.raycast(*origin, *dir, 1000.0)).is_some())
            .count();
        let each = start.elapsed().as_nanos() as f64 / rays.len() as f64;
        println!("raycast: {each:.0} ns ({hits} of {} hit)", rays.len());
    }
}
