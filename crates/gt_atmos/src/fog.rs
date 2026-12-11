//! The ground fog's law: when it gathers, how much sky it is lit by, how it drifts.
//! Numbers in, numbers out.
//!
//! [`FogLaw`] is the weather's side of the fog, one set of numbers for the world, and
//! lives in `Atmos`. [`FogLook`] is the shape of the layers a camera sees, and lives in
//! the pass's config. The defaults of both are the numbers of the game this fog came
//! from, except the three the world owns (the clear box and the field).

use crate::noise::{mix, mix3, smoothstep};

/// How many dense sources the fog thickens around at once.
pub const FOG_SOURCES: usize = 4;

/// How many lanes of the fog's uniform belong to the game, never read by the crate.
pub const FOG_EXTRA: usize = 4;

/// Koschmieder: the visibility, in metres, to 2% contrast is `3.912 / extinction`.
const KOSCHMIEDER: f32 = 3.912;

/// The numbers the fog's feed follows: the weather's fog and clouds, the night's fog, the
/// sky light it is lit by and how it drifts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogLaw {
    /// The fog tendency every night brings, whatever the day's weather (0.0 to 1.0).
    pub night: f32,
    /// The hours over which the night's fog gathers in the evening.
    pub gathers: (f32, f32),
    /// The hours over which the night's fog lifts after dawn.
    pub lifts: (f32, f32),
    /// The camera heights above the ground over which the ground fog thins out, so a
    /// zoomed-out map is not a white blanket.
    pub overview: (f32, f32),
    /// The cloud cover aloft from a clear day (a few fair-weather puffs) to a rainy one.
    pub cover: (f32, f32),
    /// The diffuse sky light on a clear day, in lux.
    pub sky_lux: f32,
    /// The sky light's tint at night, linear RGB.
    pub sky_night: [f32; 3],
    /// The sky light's tint by day, linear RGB.
    pub sky_day: [f32; 3],
    /// The share of the moon's light that reaches the fog as sky light.
    pub moon_share: f32,
    /// How much a full cloud cover dims the sky light (0.0 to 1.0).
    pub cloud_dim: f32,
    /// The rate of the fog's slow internal churn, per second.
    pub churn: f32,
    /// How many times more a full gust churns the fog.
    pub gust_churn: f32,
    /// The top of dense fog over a source above the ground, in metres: thicker than the
    /// thickest bank and taller than the layer's top.
    pub source_top: f32,
    /// The visibility inside the dense fog over a source, in metres.
    pub source_visibility: f32,
}

impl FogLaw {
    /// The numbers the fog was tuned with.
    pub const DEFAULT: FogLaw = FogLaw {
        night: 0.7,
        gathers: (19.0, 21.0),
        lifts: (7.5, 9.5),
        overview: (140.0, 520.0),
        cover: (0.3, 0.6),
        sky_lux: 18_000.0,
        sky_night: [0.50, 0.60, 1.0],
        sky_day: [0.80, 0.87, 1.0],
        moon_share: 0.3,
        cloud_dim: 0.35,
        churn: 0.05,
        gust_churn: 2.0,
        source_top: 7.0,
        source_visibility: 3.0,
    };

    /// The fog tendency of the night at `hour`: it gathers after dusk and lifts a few
    /// hours after dawn.
    pub fn night_fog(&self, hour: f32) -> f32 {
        let gathered = smoothstep(self.gathers.0, self.gathers.1, hour);
        let lingering = 1.0 - smoothstep(self.lifts.0, self.lifts.1, hour);
        self.night * gathered.max(lingering)
    }

    /// How readily the ground fog gathers now (0.0 to 1.0): the weather's `fog`, or the
    /// night's, whichever is more.
    pub fn tendency(&self, fog: f32, hour: f32) -> f32 {
        fog.max(self.night_fog(hour))
    }

