//! A camera that travels from a character's eyes to a distant view.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use crate::response;

/// Distances in character metres, angles in radians. Positive pitch looks down.
#[derive(Clone, Copy, Debug)]
pub struct EyeRules {
    /// Initial arm length and boundary of the near zoom curve.
    pub join_m: f32,
    pub lines_to_eyes: f32,
    /// Distance multiplier per inward wheel line beyond the join.
    pub zoom_step: f32,
    pub turn_per_pixel: f32,
    pub initial_pitch: f32,
    /// Near and far pitch limits, each [low, high].
    pub near_pitch: [f32; 2],
    pub far_pitch: [f32; 2],
    /// Arm lengths at which the pitch limits start and finish changing.
    pub pitch_blend_m: [f32; 2],
    /// Right and up over the shoulder.
    pub shoulder_m: Vec2,
    /// Full offset from the first to the second distance, gone by the third.
    pub shoulder_range_m: [f32; 3],
    pub first_person_forward_m: f32,
    /// Hide the figure below this distance and fade in the forward offset.
    pub hide_m: f32,
    /// Within this arm length a nearby obstruction takes priority over a roof.
    pub close_m: f32,
    pub radius_m: f32,
    pub recovery_m_per_s: f32,
    pub return_rate: f32,
    pub snap_angle: f32,
}

impl Default for EyeRules {
    fn default() -> Self {
        Self {
            join_m: 5.0,
            lines_to_eyes: 12.0,
            zoom_step: 0.9,
            turn_per_pixel: 0.002,
            initial_pitch: 15_f32.to_radians(),
            near_pitch: [-80_f32.to_radians(), 80_f32.to_radians()],
            far_pitch: [12_f32.to_radians(), 86_f32.to_radians()],
            pitch_blend_m: [3.0, 8.0],
            shoulder_m: Vec2::new(0.45, 0.15),
            shoulder_range_m: [1.5, 6.0, 12.0],
            first_person_forward_m: 0.10,
            hide_m: 0.6,
            close_m: 8.0,
            radius_m: 0.11,
            recovery_m_per_s: 6.0,
            return_rate: 10.0,
            snap_angle: 0.005,
        }
    }
}

/// A rule or a value given during play that would leave the eye undefined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EyeError {
    Zoom,
    Angles,
    Distances,
    Motion,
    /// A value given during play. The eye is left as it was.
    Input,
}

impl std::fmt::Display for EyeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Zoom => "eye zoom needs positive length and lines and a step strictly between zero and one",
            Self::Angles => "eye needs finite yaw and a starting pitch within ordered pitch limits of at most a quarter turn",
            Self::Distances => "eye distances must be finite, nonnegative and have increasing fade ranges",
            Self::Motion => "eye recovery and return rates and snap angle must be positive and sensitivity nonnegative",
            Self::Input => {
                "eye input not finite or out of range (time, maximum, scale or clear fraction)"
            }
        })
    }
}

