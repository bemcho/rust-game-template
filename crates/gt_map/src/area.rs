/// The world square a map shows. World points are (x, z) metres; a map share is
/// 0..1 across the square, so +X is right and -Z is up, unless `turned`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapArea {
    /// World (x, z) of the least corner: the top left, or turned the bottom
    /// right.
    pub min: [f32; 2],
    /// The side, in metres.
    pub size: f32,
    /// Seen turned half round: +X to the left and +Z up.
    pub turned: bool,
}

impl MapArea {
    /// The square of side `size` centred on the world origin.
    pub fn centred(size: f32) -> Self {
        Self {
            min: [-size / 2.0; 2],
            size,
            turned: false,
        }
    }

    /// An error names the field that is not usable, and its value.
    pub fn validate(&self) -> Result<(), String> {
        // The size first: `centred` derives `min` from it.
        if !(self.size.is_finite() && self.size > 0.0) {
            return Err(format!(
                "MapArea.size must be finite and above 0, not {}",
                self.size
            ));
        }
        if !self.min.iter().all(|v| v.is_finite()) {
            return Err(format!("MapArea.min must be finite, not {:?}", self.min));
        }
        Ok(())
    }

    /// The map share of a world point. Not clamped: a point off the map has a
    /// share outside 0..1.
    pub fn to_share(&self, world: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| {
            if self.turned {
                (self.min[i] + self.size - world[i]) / self.size
            } else {
                (world[i] - self.min[i]) / self.size
            }
        })
    }

    /// The world point at a map share: the inverse of [`Self::to_share`].
    pub fn to_world(&self, share: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| {
            if self.turned {
                self.min[i] + self.size - share[i] * self.size
            } else {
                self.min[i] + share[i] * self.size
            }
        })
    }

    /// Whether a world point lies on the map, its edges included; a non-finite
    /// point is never contained.
    pub fn contains(&self, world: [f32; 2]) -> bool {
        (0..2).all(|i| world[i] >= self.min[i] && world[i] <= self.min[i] + self.size)
    }
}

/// The distance between two world points, with `Vec2::distance`'s operation
/// order (the sum of squares, then the root), so a moved test or trace keeps
/// its bits.
pub(crate) fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dz) = (a[0] - b[0], a[1] - b[1]);
    (dx * dx + dz * dz).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_and_centre_map_to_shares() {
        let a = MapArea::centred(4096.0);
        assert_eq!(a.min, [-2048.0, -2048.0]);
        assert_eq!(a.to_share([-2048.0, -2048.0]), [0.0, 0.0]);
        assert_eq!(a.to_share([2048.0, 2048.0]), [1.0, 1.0]);
        assert_eq!(a.to_share([0.0, 0.0]), [0.5, 0.5]);
    }

    #[test]
    fn up_is_minus_z() {
        assert_eq!(
            MapArea::centred(4096.0).to_share([0.0, -2048.0]),
            [0.5, 0.0]
        );
    }

    #[test]
    fn share_and_world_round_trip() {
        round_trips(MapArea::centred(4096.0));
    }

    fn round_trips(a: MapArea) {
        // A 10 x 10 grid over ±3000 m, so points off the map are included.
        let axis = |i: u8| -3000.0 + f32::from(i) * 6000.0 / 9.0;
        for p in (0..10).flat_map(|i| (0..10).map(move |j| [axis(i), axis(j)])) {
            let back = a.to_world(a.to_share(p));
            assert!(
                (back[0] - p[0]).abs() < 1e-3 && (back[1] - p[1]).abs() < 1e-3,
                "{p:?} came back as {back:?}"
            );
        }
    }

    #[test]
    fn a_turned_area_puts_plus_x_left_and_plus_z_up() {
        let a = MapArea {
            turned: true,
            ..MapArea::centred(3456.0)
        };
        assert_eq!(a.to_share([1728.0, 1728.0]), [0.0, 0.0]);
        assert_eq!(a.to_share([-1728.0, -1728.0]), [1.0, 1.0]);
        assert_eq!(a.to_share([0.0, 0.0]), [0.5, 0.5]);
        round_trips(a);
    }

    #[test]
    fn a_centred_area_is_not_turned() {
        let plain = MapArea::centred(10.0);
        assert!(!plain.turned);
        let turned = MapArea {
            turned: true,
            ..plain
        };
        for at in [[0.0, 0.0], [5.0, -5.0], [5.01, 0.0]] {
            assert_eq!(plain.contains(at), turned.contains(at), "{at:?}");
        }
    }

    #[test]
    fn contains_is_inclusive_and_finite() {
        let a = MapArea::centred(100.0);
        assert!(a.contains([50.0, -50.0]) && !a.contains([50.01, 0.0]));
        assert!(!a.contains([f32::NAN, 0.0]));
    }

    #[test]
    fn bad_areas_name_the_field() {
        let size = MapArea::centred(0.0).validate().unwrap_err();
        assert!(size.contains("MapArea.size"), "{size}");
        let min = MapArea {
            min: [f32::NAN, 0.0],
            size: 10.0,
            turned: false,
        };
        let min = min.validate().unwrap_err();
        assert!(min.contains("MapArea.min"), "{min}");
        assert!(MapArea::centred(f32::INFINITY).validate().is_err());
        assert_eq!(MapArea::centred(4096.0).validate(), Ok(()));
    }

    #[test]
    fn distance_is_glams_order() {
        assert_eq!(distance([0.0, 0.0], [3.0, 4.0]), 5.0);
        for (a, b) in [
            ([0.1_f32, 0.7], [3.3, -2.9]),
            ([-512.5, 80.25], [30.0, -7.0]),
            ([1e-3, 2e3], [-4e2, 5e-2]),
        ] {
            let by_hand = ((a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1])).sqrt();
            assert_eq!(distance(a, b).to_bits(), by_hand.to_bits(), "{a:?} {b:?}");
        }
    }
}