    /// The cover of the cloud layers for the weather's cloudiness (0.0 to 1.0).
    pub fn cloud_cover(&self, cloud: f32) -> f32 {
        mix(self.cover.0, self.cover.1, cloud.clamp(0.0, 1.0))
    }

    /// How much of the ground fog a camera `height` metres above the ground still sees:
    /// 1.0 low, 0.0 in an overview.
    pub fn overview_fade(&self, height: f32) -> f32 {
        1.0 - smoothstep(self.overview.0, self.overview.1, height)
    }

    /// The sky light the fog is lit by, in lux per channel, at `day` (0.0 at night to 1.0)
    /// with the moon at `moon_lux` and `cloud` cover (0.0 to 1.0).
    pub fn sky_light(&self, day: f32, moon_lux: f32, cloud: f32) -> [f32; 3] {
        let tint = mix3(self.sky_night, self.sky_day, day);
        let lux = mix(moon_lux * self.moon_share, self.sky_lux, day);
        let dim = 1.0 - self.cloud_dim * cloud;
        tint.map(|channel| channel * lux * dim)
    }

    /// How far a frame of `dt` seconds drifts the banks, with the wind's `velocity` and
    /// `gust`, and how much it churns them up. Gusts drift the banks faster and churn
    /// them more.
    pub fn drift(&self, velocity: [f32; 2], gust: f32, dt: f32) -> ([f32; 2], f32) {
        let drift = [velocity[0] * dt, velocity[1] * dt];
        let churn = dt * self.churn * (1.0 + self.gust_churn * gust);
        (drift, churn)
    }

    /// The extinction, per metre, of fog that one can see `visibility` metres through.
    pub fn extinction(visibility: f32) -> f32 {
        KOSCHMIEDER / visibility
    }

    /// Checks the numbers; the error names the field.
    pub fn validate(&self) -> Result<(), String> {
        finite_in("fog.night", self.night, 0.0, 1.0)?;
        ascending("fog.gathers", self.gathers)?;
        ascending("fog.lifts", self.lifts)?;
        ascending("fog.overview", self.overview)?;
        finite_in("fog.cover.0", self.cover.0, 0.0, 1.0)?;
        finite_in("fog.cover.1", self.cover.1, 0.0, 1.0)?;
        above_zero("fog.sky_lux", self.sky_lux)?;
        tint("fog.sky_night", self.sky_night)?;
        tint("fog.sky_day", self.sky_day)?;
        finite_in("fog.moon_share", self.moon_share, 0.0, 1.0)?;
        finite_in("fog.cloud_dim", self.cloud_dim, 0.0, 1.0)?;
        above_zero("fog.churn", self.churn)?;
        finite_in("fog.gust_churn", self.gust_churn, 0.0, f32::MAX)?;
        above_zero("fog.source_top", self.source_top)?;
        above_zero("fog.source_visibility", self.source_visibility)
    }
}

impl Default for FogLaw {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The shape of the layers a camera sees: how high the fog reaches and how far one sees
/// through it, in metres, plus the three numbers the world owns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogLook {
    /// The height of the low layer's top above the ground, from its thinnest banks to its
    /// densest: half a car's height up to its roof.
    pub top: (f32, f32),
    /// The visibility in the low layer, from its densest banks to its thinnest, in metres.
    pub visibility: (f32, f32),
    /// The height of the settled fog's top above the ground, from its thinnest banks to
    /// its densest, in metres.
    pub settled_top: (f32, f32),
    /// The visibility in the settled fog, from its thinnest banks to its densest, in
    /// metres. It stands over the field's settled share, where the low layer is clear.
    pub settled_visibility: (f32, f32),
    /// The box with no fog: centre x, z and half extents x, z. All zero is none.
    pub clear_box: [f32; 4],
    /// Where the fog field starts: its x and z corner.
    pub field_origin: [f32; 2],
    /// The field's side, in metres.
    pub field_extent: f32,
}

