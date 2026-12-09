//! What a blast looks like: glows in physical units, smoke stages, the shards' material and the
//! flash.

/// Fire and smoke each have this many stages: a part moves on to the next as it ages.
pub const STAGES: usize = 5;

/// Puffs, sparks and pieces in one blast.
pub(crate) const FIRE: u32 = 16;
pub(crate) const SPARKS: u32 = 28;
pub(crate) const DEBRIS: u32 = 9;
pub(crate) const SMOKE: u32 = 14;
/// The longest any part of a blast lasts: the smoke's life after its delay.
pub(crate) const LONGEST: f32 = 9.5;
pub(crate) const GRAVITY: f32 = 9.8;
/// Seconds between a wreck's wisps, the shortest and the longest: sparse,
/// a tell for the eye that lingers, not a fire.
pub(crate) const SMOULDER_EVERY: (f32, f32) = (7.0, 19.0);
/// Sparks in a wisp.
pub(crate) const WISP_SPARKS: u32 = 3;

/// What one part of a blast is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mote {
    Fire,
    Smoke,
    Spark,
    Debris,
}

/// A part's material stage at `progress` of its life, of `stages`.
pub(crate) fn stage_at(progress: f32, stages: usize) -> usize {
    ((progress * stages as f32) as usize).min(stages - 1)
}

/// The flash's strength `age` seconds in: it fades as a square, to nothing at `fade`.
pub(crate) fn flash_strength(peak: f32, fade: f32, age: f32) -> f32 {
    let left = (1.0 - age / fade).max(0.0);
    peak * left * left
}

/// A linear colour times a strength, in nits: an additive emissive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub colour: [f32; 3],
    pub strength: f32,
}

/// One smoke stage: its sRGB grey (blue a little less) and opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Haze {
    pub grey: f32,
    pub alpha: f32,
}

/// A hot shard's material.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shard {
    /// sRGB base colour.
    pub colour: [f32; 3],
    pub glow: Glow,
    pub metallic: f32,
    pub roughness: f32,
}

/// The flash that lights the ground round a blast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlashLook {
    /// sRGB.
    pub colour: [f32; 3],
    /// The peak, in lumens.
    pub peak: f32,
    /// How far it reaches, in metres.
    pub range: f32,
    /// How long it takes to fade, in seconds.
    pub fade: f32,
}

/// Everything a blast looks like. [`Default`] is the stock look, tuned for a bright day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlastLook {
    /// White hot cooling to an ember, one stage per fifth of a puff's life.
    pub fire: [Glow; STAGES],
    /// Lightening and thinning.
    pub smoke: [Haze; STAGES],
    pub spark: Glow,
    pub shard: Shard,
    pub flash: FlashLook,
}

impl BlastLook {
    /// The camera exposure the stock glows are tuned for: a bright day.
    pub const REFERENCE_EV100: f32 = 13.0;

    /// This look for a camera at `ev100`: every glow's strength and the flash's peak are scaled
    /// by two to the power of the stops away from [`Self::REFERENCE_EV100`]. Colours, smoke and
    /// the rest are unchanged.
    pub fn at_exposure(self, ev100: f32) -> Self {
        let scale = 2f32.powf(ev100 - Self::REFERENCE_EV100);
        let glow = |glow: Glow| Glow {
            strength: glow.strength * scale,
            ..glow
        };
        Self {
            fire: self.fire.map(glow),
            spark: glow(self.spark),
            shard: Shard {
                glow: glow(self.shard.glow),
                ..self.shard
            },
            flash: FlashLook {
                peak: self.flash.peak * scale,
                ..self.flash
            },
            ..self
        }
    }

    /// `Ok` if every number is finite; strengths, the peak and colours are at least 0; the range
    /// and fade are above 0; and every grey and alpha lies in 0 to 1. The error names the field.
    pub fn validate(&self) -> Result<(), String> {
        for (stage, glow) in self.fire.iter().enumerate() {
            glow.validate(&format!("fire[{stage}]"))?;
        }
        for (stage, haze) in self.smoke.iter().enumerate() {
            fraction(&format!("smoke[{stage}].grey"), haze.grey)?;
            fraction(&format!("smoke[{stage}].alpha"), haze.alpha)?;
        }
        self.spark.validate("spark")?;
        colour("shard.colour", self.shard.colour)?;
        self.shard.glow.validate("shard.glow")?;
        finite("shard.metallic", self.shard.metallic)?;
        finite("shard.roughness", self.shard.roughness)?;
        colour("flash.colour", self.flash.colour)?;
        at_least_zero("flash.peak", self.flash.peak)?;
        above_zero("flash.range", self.flash.range)?;
        above_zero("flash.fade", self.flash.fade)
    }
}

