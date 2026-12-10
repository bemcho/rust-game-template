//! Footsteps, one per surface and gait: a heel thud under the surface's texture,
//! softened and faded. The stock surfaces are a set of eight grounds; make a
//! `Surface` of your own from any texture.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use crate::noise::XorShift64;
use crate::{RATE, encode_wav, primed};

/// How a gait treads: its seed, the clip's length, its loudness and the body's
/// weight in the heel's thud (crawling drags more than it strikes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tread {
    pub seed: u64,
    pub duration: f32,
    pub gain: f32,
    pub strike: f32,
}

impl Tread {
    /// A walking step.
    pub const WALK: Self = Self {
        seed: 0xBE07,
        duration: 0.2,
        gain: 0.36,
        strike: 1.0,
    };
    /// A running step: longer, louder and harder.
    pub const RUN: Self = Self {
        seed: 0xB007,
        duration: 0.24,
        gain: 0.52,
        strike: 1.25,
    };
    /// A crawling step: long and soft, more drag than strike.
    pub const CRAWL: Self = Self {
        seed: 0xC2A1,
        duration: 0.38,
        gain: 0.26,
        strike: 0.35,
    };
    /// Walking, running and crawling.
    pub const ALL: [Self; 3] = [Self::WALK, Self::RUN, Self::CRAWL];
}

/// The heel's low thud: a tone at `pitch` gone in `decay` seconds, at `level` times the tread's strike.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heel {
    pub pitch: f32,
    pub decay: f32,
    pub level: f32,
}

/// What sounds over the heel, with its numbers (Hz, seconds, levels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Texture {
    /// Blades brushing the boot: the hiss through a band at `frequency`, rising over
    /// `attack` s, at `level`, over a low `rumble`.
    Brush {
        frequency: f32,
        damping: f32,
        attack: f32,
        level: f32,
        rumble: f32,
    },
    /// Loose soil: white and low noise.
    Soil { white: f32, low: f32 },
    /// A sunk heel: noise through a band sweeping up from `from` Hz by `sweep` Hz, and
    /// the suck of the boot pulling free at `suck_at` of the clip.
    Squelch {
        from: f32,
        sweep: f32,
        damping: f32,
        level: f32,
        suck_pitch: f32,
        suck_at: f32,
        suck_width: f32,
        suck_level: f32,
    },
    /// Little stones grinding: a grain at `chance` a sample, kept `keep` a sample, through a band.
    Crunch {
        chance: f32,
        keep: f32,
        frequency: f32,
        damping: f32,
        level: f32,
    },
    /// A sharp click dying in `decay` s and a short scuff, all times `scale`.
    Click {
        decay: f32,
        level: f32,
        scuff: f32,
        scale: f32,
    },
    /// A hard knock: a brief ring, a snap and sparse grit, all times `scale`.
    Knock {
        partials: [(f32, f32, f32); 2],
        snap: f32,
        snap_level: f32,
        chance: f32,
        keep: f32,
        grit: f32,
        scale: f32,
    },
    /// A loose stone rocking: a ring, again `echo_at` s later at `echo_level`, over a rumble.
    Clacks {
        partials: [(f32, f32, f32); 2],
        echo_at: f32,
        echo_level: f32,
        rumble: f32,
    },
    /// Sheet metal: inharmonic partials as loud as the strike (up to full) and a snap.
    Clang {
        partials: [(f32, f32, f32); 4],
        snap: f32,
        snap_level: f32,
    },
}

/// A ground and how a step sounds on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// Salts the tread's seed (`seed ^ (salt * 0x9E37)`), so each surface has its own grain.
    pub salt: u64,
    /// The clip lasts at least this long: a ringing surface rings on past the step.
    pub min_seconds: f32,
    pub heel: Heel,
    pub texture: Texture,
    /// A crawl's drag is heard on it (hard surfaces).
    pub drag: bool,
}

