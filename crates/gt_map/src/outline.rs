//! Where the camera's view meets the level ground: the corners of the outline
//! the map draws.

/// A ray from the camera through a corner of its view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ray {
    /// Where it starts, in world metres.
    pub origin: [f32; 3],
    /// Its direction, of unit length.
    pub dir: [f32; 3],
}

/// The world (x, z) where each ray meets the plane `y = ground`, in the rays'
/// order. A ray that does not meet it within `reach` metres is cut there. `None`
/// for a ray that starts at or under the plane, a `reach` that is not above 0, or
/// any value that is not finite.
pub(crate) fn ground_quad(rays: [Ray; 4], ground: f32, reach: f32) -> Option<[[f32; 2]; 4]> {
    let usable = |ray: &Ray| {
        let finite = ray.origin.iter().chain(&ray.dir).all(|v| v.is_finite());
        finite && ray.origin[1] > ground
    };
    if !(ground.is_finite() && reach.is_finite() && reach > 0.0 && rays.iter().all(usable)) {
        return None;
    }
    Some(rays.map(|Ray { origin, dir }| {
        let to_ground = (ground - origin[1]) / dir[1];
        let along = if dir[1] < 0.0 && to_ground <= reach {
            to_ground
        } else {
            reach
        };
        [origin[0] + dir[0] * along, origin[2] + dir[2] * along]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Straight down from 10 m over the origin.
    const DOWN: Ray = Ray {
        origin: [0.0, 10.0, 0.0],
        dir: [0.0, -1.0, 0.0],
    };

    /// The fourth corner of a view whose other rays are [`DOWN`], reach 100 m.
    fn fourth(dir: [f32; 3]) -> [f32; 2] {
        let ray = Ray { dir, ..DOWN };
        ground_quad([DOWN, DOWN, DOWN, ray], 0.0, 100.0).unwrap()[3]
    }

    #[test]
    fn rays_straight_down_give_the_footprint() {
        let down = |x, z| Ray {
            origin: [x, 100.0, z],
            dir: [0.0, -1.0, 0.0],
        };
        let q = ground_quad(
            [
                down(-10.0, -10.0),
                down(10.0, -10.0),
                down(10.0, 10.0),
                down(-10.0, 10.0),
            ],
            0.0,
            1000.0,
        );
        assert_eq!(
            q,
            Some([[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]])
        );
    }

    #[test]
    fn a_ray_above_the_horizon_is_cut_at_the_reach() {
        assert_eq!(fourth([0.0, 0.0, -1.0]), [0.0, -100.0]); // level
        assert_eq!(fourth([0.0, 0.6, 0.8]), [0.0, 80.0]); // up
    }

    #[test]
    fn a_ray_that_meets_the_ground_past_the_reach_is_cut_too() {
        // 10 m down at a slope of 0.05 is 200 m along the ray.
        let [x, z] = fourth([0.998_749_2, -0.05, 0.0]);
        assert!((x - 99.874_92).abs() < 1e-3 && z == 0.0, "{x}, {z}");
    }

    #[test]
    fn a_camera_under_the_plane_or_bad_input_gives_none() {
        let quad = |ray, ground, reach| ground_quad([DOWN, DOWN, DOWN, ray], ground, reach);
        assert!(quad(DOWN, 0.0, 100.0).is_some());
        let on_the_plane = Ray {
            origin: [0.0; 3],
            ..DOWN
        };
        assert_eq!(quad(on_the_plane, 0.0, 100.0), None);
        let no_dir = Ray {
            dir: [f32::NAN, -1.0, 0.0],
            ..DOWN
        };
        assert_eq!(quad(no_dir, 0.0, 100.0), None);
        let no_origin = Ray {
            origin: [0.0, 10.0, f32::INFINITY],
            ..DOWN
        };
        assert_eq!(quad(no_origin, 0.0, 100.0), None);
        assert_eq!(quad(DOWN, f32::NEG_INFINITY, 100.0), None);
        assert_eq!(quad(DOWN, 0.0, 0.0), None);
        assert_eq!(quad(DOWN, 0.0, f32::INFINITY), None);
    }
}