impl Default for FogLook {
    fn default() -> Self {
        Self {
            top: (1.25, 2.6),
            visibility: (2.0, 10.0),
            settled_top: (1.5, 8.0),
            settled_visibility: (150.0, 90.0),
            clear_box: [0.0; 4],
            field_origin: [0.0; 2],
            field_extent: 1.0,
        }
    }
}

impl FogLook {
    /// The uniform's `shape` lane: the layer's top range (m) and its extinction range
    /// (1/m), thin to dense (the thin visibility is the larger number).
    pub fn shape(&self) -> [f32; 4] {
        [
            self.top.0,
            self.top.1,
            FogLaw::extinction(self.visibility.1),
            FogLaw::extinction(self.visibility.0),
        ]
    }

    /// The uniform's `settled` lane: the settled fog's top range (m) and its extinction
    /// range (1/m), thin to dense.
    pub fn settled(&self) -> [f32; 4] {
        [
            self.settled_top.0,
            self.settled_top.1,
            FogLaw::extinction(self.settled_visibility.0),
            FogLaw::extinction(self.settled_visibility.1),
        ]
    }

    /// Checks the numbers; the error names the field.
    pub fn validate(&self) -> Result<(), String> {
        range("look.top", self.top)?;
        positive_pair("look.visibility", self.visibility)?;
        range("look.settled_top", self.settled_top)?;
        positive_pair("look.settled_visibility", self.settled_visibility)?;
        for (n, value) in self.clear_box.into_iter().enumerate() {
            finite_in(&format!("look.clear_box.{n}"), value, f32::MIN, f32::MAX)?;
        }
        for (n, value) in self.field_origin.into_iter().enumerate() {
            finite_in(&format!("look.field_origin.{n}"), value, f32::MIN, f32::MAX)?;
        }
        above_zero("look.field_extent", self.field_extent)
    }
}

fn finite_in(field: &str, value: f32, low: f32, high: f32) -> Result<(), String> {
    if value.is_finite() && (low..=high).contains(&value) {
        Ok(())
    } else {
        Err(format!(
            "{field} must be finite and within {low} to {high}, not {value}"
        ))
    }
}

fn above_zero(field: &str, value: f32) -> Result<(), String> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(format!("{field} must be finite and above 0, not {value}"))
    }
}

/// A pair that rises: both numbers finite and the second larger (smoothstep's edges).
fn ascending(field: &str, (low, high): (f32, f32)) -> Result<(), String> {
    if low.is_finite() && high.is_finite() && low < high {
        Ok(())
    } else {
        Err(format!(
            "{field} must be finite and ascending, not ({low}, {high})"
        ))
    }
}

/// A pair of heights from the smaller to the larger one, none below 0.
fn range(field: &str, (low, high): (f32, f32)) -> Result<(), String> {
    if low.is_finite() && high.is_finite() && (0.0..=high).contains(&low) {
        Ok(())
    } else {
        Err(format!(
            "{field} must be finite, not below 0 and not falling, not ({low}, {high})"
        ))
    }
}

fn positive_pair(field: &str, (a, b): (f32, f32)) -> Result<(), String> {
    if a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0 {
        Ok(())
    } else {
        Err(format!(
            "{field} must be finite and above 0, not ({a}, {b})"
        ))
    }
}

