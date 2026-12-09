//! Each day's weather from a seed: a sky, a temperature curve and a dew point, so
//! humidity peaks at dawn and fog gathers in near-saturated air; a week brings one spell
//! of overcast or rainy days; rain wets the ground and fills its hollows.

use std::f32::consts::{PI, TAU};

use crate::clock::Clock;
use crate::noise::{from_angle_times, lattice_hash, mix, mix2, smoothstep};
use crate::wetness::{Ramp, level};

/// Days in a week: each one holds one spell of bad weather.
pub const WEEK: i32 = 7;

/// What the sky is doing: how much cloud, and whether it rains.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sky {
    Clear,
    Humid,
    Overcast,
    Rain,
}

/// The weather at one moment, derived from the clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conditions {
    pub sky: Sky,
    /// Air temperature, in °C.
    pub temperature: f32,
    /// Relative humidity, from 0.0 to 1.0.
    pub humidity: f32,
    /// How readily ground fog forms, from 0.0 (dry air) to 1.0 (saturated).
    pub fog: f32,
    /// How much cloud dims the sun and moon, from 0.0 to 1.0.
    pub cloud: f32,
    /// The day's breeze, in m/s, x and z: it drifts the fog.
    pub wind: [f32; 2],
}

/// The water the weather has put on the ground, for the surfaces to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GroundWater {
    /// How wet the ground is, from 0.0 to 1.0.
    pub wet: f32,
    /// How full its hollows are, from 0.0 to 1.0.
    pub puddles: f32,
    /// 1.0 while it rains. Rain days are on or off for now.
    pub raining: f32,
}

impl GroundWater {
    /// For a surface shader's uniform: wet, puddles, raining, a spare lane.
    pub fn lanes(self) -> [f32; 4] {
        [self.wet, self.puddles, self.raining, 0.0]
    }
}

/// The seeded rules of a world's weather.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Climate {
    /// Every day's roll and the gusts.
    pub seed: u32,
    /// Of a spell's days, the share that rain.
    pub rainy: f32,
    /// Day 0's sky, or `None` to roll it as any other.
    pub first_sky: Option<Sky>,
    /// How the ground's wetness rises in the rain (it dries by `ground_wetness`).
    pub wet: Ramp,
    /// How its hollows fill with rain and drain once it stops.
    pub puddles: Ramp,
}

impl Default for Climate {
    fn default() -> Self {
        Self {
            seed: 0x5EA5_0001,
            rainy: 0.45,
            first_sky: Some(Sky::Humid),
            wet: Ramp {
                rise_h: 0.5,
                drain_h: 3.0,
            },
            puddles: Ramp {
                rise_h: 2.0,
                drain_h: 4.0,
            },
        }
    }
}

/// Settings that stay fixed for a whole day.
struct Day {
    sky: Sky,
    mean: f32,
    swing: f32,
    /// Dew point relative to the day's coldest temperature.
    dew_offset: f32,
    cloud: f32,
    wind: [f32; 2],
}

impl Climate {
    /// The weather at `clock`. Blends each day's settings into the next over the four
    /// hours around midnight.
    pub fn conditions(&self, clock: Clock) -> Conditions {
        let hour = clock.hour();
        let today = self.day(clock.day()).weather(hour);
        let (other, blend) = if hour < 2.0 {
            (self.day(clock.day() - 1), 0.5 - hour / 4.0)
        } else if hour > 22.0 {
            (self.day(clock.day() + 1), (hour - 22.0) / 4.0)
        } else {
            return today;
        };
        let other = other.weather(hour);
        let blend = smoothstep(0.0, 1.0, blend);
        Conditions {
            sky: if blend > 0.5 { other.sky } else { today.sky },
            temperature: mix(today.temperature, other.temperature, blend),
            humidity: mix(today.humidity, other.humidity, blend),
            fog: mix(today.fog, other.fog, blend),
            cloud: mix(today.cloud, other.cloud, blend),
            wind: mix2(today.wind, other.wind, blend),
        }
    }

    /// Rain leaves the ground damp into the next morning, unlike humid air.
    pub fn ground_wetness(&self, sky: Sky, clock: Clock) -> f32 {
        if sky == Sky::Rain {
            1.0
        } else if clock.hour() < 3.0 && self.day(clock.day() - 1).sky == Sky::Rain {
            1.0 - smoothstep(0.0, 3.0, clock.hour())
        } else {
            0.0
        }
    }