impl Glow {
    fn validate(&self, name: &str) -> Result<(), String> {
        colour(&format!("{name}.colour"), self.colour)?;
        at_least_zero(&format!("{name}.strength"), self.strength)
    }
}

fn check(name: &str, value: f32, rule: &str, holds: bool) -> Result<(), String> {
    if value.is_finite() && holds {
        Ok(())
    } else {
        Err(format!("{name} must be {rule}, not {value}"))
    }
}

fn finite(name: &str, value: f32) -> Result<(), String> {
    check(name, value, "finite", true)
}

fn at_least_zero(name: &str, value: f32) -> Result<(), String> {
    check(name, value, "at least 0", value >= 0.0)
}

fn above_zero(name: &str, value: f32) -> Result<(), String> {
    check(name, value, "above 0", value > 0.0)
}

fn fraction(name: &str, value: f32) -> Result<(), String> {
    check(name, value, "between 0 and 1", (0.0..=1.0).contains(&value))
}

fn colour(name: &str, rgb: [f32; 3]) -> Result<(), String> {
    rgb.iter()
        .enumerate()
        .try_for_each(|(channel, &value)| at_least_zero(&format!("{name}[{channel}]"), value))
}

impl Default for BlastLook {
    fn default() -> Self {
        let glow = |colour, strength| Glow { colour, strength };
        let haze = |grey, alpha| Haze { grey, alpha };
        Self {
            // Emissive of the fireball's stages in physical units, for the daytime exposure
            // (EV 13): white hot, cooling to an ember.
            fire: [
                glow([1.0, 0.85, 0.55], 200_000.0),
                glow([1.0, 0.62, 0.22], 110_000.0),
                glow([1.0, 0.42, 0.08], 60_000.0),
                glow([1.0, 0.26, 0.04], 30_000.0),
                glow([0.8, 0.13, 0.03], 10_000.0),
            ],
            smoke: [
                haze(0.2, 0.65),
                haze(0.26, 0.48),
                haze(0.31, 0.3),
                haze(0.34, 0.18),
                haze(0.36, 0.08),
            ],
            spark: glow([1.0, 0.75, 0.35], 150_000.0),
            shard: Shard {
                colour: [0.08, 0.07, 0.07],
                glow: glow([1.0, 0.3, 0.05], 2_000.0),
                metallic: 0.8,
                roughness: 0.6,
            },
            flash: FlashLook {
                colour: [1.0, 0.65, 0.3],
                peak: 6.0e7,
                range: 45.0,
                fade: 0.7,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_look_is_the_stock_numbers() {
        let look = BlastLook::default();
        let fire = [
            ([1.0, 0.85, 0.55], 200_000.0),
            ([1.0, 0.62, 0.22], 110_000.0),
            ([1.0, 0.42, 0.08], 60_000.0),
            ([1.0, 0.26, 0.04], 30_000.0),
            ([0.8, 0.13, 0.03], 10_000.0),
        ];
        for (stage, (colour, strength)) in fire.into_iter().enumerate() {
            assert_eq!(look.fire[stage].colour, colour, "fire[{stage}].colour");
            assert_eq!(
                look.fire[stage].strength, strength,
                "fire[{stage}].strength"
            );
        }
        let smoke = [
            (0.2, 0.65),
            (0.26, 0.48),
            (0.31, 0.3),
            (0.34, 0.18),
            (0.36, 0.08),
        ];
        for (stage, (grey, alpha)) in smoke.into_iter().enumerate() {
            assert_eq!(look.smoke[stage].grey, grey, "smoke[{stage}].grey");
            assert_eq!(look.smoke[stage].alpha, alpha, "smoke[{stage}].alpha");
        }
        assert_eq!(look.spark.colour, [1.0, 0.75, 0.35]);
        assert_eq!(look.spark.strength, 150_000.0);
        assert_eq!(look.shard.colour, [0.08, 0.07, 0.07]);
        assert_eq!(look.shard.glow.colour, [1.0, 0.3, 0.05]);
        assert_eq!(look.shard.glow.strength, 2_000.0);
        assert_eq!(look.shard.metallic, 0.8);
        assert_eq!(look.shard.roughness, 0.6);
        assert_eq!(look.flash.colour, [1.0, 0.65, 0.3]);
        assert_eq!(look.flash.peak, 6.0e7);
        assert_eq!(look.flash.range, 45.0);
        assert_eq!(look.flash.fade, 0.7);
        assert_eq!(BlastLook::REFERENCE_EV100, 13.0);
    }

    #[test]
    fn at_the_reference_exposure_nothing_changes() {
        let stock = BlastLook::default();
        let same = stock.at_exposure(13.0);
        assert_eq!(same, stock);
        let strengths = |look: &BlastLook| {
            look.fire
                .iter()
                .map(|glow| glow.strength)
                .chain([
                    look.spark.strength,
                    look.shard.glow.strength,
                    look.flash.peak,
                ])
                .map(f32::to_bits)
                .collect::<Vec<_>>()
        };
        assert_eq!(strengths(&same), strengths(&stock));
    }

    #[test]
    fn a_brighter_camera_dims_the_glows_by_its_stops() {
        let stock = BlastLook::default();
        let dim = stock.at_exposure(10.0);
        let eighth = |dimmed: f32, stock: f32| {
            assert!(
                (dimmed - stock / 8.0).abs() <= stock / 8.0 * 1e-6,
                "{dimmed}"
            );
        };
        for stage in 0..STAGES {
            eighth(dim.fire[stage].strength, stock.fire[stage].strength);
            assert_eq!(dim.fire[stage].colour, stock.fire[stage].colour);
        }
        eighth(dim.spark.strength, stock.spark.strength);
        eighth(dim.shard.glow.strength, stock.shard.glow.strength);
        eighth(dim.flash.peak, stock.flash.peak);
        // Everything else is as it was.
        assert_eq!(dim.smoke, stock.smoke);
        assert_eq!(dim.spark.colour, stock.spark.colour);
        assert_eq!(dim.shard.colour, stock.shard.colour);
        assert_eq!(dim.shard.glow.colour, stock.shard.glow.colour);
        assert_eq!(dim.shard.metallic, stock.shard.metallic);
        assert_eq!(dim.shard.roughness, stock.shard.roughness);
        assert_eq!(dim.flash.colour, stock.flash.colour);
        assert_eq!(dim.flash.range, stock.flash.range);
        assert_eq!(dim.flash.fade, stock.flash.fade);
    }

    #[test]
    fn a_bad_look_names_its_field() {
        assert_eq!(BlastLook::default().validate(), Ok(()));
        let named = |look: BlastLook, field: &str| {
            let error = look.validate().expect_err(field);
            assert!(error.starts_with(field), "{error:?} should name {field}");
        };

        let mut look = BlastLook::default();
        look.flash.fade = 0.0;
        assert_eq!(
            look.validate(),
            Err("flash.fade must be above 0, not 0".to_string())
        );
        let mut look = BlastLook::default();
        look.flash.range = -1.0;
        named(look, "flash.range");
        let mut look = BlastLook::default();
        look.fire[2].strength = f32::NAN;
        named(look, "fire[2].strength");
        let mut look = BlastLook::default();
        look.smoke[0].alpha = 1.5;
        named(look, "smoke[0].alpha");
    }

    #[test]
    fn stages_split_a_life_in_fifths() {
        assert_eq!(stage_at(0.0, 5), 0);
        assert_eq!(stage_at(0.2, 5), 1);
        assert_eq!(stage_at(0.99, 5), 4);
        assert_eq!(stage_at(1.0, 5), 4);
    }

    #[test]
    fn the_flash_fades_as_a_square_to_nothing() {
        assert_eq!(flash_strength(100.0, 0.7, 0.0), 100.0);
        assert!((flash_strength(100.0, 0.7, 0.35) - 25.0).abs() < 1e-4);
        assert_eq!(flash_strength(100.0, 0.7, 0.7), 0.0);
        assert_eq!(flash_strength(100.0, 0.7, 2.0), 0.0);
    }
}
