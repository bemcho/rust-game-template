//! How water gathers on a surface while it rains and leaves after: one quantity's
//! linear rise and drain. The climate fills the ground's water with it; a game may use
//! it for a quantity of its own.

/// How long a quantity takes to rise from dry to full while it rains, and to
/// drain from full to dry once it has stopped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    pub rise_h: f32,
    pub drain_h: f32,
}

/// The level, from 0 (dry) to 1 (full), after `hours_wet` hours of rain and
/// then `hours_dry` hours without. Rain that stops early drains from where it
/// got to, at the ramp's own pace.
pub fn level(ramp: Ramp, hours_wet: f32, hours_dry: f32) -> f32 {
    let risen = (hours_wet / ramp.rise_h).clamp(0.0, 1.0);
    (risen - hours_dry.max(0.0) / ramp.drain_h).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUDDLES: Ramp = Ramp {
        rise_h: 2.0,
        drain_h: 4.0,
    };

    #[test]
    fn a_surface_starts_dry_and_fills_over_the_rise() {
        assert_eq!(level(PUDDLES, 0.0, 0.0), 0.0);
        assert_eq!(level(PUDDLES, 1.0, 0.0), 0.5);
        assert_eq!(level(PUDDLES, 2.0, 0.0), 1.0);
        assert_eq!(level(PUDDLES, 30.0, 0.0), 1.0, "no fuller than full");
    }

    #[test]
    fn a_full_surface_drains_over_the_drain_time() {
        assert_eq!(level(PUDDLES, 24.0, 2.0), 0.5);
        assert_eq!(level(PUDDLES, 24.0, 4.0), 0.0);
        assert_eq!(level(PUDDLES, 24.0, 9.0), 0.0, "no drier than dry");
    }

    #[test]
    fn rain_that_stops_early_drains_from_where_it_got_to() {
        assert_eq!(level(PUDDLES, 1.0, 0.0), 0.5);
        assert_eq!(level(PUDDLES, 1.0, 1.0), 0.25);
        assert_eq!(level(PUDDLES, 1.0, 2.0), 0.0);
    }

    #[test]
    fn the_level_never_rises_with_time_dry_or_falls_with_time_wet() {
        for hours in 0..80 {
            let hours = hours as f32 * 0.1;
            assert!(level(PUDDLES, hours, 0.0) <= level(PUDDLES, hours + 0.1, 0.0));
            assert!(level(PUDDLES, 5.0, hours) >= level(PUDDLES, 5.0, hours + 0.1));
        }
    }
}
