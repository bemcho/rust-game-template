//! Solid shapes posed flat on the ground plane (x, z).

/// The outline of a solid in its own frame, centred on it, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Circle {
        radius: f32,
    },
    /// Half the size along the local x and z axes.
    Rect {
        half: [f32; 2],
    },
}

/// Min and max corners of an axis-aligned rectangle on the ground.
pub(crate) type Bounds = ([f32; 2], [f32; 2]);

/// The rectangle with corners `a` and `b`, given in any order.
pub(crate) fn ordered(a: [f32; 2], b: [f32; 2]) -> Bounds {
    (
        [a[0].min(b[0]), a[1].min(b[1])],
        [a[0].max(b[0]), a[1].max(b[1])],
    )
}

/// Whether two rectangles overlap or touch.
pub(crate) fn meet((a_min, a_max): Bounds, (b_min, b_max): Bounds) -> bool {
    (0..2).all(|axis| a_min[axis] <= b_max[axis] && a_max[axis] >= b_min[axis])
}

/// A [`Shape`] posed on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footprint {
    shape: Shape,
    center: [f32; 2],
    yaw: f32,
    /// `(cos yaw, sin yaw)`, kept because every query needs it.
    turn: (f32, f32),
}

impl Footprint {
    /// Positive `yaw` (radians) turns counter-clockwise seen from +Y, as
    /// `Quat::from_rotation_y` does: the local +x axis goes to `(cos yaw, -sin yaw)` on (x, z).
    /// The shape's sizes must be finite and not negative, or `push_out` may panic.
    pub fn new(shape: Shape, center: [f32; 2], yaw: f32) -> Self {
        let (sin, cos) = yaw.sin_cos();
        Self {
            shape,
            center,
            yaw,
            turn: (cos, sin),
        }
    }

    pub fn shape(&self) -> Shape {
        self.shape
    }

    pub fn center(&self) -> [f32; 2] {
        self.center
    }

    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// Signed distance from `point` to the edge, negative inside.
    pub fn distance(&self, point: [f32; 2]) -> f32 {
        let [x, z] = self.local_of(point);
        match self.shape {
            Shape::Circle { radius } => x.hypot(z) - radius,
            Shape::Rect { half } => {
                let past = [x.abs() - half[0], z.abs() - half[1]];
                let outside = past[0].max(0.0).hypot(past[1].max(0.0));
                let inside = past[0].max(past[1]).min(0.0);
                outside + inside
            }
        }
    }

    /// The nearest point where a disc of `radius` no longer overlaps; `point` itself if it
    /// does not overlap. A circle's exact centre leaves along +x.
    pub fn push_out(&self, point: [f32; 2], radius: f32) -> [f32; 2] {
        if self.distance(point) >= radius {
            return point;
        }
        match self.shape {
            // A circle looks the same at any yaw, so it is solved in world axes.
            Shape::Circle { radius: own } => push_from_circle(point, self.center, own + radius),
            Shape::Rect { half } => {
                self.world_of(push_from_rect(self.local_of(point), half, radius))
            }
        }
    }

    /// Min and max corners of the footprint.
    pub fn bounds(&self) -> Bounds {
        let [x, z] = self.center;
        let [ex, ez] = match self.shape {
            Shape::Circle { radius } => [radius, radius],
            Shape::Rect { half: [hx, hz] } => {
                let (cos, sin) = (self.turn.0.abs(), self.turn.1.abs());
                [cos * hx + sin * hz, sin * hx + cos * hz]
            }
        };
        ([x - ex, z - ez], [x + ex, z + ez])
    }

    /// `point` in the solid's own frame: the offset from the centre, turned back by the yaw.
    fn local_of(&self, point: [f32; 2]) -> [f32; 2] {
        let (cos, sin) = self.turn;
        let x = point[0] - self.center[0];
        let z = point[1] - self.center[1];
        [x * cos - z * sin, x * sin + z * cos]
    }

    fn world_of(&self, [a, b]: [f32; 2]) -> [f32; 2] {
        let (cos, sin) = self.turn;
        [
            self.center[0] + a * cos + b * sin,
            self.center[1] - a * sin + b * cos,
        ]
    }
}

/// The point `reach` from `center` towards `point`, along +x if they coincide.
fn push_from_circle(point: [f32; 2], center: [f32; 2], reach: f32) -> [f32; 2] {
    let [x, z] = [point[0] - center[0], point[1] - center[1]];
    let length = x.hypot(z);
    let [dx, dz] = if length > 0.0 {
        [x / length, z / length]
    } else {
        [1.0, 0.0]
    };
    [center[0] + dx * reach, center[1] + dz * reach]
}