    /// The water on the ground under `sky`. A rain day starts at midnight: the ground
    /// wets over its `wet` rise and the hollows fill over the `puddles` rise (rain that
    /// went on from yesterday's has long done both). When it stops the ground dries as
    /// `ground_wetness` has it, and the hollows drain over the `puddles` drain.
    pub fn ground_water(&self, sky: Sky, clock: Clock) -> GroundWater {
        let raining = sky == Sky::Rain;
        let rained_yesterday = self.day(clock.day() - 1).sky == Sky::Rain;
        let hour = clock.hour();
        // Hours of rain so far, then hours without it since.
        let (hours_wet, hours_dry) = match (raining, rained_yesterday) {
            (true, true) => (24.0 + hour, 0.0),
            (true, false) => (hour, 0.0),
            (false, true) => (24.0, hour),
            (false, false) => (0.0, 0.0),
        };
        GroundWater {
            wet: if raining {
                level(self.wet, hours_wet, 0.0)
            } else {
                self.ground_wetness(sky, clock)
            },
            puddles: level(self.puddles, hours_wet, hours_dry),
            raining: f32::from(raining),
        }
    }

    /// Whether day `index` falls in its week's spell of bad weather. A spell
    /// lasts two or three days most weeks, four or five now and then, and once in
    /// a while the whole week. Shorter spells keep off a week's first and last
    /// days and a whole bad week never follows another, so two spells never run
    /// together: none lasts more than a week.
    fn bad_weather(&self, index: i32) -> bool {
        let (week, weekday) = (index.div_euclid(WEEK), index.rem_euclid(WEEK));
        let spell = |week| lattice_hash(week, 19, self.seed);
        let length = match spell(week) {
            r if r < 0.45 => 2,
            r if r < 0.8 => 3,
            r if r < 0.9 => 4,
            r if r < 0.95 || spell(week - 1) >= 0.95 => 5,
            _ => return true,
        };
        // It starts on one of the days 1 to `latest`.
        let latest = WEEK - 1 - length;
        let start =
            1 + ((lattice_hash(week, 23, self.seed) * latest as f32) as i32).min(latest - 1);
        (start..start + length).contains(&weekday)
    }

    fn day(&self, index: i32) -> Day {
        let roll = lattice_hash(index, 7, self.seed);
        let sky = match self.first_sky {
            Some(sky) if index == 0 => sky,
            _ if self.bad_weather(index) => {
                if roll < self.rainy {
                    Sky::Rain
                } else {
                    Sky::Overcast
                }
            }
            _ if roll < 0.6 => Sky::Clear,
            _ => Sky::Humid,
        };
        let warmth = (lattice_hash(index, 11, self.seed) - 0.5) * 4.0;
        let heading = lattice_hash(index, 13, self.seed) * TAU;
        let breeze = 0.4 + 1.6 * lattice_hash(index, 17, self.seed);
        let (mean, swing, dew_offset, cloud) = match sky {
            Sky::Clear => (14.0, 7.0, -1.6, 0.0),
            Sky::Humid => (16.0, 5.0, 0.3, 0.15),
            Sky::Overcast => (12.0, 3.0, -0.6, 0.65),
            Sky::Rain => (10.0, 1.8, 0.0, 0.85),
        };
        Day {
            sky,
            mean: mean + warmth,
            swing,
            dew_offset,
            cloud,
            wind: from_angle_times(heading, breeze),
        }
    }
}

impl Day {
    fn weather(&self, hour: f32) -> Conditions {
        let temperature = self.mean + self.swing * diurnal(hour);
        let dew_point = if self.sky == Sky::Rain {
            // Falling rain keeps the air close to saturation all day.
            temperature - 0.6
        } else {
            (self.mean - self.swing + self.dew_offset).min(temperature)
        };
        let humidity = relative_humidity(temperature, dew_point);
        let rain = f32::from(self.sky == Sky::Rain);
        Conditions {
            sky: self.sky,
            temperature,
            humidity,
            fog: smoothstep(0.84, 0.995, humidity).max(rain * 0.8),
            cloud: self.cloud,
            wind: self.wind,
        }
    }
}

/// -1.0 at the coldest hour (05:00) to 1.0 at the warmest (15:00).
fn diurnal(hour: f32) -> f32 {
    let since_coldest = (hour - 5.0).rem_euclid(24.0);
    if since_coldest < 10.0 {
        -(PI * since_coldest / 10.0).cos()
    } else {
        (PI * (since_coldest - 10.0) / 14.0).cos()
    }
}