impl Surface {
    /// Grass and weeds: a soft heel, the blades brushing the boot after it.
    pub const WEEDS: Self = Self {
        salt: 1,
        min_seconds: 0.0,
        heel: Heel {
            pitch: 92.0,
            decay: 0.028,
            level: 0.38,
        },
        texture: Texture::Brush {
            frequency: 3400.0,
            damping: 0.9,
            attack: 0.025,
            level: 0.9,
            rumble: 0.5,
        },
        drag: false,
    };
    /// Bare earth: a dull thump and loose soil.
    pub const EARTH: Self = Self {
        salt: 2,
        min_seconds: 0.0,
        heel: Heel {
            pitch: 100.0,
            decay: 0.032,
            level: 0.58,
        },
        texture: Texture::Soil {
            white: 0.3,
            low: 1.55,
        },
        drag: false,
    };
    /// Wet ground: a sunk heel and the squelch of the boot pulling free.
    pub const MUD: Self = Self {
        salt: 3,
        min_seconds: 0.0,
        heel: Heel {
            pitch: 70.0,
            decay: 0.04,
            level: 0.5,
        },
        texture: Texture::Squelch {
            from: 260.0,
            sweep: 900.0,
            damping: 0.25,
            level: 0.7,
            suck_pitch: 190.0,
            suck_at: 0.55,
            suck_width: 0.018,
            suck_level: 0.25,
        },
        drag: false,
    };
    /// Crushed stone: a crunch of little stones grinding together.
    pub const GRAVEL: Self = Self {
        salt: 4,
        min_seconds: 0.0,
        heel: Heel {
            pitch: 105.0,
            decay: 0.022,
            level: 0.34,
        },
        texture: Texture::Crunch {
            chance: 0.09,
            keep: 0.82,
            frequency: 2600.0,
            damping: 1.1,
            level: 1.4,
        },
        drag: false,
    };
    /// A hard, flat surface: a sharp heel click and a short scuff.
    pub const ASPHALT: Self = Self {
        salt: 5,
        min_seconds: 0.0,
        heel: Heel {
            pitch: 125.0,
            decay: 0.018,
            level: 0.55,
        },
        texture: Texture::Click {
            decay: 0.004,
            level: 0.75,
            scuff: 0.08,
            scale: 1.6,
        },
        drag: true,
    };
    /// Rock: a hard knock with a brief stony ring and grit underfoot.
    pub const ROCK: Self = Self {
        salt: 6,
        min_seconds: 0.0,
        heel: Heel {
            pitch: 118.0,
            decay: 0.02,
            level: 0.5,
        },
        texture: Texture::Knock {
            partials: [(1650.0, 0.012, 0.22), (2380.0, 0.008, 0.14)],
            snap: 0.006,
            snap_level: 0.4,
            chance: 0.02,
            keep: 0.7,
            grit: 0.5,
            scale: 1.6,
        },
        drag: true,
    };
    /// Loose stepping stones: a hollow clack as a stone rocks, knocking once more.
    pub const STEPPING_STONES: Self = Self {
        salt: 7,
        min_seconds: 0.0,
        heel: Heel {
            pitch: 110.0,
            decay: 0.02,
            level: 0.32,
        },
        texture: Texture::Clacks {
            partials: [(540.0, 0.035, 0.45), (1370.0, 0.018, 0.25)],
            echo_at: 0.045,
            echo_level: 0.45,
            rumble: 0.25,
        },
        drag: true,
    };
    /// Sheet metal: a clang of inharmonic partials over a dull thud.
    pub const METAL: Self = Self {
        salt: 8,
        min_seconds: 0.5,
        heel: Heel {
            pitch: 82.0,
            decay: 0.03,
            level: 0.5,
        },
        texture: Texture::Clang {
            partials: [
                (318.0, 0.2, 0.3),
                (747.0, 0.14, 0.22),
                (1191.0, 0.09, 0.14),
                (1907.0, 0.05, 0.09),
            ],
            snap: 0.005,
            snap_level: 0.3,
        },
        drag: true,
    };
    /// The stock surfaces, salted 1 to 8 in this order.
    pub const ALL: [Self; 8] = [
        Self::WEEDS,
        Self::EARTH,
        Self::MUD,
        Self::GRAVEL,
        Self::ASPHALT,
        Self::ROCK,
        Self::STEPPING_STONES,
        Self::METAL,
    ];
}

/// Every step's loudness against the first design: half, -6 dB.
const MILDNESS: f32 = 0.5;
/// The one-pole low-pass over the whole step (0..1, smaller is duller): its
/// cutoff sits near 2.5 kHz, taking the click off the heel.
const SOFTEN: f32 = 0.3;
/// Seconds the step takes to reach full level.
const ATTACK: f32 = 0.012;

