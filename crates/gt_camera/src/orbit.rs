//! The orbit itself: where the eye is, and how turning, zooming and panning
//! change that.

use std::f32::consts::{PI, TAU};

use crate::response;

/// The closest the zoom goes, whatever `min_distance` says: at zero, a zoom
/// that scales the distance could never move out again.
const CLOSEST: f32 = 1e-3;
/// A turn left to ease that is too small to move a yaw. An easing never arrives
/// by itself, so it ends here.
const TURNED: f32 = 1e-7;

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
    /// What one wheel line multiplies the distance by on the way in: above 0
    /// and below 1.
    pub zoom_step: f32,
    /// A pitch the zoom sets from the distance; a drag still turns freely until
    /// the next wheel line.
    pub zoom_pitch: Option<ZoomPitch>,
    /// The low and high `[x, z]` corners every pan keeps the focus within:
    /// low <= high, neither NaN.
    pub focus_bounds: Option<[[f32; 2]; 2]>,
    /// Yaw still to ease in; see [`Orbit::turn_to`].
    pub pending_turn: f32,
}

/// A pitch that follows the zoom: three `[distance, pitch]` knots, joined by
/// straight lines over the logarithm of the distance, with the end pitches held
/// beyond them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomPitch([[f32; 2]; 3]);

impl ZoomPitch {
    /// Knots from the closest to the farthest: finite distances above 0, each
    /// above the one before, with finite pitches.
    pub fn new(knots: [[f32; 2]; 3]) -> Result<Self, String> {
        let mut below = 0.0;
        for [distance, pitch] in knots {
            if !(distance.is_finite() && distance > below) {
                return Err(format!(
                    "zoom pitch distance {distance} must be finite and above {below}"
                ));
            }
            if !pitch.is_finite() {
                return Err(format!(
                    "zoom pitch {pitch} at distance {distance} must be finite"
                ));
            }
            below = distance;
        }
        Ok(Self(knots))
    }

    /// The pitch for this distance.
    pub fn pitch_at(&self, distance: f32) -> f32 {
        let [close, middle, far] = self.0;
        let ([low, from], [high, to]) = if distance <= middle[0] {
            (close, middle)
        } else {
            (middle, far)
        };
        let along = ((distance / low).ln() / (high / low).ln()).clamp(0.0, 1.0);
        from + (to - from) * along
    }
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
            zoom_step: 0.9,
            zoom_pitch: None,
            focus_bounds: None,
            pending_turn: 0.0,
        }
    }
}

impl Orbit {
    /// Where the camera sits.
    pub fn eye(&self) -> [f32; 3] {
        self.eye_from(self.focus, self.distance)
    }

    /// The eye of this view's angles around another focus and distance.
    pub(crate) fn eye_from(&self, focus: [f32; 3], distance: f32) -> [f32; 3] {
        let back = self.back();
        std::array::from_fn(|i| focus[i] + distance * back[i])
    }

    /// Turns by `dx` of yaw and `dy` of pitch, in radians.
    pub fn rotate(&mut self, dx: f32, dy: f32) {
        self.yaw += dx;
        self.pitch = (self.pitch + dy).clamp(self.min_pitch, self.max_pitch);
    }

    /// Asks for an eased turn to `yaw`, the short way round, in place of any
    /// turn still to come.
    pub fn turn_to(&mut self, yaw: f32) {
        self.pending_turn = (yaw - self.yaw + PI).rem_euclid(TAU) - PI;
    }

    /// Adds `turn` radians to the eased turn.
    pub fn add_turn(&mut self, turn: f32) {
        self.pending_turn += turn;
    }

    /// Drops what is left of the eased turn.
    pub fn cancel_turn(&mut self) {
        self.pending_turn = 0.0;
    }

