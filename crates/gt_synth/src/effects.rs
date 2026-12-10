use std::f32::consts::TAU;
use std::sync::Arc;

use crate::clip::{once, render};
use crate::noise::XorShift64;
use crate::wav::primed;

/// Two soft rising pings, 0.55 s: something is ready. A one-shot, primed.
pub fn ready_signal() -> Arc<[u8]> {
    primed(&render(0.55, |t| {
        let ping = |start: f32, freq: f32| {
            let age = (t - start).max(0.0);
            let phase = TAU * freq * age;
            (phase.sin() + 0.25 * (phase * 2.0).sin())
                * (age / 0.015).min(1.0)
                * (-age * 13.0).exp()
        };
        (ping(0.0, 393.0) * 0.17 + ping(0.11, 523.0) * 0.15) * ((0.55 - t) * 20.0).min(1.0)
    }))
}

/// A plain step or thud: a tone at `pitch` falling a third over the clip, under
/// gritty noise; `duration` seconds at `gain`. A one-shot, primed.
pub fn step(seed: u64, duration: f32, pitch: f32, gain: f32) -> Arc<[u8]> {
    let mut rng = XorShift64::new(seed);
    let mut low = 0.0;
    primed(&render(duration, |t| {
        let white = rng.next_f32() * 2.0 - 1.0;
        low += (white - low) * 0.18;
        let phase = TAU * pitch * t * (1.0 - t / duration * 0.33);
        let impact = phase.sin() * (-t / 0.032).exp();
        let grit = (white * 0.30 + low * 1.55) * (1.0 - t / duration).powi(2);
        let envelope = (t / 0.006).min(1.0) * (1.0 - t / duration);
        (impact * 0.58 + grit) * gain * envelope
    }))
}

/// A menu cursor moving: a soft click of 35 ms, filtered noise with no tone to
/// tire the ear when it repeats. A one-shot, primed.
pub fn menu_tick() -> Arc<[u8]> {
    let mut low = 0.0;
    once(0.035, 0x71C4, |t, white| {
        low += (white - low) * 0.35;
        let envelope = (t / 0.001).min(1.0) * (-t / 0.007).exp() * ((0.035 - t) * 100.0).min(1.0);
        low * envelope * 0.15
    })
}

/// A menu choice taken: two soft rising pings, 0.22 s, the family of
/// [`ready_signal`] but shorter and quieter. A one-shot, primed.
pub fn menu_confirm() -> Arc<[u8]> {
    primed(&render(0.22, |t| {
        let ping = |start: f32, freq: f32| {
            let age = (t - start).max(0.0);
            let phase = TAU * freq * age;
            (phase.sin() + 0.25 * (phase * 2.0).sin())
                * (age / 0.008).min(1.0)
                * (-age * 22.0).exp()
        };
        (ping(0.0, 523.0) * 0.07 + ping(0.07, 785.0) * 0.06) * ((0.22 - t) * 40.0).min(1.0)
    }))
}

/// A vehicle door: a latch, a swing and a slam; getting out (`enter` false) slams later.
/// A one-shot, primed.
pub fn door(enter: bool) -> Arc<[u8]> {
    let mut rng = XorShift64::new(0xD002);
    let mut low = 0.0;
    primed(&render(0.65, |t| {
        let white = rng.next_f32() * 2.0 - 1.0;
        low += (white - low) * 0.24;
        let knock = |start: f32, pitch: f32, decay: f32| {
            let elapsed: f32 = t - start;
            if elapsed < 0.0 {
                return 0.0;
            }
            let phase = TAU * pitch * elapsed;
            let tone = phase.sin() * 0.5 + (phase * 2.57).sin() * 0.3 + low;
            tone * (elapsed * 300.0).min(1.0) * (-elapsed * decay).exp()
        };
        (knock(0.0, 670.0, 58.0) * 0.28
            + knock(0.08, 240.0, 24.0) * 0.39
            + knock(if enter { 0.37 } else { 0.46 }, 95.0, 26.0) * 0.62)
            * (1.0 - t / 0.65)
    }))
}

/// One second of an idling engine, a seamless loop (so not primed): the game raises its
/// playback speed and volume with the load.
pub fn engine() -> Arc<[u8]> {
    render(1.0, |t| {
        let phase = TAU * 48.0 * t;
        let firing = 0.62 * phase.sin() + 0.31 * (phase * 2.0).sin() + 0.16 * (phase * 4.0).sin();
        let rumble = 0.38 * (TAU * 24.0 * t).sin() + 0.15 * (TAU * 137.0 * t).sin();
        let rattle = (TAU * 397.0 * t).sin() * phase.cos().powi(4) * 0.12;
        (firing + rumble + rattle) * (0.32 + 0.06 * (TAU * 5.0 * t).sin())
    })
}

/// A note of a [`voice`]: (start, length in seconds, opening and closing frequency in Hz).
pub type Note = (f32, f32, f32, f32);

