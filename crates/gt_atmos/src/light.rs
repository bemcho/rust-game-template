//! The light the sky gives a world at an hour and a cloud cover: how bright its two
//! lights are, which of them casts shadows, the camera's exposure and the distance fog's
//! colours.

use crate::noise::{mix, mix3, smoothstep};

/// The numbers of the sky's light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyLight {
    /// The sun's illuminance, in lux: raw sunlight, before the atmosphere.
    pub sun_lux: f32,
    /// The full moon's illuminance, in lux: far brighter than real, so night stays
    /// playable.
    pub moon_lux: f32,
    /// The moon's light colour, linear RGB.
    pub moon_colour: [f32; 3],
    /// The camera's exposure value by day.
    pub day_ev: f32,
    /// The camera's exposure value at night.
    pub night_ev: f32,
    /// The distance fog's colour by day, on a clear sky, linear RGB.
    pub haze_clear: [f32; 3],
    /// The distance fog's colour by day, under full cloud, linear RGB.
    pub haze_overcast: [f32; 3],
    /// The distance fog's colour at dusk and dawn, linear RGB.
    pub dusk: [f32; 3],
    /// The distance fog's colour at night, linear RGB.
    pub night: [f32; 3],
    /// The distance fog's colour toward the sun, and its strength (the fourth lane).
    pub glow: [f32; 4],
    /// The atmosphere's density relative to Earth's.
    pub density: f32,
}

impl Default for SkyLight {
    fn default() -> Self {
        Self {
            sun_lux: 130_000.0,
            moon_lux: 1_800.0,
            moon_colour: [0.62, 0.74, 1.0],
            day_ev: 13.0,
            night_ev: 9.0,
            haze_clear: [0.72, 0.80, 0.76],
            haze_overcast: [0.62, 0.66, 0.68],
            dusk: [0.78 * 0.55, 0.52 * 0.55, 0.40 * 0.55],
            night: [0.030, 0.042, 0.065],
            glow: [1.0, 0.74, 0.38, 0.18],
            density: 2.5,
        }
    }
}

/// What the sky's light comes to at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyLook {
    /// The sun light's illuminance, dimmed by cloud.
    pub sun_lux: f32,
    /// The moon light's illuminance, dimmed by cloud.
    pub moon_lux: f32,
    /// Whether the sun casts shadows: it is up, or just below the horizon.
    pub sun_shadows: bool,
    /// Whether the moon casts shadows: the sun is down and it is up.
    pub moon_shadows: bool,
    /// 0.0 at night to 1.0 once the sun is well clear of the horizon.
    pub daylight: f32,
    /// The camera's exposure value.
    pub ev100: f32,
    /// The distance fog's colour, linear RGB.
    pub fog: [f32; 3],
    /// The distance fog's colour toward the sun, linear RGBA.
    pub glow: [f32; 4],
}

impl SkyLight {
    /// The sky's light with the sun and the moon in the directions `sun` and `moon`
    /// (`[east, up, north]`) under `cloud` cover, 0.0 to 1.0.
    pub fn look(&self, sun: [f32; 3], moon: [f32; 3], cloud: f32) -> SkyLook {
        let sun_up = sun[1] > -0.03;
        let shade = 1.0 - cloud * 0.7;
        let daylight = smoothstep(-0.12, 0.25, sun[1]);
        let twilight = smoothstep(-0.14, 0.0, sun[1]) * (1.0 - smoothstep(0.04, 0.3, sun[1]));
        let haze = mix3(self.haze_clear, self.haze_overcast, cloud);
        let fog = mix3(mix3(self.night, haze, daylight), self.dusk, twilight * 0.6);
        let g = self.glow;
        SkyLook {
            sun_lux: self.sun_lux * shade,
            moon_lux: self.moon_lux * shade,
            sun_shadows: sun_up,
            moon_shadows: !sun_up && moon[1] > 0.0,
            daylight,
            ev100: mix(self.night_ev, self.day_ev, daylight) - cloud * daylight,
            fog,
            glow: [
                g[0],
                g[1],
                g[2],
                g[3] * smoothstep(-0.02, 0.1, sun[1]) * (1.0 - cloud),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sun::SunPath;

    fn look(hour: f32, cloud: f32) -> SkyLook {
        let path = SunPath::default();
        SkyLight::default().look(path.sun(hour), path.moon(hour), cloud)
    }

    #[test]
    fn midnight_is_the_night_colour_at_night_exposure() {
        let light = SkyLight::default();
        let midnight = look(0.0, 0.0);
        assert_eq!(midnight.ev100, light.night_ev);
        assert_eq!(midnight.fog, light.night);
        assert!(!midnight.sun_shadows);
        assert!(midnight.moon_shadows);
        assert_eq!(midnight.glow[3], 0.0);
    }

    #[test]
    fn noon_is_the_haze_at_day_exposure_and_the_sun_casts() {
        let light = SkyLight::default();
        let noon = look(12.0, 0.0);
        assert_eq!(noon.daylight, 1.0);
        assert_eq!(noon.ev100, light.day_ev);
        assert_eq!(noon.fog, light.haze_clear);
        assert!(noon.sun_shadows);
        assert!(!noon.moon_shadows);
        assert_eq!(noon.glow[3], 0.18);
    }

    #[test]
    fn clouds_dim_both_lights_the_exposure_and_the_glow() {
        let light = SkyLight::default();
        let cloud = 1.0_f32;
        let shade = 1.0 - cloud * 0.7;
        let overcast = look(12.0, cloud);
        assert_eq!(overcast.sun_lux, light.sun_lux * shade);
        assert_eq!(overcast.moon_lux, light.moon_lux * shade);
        assert_eq!(overcast.ev100, light.day_ev - 1.0);
        assert_eq!(overcast.fog, light.haze_overcast);
        assert_eq!(overcast.glow[3], 0.0);
    }

    #[test]
    fn dusk_tints_the_fog() {
        let path = SunPath::default();
        let light = SkyLight::default();
        // The hour of the evening when the sun stands on the horizon.
        let hour = (1700..2000)
            .map(|hundredths| hundredths as f32 / 100.0)
            .min_by(|a, b| path.sun(*a)[1].abs().total_cmp(&path.sun(*b)[1].abs()))
            .expect("hours to search");
        let at_dusk = look(hour, 0.0);
        let untinted = mix3(light.night, light.haze_clear, at_dusk.daylight);
        assert_ne!(at_dusk.fog, untinted);
        assert!(at_dusk.fog[0] > untinted[0], "toward the dusk's red");
    }
}
