//! The four-tyre ground fit: where a car stands on a height field and how it tilts, with the
//! suspension travel that is left for each wheel.

use bevy::math::{Mat3, Quat, Vec2, Vec3, Vec3Swizzles};

use crate::rules::Chassis;

/// How far above the hull's origin the crest probes sit, in metres.
const CREST_HEIGHT: f32 = 0.25;

/// The pose that keeps the car's heading and nothing of its tilt.
pub fn heading(rotation: Quat) -> Quat {
    let forward = rotation * Vec3::Z;
    Quat::from_rotation_y(forward.x.atan2(forward.z))
}

/// The pose a hull takes on the ground: its tilt, its height, and where each tyre touches.
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub rotation: Quat,
    /// The height of the hull's origin.
    pub height: f32,
    tire_heights: [f32; 4],
}

impl Contact {
    /// The hull's up, which the ground tilts.
    pub fn up(&self) -> Vec3 {
        self.rotation * Vec3::Y
    }

    /// Each wheel's offset from its rest position, in model units: the travel the hull's height
    /// leaves it, within the chassis's `wheel_travel`.
    pub fn suspension(&self, chassis: &Chassis) -> [Vec3; 4] {
        let local_up = self.rotation.inverse() * Vec3::Y / chassis.scale;
        self.tire_heights.map(|y| {
            local_up * (y - self.height).clamp(-chassis.wheel_travel, chassis.wheel_travel)
        })
    }
}

/// Where a hull of `chassis` centred on `center` facing `yaw` stands on `height_at`: tilted to
/// the four tyres, high enough to clear the crests between the axles.
pub fn sample(
    chassis: &Chassis,
    center: Vec2,
    yaw: Quat,
    height_at: impl Fn(Vec2) -> f32,
) -> Contact {
    let tires = chassis.tires.map(|p| Vec3::from(p) * chassis.scale);
    let [fr, fl, rr, rl] = tires.map(|p| height_at(center + (yaw * p).xz()));
    let pitch = ((fr + fl) - (rr + rl)) / (2.0 * (tires[0].z - tires[2].z));
    let bank = ((fl + rl) - (fr + rr)) / (2.0 * (tires[1].x - tires[0].x));
    let forward = (yaw * Vec3::Z + Vec3::Y * pitch).normalize();
    let up = forward.cross(yaw * Vec3::X + Vec3::Y * bank).normalize();
    let rotation = Quat::from_mat3(&Mat3::from_cols(up.cross(forward), up, forward));

    // Fit the tilted footprint a second time, then spend limited suspension
    // travel on differences between the four contact heights.
    let root_height = |p: Vec3| {
        let p = rotation * p;
        height_at(center + p.xz()) - p.y + chassis.clearance
    };
    let tire_heights = tires.map(root_height);
    let average = tire_heights.iter().sum::<f32>() * 0.25;
    let high = tire_heights.into_iter().fold(average, f32::max);
    let mut height = average.max(high - chassis.wheel_travel);
    // The chassis must also clear crests between the axles.
    for [x, z] in chassis.crest_probes {
        height = height.max(root_height(Vec3::new(x, CREST_HEIGHT, z)));
    }
    Contact {
        rotation,
        height,
        tire_heights,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHASSIS: Chassis = Chassis::TEST;

    #[test]
    fn four_tires_touch_a_banked_slope_without_the_hull_staying_level() {
        let surface = |p: Vec2| 0.29 * p.x + 0.42 * p.y;
        let fit = sample(&CHASSIS, Vec2::ZERO, Quat::IDENTITY, surface);
        assert!(fit.up().dot(Vec3::new(-0.29, 1.0, -0.42).normalize()) > 0.99999);
        for (tire, suspension) in CHASSIS.tires.into_iter().zip(fit.suspension(&CHASSIS)) {
            let foot = Vec3::Y * fit.height
                + fit.rotation * ((Vec3::from(tire) + suspension) * CHASSIS.scale);
            assert!((foot.y - surface(foot.xz()) - CHASSIS.clearance).abs() < 0.001);
        }
    }

    #[test]
    fn heading_is_the_yaw_of_a_tilted_pose() {
        let rotation = Quat::from_rotation_y(0.7) * Quat::from_rotation_x(0.2);
        let facing = heading(rotation) * Vec3::Z;
        assert!((facing.x.atan2(facing.z) - 0.7).abs() < 1e-5);
        assert_eq!(facing.y, 0.0);
    }

    #[test]
    fn flat_ground_gives_a_level_pose_at_the_clearance() {
        let yaw = Quat::from_rotation_y(0.4);
        let fit = sample(&CHASSIS, Vec2::new(5.0, -3.0), yaw, |_| 3.0);
        assert!((fit.rotation * Vec3::Z - yaw * Vec3::Z).length() < 1e-5);
        assert!((fit.up() - Vec3::Y).length() < 1e-5);
        assert!((fit.height - (3.0 + CHASSIS.clearance)).abs() < 1e-5);
        for offset in fit.suspension(&CHASSIS) {
            assert!(offset.length() < 1e-5, "{offset}");
        }
    }

    #[test]
    fn a_crest_between_the_axles_lifts_the_hull() {
        // The middle probe sits `CREST_HEIGHT` over the hull's origin: the hull must ride the
        // bump's top, less that, plus the clearance. The tyres, over a metre away, see flat ground.
        let bump = |p: Vec2| if p.length() < 0.3 { 0.5 } else { 0.0 };
        let flat = sample(&CHASSIS, Vec2::ZERO, Quat::IDENTITY, |_| 0.0);
        let crest = sample(&CHASSIS, Vec2::ZERO, Quat::IDENTITY, bump);
        let expected = 0.5 - CREST_HEIGHT + CHASSIS.clearance;
        assert!(crest.height >= expected - 1e-5);
        assert!((crest.height - expected).abs() < 1e-5);
        assert!(flat.height < crest.height);
    }

    #[test]
    fn suspension_stays_within_the_wheel_travel() {
        // A 3 m step under the front left tyre alone.
        let step = |p: Vec2| if p.x > 0.5 && p.y > 0.5 { 3.0 } else { 0.0 };
        let fit = sample(&CHASSIS, Vec2::ZERO, Quat::IDENTITY, step);
        let limit = CHASSIS.wheel_travel / CHASSIS.scale;
        let lengths = fit.suspension(&CHASSIS).map(|offset| offset.length());
        assert!(
            lengths.iter().all(|&length| length <= limit + 1e-6),
            "{lengths:?}"
        );
        assert!(
            lengths.iter().any(|&length| length > limit - 1e-4),
            "{lengths:?}"
        );
    }
}
