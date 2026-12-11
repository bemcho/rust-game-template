//! Posing a wheel pivot on the car.

use bevy::prelude::*;

/// Springs a wheel pivot from its `rest` position, rolls it, and steers it if it is a front
/// wheel. `gear` is the steering angle, the roll and the suspension offsets of the four wheels;
/// slots 0 and 1 are the front wheels, right then left.
pub fn pose_wheel(transform: &mut Transform, slot: usize, rest: Vec3, gear: (f32, f32, [Vec3; 4])) {
    let (steer, roll, suspension) = gear;
    let steer = if slot < 2 { steer } else { 0.0 };
    transform.translation = rest + suspension[slot];
    transform.rotation = Quat::from_rotation_y(steer) * Quat::from_rotation_x(roll);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUSPENSION: [Vec3; 4] = [
        Vec3::new(0.0, 0.01, 0.0),
        Vec3::new(0.0, 0.02, 0.0),
        Vec3::new(0.0, 0.03, 0.0),
        Vec3::new(0.0, 0.04, 0.0),
    ];

    #[test]
    fn front_wheels_steer_and_rear_wheels_do_not() {
        let (steer, roll) = (0.3, 1.1);
        for slot in 0..4 {
            let mut transform = Transform::default();
            pose_wheel(&mut transform, slot, Vec3::ZERO, (steer, roll, SUSPENSION));
            let steered = if slot < 2 { steer } else { 0.0 };
            assert_eq!(
                transform.rotation,
                Quat::from_rotation_y(steered) * Quat::from_rotation_x(roll)
            );
        }
    }

    #[test]
    fn the_suspension_offsets_the_rest_position() {
        let rest = Vec3::new(0.5, 0.2, -1.0);
        for (slot, offset) in SUSPENSION.into_iter().enumerate() {
            let mut transform = Transform::default();
            pose_wheel(&mut transform, slot, rest, (0.0, 0.0, SUSPENSION));
            assert_eq!(transform.translation, rest + offset);
        }
    }
}