/// All in the rectangle's own frame. From outside, `radius` away from the closest edge point;
/// from on or inside the edge, out through the side with the least depth.
fn push_from_rect([x, z]: [f32; 2], [hx, hz]: [f32; 2], radius: f32) -> [f32; 2] {
    let edge = [x.clamp(-hx, hx), z.clamp(-hz, hz)];
    let away = [x - edge[0], z - edge[1]];
    let gap = away[0].hypot(away[1]);
    if gap > 0.0 {
        [
            edge[0] + away[0] / gap * radius,
            edge[1] + away[1] / gap * radius,
        ]
    } else if hx - x.abs() <= hz - z.abs() {
        [(hx + radius).copysign(x), z]
    } else {
        [x, (hz + radius).copysign(z)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_6};

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-4,
            "{actual} is not {expected}"
        );
    }

    fn assert_close2(actual: [f32; 2], expected: [f32; 2]) {
        assert_close(actual[0], expected[0]);
        assert_close(actual[1], expected[1]);
    }

    #[test]
    fn circle_distance() {
        let c = Footprint::new(Shape::Circle { radius: 2.0 }, [10.0, 0.0], 0.0);
        assert_close(c.distance([13.0, 0.0]), 1.0);
        assert_close(c.distance([10.0, 0.0]), -2.0);
    }

    #[test]
    fn circle_push_out() {
        let c = Footprint::new(Shape::Circle { radius: 2.0 }, [0.0, 0.0], 0.0);
        assert_close2(c.push_out([2.5, 0.0], 1.0), [3.0, 0.0]);
        assert_eq!(c.push_out([4.0, 0.0], 1.0), [4.0, 0.0]); // not overlapping: unchanged
        assert_close2(c.push_out([0.0, 0.0], 1.0), [3.0, 0.0]); // exact centre leaves along +x
    }

    #[test]
    fn yaw_does_not_turn_a_circle_push_out() {
        let c = Footprint::new(Shape::Circle { radius: 2.0 }, [1.0, 1.0], FRAC_PI_2);
        assert_close2(c.push_out([3.5, 1.0], 1.0), [4.0, 1.0]);
        assert_close2(c.push_out([1.0, 1.0], 1.0), [4.0, 1.0]);
    }

    #[test]
    fn rect_distance_axis_aligned() {
        let r = Footprint::new(Shape::Rect { half: [2.0, 1.0] }, [0.0, 0.0], 0.0);
        assert_close(r.distance([3.0, 0.0]), 1.0);
        assert_close(r.distance([0.0, 0.0]), -1.0);
        assert_close(r.distance([3.0, 2.0]), 2f32.sqrt());
    }

    #[test]
    fn rect_push_out_from_a_corner() {
        let r = Footprint::new(Shape::Rect { half: [2.0, 1.0] }, [0.0, 0.0], 0.0);
        let h = 0.5f32.sqrt();
        assert_close2(r.push_out([2.5, 1.5], 1.0), [2.0 + h, 1.0 + h]);
    }

    #[test]
    fn rect_push_out_from_inside_takes_the_nearest_side() {
        let r = Footprint::new(Shape::Rect { half: [2.0, 1.0] }, [0.0, 0.0], 0.0);
        assert_close2(r.push_out([1.5, 0.2], 0.5), [2.5, 0.2]);
        assert_close2(r.push_out([-1.5, 0.2], 0.5), [-2.5, 0.2]);
        assert_close2(r.push_out([0.0, 0.0], 0.5), [0.0, 1.5]); // exact centre
    }

    #[test]
    fn yawed_rect_push_out_answers_in_world_space() {
        let r = Footprint::new(Shape::Rect { half: [2.0, 1.0] }, [10.0, 20.0], FRAC_PI_2);
        assert_close2(r.push_out([10.0, 17.5], 1.0), [10.0, 17.0]); // outside, past local +x
        assert_close2(r.push_out([10.8, 20.0], 0.5), [11.5, 20.0]); // inside, nearest local +z
        assert_eq!(r.push_out([13.0, 20.0], 1.0), [13.0, 20.0]); // not overlapping: unchanged
    }

    #[test]
    fn yaw_turns_counter_clockwise_seen_from_above() {
        let r = Footprint::new(Shape::Rect { half: [2.0, 1.0] }, [0.0, 0.0], FRAC_PI_2);
        assert_close(r.distance([0.0, -3.0]), 1.0); // local +x now points to world -z
        assert_close(r.distance([1.5, 0.0]), 0.5); // local +z now points to world +x
    }

    #[test]
    fn yawed_rect_bounds() {
        let r = Footprint::new(Shape::Rect { half: [1.0, 1.0] }, [0.0, 0.0], FRAC_PI_4);
        let s = 2f32.sqrt();
        assert_close2(r.bounds().0, [-s, -s]);
        assert_close2(r.bounds().1, [s, s]);
    }

    /// At 30 degrees neither the cosine nor the sine hides a term, and the unequal sides
    /// tell x from z.
    #[test]
    fn rect_at_thirty_degrees_push_out_and_bounds() {
        let r = Footprint::new(Shape::Rect { half: [2.0, 1.0] }, [10.0, 20.0], FRAC_PI_6);
        // Local (0.5, 0.8) leaves through local +z, to local (0.5, 1.5).
        assert_close2(
            r.push_out([10.833013, 20.44282], 0.5),
            [11.183013, 21.049038],
        );
        assert_close2(r.bounds().0, [7.767949, 18.133975]);
        assert_close2(r.bounds().1, [12.232051, 21.866025]);
    }

    #[test]
    fn circle_bounds() {
        let c = Footprint::new(Shape::Circle { radius: 1.0 }, [5.0, 5.0], 0.3);
        assert_eq!(c.bounds(), ([4.0, 4.0], [6.0, 6.0]));
    }
}
