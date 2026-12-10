//! The wind's gust scheduler: as a gust blows, it picks which one-shot of the
//! [`GustBank`] sounds and how loud, from a generator seeded for each gust. The
//! game plays the picks; the clips are the bank's [`samples`](Puff::samples).

use crate::noise::XorShift64;
use crate::wind::{
    CREAKS, Creak, FLAPS, Flap, Odds, PUFFS, Puff, RUSTLES, Rustle, WHISTLES, Whistle,
};

/// The generator's seed for the first gust; every gust takes its own.
const GUST_SEED: u64 = 0x6057_3D00;

/// The wind's one-shots, by kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Puff,
    Flap,
    Whistle,
    Rustle,
    Creak,
}

impl Family {
    pub const ALL: [Self; 5] = [
        Self::Puff,
        Self::Flap,
        Self::Whistle,
        Self::Rustle,
        Self::Creak,
    ];

    /// A variant's volume at `gust`, from its peak at a full gust: the
    /// puffs, whistles, rustles and creaks follow the gust, the cloth's slaps
    /// its square.
    fn volume(self, gain: f32, gust: f32) -> f32 {
        match self {
            Self::Flap => gain * gust * gust,
            Self::Puff | Self::Whistle | Self::Rustle | Self::Creak => gain * gust,
        }
    }
}

/// When a family sounds: none up to `onset` gust, rising to `full` events a
/// second at a full gust.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cadence {
    pub onset: f32,
    pub full: f32,
}

/// The one-shots a scheduler picks from, and each family's cadence (by
/// `Family as usize`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GustBank {
    pub puffs: &'static [Puff],
    pub flaps: &'static [Flap],
    pub whistles: &'static [Whistle],
    pub rustles: &'static [Rustle],
    pub creaks: &'static [Creak],
    pub cadences: [Cadence; 5],
}

impl GustBank {
    /// The stock banks; puffs and rustles come with any gust, the rest from
    /// about half way.
    pub const STOCK: Self = Self {
        puffs: &PUFFS,
        flaps: &FLAPS,
        whistles: &WHISTLES,
        rustles: &RUSTLES,
        creaks: &CREAKS,
        cadences: [
            Cadence {
                onset: 0.15,
                full: 2.2,
            }, // puffs
            Cadence {
                onset: 0.5,
                full: 1.3,
            }, // flaps
            Cadence {
                onset: 0.4,
                full: 1.0,
            }, // whistles
            Cadence {
                onset: 0.1,
                full: 2.4,
            }, // rustles
            Cadence {
                onset: 0.45,
                full: 0.35,
            }, // creaks
        ],
    };

    /// Events a second of `family` at `gust`: none up to the family's onset,
    /// rising to its full cadence at a full gust.
    pub fn rate(&self, family: Family, gust: f32) -> f32 {
        let Cadence { onset, full } = self.cadences[family as usize];
        ((gust - onset) / (1.0 - onset)).clamp(0.0, 1.0) * full
    }

    /// The variants of `family` in the bank.
    pub fn variants(&self, family: Family) -> usize {
        match family {
            Family::Puff => self.puffs.len(),
            Family::Flap => self.flaps.len(),
            Family::Whistle => self.whistles.len(),
            Family::Rustle => self.rustles.len(),
            Family::Creak => self.creaks.len(),
        }
    }

    /// Each variant's samples, in bank order (peaking at 1). Each is a one-shot: encode it
    /// with [`encode_wav`](crate::encode_wav) and lead it with [`primed`](crate::primed).
    pub fn voices(&self, family: Family) -> Vec<Vec<f32>> {
        match family {
            Family::Puff => self.puffs.iter().map(Puff::samples).collect(),
            Family::Flap => self.flaps.iter().map(Flap::samples).collect(),
            Family::Whistle => self.whistles.iter().map(Whistle::samples).collect(),
            Family::Rustle => self.rustles.iter().map(Rustle::samples).collect(),
            Family::Creak => self.creaks.iter().map(Creak::samples).collect(),
        }
    }

    /// A variant's peak at a full gust, and its odds.
    fn traits(&self, family: Family, variant: usize) -> Option<(f32, Odds)> {
        match family {
            Family::Puff => self.puffs.get(variant).map(|p| (p.gain, p.odds)),
            Family::Flap => self.flaps.get(variant).map(|f| (f.gain, f.odds)),
            Family::Whistle => self.whistles.get(variant).map(|w| (w.gain, w.odds)),
            Family::Rustle => self.rustles.get(variant).map(|r| (r.gain, r.odds)),
            Family::Creak => self.creaks.get(variant).map(|c| (c.gain, c.odds)),
        }
    }
}

impl Default for GustBank {
    fn default() -> Self {
        Self::STOCK
    }
}

/// One of the wind's one-shots, to play now at `volume`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gusted {
    pub family: Family,
    pub variant: usize,
    pub volume: f32,
}