/// A two-pole band-pass (a state-variable filter), for resonant textures.
#[derive(Default)]
struct Band {
    low: f32,
    band: f32,
}

impl Band {
    fn pass(&mut self, input: f32, frequency: f32, damping: f32) -> f32 {
        let f = 2.0 * (PI * frequency / RATE as f32).sin();
        self.low += f * self.band;
        let high = input - self.low - damping * self.band;
        self.band += f * high;
        self.band
    }
}

/// A heel's low thud at `pitch`, gone in `decay` seconds.
fn thud(t: f32, pitch: f32, decay: f32) -> f32 {
    (TAU * pitch * t * (1.0 - t * 1.2).max(0.6)).sin() * (-t / decay).exp()
}

/// Decaying partials `(frequency, seconds to fade, level)`: a ringing body.
fn ring(t: f32, partials: &[(f32, f32, f32)]) -> f32 {
    partials
        .iter()
        .map(|&(frequency, decay, level)| (TAU * frequency * t).sin() * (-t / decay).exp() * level)
        .sum()
}

/// One sample's inputs.
#[derive(Clone, Copy)]
struct Moment {
    t: f32,
    duration: f32,
    fade: f32,
    white: f32,
    low: f32,
    hiss: f32,
    strike: f32,
}

/// What a step keeps between samples.
#[derive(Default)]
struct Filters {
    low: f32,
    grain: f32,
    band: Band,
}

/// One footstep on `surface` at `tread`'s gait, a one-shot, primed.
pub fn footstep(surface: Surface, tread: Tread) -> Arc<[u8]> {
    let Tread {
        seed,
        duration,
        gain,
        strike,
    } = tread;
    let duration = duration.max(surface.min_seconds);
    let mut rng = XorShift64::new(seed ^ (surface.salt * 0x9E37));
    let mut filters = Filters::default();
    let count = (duration * RATE as f32) as usize;
    let mut soft = 0.0;
    let samples = (0..count).map(|i| {
        let t = i as f32 / RATE as f32;
        let fade = 1.0 - t / duration;
        let white = rng.next_f32() * 2.0 - 1.0;
        filters.low += (white - filters.low) * 0.18;
        let hiss = white - filters.low;
        // A crawl drags the knees and gear over hard ground.
        let drag = hiss * (1.0 - strike).max(0.0) * 0.3 * fade;
        let Heel {
            pitch,
            decay,
            level,
        } = surface.heel;
        let heel = thud(t, pitch, decay) * level * strike;
        let at = Moment {
            t,
            duration,
            fade,
            white,
            low: filters.low,
            hiss,
            strike,
        };
        let sample = surface.texture.sample(heel, at, &mut filters, &mut rng);
        let sample = if surface.drag { sample + drag } else { sample };
        soft += (sample - soft) * SOFTEN;
        soft * gain * MILDNESS * (t / ATTACK).min(1.0) * fade
    });
    primed(&encode_wav(RATE, count, samples))
}

