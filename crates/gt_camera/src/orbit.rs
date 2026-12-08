//! The orbit itself: where the eye is, and how turning, zooming and panning
//! change that.

/// The closest the zoom goes, whatever `min_distance` says: at zero, a zoom
/// that scales the distance could never move out again.
const CLOSEST: f32 = 1e-3;

/// A view orbiting `focus`. Angles are in radians; `yaw` 0 puts the eye on the
/// +Z side, and a positive `pitch` puts it above the focus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub focus: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    /// Zoom limits: `0 < min_distance <= max_distance`, neither NaN. A
    /// smaller minimum counts as 0.001, so the zoom can always move out.
    pub min_distance: f32,
    pub max_distance: f32,
    /// Pitch limits: `min_pitch <= max_pitch`, neither NaN, both strictly
    /// inside ±π/2, where a camera looking at the focus with +Y up is defined.
    pub min_pitch: f32,
    pub max_pitch: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            focus: [0.0; 3],
            yaw: 0.6,
            pitch: 0.5,
            distance: 30.0,
            min_distance: 2.0,
            max_distance: 500.0,
            min_pitch: -0.1,
            max_pitch: 1.5,
        }
    }
}

impl Orbit {
    /// Where the camera sits.
    pub fn eye(&self) -> [f32; 3] {
        let back = self.back();
        std::array::from_fn(|i| self.focus[i] + self.distance * back[i])
    }

    /// Turns by `dx` of yaw and `dy` of pitch, in radians.
    pub fn rotate(&mut self, dx: f32, dy: f32) {
        self.yaw += dx;
        self.pitch = (self.pitch + dy).clamp(self.min_pitch, self.max_pitch);
    }

    /// Zooms by wheel `lines`: positive moves in, each line by a tenth.
    pub fn zoom(&mut self, lines: f32) {
        let distance = self.distance * 0.9_f32.powf(lines);
        let closest = self.min_distance.max(CLOSEST);
        self.distance = distance.max(closest).min(self.max_distance);
    }

    /// Moves the focus `dx` right and `dy` up on screen, both as fractions of
    /// the distance, so a pan looks the same at every zoom.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let right = [cos_yaw, 0.0, -sin_yaw];
        let up = [-sin_pitch * sin_yaw, cos_pitch, -sin_pitch * cos_yaw];
        for i in 0..3 {
            self.focus[i] += self.distance * (dx * right[i] + dy * up[i]);
        }
    }

    /// Moves the focus level over the ground, `right` across the view and
    /// `forward` along it, both as fractions of the distance. The focus keeps
    /// its height.
    pub fn pan_ground(&mut self, right: f32, forward: f32) {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        self.focus[0] += self.distance * (right * cos_yaw - forward * sin_yaw);
        self.focus[2] -= self.distance * (right * sin_yaw + forward * cos_yaw);
    }

    /// Unit vector from the focus towards the eye.
    fn back(&self) -> [f32; 3] {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        [cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offset(from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| to[i] - from[i])
    }

    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    fn length(v: [f32; 3]) -> f32 {
        dot(v, v).sqrt()
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        length(offset(a, b)) < 1e-4
    }

    #[test]
    fn eye_is_distance_from_focus() {
        let mut orbit = Orbit {
            focus: [1.0, 2.0, 3.0],
            ..Orbit::default()
        };
        assert!((length(offset(orbit.focus, orbit.eye())) - 30.0).abs() < 1e-4);

        (orbit.yaw, orbit.pitch) = (0.0, 0.0);
        assert!(close(orbit.eye(), [1.0, 2.0, 33.0]));
        orbit.yaw = std::f32::consts::FRAC_PI_2;
        assert!(close(orbit.eye(), [31.0, 2.0, 3.0]));
    }

    #[test]
    fn pitch_is_clamped() {
        let mut orbit = Orbit::default();
        orbit.rotate(0.25, 10.0);
        assert_eq!((orbit.yaw, orbit.pitch), (0.85, 1.5));
        orbit.rotate(0.0, -10.0);
        assert_eq!(orbit.pitch, -0.1);
    }

    #[test]
    fn zoom_in_shrinks_distance_and_clamps() {
        let mut orbit = Orbit::default();
        orbit.zoom(1.0);
        assert!((orbit.distance - 27.0).abs() < 1e-4);
        orbit.zoom(-1.0);
        assert!((orbit.distance - 30.0).abs() < 1e-4);
        orbit.zoom(1000.0);
        assert_eq!(orbit.distance, 2.0);
        orbit.zoom(-1000.0);
        assert_eq!(orbit.distance, 500.0);
    }

    #[test]
    fn a_zero_minimum_cannot_lock_the_zoom() {
        let mut orbit = Orbit {
            min_distance: 0.0,
            ..Orbit::default()
        };
        orbit.zoom(1000.0);
        assert!(orbit.distance > 0.0);
        let closest = orbit.distance;
        orbit.zoom(-1.0);
        assert!(orbit.distance > closest);
    }

    #[test]
    fn pan_ground_moves_level_along_the_view() {
        let mut forward = Orbit::default(); // yaw 0.6, distance 30
        forward.pan_ground(0.0, 0.1);
        let expected = [-3.0 * 0.6f32.sin(), 0.0, -3.0 * 0.6f32.cos()];
        assert!(close(forward.focus, expected));

        let mut right = Orbit::default();
        right.pan_ground(0.1, 0.0);
        let expected = [3.0 * 0.6f32.cos(), 0.0, -3.0 * 0.6f32.sin()];
        assert!(close(right.focus, expected));
    }

    #[test]
    fn pan_moves_focus_not_distance() {
        let start = Orbit::default();
        let view = offset(start.focus, start.eye());

        let mut right = start;
        right.pan(0.1, 0.0);
        let moved = offset(start.focus, right.focus);
        // A tenth of the distance, level, and across the view.
        assert!((length(moved) - 3.0).abs() < 1e-4);
        assert!(moved[1].abs() < 1e-4);
        assert!(dot(moved, view).abs() < 1e-3);
        assert!(moved[0] > 0.0);

        let mut up = start;
        up.pan(0.0, 0.1);
        let moved = offset(start.focus, up.focus);
        assert!((length(moved) - 3.0).abs() < 1e-4);
        assert!(dot(moved, view).abs() < 1e-3);
        assert!(moved[1] > 0.0);

        for panned in [right, up] {
            assert_eq!(panned.distance, start.distance);
            assert!(close(offset(panned.focus, panned.eye()), view));
        }
    }
}