impl std::error::Error for EyeError {}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn positive(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

fn nonnegative(value: f32) -> bool {
    value.is_finite() && value >= 0.0
}

/// Refuses a value given during play before it reaches the eye's state.
fn require(usable: bool) -> Result<(), EyeError> {
    usable.then_some(()).ok_or(EyeError::Input)
}

impl EyeRules {
    fn validate(self) -> Result<(), EyeError> {
        if !(positive(self.join_m)
            && positive(self.lines_to_eyes)
            && self.zoom_step > 0.0
            && self.zoom_step < 1.0
            && positive(self.power()))
        {
            return Err(EyeError::Zoom);
        }
        let [start, end] = self.pitch_blend_m;
        let [full, fade, gone] = self.shoulder_range_m;
        if !self.shoulder_m.is_finite()
            || !positive(self.hide_m)
            || ![
                start,
                end,
                full,
                fade,
                gone,
                self.first_person_forward_m,
                self.close_m,
                self.radius_m,
            ]
            .into_iter()
            .all(nonnegative)
            || start >= end
            || full == 0.0
            || full > fade
            || fade >= gone
        {
            return Err(EyeError::Distances);
        }
        let valid = |[lo, hi]: [f32; 2]| lo >= -PI / 2.0 && lo <= hi && hi <= PI / 2.0;
        let [lo, hi] = self.limits(self.join_m);
        if !valid(self.near_pitch)
            || !valid(self.far_pitch)
            || !(lo..=hi).contains(&self.initial_pitch)
        {
            return Err(EyeError::Angles);
        }
        if !nonnegative(self.turn_per_pixel)
            || !positive(self.return_rate)
            || !positive(self.recovery_m_per_s)
            || !positive(self.snap_angle)
        {
            return Err(EyeError::Motion);
        }
        Ok(())
    }

    fn limits(self, arm: f32) -> [f32; 2] {
        let [start, end] = self.pitch_blend_m;
        let t = ease((arm - start) / (end - start));
        // Weighted, not `near + t * (far - near)`: rounding must not cross the two limits.
        std::array::from_fn(|i| (1.0 - t) * self.near_pitch[i] + t * self.far_pitch[i])
    }

    // Match the slopes of the two curves at the join.
    fn power(self) -> f32 {
        -self.lines_to_eyes * self.zoom_step.ln()
    }

    fn zoom(self, arm: f32, lines: f32) -> f32 {
        if lines == 0.0 {
            return arm;
        }
        // Add in wheel coordinates so a fractional line can cross the join.
        let ratio = arm / self.join_m;
        let before = if ratio > 1.0 {
            ratio.log(self.zoom_step)
        } else {
            self.lines_to_eyes * (1.0 - ratio.powf(self.power().recip()))
        };
        let after = before + lines;
        if after >= self.lines_to_eyes * (1.0 - 8.0 * f32::EPSILON) {
            0.0
        } else if after >= 0.0 {
            self.join_m * (1.0 - after / self.lines_to_eyes).powf(self.power())
        } else {
            self.join_m * self.zoom_step.powf(after)
        }
    }
}

/// Radians of yaw and pitch.
#[derive(Clone, Copy, Debug, Default)]
struct Gaze {
    yaw: f32,
    pitch: f32,
}

impl Gaze {
    /// Turned by mouse motion, refused if that leaves no finite direction.
    fn turned(self, mouse: Vec2, per_pixel: f32) -> Result<Self, EyeError> {
        let to = Self {
            yaw: self.yaw - mouse.x * per_pixel,
            pitch: self.pitch + mouse.y * per_pixel,
        };
        require(to.yaw.is_finite() && to.pitch.is_finite())?;
        Ok(to)
    }
}

/// Keep one per character camera. The game owns input, geometry and the transform.
/// Each frame it zooms, then either looks aside (free-look button down) or looks
/// ahead again and turns.
#[derive(Clone, Debug)]
pub struct Eye {
    rules: EyeRules,
    /// Where the walk goes on to.
    way: Gaze,
    /// How far the eye looks away from the way: only during a look aside and on the way back.
    aside: Gaze,
    arm_m: f32,
    limited_m: Option<f32>,
}

impl Eye {
    /// Start behind a character facing `yaw`, with the same axes as the orbit rig.
    pub fn behind(yaw: f32, rules: EyeRules) -> Result<Self, EyeError> {
        rules.validate()?;
        if !yaw.is_finite() {
            return Err(EyeError::Angles);
        }
        Ok(Self {
            rules,
            way: Gaze {
                yaw,
                pitch: rules.initial_pitch,
            },
            aside: Gaze::default(),
            arm_m: rules.join_m,
            limited_m: None,
        })
    }

    /// Requested distance, unaffected by obstructions.
    pub fn arm_m(&self) -> f32 {
        self.arm_m
    }

    /// Requested yaw and pitch of the view, before floor lift.
    pub fn angles(&self) -> (f32, f32) {
        (
            self.way.yaw + self.aside.yaw,
            self.way.pitch + self.aside.pitch,
        )
    }

    /// The direction of travel, also while the eye looks elsewhere.
    pub fn way_yaw(&self) -> f32 {
        self.way.yaw
    }

    /// Apply wheel lines (positive inward), up to a nonnegative maximum distance.
    pub fn zoom(&mut self, lines: f32, max_m: f32) -> Result<(), EyeError> {
        require(lines.is_finite() && max_m >= 0.0)?;
        let arm_m = self.rules.zoom(self.arm_m, lines).min(max_m);
        require(arm_m.is_finite())?;
        self.arm_m = arm_m;
        self.keep_within_the_pitch();
        Ok(())
    }

    /// Steer with mouse motion: the way of travel turns with the view.
    pub fn turn(&mut self, mouse: Vec2) -> Result<(), EyeError> {
        self.way = self.way.turned(mouse, self.rules.turn_per_pixel)?;
        self.keep_within_the_pitch();
        Ok(())
    }

    /// Look away with mouse motion while the free-look button is down. The way of travel holds.
    pub fn look_aside(&mut self, mouse: Vec2) -> Result<(), EyeError> {
        self.aside = self.aside.turned(mouse, self.rules.turn_per_pixel)?;
        self.keep_within_the_pitch();
        Ok(())
    }

    /// Call on frames without the free-look button: the view eases back to the way of travel,
    /// at once with reduced motion. `seconds` is the elapsed time, zero while paused.
    pub fn look_ahead_again(&mut self, seconds: f32, reduced: bool) -> Result<(), EyeError> {
        require(nonnegative(seconds))?;
        let turn = (self.aside.yaw + PI).rem_euclid(TAU) - PI;
        let nod = self.aside.pitch;
        self.aside = if reduced || turn.abs().max(nod.abs()) < self.rules.snap_angle {
            Gaze::default()
        } else {
            let left = 1.0 - response(self.rules.return_rate, seconds);
            Gaze {
                yaw: turn * left,
                pitch: nod * left,
            }
        };
        Ok(())
    }

    /// Both the way and the view stay within the pitch limits of the distance.
    fn keep_within_the_pitch(&mut self) {
        let [lo, hi] = self.rules.limits(self.arm_m);
        let seen = (self.way.pitch + self.aside.pitch).clamp(lo, hi);
        self.way.pitch = self.way.pitch.clamp(lo, hi);
        self.aside.pitch = seen - self.way.pitch;
    }

    /// Place from an eye-height pivot. Supply positive world units per metre.
    /// `sweep(from, to, radius)` returns the clear fraction in 0..=1, zero for a
    /// ball that starts inside an obstacle. `floor` returns the minimum eye Y at
    /// the target, if any: `None` where a roof overhead should stay overhead.
    /// Both use world units. Pass nonnegative elapsed seconds, zero while paused.
    pub fn position(
        &mut self,
        pivot: Vec3,
        units_per_m: f32,
        mut sweep: impl FnMut(Vec3, Vec3, f32) -> f32,
        floor: impl FnOnce(Vec3) -> Option<f32>,
        seconds: f32,
        reduced: bool,
    ) -> Result<Transform, EyeError> {
        require(pivot.is_finite() && positive(units_per_m) && nonnegative(seconds))?;
        let rules = self.rules;
        let (yaw, pitch) = self.angles();
        let turn = Quat::from_rotation_y(yaw);
        let mut rotation = turn * Quat::from_rotation_x(-pitch);
        let [full, fade, gone] = rules.shoulder_range_m;
        let offset =
            rules.shoulder_m * ease(self.arm_m / full) * ease((gone - self.arm_m) / (gone - fade));
        let shift = (turn * Vec3::X * offset.x + Vec3::Y * offset.y) * units_per_m;
        let behind =
            self.arm_m - rules.first_person_forward_m * (1.0 - ease(self.arm_m / rules.hide_m));
        let mut wanted = pivot + shift + rotation * Vec3::Z * (behind * units_per_m);
        let radius = units_per_m * rules.radius_m;
        let mut clear_share = |to: Vec3| {
            let share = sweep(pivot, to, radius);
            require((0.0..=1.0).contains(&share)).map(|()| share)
        };
        let mut way = (self.arm_m <= rules.close_m)
            .then(|| clear_share(wanted))
            .transpose()?;
        if way.is_none_or(|share| share >= 1.0)
            && let Some(y) = floor(wanted)
        {
            require(y.is_finite())?;
            if y > wanted.y {
                wanted.y = y;
                let back = wanted - pivot - shift;
                rotation = turn * Quat::from_rotation_x(-back.y.atan2(back.xz().length()));
                way = None;
            }
        }
        let length = pivot.distance(wanted) / units_per_m;
        require(length.is_finite())?;
        let clear = length * way.map_or_else(|| clear_share(wanted), Ok)?;
        let distance = match self.limited_m {
            Some(last) if !reduced => clear.min(last + rules.recovery_m_per_s * seconds),
            _ => clear,
        };
        self.limited_m = (distance < length).then_some(distance);
        let share = if length > 0.0 { distance / length } else { 0.0 };
        Ok(Transform::from_translation(pivot.lerp(wanted, share)).with_rotation(rotation))
    }

    /// Hide the local body when zoom or an obstacle puts the camera inside it.
    pub fn hides_figure(&self) -> bool {
        self.arm_m < self.rules.hide_m || self.limited_m.is_some_and(|d| d < self.rules.hide_m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eye() -> Eye {
        Eye::behind(0.0, EyeRules::default()).unwrap()
    }

    fn clear(_: Vec3, _: Vec3, _: f32) -> f32 {
        1.0
    }

    fn place(eye: &mut Eye, sweep: impl FnMut(Vec3, Vec3, f32) -> f32) -> Transform {
        eye.position(Vec3::ZERO, 2.0, sweep, |_| None, 0.05, false)
            .unwrap()
    }

    fn come_back(eye: &mut Eye) {
        for _ in 0..60 {
            eye.look_ahead_again(0.05, false).unwrap();
        }
    }

    #[test]
    fn twelve_steps_in_reach_the_eyes_and_twelve_back_reach_the_join() {
        let mut eye = eye();
        let start = eye.arm_m();
        for _ in 0..12 {
            eye.zoom(1.0, 100.0).unwrap();
        }
        assert_eq!(eye.arm_m(), 0.0);
        assert!(eye.hides_figure());
        for _ in 0..12 {
            eye.zoom(-1.0, 100.0).unwrap();
        }
        assert!((eye.arm_m() - start).abs() < 1e-4);
    }

    #[test]
    fn fractional_lines_combine_across_a_custom_join_with_matching_slopes() {
        let rules = EyeRules {
            join_m: 4.0,
            lines_to_eyes: 8.0,
            ..default()
        };
        let mut eye = Eye::behind(0.0, rules).unwrap();
        eye.zoom(-1.25, 100.0).unwrap();
        for _ in 0..5 {
            eye.zoom(0.5, 100.0).unwrap();
        }
        assert!((eye.arm_m() - rules.zoom(4.0, 1.25)).abs() < 1e-5);
        assert!((rules.zoom(4.0, -0.01) + rules.zoom(4.0, 0.01) - 8.0).abs() < 2e-5);
    }

    #[test]
    fn the_eye_moves_forward_at_both_pitch_limits_and_the_shoulder_fades_out() {
        for sign in [-1.0, 1.0] {
            let mut eye = eye();
            eye.zoom(12.0, 100.0).unwrap();
            eye.turn(Vec2::Y * sign * 10000.0).unwrap();
            let at = place(&mut eye, clear);
            assert!(at.translation.distance(*at.forward() * 0.2) < 1e-5);
            assert!((eye.angles().1.to_degrees() - sign * 80.0).abs() < 1e-4);
            eye.zoom(-12.0, 100.0).unwrap();
            let at = place(&mut eye, clear);
            assert!((at.translation.x - 0.9).abs() < 1e-5);
            eye.zoom(-100.0, 30.0).unwrap();
            let at = place(&mut eye, clear);
            assert_eq!(at.translation.x, 0.0);
        }
    }

    #[test]
    fn a_fixed_far_pitch_holds_through_the_whole_zoom_transition() {
        let rules = EyeRules {
            far_pitch: [45_f32.to_radians(); 2],
            ..default()
        };
        let mut eye = Eye::behind(0.0, rules).unwrap();
        for (lines, steps) in [(-0.05, 200), (0.05, 400)] {
            for _ in 0..steps {
                eye.zoom(lines, 100.0).unwrap();
            }
        }
        eye.zoom(-100.0, rules.pitch_blend_m[1]).unwrap();
        assert_eq!(eye.angles().1, 45_f32.to_radians());
    }

    fn wall(from: Vec3, to: Vec3, radius: f32) -> f32 {
        if to.z + radius > 0.6 {
            (0.6 - radius - from.z) / (to.z - from.z)
        } else {
            1.0
        }
    }

    #[test]
    fn the_scaled_eye_stops_before_a_wall_from_every_angle() {
        for degrees in (0..360).step_by(5) {
            for n in 0..=24 {
                let mut eye = eye();
                eye.way.yaw = (degrees as f32).to_radians();
                eye.arm_m = n as f32 * 0.5;
                let at = eye
                    .position(Vec3::Y, 2.0, wall, |_| None, 0.0, false)
                    .unwrap();
                assert!(at.translation.z + 2.0 * eye.rules.radius_m <= 0.60001);
            }
        }
    }

    #[test]
    fn a_low_lintel_above_the_head_leaves_room_to_look_up() {
        let mut eye = eye();
        eye.arm_m = 2.0;
        eye.way.pitch = -10_f32.to_radians();
        let lintel = |from: Vec3, to: Vec3, radius: f32| {
            let underside = from.y + 0.14;
            if from.y + radius > underside {
                // A ball that starts inside the lintel cannot move.
                0.0
            } else if to.y + radius > underside {
                (underside - radius - from.y) / (to.y - from.y)
            } else {
                1.0
            }
        };
        let pivot = Vec3::Y * 1.7;
        let at = eye
            .position(pivot, 1.0, lintel, |_| None, 0.05, false)
            .unwrap();
        assert!(at.translation.distance(pivot) > 1.9);
    }

    #[test]
    fn a_close_wall_beats_the_roof_and_releasing_it_preserves_zoom() {
        let mut eye = eye();
        let start = eye.arm_m();
        let at = eye
            .position(
                Vec3::ZERO,
                2.0,
                wall,
                |_| panic!("roof queried"),
                0.0,
                false,
            )
            .unwrap();
        assert!(eye.hides_figure());
        eye.way.yaw = PI;
        let next = place(&mut eye, wall);
        assert!((next.translation.length() - at.translation.length() - 0.6).abs() < 0.001);
        let back = eye
            .position(Vec3::ZERO, 2.0, wall, |_| None, 0.05, true)
            .unwrap();
        assert!(back.translation.length() >= 2.0 * start);
        assert!(!eye.hides_figure());
        assert_eq!(eye.arm_m(), start);
    }

    #[test]
    fn a_wide_view_sweeps_the_lifted_path_over_a_roof() {
        let mut eye = eye();
        eye.zoom(-100.0, 30.0).unwrap();
        assert_eq!(eye.arm_m(), 30.0);
        let sweep = |_: Vec3, to: Vec3, _: f32| if to.y >= 50.0 { 0.5 } else { 1.0 };
        let at = eye
            .position(Vec3::ZERO, 1.0, sweep, |_| Some(50.0), 0.0, false)
            .unwrap();
        assert!((at.translation.y - 25.0).abs() < 1e-4);
        assert!(at.forward().dot(-at.translation.normalize()) > 0.999);
    }

    #[test]
    fn a_look_aside_keeps_the_way_and_comes_back_the_short_way_round() {
        let mut eye = Eye::behind(3.0, EyeRules::default()).unwrap();
        let start = eye.angles();
        eye.look_aside(Vec2::new(-500.0, 200.0)).unwrap();
        assert_eq!(eye.way_yaw(), 3.0);
        assert!((eye.angles().0 - 4.0).abs() < 1e-5);
        eye.look_ahead_again(0.05, false).unwrap();
        let (yaw, _) = eye.angles();
        assert!(yaw < 4.0 && yaw > 3.0 && eye.way_yaw() == 3.0);
        come_back(&mut eye);
        assert_eq!(eye.angles(), start);

        eye.look_aside(Vec2::X * 2000.0).unwrap();
        eye.look_ahead_again(0.05, false).unwrap();
        let (yaw, _) = eye.angles();
        assert!(yaw > 3.0 && yaw < 3.0 + PI, "round by the near side");
        come_back(&mut eye);
        assert_eq!(eye.angles(), start);

        eye.look_aside(Vec2::X * 100.0).unwrap();
        eye.look_ahead_again(0.0, true).unwrap();
        assert_eq!(eye.angles(), start);
    }

    #[test]
    fn the_mouse_steers_at_once_after_a_look_aside() {
        let mut eye = eye();
        eye.look_aside(Vec2::X * 500.0).unwrap();
        for _ in 0..60 {
            eye.look_ahead_again(1.0 / 60.0, false).unwrap();
            eye.turn(Vec2::X * 5.0).unwrap();
        }
        assert!((eye.way_yaw() + 300.0 * eye.rules.turn_per_pixel).abs() < 1e-4);
        assert_eq!(eye.angles().0, eye.way_yaw());
    }

    #[test]
    fn the_wheel_during_a_look_aside_does_not_hold_the_eye_there() {
        for (first, pitch, then, back_at) in
            [(0.0, 0.0, -5.0, 12.0), (-30.0, 86.0_f32, 40.0, 80.0)]
        {
            let mut eye = eye();
            eye.zoom(first, 500.0).unwrap();
            eye.way.pitch = pitch.to_radians();
            eye.look_aside(Vec2::X * 300.0).unwrap();
            eye.zoom(then, 500.0).unwrap();
            come_back(&mut eye);
            assert_eq!(eye.angles().0, 0.0);
            assert!((eye.angles().1.to_degrees() - back_at).abs() < 1e-3);
        }
    }

    #[test]
    fn zooming_out_and_in_again_does_not_restore_a_refused_pitch() {
        let mut eye = eye();
        eye.way.pitch = 0.0;
        eye.look_aside(Vec2::X * 300.0).unwrap();
        eye.zoom(-5.0, 500.0).unwrap();
        eye.zoom(5.0, 500.0).unwrap();
        come_back(&mut eye);
        assert!((eye.angles().1.to_degrees() - 12.0).abs() < 1e-3);
    }

    #[test]
    fn the_wheel_does_not_nod_an_eye_that_looks_aside() {
        let mut eye = eye();
        eye.way.pitch = 0.0;
        let down = 30_f32.to_radians() / eye.rules.turn_per_pixel;
        eye.look_aside(Vec2::Y * down).unwrap();
        for _ in 0..5 {
            eye.zoom(-1.0, 500.0).unwrap();
            assert!((eye.angles().1.to_degrees() - 30.0).abs() < 1e-3);
        }
    }

    #[test]
    fn unusable_mouse_wheel_and_time_are_refused_and_change_nothing() {
        let mut eye = eye();
        let before = (eye.angles(), eye.arm_m());
        let refused = Err(EyeError::Input);
        assert_eq!(eye.turn(Vec2::new(f32::NAN, 0.0)), refused);
        assert_eq!(eye.look_aside(Vec2::new(0.0, f32::INFINITY)), refused);
        assert_eq!(eye.zoom(f32::NAN, 100.0), refused);
        assert_eq!(eye.zoom(1.0, -1.0), refused);
        assert_eq!(eye.zoom(1.0, f32::NAN), refused);
        assert_eq!(eye.look_ahead_again(f32::NAN, false), refused);
        assert_eq!(eye.look_ahead_again(-1.0, false), refused);
        assert_eq!((eye.angles(), eye.arm_m()), before);
    }

    #[test]
    fn unusable_placement_input_is_refused_and_the_next_frame_is_finite() {
        let mut eye = eye();
        for (pivot, units, share, floor, seconds) in [
            (Vec3::NAN, 1.0, 1.0, None, 0.0),
            (Vec3::ZERO, 0.0, 1.0, None, 0.0),
            (Vec3::ZERO, -1.0, 1.0, None, 0.0),
            (Vec3::ZERO, f32::NAN, 1.0, None, 0.0),
            (Vec3::ZERO, 1.0, f32::NAN, None, 0.0),
            (Vec3::ZERO, 1.0, -0.5, None, 0.0),
            (Vec3::ZERO, 1.0, 1.0, Some(f32::NAN), 0.0),
            (Vec3::ZERO, 1.0, 1.0, None, -0.1),
        ] {
            let at = eye.position(pivot, units, |_, _, _| share, |_| floor, seconds, false);
            assert_eq!(
                at,
                Err(EyeError::Input),
                "{pivot} {units} {share} {floor:?}"
            );
        }
        let at = place(&mut eye, clear);
        assert!(at.translation.is_finite() && at.rotation.is_finite());
    }

    #[test]
    fn invalid_zoom_and_degenerate_fades_are_refused() {
        let bad = EyeRules {
            zoom_step: 1.0,
            ..default()
        };
        assert_eq!(Eye::behind(0.0, bad).unwrap_err(), EyeError::Zoom);
        let bad = EyeRules {
            shoulder_range_m: [1.0; 3],
            ..default()
        };
        assert_eq!(Eye::behind(0.0, bad).unwrap_err(), EyeError::Distances);
    }
}