/// Picks the wind's one-shots as a gust blows: each family's events come at
/// its bank's rate, each a variant drawn by its `Odds` from a generator
/// seeded for this gust, never the one the family played last.
#[derive(Default)]
pub struct GustScheduler {
    /// The one-shots to pick from; the stock bank by default.
    bank: GustBank,
    /// Gusts blown so far.
    gusts: u64,
    /// This gust's generator; none in a calm.
    rng: Option<XorShift64>,
    /// Each family's countdown to its next event, in events.
    due: [f32; 5],
    /// Each family's last variant.
    last: [Option<usize>; 5],
}

impl GustScheduler {
    /// A scheduler over `bank`; `default()` takes the stock bank.
    pub fn new(bank: GustBank) -> Self {
        Self {
            bank,
            ..Self::default()
        }
    }

    /// The events of the `dt` seconds just blown at `gust`; cloth flaps
    /// only when `exposed` to the wind.
    pub fn advance(&mut self, gust: f32, dt: f32, exposed: bool) -> Vec<Gusted> {
        if gust <= 0.0 {
            self.rng = None;
            return Vec::new();
        }
        if self.rng.is_none() {
            self.gusts += 1;
            let seed = GUST_SEED.wrapping_add(self.gusts.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut rng = XorShift64::new(seed);
            self.due = Family::ALL.map(|_| rng.range(0.2, 1.0));
            self.rng = Some(rng);
        }
        let mut events = Vec::new();
        for family in Family::ALL {
            if family == Family::Flap && !exposed {
                continue;
            }
            let f = family as usize;
            self.due[f] -= self.bank.rate(family, gust) * dt;
            while self.due[f] <= 0.0 {
                let Some(rng) = self.rng.as_mut() else {
                    break;
                };
                self.due[f] += rng.range(0.5, 1.5);
                events.extend(self.pick(family, gust));
            }
        }
        events
    }

    /// A variant of `family` open at `gust`, drawn by weight, not the last.
    fn pick(&mut self, family: Family, gust: f32) -> Option<Gusted> {
        let bank = self.bank;
        let last = self.last[family as usize];
        let open = |variant: &usize| {
            last != Some(*variant)
                && bank
                    .traits(family, *variant)
                    .is_some_and(|(_, o)| o.gust <= gust)
        };
        let weight = |variant: usize| bank.traits(family, variant).map_or(0.0, |(_, o)| o.weight);
        let total: f32 = (0..bank.variants(family)).filter(open).map(weight).sum();
        let mut roll = self.rng.as_mut()?.next_f32() * total;
        let variant = (0..bank.variants(family))
            .filter(open)
            .find(|&variant| {
                roll -= weight(variant);
                roll < 0.0
            })
            // Rounding can leave the roll at the very top.
            .or_else(|| (0..bank.variants(family)).rev().find(open))?;
        self.last[family as usize] = Some(variant);
        let (gain, _) = bank.traits(family, variant)?;
        Some(Gusted {
            family,
            variant,
            volume: family.volume(gain, gust),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scheduler's events over `seconds` of a steady `gust`, at 60 frames
    /// a second.
    fn blow(scheduler: &mut GustScheduler, gust: f32, seconds: f32, exposed: bool) -> Vec<Gusted> {
        let frames = (seconds * 60.0) as usize;
        (0..frames)
            .flat_map(|_| scheduler.advance(gust, 1.0 / 60.0, exposed))
            .collect()
    }

    fn count(events: &[Gusted], family: Family) -> usize {
        events.iter().filter(|e| e.family == family).count()
    }

    #[test]
    // A calm is silent: no one-shot.
    fn a_calm_is_silent() {
        let mut scheduler = GustScheduler::default();
        assert!(blow(&mut scheduler, 0.0, 120.0, true).is_empty());
    }

    #[test]
    // A light gust brings only puffs and rustles; a stronger one more of
    // them, and the rest from about half way; a full gust the most of all.
    fn the_events_come_faster_as_the_gust_rises() {
        let counts = |gust| {
            let events = blow(&mut GustScheduler::default(), gust, 300.0, true);
            Family::ALL.map(|family| count(&events, family))
        };
        let [light, middle, full] = [0.3, 0.7, 1.0].map(counts);
        let [puffs, flaps, whistles, rustles, creaks] = [0, 1, 2, 3, 4];
        assert!(light[puffs] > 0 && light[rustles] > 0);
        assert!(light[flaps] == 0 && light[whistles] == 0 && light[creaks] == 0);
        for family in [puffs, flaps, whistles, rustles, creaks] {
            assert!(full[family] > middle[family], "{middle:?} {full:?}");
            assert!(middle[family] > light[family], "{light:?} {middle:?}");
        }
        // Puffs a second or two at the peak, a slap cluster about every
        // second, a whistle about every second, a rustle every half second
        // and a creak every few seconds.
        let per_second = full.map(|n| n as f32 / 300.0);
        assert!((1.6..2.8).contains(&per_second[puffs]), "{per_second:?}");
        assert!((0.9..1.8).contains(&per_second[flaps]), "{per_second:?}");
        assert!((0.6..1.4).contains(&per_second[whistles]), "{per_second:?}");
        assert!((1.8..3.0).contains(&per_second[rustles]), "{per_second:?}");
        assert!((0.2..0.5).contains(&per_second[creaks]), "{per_second:?}");
        for family in Family::ALL {
            assert_eq!(GustBank::STOCK.rate(family, 0.0), 0.0);
        }
    }

    #[test]
    // Cloth flaps only when exposed; the rest blow either way.
    fn cloth_flaps_only_when_exposed() {
        let sheltered = blow(&mut GustScheduler::default(), 1.0, 120.0, false);
        assert_eq!(count(&sheltered, Family::Flap), 0);
        for family in [Family::Puff, Family::Whistle, Family::Rustle, Family::Creak] {
            assert!(count(&sheltered, family) > 0, "{family:?}");
        }
        let exposed = blow(&mut GustScheduler::default(), 1.0, 120.0, true);
        assert!(count(&exposed, Family::Flap) > 0);
    }

    #[test]
    // Every family plays all kinds: never one variant twice in a row, every
    // variant heard over many strong gusts, and the louder one-shots in the
    // louder gusts.
    fn no_variant_plays_twice_in_a_row_and_every_one_is_heard() {
        let mut scheduler = GustScheduler::default();
        let mut events = Vec::new();
        for _ in 0..60 {
            events.extend(blow(&mut scheduler, 1.0, 8.0, true));
            blow(&mut scheduler, 0.0, 1.0, true);
        }
        for family in Family::ALL {
            let played: Vec<usize> = events
                .iter()
                .filter(|e| e.family == family)
                .map(|e| e.variant)
                .collect();
            assert!(played.windows(2).all(|w| w[0] != w[1]), "{family:?}");
            for variant in 0..GustBank::STOCK.variants(family) {
                assert!(played.contains(&variant), "{family:?} {variant}");
            }
        }
        let quiet = blow(&mut GustScheduler::default(), 0.75, 60.0, true);
        let loud = blow(&mut GustScheduler::default(), 1.0, 60.0, true);
        let mean =
            |events: &[Gusted]| events.iter().map(|e| e.volume).sum::<f32>() / events.len() as f32;
        assert!(
            mean(&loud) > mean(&quiet),
            "{} {}",
            mean(&quiet),
            mean(&loud)
        );
    }

    #[test]
    // The same gust blows the same way every run; the next gust differently.
    fn each_gust_is_seeded_and_the_next_differs() {
        let gust = |scheduler: &mut GustScheduler| blow(scheduler, 1.0, 8.0, true);
        let (mut a, mut b) = (GustScheduler::default(), GustScheduler::default());
        let first = gust(&mut a);
        assert_eq!(first, gust(&mut b));
        blow(&mut a, 0.0, 1.0, true);
        let second = gust(&mut a);
        assert!(!first.is_empty() && second != first);
    }

    #[test]
    fn the_default_bank_is_the_stock_one_with_its_sizes() {
        let stock_sizes = [8, 8, 21, 8, 5];
        assert_eq!(GustBank::default(), GustBank::STOCK);
        for (family, size) in Family::ALL.into_iter().zip(stock_sizes) {
            assert_eq!(GustBank::STOCK.variants(family), size, "{family:?}");
        }
    }

    #[test]
    // A bank of one's own: its one-variant families sound once (the no-repeat
    // rule leaves them silent after), and its empty families never.
    fn a_bank_of_ones_own_plays_only_its_variants() {
        static ONE_PUFF: [Puff; 1] = [PUFFS[0]];
        static ONE_RUSTLE: [Rustle; 1] = [RUSTLES[0]];
        let bank = GustBank {
            puffs: &ONE_PUFF,
            flaps: &[],
            whistles: &[],
            rustles: &ONE_RUSTLE,
            creaks: &[],
            cadences: GustBank::STOCK.cadences,
        };
        assert_ne!(bank, GustBank::STOCK);
        let events = blow(&mut GustScheduler::new(bank), 1.0, 60.0, true);
        assert!(count(&events, Family::Puff) > 0);
        assert!(count(&events, Family::Rustle) > 0);
        assert!(
            events
                .iter()
                .all(|e| matches!(e.family, Family::Puff | Family::Rustle) && e.variant == 0),
            "{events:?}"
        );
    }

    #[test]
    fn voices_are_one_per_variant() {
        assert_eq!(GustBank::STOCK.voices(Family::Whistle).len(), 21);
    }
}