    /// Turns by the share of the pending turn that `rate` per second takes in
    /// `dt` seconds. A yaw that passes ±π wraps to the other side.
    pub fn ease_turn(&mut self, rate: f32, dt: f32) {
        let step = self.pending_turn * response(rate, dt);
        self.yaw += step;
        if self.yaw.abs() > PI {
            self.yaw = (self.yaw + PI).rem_euclid(TAU) - PI;
        }
        self.pending_turn -= step;
        if self.pending_turn.abs() < TURNED {
            self.pending_turn = 0.0;
        }
    }

    /// Zooms by wheel `lines`: positive moves in, each line by `zoom_step`.
    /// With a `zoom_pitch`, the pitch follows. No lines change nothing, so a
    /// frame without the wheel keeps the pitch a drag gave.
    pub fn zoom(&mut self, lines: f32) {
        if lines == 0.0 {
            return;
        }
        let distance = self.distance * self.zoom_step.powf(lines);
        let closest = self.min_distance.max(CLOSEST);
        self.distance = distance.max(closest).min(self.max_distance);
        if let Some(curve) = self.zoom_pitch {
            let pitch = curve.pitch_at(self.distance);
            self.pitch = pitch.clamp(self.min_pitch, self.max_pitch);
        }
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
        self.keep_focus_in_bounds();
    }

    /// Moves the focus level over the ground, `right` across the view and
    /// `forward` along it, both as fractions of the distance. The focus keeps
    /// its height.
    pub fn pan_ground(&mut self, right: f32, forward: f32) {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        self.focus[0] += self.distance * (right * cos_yaw - forward * sin_yaw);
        self.focus[2] -= self.distance * (right * sin_yaw + forward * cos_yaw);
        self.keep_focus_in_bounds();
    }

