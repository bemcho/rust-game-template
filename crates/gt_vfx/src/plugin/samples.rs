//! Test data the bends' and the mesh's tests share.

use bevy::math::{Vec2, Vec3};

use super::{Bounds, Deformation, Footprint};

/// A box 2 m wide, 1.8 m tall and 5 m long, standing on the ground plane.
pub(super) fn bounds() -> Bounds {
    Bounds {
        min: Vec3::new(-1.0, 0.0, -2.5),
        max: Vec3::new(1.0, 1.8, 2.5),
    }
}

/// One of each deformation, placed over the test box so that part of
/// every lattice is touched and part is not.
pub(super) fn deformations() -> [Deformation; 4] {
    [
        Deformation::Squash {
            footprint: Footprint {
                center: Vec2::new(0.0, 2.0),
                radius: 1.5,
            },
            top: 1.8,
            ground: 0.0,
        },
        Deformation::Twist {
            origin: Vec3::new(0.0, 0.9, -2.5),
            axis: Vec3::Z,
            len: 5.0,
            turns: 1.25,
        },
        Deformation::Sag {
            center: Vec3::new(0.9, 0.35, 1.6),
            depth: 0.5,
        },
        Deformation::Scorch {
            amount: 0.8,
            seed: 7,
        },
    ]
}
