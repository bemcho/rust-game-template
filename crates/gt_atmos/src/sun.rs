//! Where the sun and a full moon stand at an hour, from a latitude and the sun's
//! declination.

use std::f32::consts::{PI, TAU};

use crate::noise::smoothstep;

/// The sun's path over a place, in radians. Directions are `[east, up, north]`: +X east,
/// +Y up, +Z north; the moon is full, opposite the sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunPath {
    /// The place's latitude, positive north.
    pub latitude: f32,
    /// The sun's angle above the celestial equator, which stands for the season.
    pub declination: f32,
}

impl Default for SunPath {
    fn default() -> Self {
        Self {
            latitude: 50.0 * PI / 180.0,
            declination: 10.0 * PI / 180.0,
        }
    }
}

impl SunPath {
    /// Direction toward the sun at `hour` of the day.
    pub fn sun(&self, hour: f32) -> [f32; 3] {
        self.direction((hour - 12.0) / 24.0 * TAU, self.declination)
    }

    /// A full moon, opposite the sun.
    pub fn moon(&self, hour: f32) -> [f32; 3] {
        self.direction((hour - 12.0) / 24.0 * TAU + PI, -self.declination)
    }

    /// 0.0 at night to 1.0 once the sun is well clear of the horizon.
    pub fn daylight(&self, hour: f32) -> f32 {
        smoothstep(-0.12, 0.25, self.sun(hour)[1])
    }

    /// Direction toward a body on the celestial equator's `declination`, at hour angle
    /// `hour_angle` (0 at its highest).
    fn direction(&self, hour_angle: f32, declination: f32) -> [f32; 3] {
        let east = -declination.cos() * hour_angle.sin();
        let north = declination.sin() * self.latitude.cos()
            - declination.cos() * self.latitude.sin() * hour_angle.cos();
        let up = declination.sin() * self.latitude.sin()
            + declination.cos() * self.latitude.cos() * hour_angle.cos();
        [east, up, north]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sun_rises_in_the_east_peaks_south_and_sets_in_the_west() {
        let path = SunPath::default();
        let dawn = path.sun(6.0);
        let noon = path.sun(12.0);
        let dusk = path.sun(18.0);
        let midnight = path.sun(0.0);
        assert!(dawn[0] > 0.5 && dawn[1] > 0.0, "dawn {dawn:?}");
        assert!(noon[2] < 0.0 && noon[1] > 0.7, "noon {noon:?}");
        assert!(dusk[0] < -0.5 && dusk[1] > 0.0, "dusk {dusk:?}");
        assert!(midnight[1] < -0.4, "midnight {midnight:?}");
        assert!(path.moon(0.0)[1] > 0.4);
        assert!(path.daylight(0.0) == 0.0 && path.daylight(12.0) == 1.0);
    }

    #[test]
    fn at_the_equator_at_an_equinox_noon_is_overhead() {
        let path = SunPath {
            latitude: 0.0,
            declination: 0.0,
        };
        assert!(path.sun(12.0)[1] > 0.9999);
        assert!(path.moon(0.0)[1] > 0.9999);
    }

    #[test]
    fn a_higher_latitude_lowers_the_noon_sun() {
        let noon = |degrees: f32| {
            let path = SunPath {
                latitude: degrees * PI / 180.0,
                ..SunPath::default()
            };
            path.sun(12.0)[1]
        };
        assert!(noon(60.0) < noon(50.0) && noon(50.0) < noon(30.0));
    }
}
