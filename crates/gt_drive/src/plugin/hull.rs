//! The hull test: a box on the ground plane against posed pillars.
//!
//! The maths gives the same bits for the same inputs: keep each expression and its order.

use bevy::prelude::*;

use super::contact;

/// A pillar posed in the world: a post of a given radius standing between two heights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PosedPillar {
    /// The pillar's foot position.
    pub center: Vec3,
    /// Its radius, already scaled.
    pub radius: f32,
    /// The absolute height of its bottom.
    pub bottom: f32,
    /// The absolute height of its top.
    pub top: f32,
}

/// Whether a hull posed at `at` would stand in one of `posts`: it rides over what is lower than
/// `step` above its underside and passes under what is higher than its `height`. The underside
/// is measured along the hull's own up, so a tilted hull lifts one end and lowers the other.
pub fn hull_blocked(
    at: &Transform,
    half_extents: Vec2,
    (step, height): (f32, f32),
    posts: impl IntoIterator<Item = PosedPillar>,
) -> bool {
    let heading = contact::heading(at.rotation);
    let world_to_vehicle = heading.inverse();
    let up = at.rotation * Vec3::Y;
    posts.into_iter().any(|pillar| {
        let local = (world_to_vehicle * (pillar.center - at.translation)).xz();
        if (local.abs() - half_extents)
            .max(Vec2::ZERO)
            .length_squared()
            >= pillar.radius.powi(2)
        {
            return false;
        }
        let p = local.clamp(-half_extents, half_extents);
        let offset = heading * Vec3::new(p.x, 0.0, p.y);
        let base = at.translation.y - up.dot(offset) / up.y;
        pillar.top > base + step && pillar.bottom < base + height
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Chassis;

    const HALF: Vec2 = Vec2::new(Chassis::TEST.half_extents[0], Chassis::TEST.half_extents[1]);
    const HEIGHT: f32 = Chassis::TEST.height;
    const STEP: f32 = 0.4;

    /// A post 0.35 m wide from `bottom` to `top`, standing at `center`.
    fn post(center: Vec3, bottom: f32, top: f32) -> PosedPillar {
        PosedPillar {
            center,
            radius: 0.35,
            bottom,
            top,
        }
    }

    fn blocked(at: &Transform, posts: &[PosedPillar]) -> bool {
        hull_blocked(at, HALF, (STEP, HEIGHT), posts.iter().copied())
    }

    #[test]
    fn vehicle_stops_at_obstacles_but_clears_their_high_and_low_edges() {
        let at = Transform::default().with_rotation(Quat::from_rotation_y(0.5));
        let forward = at.rotation * Vec3::Z;
        // A post one metre tall from its foot, `distance` ahead and `height` up.
        let placed = |height: f32, distance: f32| {
            let foot = forward * distance + Vec3::Y * height;
            post(foot, foot.y, foot.y + 1.0)
        };
        assert!(blocked(&at, &[placed(0.0, HALF.y + 0.2)]));
        for (height, distance) in [(-0.7, 0.0), (HEIGHT + 0.1, 0.0), (0.0, 3.2)] {
            assert!(!blocked(&at, &[placed(height, distance)]));
        }
    }

    #[test]
    fn a_post_beside_the_hull_blocks_only_inside_the_footprint_distance() {
        let at = Transform::default();
        let tall = |center| post(center, -1.0, 5.0);
        for (gap, expected) in [(0.34, true), (0.36, false)] {
            assert_eq!(blocked(&at, &[tall(Vec3::Z * (HALF.y + gap))]), expected);
            assert_eq!(blocked(&at, &[tall(Vec3::X * (HALF.x + gap))]), expected);
            assert_eq!(
                blocked(&at, &[tall(Vec3::NEG_X * (HALF.x + gap))]),
                expected
            );
        }
        // Past a corner it is the diagonal that counts.
        let corner = Vec3::new(HALF.x + 0.25, 0.0, HALF.y + 0.25);
        assert!(!blocked(&at, &[tall(corner)]));
        let corner = Vec3::new(HALF.x + 0.2, 0.0, HALF.y + 0.2);
        assert!(blocked(&at, &[tall(corner)]));
    }

    #[test]
    fn a_tilted_hull_measures_the_base_along_its_own_up() {
        // Nose down by 0.3 rad: the underside is 0.8 m below the origin at the nose and 0.8 m
        // above it at the tail.
        let at = Transform::default().with_rotation(Quat::from_rotation_x(0.3));
        let low = |z: f32| post(Vec3::new(0.0, 0.0, z), -1.0, 0.1);
        assert!(blocked(&at, &[low(HALF.y + 0.1)]), "under the nose");
        assert!(!blocked(&at, &[low(-HALF.y - 0.1)]), "under the tail");
        // The same post is stepped over by a level hull anywhere.
        let level = Transform::default();
        assert!(!blocked(&level, &[low(HALF.y + 0.1)]));
        assert!(!blocked(&level, &[low(-HALF.y - 0.1)]));
    }

    #[test]
    fn no_posts_block_nothing() {
        assert!(!blocked(&Transform::default(), &[]));
    }
}