impl Texture {
    /// The step's sample: `heel` plus this texture, before a crawl's drag.
    fn sample(&self, heel: f32, at: Moment, filters: &mut Filters, rng: &mut XorShift64) -> f32 {
        let Moment {
            t,
            duration,
            fade,
            white,
            low,
            hiss,
            strike,
        } = at;
        match *self {
            Self::Brush {
                frequency,
                damping,
                attack,
                level,
                rumble,
            } => {
                let brush = filters.band.pass(hiss, frequency, damping)
                    * (t / attack).min(1.0)
                    * fade.powi(2);
                heel + brush * level + low * rumble * fade.powi(3)
            }
            Self::Soil { white: w, low: l } => heel + (white * w + low * l) * fade.powi(2),
            Self::Squelch {
                from,
                sweep,
                damping,
                level,
                suck_pitch,
                suck_at,
                suck_width,
                suck_level,
            } => {
                let sweep = from + sweep * (t / duration);
                let squelch = filters.band.pass(white, sweep, damping) * fade.powf(1.5);
                let suck = (TAU * suck_pitch * (t - duration * suck_at)).sin()
                    * (-((t - duration * suck_at) / suck_width).powi(2)).exp();
                heel + squelch * level + suck * suck_level
            }
            Self::Crunch {
                chance,
                keep,
                frequency,
                damping,
                level,
            } => {
                if rng.next_f32() < chance * fade.powf(1.5) {
                    filters.grain = rng.next_f32() * 2.0 - 1.0;
                }
                filters.grain *= keep;
                heel + filters.band.pass(filters.grain, frequency, damping) * level
            }
            Self::Click {
                decay,
                level,
                scuff,
                scale,
            } => {
                let click = hiss * (-t / decay).exp();
                (heel + click * level + hiss * scuff * fade.powi(3)) * scale
            }
            Self::Knock {
                partials,
                snap,
                snap_level,
                chance,
                keep,
                grit,
                scale,
            } => {
                if rng.next_f32() < chance * fade {
                    filters.grain = rng.next_f32() * 2.0 - 1.0;
                }
                filters.grain *= keep;
                let knock = ring(t, &partials);
                (heel + knock + hiss * (-t / snap).exp() * snap_level + filters.grain * grit)
                    * scale
            }
            Self::Clacks {
                partials,
                echo_at,
                echo_level,
                rumble,
            } => {
                let clack = |start: f32| {
                    let age = t - start;
                    if age < 0.0 { 0.0 } else { ring(age, &partials) }
                };
                heel + clack(0.0) + clack(echo_at) * echo_level + low * rumble * fade.powi(2)
            }
            Self::Clang {
                partials,
                snap,
                snap_level,
            } => {
                heel + ring(t, &partials) * strike.min(1.0) + hiss * (-t / snap).exp() * snap_level
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PRIME_SAMPLES;
    use crate::wav::samples;

    #[test]
    fn steps_are_half_as_loud_and_mild() {
        // The loudest surface at the loudest gait stayed under 0.55 before
        // (peak 0.98 at the limit); halved and softened it stays under 0.4.
        for surface in Surface::ALL {
            for tread in Tread::ALL {
                let clip = samples(&footstep(surface, tread));
                let peak = clip.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
                assert!(peak < 0.4, "{surface:?} peaks at {peak}");
            }
        }
    }

    #[test]
    fn every_ground_and_gait_sounds_its_own_step_without_clipping() {
        let mut heard = Vec::new();
        for surface in Surface::ALL {
            for tread in Tread::ALL {
                let clip = samples(&footstep(surface, tread));
                let peak = clip.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
                assert!((0.025..0.98).contains(&peak), "{surface:?} peaks at {peak}");
                assert!(
                    clip.last().is_some_and(|s| s.abs() < 0.01),
                    "{surface:?} clicks off"
                );
                heard.push(clip);
            }
        }
        for (i, a) in heard.iter().enumerate() {
            assert!(
                heard[..i].iter().all(|b| b != a),
                "clip {i} repeats another"
            );
        }
    }

    #[test]
    fn the_stock_surfaces_are_salted_by_their_place() {
        for (i, surface) in Surface::ALL.iter().enumerate() {
            assert_eq!(surface.salt, i as u64 + 1);
        }
    }

    #[test]
    fn metal_rings_on_past_a_short_step() {
        let header = 44;
        let metal = footstep(Surface::METAL, Tread::WALK);
        let lead = 2 * PRIME_SAMPLES;
        assert_eq!(
            metal.len(),
            header + lead + 2 * (0.5 * RATE as f32) as usize
        );
        let asphalt = footstep(Surface::ASPHALT, Tread::WALK);
        assert_eq!(
            asphalt.len(),
            header + lead + 2 * (0.2 * RATE as f32) as usize
        );
    }

    #[test]
    fn a_surface_of_ones_own_changes_the_step() {
        let Texture::Clang { partials, snap, .. } = Surface::METAL.texture else {
            unreachable!("metal is a clang");
        };
        let quiet_snap = Surface {
            texture: Texture::Clang {
                partials,
                snap,
                snap_level: 0.0,
            },
            ..Surface::METAL
        };
        assert_ne!(
            footstep(quiet_snap, Tread::WALK),
            footstep(Surface::METAL, Tread::WALK)
        );
    }

    #[test]
    fn only_hard_surfaces_drag() {
        let drags = Surface::ALL.map(|surface| surface.drag);
        assert_eq!(drags, [false, false, false, false, true, true, true, true]);
    }
}