fn tint(field: &str, channels: [f32; 3]) -> Result<(), String> {
    if channels.iter().all(|c| c.is_finite() && *c >= 0.0) {
        Ok(())
    } else {
        Err(format!(
            "{field} must be finite and not below 0, not {channels:?}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAW: FogLaw = FogLaw::DEFAULT;

    #[test]
    fn the_default_law_is_roadsides_numbers() {
        assert_eq!(FogLaw::default(), LAW);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let numbers = [
            LAW.night,
            LAW.gathers.0,
            LAW.gathers.1,
            LAW.lifts.0,
            LAW.lifts.1,
            LAW.overview.0,
            LAW.overview.1,
            LAW.cover.0,
            LAW.cover.1,
            LAW.sky_lux,
            LAW.sky_night[0],
            LAW.sky_night[1],
            LAW.sky_night[2],
            LAW.sky_day[0],
            LAW.sky_day[1],
            LAW.sky_day[2],
            LAW.moon_share,
            LAW.cloud_dim,
            LAW.churn,
            LAW.gust_churn,
            LAW.source_top,
            LAW.source_visibility,
        ];
        let expected = [
            0.7, 19.0, 21.0, 7.5, 9.5, 140.0, 520.0, 0.3, 0.6, 18_000.0, 0.50, 0.60, 1.0, 0.80,
            0.87, 1.0, 0.3, 0.35, 0.05, 2.0, 7.0, 3.0,
        ];
        assert_eq!(bits(&numbers), bits(&expected));
        assert_eq!((FOG_SOURCES, FOG_EXTRA), (4, 4));
        let look = FogLook::default();
        assert_eq!(look.top, (1.25, 2.6));
        assert_eq!(look.visibility, (2.0, 10.0));
        assert_eq!(look.settled_top, (1.5, 8.0));
        assert_eq!(look.settled_visibility, (150.0, 90.0));
        assert_eq!(look.clear_box, [0.0; 4]);
        assert_eq!(look.field_origin, [0.0; 2]);
        assert_eq!(look.field_extent, 1.0);
    }

    #[test]
    fn fog_gathers_every_night_and_lifts_after_dawn() {
        for hour in [22.0, 0.0, 3.0, 5.5, 7.0] {
            assert_eq!(LAW.night_fog(hour), LAW.night, "at {hour}");
        }
        for hour in [10.0, 13.0, 18.5] {
            assert_eq!(LAW.night_fog(hour), 0.0, "at {hour}");
        }
        assert!(LAW.night_fog(8.5) < LAW.night_fog(8.0));
        assert!(LAW.night_fog(20.0) > LAW.night_fog(19.5));
    }

    #[test]
    fn clear_days_keep_a_few_clouds_and_rain_brings_the_most() {
        assert!(LAW.cloud_cover(0.0) > 0.0);
        assert!(LAW.cloud_cover(0.0) < LAW.cloud_cover(0.65));
        assert!(LAW.cloud_cover(0.65) < LAW.cloud_cover(0.85));
        assert_eq!(LAW.cloud_cover(2.0), LAW.cover.1);
    }

    #[test]
    fn the_tendency_is_the_day_or_the_night_whichever_is_more() {
        assert_eq!(LAW.tendency(0.0, 23.0), LAW.night);
        assert_eq!(LAW.tendency(0.9, 23.0), 0.9);
        assert_eq!(LAW.tendency(0.1, 12.0), 0.1);
    }

    #[test]
    fn the_overview_fade_is_one_low_and_zero_high() {
        assert_eq!(LAW.overview_fade(0.0), 1.0);
        assert_eq!(LAW.overview_fade(140.0), 1.0);
        assert_eq!(LAW.overview_fade(520.0), 0.0);
        let middle = LAW.overview_fade(330.0);
        assert!(0.0 < middle && middle < 1.0, "{middle}");
        let mut before = 1.0;
        for step in 0..=60 {
            let fade = LAW.overview_fade(step as f32 * 10.0);
            assert!(fade <= before, "rises at {step}0 m");
            before = fade;
        }
    }

    /// The sky light as a game that wrote it inline had it: the tint, the lux and the
    /// cloud's dimming multiplied in that order.
    fn inline_sky_light(day: f32, moon_lux: f32, cloud: f32) -> [f32; 3] {
        let tint = |night: f32, noon: f32| night * (1.0 - day) + noon * day;
        let lux = (moon_lux * 0.3) * (1.0 - day) + 18_000.0 * day;
        let dim = 1.0 - 0.35 * cloud;
        [tint(0.50, 0.80), tint(0.60, 0.87), tint(1.0, 1.0)].map(|c| c * lux * dim)
    }

    #[test]
    fn sky_light_runs_from_a_dim_blue_night_to_a_bright_day() {
        let bits = |v: [f32; 3]| v.map(f32::to_bits);
        for (day, moon, cloud) in [
            (0.0, 1800.0, 0.0),
            (1.0, 1800.0, 0.0),
            (0.0, 1800.0, 1.0),
            (0.37, 1234.5, 0.65),
            (0.9, 0.0, 0.85),
        ] {
            assert_eq!(
                bits(LAW.sky_light(day, moon, cloud)),
                bits(inline_sky_light(day, moon, cloud)),
                "day {day}, moon {moon}, cloud {cloud}"
            );
        }
        let night = LAW.sky_light(0.0, 1800.0, 0.0);
        assert_eq!(night, [0.50 * 540.0, 0.60 * 540.0, 540.0]);
        let day = LAW.sky_light(1.0, 1800.0, 0.0);
        assert_eq!(day, [0.80 * 18_000.0, 0.87 * 18_000.0, 18_000.0]);
        let clouded = LAW.sky_light(1.0, 1800.0, 1.0);
        for (dim, bright) in clouded.into_iter().zip(day) {
            assert_eq!(dim.to_bits(), (bright * (1.0 - 0.35)).to_bits());
        }
    }

    #[test]
    fn gusts_drift_the_banks_faster_and_churn_them_up() {
        let (drift, churn) = LAW.drift([3.0, 1.0], 0.0, 0.5);
        assert_eq!(drift, [1.5, 0.5]);
        assert_eq!(churn, 0.5 * 0.05);
        let (_, gusty) = LAW.drift([3.0, 1.0], 1.0, 0.5);
        assert_eq!(gusty, 0.5 * 0.05 * 3.0);
    }

    #[test]
    fn extinction_is_koschmieders() {
        assert_eq!(FogLaw::extinction(10.0), 0.3912);
        assert_eq!(FogLaw::extinction(150.0), 3.912 / 150.0);
    }

    #[test]
    fn the_look_makes_the_lanes_the_uniform_had() {
        let look = FogLook::default();
        // The low layer's visibility was written in 2 m ground tiles: 5 tiles, then 1.
        assert_eq!(look.shape(), [1.25, 2.6, 3.912 / 10.0, 3.912 / 2.0]);
        assert_eq!(look.settled(), [1.5, 8.0, 3.912 / 150.0, 3.912 / 90.0]);
    }

    #[test]
    fn validate_refuses_what_would_divide_by_zero_or_run_backwards() {
        assert_eq!(LAW.validate(), Ok(()));
        assert_eq!(FogLook::default().validate(), Ok(()));
        type Spoil = fn(&mut FogLaw);
        let cases: [(&str, Spoil); 6] = [
            ("fog.sky_lux", |l| l.sky_lux = 0.0),
            ("fog.overview", |l| l.overview = (520.0, 140.0)),
            ("fog.cover.1", |l| l.cover.1 = 1.5),
            ("fog.source_visibility", |l| l.source_visibility = 0.0),
            ("fog.churn", |l| l.churn = f32::NAN),
            ("fog.gathers", |l| l.gathers = (19.0, f32::NAN)),
        ];
        for (field, spoil) in cases {
            let mut law = LAW;
            spoil(&mut law);
            let error = law.validate().expect_err(field);
            assert!(error.starts_with(&format!("{field} must be")), "{error}");
        }
        type SpoilLook = fn(&mut FogLook);
        let looks: [(&str, SpoilLook); 4] = [
            ("look.visibility", |l| l.visibility.0 = 0.0),
            ("look.top", |l| l.top = (2.6, 1.25)),
            ("look.field_extent", |l| l.field_extent = 0.0),
            ("look.clear_box.2", |l| l.clear_box[2] = f32::INFINITY),
        ];
        for (field, spoil) in looks {
            let mut look = FogLook::default();
            spoil(&mut look);
            let error = look.validate().expect_err(field);
            assert!(error.starts_with(&format!("{field} must be")), "{error}");
        }
    }
}