/// A call or cry: reed-like notes gliding from their opening to their closing
/// frequency, `rough` (0 to 1) from pure to rasping, warbling at `tremolo` Hz. It
/// lasts until its last note ends. A one-shot, primed.
pub fn voice(seed: u64, notes: &[Note], rough: f32, tremolo: f32) -> Arc<[u8]> {
    let duration = notes.iter().map(|n| n.0 + n.1).fold(0.0, f32::max);
    let mut random = XorShift64::new(seed);
    let (mut warm, mut hiss) = (0.0, 0.0);
    primed(&render(duration, |t| {
        let white = 2.0 * random.next_f32() - 1.0;
        warm += (white - warm) * 0.11;
        hiss += (white - hiss) * 0.48;
        notes
            .iter()
            .filter_map(|&(start, length, from, to)| {
                let age = t - start;
                let u = age / length;
                if !(0.0..1.0).contains(&u) {
                    return None;
                }
                let phase = TAU * age * (from + (to - from) * u * 0.5);
                let pulse = (tremolo * age * TAU).sin();
                let pitch = phase + 1.25 * rough * warm + pulse * 0.28;
                let upper = (pitch * 2.02).sin() * 0.37 + (pitch * 3.04).sin() * 0.20;
                let reed = pitch.sin() * (0.86 - rough * 0.26) + upper * (0.29 + rough * 0.64);
                let grain = (phase * 0.52 + warm * 1.3).sin() * 0.21 + (hiss - warm) * 0.91;
                let envelope = (age / 0.017).min(1.0)
                    * ((length - age) / 0.065).min(1.0)
                    * (0.76 + pulse * 0.18)
                    * (1.0 - u * 0.22);
                Some((reed + rough * grain).tanh() * envelope * 0.78)
            })
            .sum::<f32>()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav::samples;
    use crate::{PRIME_SAMPLES, RATE};

    fn seconds(clip: &[u8]) -> usize {
        samples(clip).len()
    }

    fn whole(seconds: f32) -> usize {
        (seconds * RATE as f32) as usize
    }

    fn peak(clip: &[u8]) -> f32 {
        samples(clip)
            .iter()
            .fold(0.0f32, |peak, s| peak.max(s.abs()))
    }

    /// The index of the loudest sample of a one-shot's own, past its lead, from `from` seconds on.
    fn loudest_from(clip: &[u8], from: f32) -> usize {
        let values = &samples(clip)[PRIME_SAMPLES..];
        let start = whole(from);
        (start..values.len())
            .max_by(|&a, &b| values[a].abs().total_cmp(&values[b].abs()))
            .expect("a sample after the start")
    }

    #[test]
    fn the_effects_have_their_lengths() {
        // A one-shot is its seconds after its lead; the engine, a loop, has none.
        let lead = PRIME_SAMPLES;
        assert_eq!(seconds(&ready_signal()), lead + whole(0.55));
        assert_eq!(seconds(&door(true)), lead + whole(0.65));
        assert_eq!(seconds(&door(false)), lead + whole(0.65));
        assert_eq!(seconds(&engine()), whole(1.0));
        assert_eq!(
            seconds(&step(0xA13, 0.12, 120.0, 0.145)),
            lead + whole(0.12)
        );
        assert_eq!(seconds(&menu_tick()), lead + whole(0.035));
        assert_eq!(seconds(&menu_confirm()), lead + whole(0.22));
    }

    #[test]
    fn every_effect_is_heard() {
        let clips = [
            ready_signal(),
            door(true),
            door(false),
            engine(),
            step(0xA13, 0.12, 120.0, 0.145),
            menu_tick(),
            menu_confirm(),
        ];
        for (i, clip) in clips.iter().enumerate() {
            assert!(peak(clip) > 0.02, "effect {i} peaks at {}", peak(clip));
        }
    }

    #[test]
    fn the_menu_cues_are_soft_and_short() {
        let (tick, confirm) = (menu_tick(), menu_confirm());
        assert!(seconds(&tick) < seconds(&confirm));
        assert!(seconds(&confirm) < seconds(&ready_signal()));
        assert!(peak(&confirm) < peak(&ready_signal()));
        assert!(peak(&tick) < 0.2, "the tick peaks at {}", peak(&tick));
        // Both end in silence, so neither clicks at its end.
        for clip in [&tick, &confirm] {
            let last = *samples(clip).last().expect("a sample");
            assert!(last.abs() < 0.005, "ends at {last}");
        }
    }

    #[test]
    fn the_menu_cues_repeat_their_bytes() {
        assert_eq!(menu_tick(), menu_tick());
        assert_eq!(menu_confirm(), menu_confirm());
    }

    #[test]
    fn getting_out_slams_later() {
        let (enter, leave) = (door(true), door(false));
        assert_ne!(enter, leave);
        // The slam is at 0.37 s getting in and 0.46 s getting out.
        assert!(loudest_from(&leave, 0.3) > loudest_from(&enter, 0.3));
    }

    #[test]
    fn a_voice_lasts_until_its_last_note_ends() {
        let notes = [(0.0, 0.3, 400.0, 300.0), (0.25, 0.25, 500.0, 350.0)];
        let clip = voice(7, &notes, 0.4, 20.0);
        assert_eq!(seconds(&clip), PRIME_SAMPLES + whole(0.5));
        assert_eq!(clip, voice(7, &notes, 0.4, 20.0));
    }
}