    fn keep_focus_in_bounds(&mut self) {
        if let Some([low, high]) = self.focus_bounds {
            self.focus[0] = self.focus[0].clamp(low[0], high[0]);
            self.focus[2] = self.focus[2].clamp(low[1], high[1]);
        }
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

    const ROADSIDE: [[f32; 2]; 3] = [[6.0, 0.3], [90.0, 0.98], [4600.0, 1.4]];

    #[test]
    fn the_default_orbit_is_todays() {
        let today = Orbit {
            focus: [0.0; 3],
            yaw: 0.6,
            pitch: 0.5,
            distance: 30.0,
            min_distance: 2.0,
            max_distance: 500.0,
            min_pitch: -0.1,
            max_pitch: 1.5,
            zoom_step: 0.9,
            zoom_pitch: None,
            focus_bounds: None,
            pending_turn: 0.0,
        };
        assert_eq!(Orbit::default(), today);
    }

    #[test]
    fn zoom_step_scales_each_notch() {
        let mut orbit = Orbit {
            zoom_step: 0.84,
            ..Orbit::default()
        };
        orbit.zoom(1.0);
        assert!((orbit.distance - 30.0 * 0.84).abs() < 1e-4);
    }

    #[test]
    fn zoom_pitch_interpolates_on_log_distance_and_holds_its_ends() {
        let curve = ZoomPitch::new(ROADSIDE).unwrap();
        for (distance, pitch) in [
            (6.0, 0.3),
            (90.0, 0.98),
            (4600.0, 1.4),
            (3.0, 0.3),
            (9000.0, 1.4),
        ] {
            assert!(
                (curve.pitch_at(distance) - pitch).abs() < 1e-6,
                "{distance}"
            );
        }
        let expected = 0.3 + 0.68 * (30.0f32 / 6.0).ln() / (90.0f32 / 6.0).ln();
        assert!((curve.pitch_at(30.0) - expected).abs() < 1e-6);
    }

    #[test]
    fn a_notch_sets_the_pitch_and_zero_lines_change_nothing() {
        let curve = ZoomPitch::new(ROADSIDE).unwrap();
        let mut orbit = Orbit {
            zoom_pitch: Some(curve),
            max_pitch: 1.5,
            ..Orbit::default()
        };
        orbit.zoom(1.0);
        assert_eq!(orbit.pitch, curve.pitch_at(orbit.distance));
        orbit.rotate(0.0, 0.2);
        let turned = orbit;
        orbit.zoom(0.0);
        assert_eq!(orbit, turned); // a drag frame must not undo the rotation
    }

    #[test]
    fn a_notch_pitch_is_clamped_to_the_limits() {
        let mut orbit = Orbit {
            zoom_pitch: Some(ZoomPitch::new(ROADSIDE).unwrap()),
            max_distance: 4600.0,
            max_pitch: 0.5,
            ..Orbit::default()
        };
        orbit.zoom(-1000.0);
        assert_eq!((orbit.distance, orbit.pitch), (4600.0, 0.5));
    }

    #[test]
    fn bad_zoom_pitch_knots_are_refused_by_name() {
        let bad_distances = [
            [[f32::NAN, 0.3], [90.0, 0.98], [4600.0, 1.4]],
            [[6.0, 0.3], [90.0, 0.98], [f32::INFINITY, 1.4]],
            [[0.0, 0.3], [90.0, 0.98], [4600.0, 1.4]],
            [[-6.0, 0.3], [90.0, 0.98], [4600.0, 1.4]],
            [[6.0, 0.3], [6.0, 0.98], [4600.0, 1.4]],
            [[6.0, 0.3], [90.0, 0.98], [80.0, 1.4]],
        ];
        for knots in bad_distances {
            let error = ZoomPitch::new(knots).unwrap_err();
            assert!(error.contains("distance"), "{knots:?}: {error}");
        }
        for pitch in [f32::NAN, f32::INFINITY] {
            let knots = [[6.0, 0.3], [90.0, pitch], [4600.0, 1.4]];
            let error = ZoomPitch::new(knots).unwrap_err();
            assert!(error.contains(&format!("pitch {pitch} ")), "{error}");
        }
    }

    #[test]
    fn focus_bounds_clamp_every_pan() {
        let start = Orbit {
            focus: [0.0, 2.0, 0.0],
            focus_bounds: Some([[-10.0, -10.0], [10.0, 10.0]]),
            ..Orbit::default()
        };
        let within = |orbit: &Orbit| orbit.focus[0].abs() <= 10.0 && orbit.focus[2].abs() <= 10.0;

        let mut level = start;
        level.pan_ground(100.0, 0.0);
        assert!(within(&level), "{level:?}");
        assert_eq!(level.focus[1], 2.0);

        let mut on_screen = start;
        on_screen.pan(0.0, 100.0);
        assert!(within(&on_screen), "{on_screen:?}");
    }

    #[test]
    fn turn_to_takes_the_short_arc() {
        let mut orbit = Orbit {
            yaw: PI - 0.1,
            ..Orbit::default()
        };
        orbit.turn_to(-PI + 0.1);
        assert!((orbit.pending_turn - 0.2).abs() < 1e-5);
    }

    #[test]
    fn an_eased_turn_arrives_and_keeps_yaw_within_pi() {
        let mut orbit = Orbit {
            yaw: PI - 0.1,
            ..Orbit::default()
        };
        orbit.turn_to(-PI + 0.1);
        orbit.ease_turn(10.0, 0.02);
        assert!(orbit.yaw > PI - 0.1 && orbit.yaw <= PI, "{}", orbit.yaw);
        for _ in 0..50 {
            orbit.ease_turn(10.0, 0.02);
        }
        assert!((orbit.yaw - (-PI + 0.1)).abs() < 0.001, "{}", orbit.yaw);
    }

    #[test]
    fn an_eased_turn_ends() {
        let mut orbit = Orbit::default();
        orbit.add_turn(0.2);
        for _ in 0..200 {
            orbit.ease_turn(10.0, 1.0 / 60.0);
        }
        assert_eq!(orbit.pending_turn, 0.0);
    }

    #[test]
    fn add_and_cancel_turn() {
        let mut orbit = Orbit::default();
        orbit.add_turn(0.1);
        orbit.add_turn(0.1);
        assert!((orbit.pending_turn - 0.2).abs() < 1e-6);
        orbit.cancel_turn();
        assert_eq!(orbit.pending_turn, 0.0);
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