/// Magnus approximation, from air temperature and dew point in °C.
fn relative_humidity(temperature: f32, dew_point: f32) -> f32 {
    let saturation = |t: f32| (17.62 * t / (243.12 + t)).exp();
    (saturation(dew_point) / saturation(temperature)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hour the default climate's clock starts at.
    const START_HOUR: f32 = 6.25;

    #[test]
    fn humidity_peaks_at_dawn_and_fog_burns_off_on_a_clear_day() {
        let climate = Climate::default();
        let clear = (1..60)
            .map(|index| climate.day(index))
            .find(|day| day.sky == Sky::Clear)
            .expect("a clear day");
        let dawn = clear.weather(5.0);
        let afternoon = clear.weather(15.0);
        assert!(dawn.temperature < afternoon.temperature);
        assert!(
            dawn.humidity > 0.85 && afternoon.humidity < 0.7,
            "{dawn:?} {afternoon:?}"
        );
        assert!(dawn.fog > afternoon.fog);
        assert_eq!(afternoon.fog, 0.0);
    }

    #[test]
    fn humid_and_rainy_days_keep_the_air_foggy() {
        let climate = Climate::default();
        let rain = (1..80)
            .map(|index| climate.day(index))
            .find(|day| day.sky == Sky::Rain)
            .expect("a rainy day");
        assert!(rain.weather(14.0).fog >= 0.8);
        let opening = climate.day(0);
        assert_eq!(opening.sky, Sky::Humid);
        assert!(opening.weather(START_HOUR).fog > 0.9);
        assert!(opening.weather(3.0).fog > opening.weather(14.0).fog);
    }

    #[test]
    fn rain_leaves_wet_ground_until_the_following_morning() {
        let climate = Climate::default();
        let last_rain = (1..80)
            .find(|&day| climate.day(day).sky == Sky::Rain && climate.day(day + 1).sky != Sky::Rain)
            .expect("the rain lets up");
        let wetness = |hours| {
            let clock = Clock::at(hours);
            climate.ground_wetness(climate.conditions(clock).sky, clock)
        };
        assert_eq!(wetness(last_rain as f32 * 24.0 + 16.0), 1.0);
        let following = (last_rain + 1) as f32 * 24.0;
        assert!(wetness(following + 0.5) > wetness(following + 2.0));
        assert!(wetness(following + 2.0) > 0.0);
        assert_eq!(wetness(following + 4.0), 0.0);
        assert_eq!(wetness(6.0), 0.0, "humidity alone is not soaked ground");
    }

    /// The first rain day that is not the second of a spell, as a clock at
    /// `hours` into it.
    fn rain_starting(climate: &Climate, hours: f32) -> Clock {
        let day = (1..400)
            .find(|&day| climate.day(day).sky == Sky::Rain && climate.day(day - 1).sky != Sky::Rain)
            .expect("a rain day after a dry one");
        Clock::at(day as f32 * 24.0 + hours)
    }

    fn water(climate: &Climate, clock: Clock) -> GroundWater {
        climate.ground_water(climate.conditions(clock).sky, clock)
    }

    #[test]
    fn rain_wets_the_ground_in_half_an_hour_and_fills_the_hollows_in_two() {
        let climate = Climate::default();
        let at = |hours| water(&climate, rain_starting(&climate, hours));
        assert_eq!(
            at(0.0),
            GroundWater {
                wet: 0.0,
                puddles: 0.0,
                raining: 1.0
            },
            "a dry start"
        );
        assert_eq!(at(0.25).wet, 0.5);
        assert_eq!(at(0.5).wet, 1.0);
        assert_eq!(at(0.5).puddles, 0.25);
        assert_eq!(at(1.0).puddles, 0.5);
        assert_eq!(at(2.0).puddles, 1.0);
        assert_eq!(at(14.0).lanes(), [1.0, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn the_hollows_drain_over_four_hours_the_next_morning_as_the_ground_dries() {
        let climate = Climate::default();
        let last_rain = (1..400)
            .find(|&day| climate.day(day).sky == Sky::Rain && climate.day(day + 1).sky != Sky::Rain)
            .expect("the rain lets up");
        let morning = |hours| {
            let clock = Clock::at((last_rain + 1) as f32 * 24.0 + hours);
            let sky = climate.conditions(clock).sky;
            (water(&climate, clock), climate.ground_wetness(sky, clock))
        };
        let (start, _) = morning(0.0);
        assert_eq!((start.wet, start.puddles, start.raining), (1.0, 1.0, 0.0));
        let (two, dry_ground) = morning(2.0);
        assert_eq!(two.puddles, 0.5);
        assert_eq!(two.wet, dry_ground, "the ground dries as before");
        assert!(two.wet > 0.0);
        assert_eq!(morning(4.0).0.puddles, 0.0);
        assert_eq!(morning(12.0).0, GroundWater::default());
    }

    #[test]
    fn a_second_rain_day_starts_wet_and_full() {
        let climate = Climate::default();
        let second = (1..400)
            .find(|&day| climate.day(day).sky == Sky::Rain && climate.day(day - 1).sky == Sky::Rain)
            .expect("two rain days in a row");
        let clock = Clock::at(second as f32 * 24.0);
        assert_eq!(water(&climate, clock).lanes(), [1.0, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn dry_days_leave_no_water() {
        let climate = Climate::default();
        let dry = (1..400)
            .find(|&day| climate.day(day).sky != Sky::Rain && climate.day(day - 1).sky != Sky::Rain)
            .expect("two dry days in a row");
        for hours in [0.0, 6.25, 12.0, 23.9] {
            let clock = Clock::at(dry as f32 * 24.0 + hours);
            assert_eq!(water(&climate, clock), GroundWater::default(), "{hours}");
        }
    }

    #[test]
    fn every_week_brings_two_or_more_bad_days_in_spells_of_up_to_a_week() {
        let climate = Climate::default();
        let weeks = 2000;
        let bad: Vec<bool> = (0..weeks * WEEK)
            .map(|index| climate.bad_weather(index))
            .collect();
        for week in bad.chunks(WEEK as usize) {
            assert!(week.iter().filter(|&&day| day).count() >= 2, "{week:?}");
        }
        let total = bad.iter().filter(|&&day| day).count() as f32;
        let per_week = total / weeks as f32;
        assert!((2.5..3.5).contains(&per_week), "{per_week} a week");
        let spells: Vec<usize> = bad
            .split(|&day| !day)
            .map(<[bool]>::len)
            .filter(|&length| length > 0)
            .collect();
        assert_eq!(spells.iter().max(), Some(&(WEEK as usize)));
        assert!(spells.iter().filter(|&&length| length <= 3).count() > spells.len() / 2);
        // Both kinds of bad day come.
        let skies: Vec<Sky> = (1..200)
            .filter(|&day| climate.bad_weather(day))
            .map(|day| climate.day(day).sky)
            .collect();
        assert!(skies.contains(&Sky::Rain) && skies.contains(&Sky::Overcast));
        assert!(
            skies
                .iter()
                .all(|sky| matches!(sky, Sky::Rain | Sky::Overcast))
        );
    }

    #[test]
    fn weather_changes_smoothly_across_midnight() {
        let climate = Climate::default();
        let before = climate.conditions(Clock::at(24.0 * 3.0 - 0.01));
        let after = climate.conditions(Clock::at(24.0 * 3.0 + 0.01));
        assert!((before.temperature - after.temperature).abs() < 0.2);
        assert!((before.humidity - after.humidity).abs() < 0.02);
    }

    #[test]
    fn the_first_day_takes_its_sky_or_rolls_like_any_other() {
        let overcast = Climate {
            first_sky: Some(Sky::Overcast),
            ..Climate::default()
        };
        assert_eq!(overcast.day(0).sky, Sky::Overcast);
        let rolled = Climate {
            first_sky: None,
            ..Climate::default()
        };
        let sky = rolled.day(0).sky;
        if rolled.bad_weather(0) {
            assert!(matches!(sky, Sky::Rain | Sky::Overcast));
        } else {
            let roll = lattice_hash(0, 7, rolled.seed);
            assert_eq!(sky, if roll < 0.6 { Sky::Clear } else { Sky::Humid });
        }
    }

    #[test]
    fn another_seed_brings_other_days() {
        let skies = |seed| {
            let climate = Climate {
                seed,
                ..Climate::default()
            };
            (1..60)
                .map(|index| climate.day(index).sky)
                .collect::<Vec<_>>()
        };
        let default = Climate::default().seed;
        assert_eq!(skies(1), skies(1));
        assert_eq!(skies(default), skies(default));
        assert_ne!(skies(1), skies(default));
    }

    #[test]
    fn the_waters_lanes_are_wet_puddles_raining_and_a_spare() {
        let water = GroundWater {
            wet: 0.25,
            puddles: 0.5,
            raining: 1.0,
        };
        assert_eq!(water.lanes(), [0.25, 0.5, 1.0, 0.0]);
    }
}
