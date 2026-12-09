//! One part of a blast, flying in world space, and the wreck that gives off wisps.

use std::f32::consts::TAU;

use bevy::prelude::*;

use crate::blast::{DEBRIS, FIRE, GRAVITY, Mote, SMOKE, SMOULDER_EVERY, SPARKS, WISP_SPARKS};
use crate::hash::lattice_hash;

/// One part of a blast, flying in world space.
#[derive(Component, Clone, Copy, Debug)]
pub struct Particle {
    pub(crate) mote: Mote,
    pub(crate) velocity: Vec3,
    /// Seconds before it shows, then how long it lasts.
    pub(crate) delay: f32,
    pub(crate) life: f32,
    pub(crate) age: f32,
    /// Its size at full growth, and how fast it tumbles (debris only).
    pub(crate) size: f32,
    pub(crate) spin: Vec3,
    pub(crate) stage: usize,
}

impl Particle {
    /// What kind of part it is.
    pub fn mote(&self) -> Mote {
        self.mote
    }

    /// How far through its life it is, 0 to 1, or `None` before it shows.
    pub(crate) fn progress(&self) -> Option<f32> {
        let age = self.age - self.delay;
        (age >= 0.0).then(|| (age / self.life).min(1.0))
    }

    /// Moves it on by `dt` seconds: drag and lift for fire and smoke, falling and
    /// bouncing off `ground` for sparks and debris.
    pub(crate) fn advance(&mut self, pose: &mut Transform, dt: f32, ground: f32) {
        self.age += dt;
        let Some(progress) = self.progress() else {
            return;
        };
        match self.mote {
            Mote::Fire => {
                self.velocity *= (-3.2 * dt).exp();
                self.velocity.y += 2.5 * dt;
                let swell = 1.0 - (-progress * 7.0).exp();
                pose.scale = Vec3::splat(self.size * (0.3 + 0.9 * swell) * (1.0 - 0.35 * progress));
            }
            Mote::Smoke => {
                self.velocity *= (-0.9 * dt).exp();
                self.velocity.y += (2.0 - self.velocity.y) * dt;
                pose.scale = Vec3::splat(self.size * (0.5 + 1.8 * progress.sqrt()));
            }
            Mote::Spark | Mote::Debris => {
                self.velocity.y -= GRAVITY * dt;
                self.velocity *= (-0.4 * dt).exp();
            }
        }
        pose.translation += self.velocity * dt;
        match self.mote {
            Mote::Spark => {
                // A streak along its flight.
                if let Some(along) = self.velocity.try_normalize() {
                    pose.rotation = Quat::from_rotation_arc(Vec3::Z, along);
                }
                let streak = (self.velocity.length() * 0.03).clamp(0.08, 0.6);
                pose.scale = Vec3::new(0.05, 0.05, streak) * (1.0 - progress * 0.6);
                if pose.translation.y < ground {
                    self.age = self.delay + self.life;
                }
            }
            Mote::Debris => {
                if pose.translation.y < ground {
                    pose.translation.y = ground;
                    self.velocity.y = -self.velocity.y * 0.3;
                    self.velocity.x *= 0.5;
                    self.velocity.z *= 0.5;
                    self.spin *= 0.5;
                }
                pose.rotation *= Quat::from_scaled_axis(self.spin * dt);
            }
            _ => {}
        }
    }
}

/// The blast's parts, fixed by its `number`: where each sets off, how fast and how big.
pub(crate) fn particles(number: u32, size: f32) -> Vec<(Particle, Vec3)> {
    let roll = |i: u32, salt: u32| lattice_hash(number as i32, i as i32, 0xB1A5 + salt);
    let direction = |i: u32, salt: u32, lift: f32| {
        let around = Vec2::from_angle(roll(i, salt) * TAU);
        let up = lift + (1.0 - lift) * roll(i, salt + 1);
        Vec3::new(around.x, 0.0, around.y) * (1.0 - up * up).sqrt() + Vec3::Y * up
    };
    let part = |mote, velocity, delay, life, size, spin| Particle {
        mote,
        velocity,
        delay,
        life,
        age: 0.0,
        size,
        spin,
        stage: 0,
    };
    let mut parts = Vec::new();
    for i in 0..FIRE {
        let out = direction(i, 0, 0.1);
        let fire = part(
            Mote::Fire,
            out * size * (2.0 + 4.0 * roll(i, 2)),
            0.06 * roll(i, 3),
            1.4 + 0.8 * roll(i, 4),
            size * (0.6 + 0.4 * roll(i, 5)),
            Vec3::ZERO,
        );
        parts.push((fire, out * size * 0.2));
    }
    for i in 0..SPARKS {
        let out = direction(i, 10, 0.25);
        let spark = part(
            Mote::Spark,
            out * (9.0 + 14.0 * roll(i, 12)),
            0.0,
            0.7 + 0.9 * roll(i, 13),
            1.0,
            Vec3::ZERO,
        );
        parts.push((spark, Vec3::ZERO));
    }
    for i in 0..DEBRIS {
        let out = direction(i, 20, 0.35);
        let spin = direction(i, 23, 0.0) * (4.0 + 8.0 * roll(i, 24));
        let piece = part(
            Mote::Debris,
            out * (5.0 + 7.0 * roll(i, 22)),
            0.0,
            3.5 + 1.5 * roll(i, 25),
            size * (0.12 + 0.12 * roll(i, 26)),
            spin,
        );
        parts.push((piece, Vec3::ZERO));
    }
    for i in 0..SMOKE {
        let out = direction(i, 30, 0.2);
        let smoke = part(
            Mote::Smoke,
            out * (1.5 + 2.5 * roll(i, 32)),
            0.4 + 0.8 * roll(i, 33),
            4.5 + 3.0 * roll(i, 34),
            size * (0.35 + 0.25 * roll(i, 35)),
            Vec3::ZERO,
        );
        parts.push((smoke, out * size * 0.8));
    }
    parts
}

/// A wreck that smoulders: every 7 to 19 s a few sparks hop and a puff rises from it, fixed by
/// `seed` (its low 32 bits). Put it on an entity with a `GlobalTransform` and a `Visibility`: it
/// smoulders only while seen (its inherited visibility), and a wisp rises from 0.3 of its height
/// and is sized by its scale.
#[derive(Component, Clone, Copy, Debug)]
pub struct Smoulder {
    seed: u32,
    pub(crate) wisps: u32,
    pub(crate) wait: f32,
}

impl Smoulder {
    /// One fixed by `seed`: when its wisps come and how each goes.
    pub fn new(seed: u64) -> Self {
        let mut smoulder = Self {
            seed: seed as u32,
            wisps: 0,
            wait: 0.0,
        };
        smoulder.wait = smoulder.next_wait();
        smoulder
    }

    fn roll(&self, i: u32, salt: u32) -> f32 {
        lattice_hash(self.seed as i32, self.wisps as i32, 0x5A0C + 16 * i + salt)
    }

    pub(crate) fn next_wait(&self) -> f32 {
        let (shortest, longest) = SMOULDER_EVERY;
        shortest + (longest - shortest) * self.roll(0, 0)
    }

    /// The parts of its next wisp from a body `size` meters tall: sparks
    /// that hop and fall back, and one puff that rises and thins.
    pub(crate) fn wisp(&self, size: f32) -> Vec<(Particle, Vec3)> {
        let part = |mote, velocity, life, size| Particle {
            mote,
            velocity,
            delay: 0.0,
            life,
            age: 0.0,
            size,
            spin: Vec3::ZERO,
            stage: 0,
        };
        let mut parts: Vec<(Particle, Vec3)> = (0..WISP_SPARKS)
            .map(|i| {
                let around = Vec2::from_angle(self.roll(i, 1) * TAU) * 0.8;
                let velocity = Vec3::new(around.x, 1.5 + 2.0 * self.roll(i, 2), around.y);
                (
                    part(Mote::Spark, velocity, 0.4 + 0.4 * self.roll(i, 3), 1.0),
                    Vec3::ZERO,
                )
            })
            .collect();
        let smoke = part(
            Mote::Smoke,
            Vec3::Y * 0.4,
            4.0 + 2.0 * self.roll(9, 4),
            size * 0.18,
        );
        parts.push((smoke, Vec3::ZERO));
        parts
    }
}

#[cfg(test)]
mod tests {
    use crate::blast::{LONGEST, stage_at};

    use super::*;

    #[test]
    fn a_blast_flings_fire_sparks_debris_and_smoke_that_all_end_in_time() {
        let parts = particles(1, 2.3);
        let count = |mote| parts.iter().filter(|(p, _)| p.mote == mote).count() as u32;
        assert_eq!(
            (
                count(Mote::Fire),
                count(Mote::Spark),
                count(Mote::Debris),
                count(Mote::Smoke)
            ),
            (FIRE, SPARKS, DEBRIS, SMOKE)
        );
        for (particle, _) in &parts {
            assert!(particle.delay + particle.life < LONGEST, "{particle:?}");
            if particle.mote != Mote::Smoke {
                // Thrown out and up, never down into the ground.
                assert!(particle.velocity.y >= 0.0, "{particle:?}");
            }
        }
        assert_ne!(
            particles(2, 2.3)[0].0.velocity,
            parts[0].0.velocity,
            "each blast differs"
        );
    }

    #[test]
    fn fire_swells_and_cools_smoke_rises_and_debris_comes_to_rest() {
        let parts = particles(3, 2.0);
        let pick = |mote| parts.iter().find(|(p, _)| p.mote == mote).expect("part").0;
        let (mut fire, mut smoke, mut piece) =
            (pick(Mote::Fire), pick(Mote::Smoke), pick(Mote::Debris));
        let (mut fire_at, mut smoke_at, mut piece_at) = (
            Transform::default(),
            Transform::default(),
            Transform::default(),
        );
        let mut sizes = Vec::new();
        let dt = 1.0 / 60.0;
        for _ in 0..600 {
            fire.advance(&mut fire_at, dt, -10.0);
            smoke.advance(&mut smoke_at, dt, -10.0);
            piece.advance(&mut piece_at, dt, 0.0);
            sizes.push(fire_at.scale.x);
        }
        assert!(sizes[20] > sizes[2], "the fireball swells");
        assert_eq!(stage_at(0.0, 5), 0);
        assert_eq!(stage_at(0.99, 5), 4);
        assert_eq!(stage_at(1.0, 5), 4);
        assert!(
            smoke_at.translation.y > 4.0,
            "smoke rises: {}",
            smoke_at.translation
        );
        assert!(piece_at.translation.y.abs() < 0.05 && piece.velocity.length() < 0.5);
    }

    fn bits(part: &(Particle, Vec3)) -> Vec<u32> {
        let (particle, offset) = part;
        [
            particle.velocity.to_array().as_slice(),
            &[particle.delay, particle.life, particle.size],
            particle.spin.to_array().as_slice(),
            offset.to_array().as_slice(),
        ]
        .concat()
        .into_iter()
        .map(f32::to_bits)
        .collect()
    }

    #[test]
    fn the_same_number_gives_the_same_blast_and_another_differs() {
        let (first, again, other) = (particles(5, 2.0), particles(5, 2.0), particles(6, 2.0));
        assert_eq!(first.len(), again.len());
        for (a, b) in first.iter().zip(&again) {
            assert_eq!(a.0.mote, b.0.mote);
            assert_eq!(bits(a), bits(b));
        }
        assert_ne!(first[0].0.velocity, other[0].0.velocity);
    }

    #[test]
    fn a_part_waits_its_delay_before_it_moves() {
        let (mut smoke, _) = particles(1, 2.0)
            .into_iter()
            .find(|(p, _)| p.mote == Mote::Smoke)
            .expect("smoke");
        assert!(smoke.delay > 0.0);
        let mut pose = Transform::from_xyz(1.0, 2.0, 3.0);
        smoke.advance(&mut pose, smoke.delay * 0.5, -10.0);
        assert_eq!(pose, Transform::from_xyz(1.0, 2.0, 3.0));
        assert_eq!(smoke.progress(), None);
    }

    #[test]
    fn a_spark_that_falls_below_the_ground_ends() {
        let (mut spark, _) = particles(1, 2.0)
            .into_iter()
            .find(|(p, _)| p.mote == Mote::Spark)
            .expect("spark");
        let mut pose = Transform::from_xyz(0.0, 0.0, 0.0);
        spark.advance(&mut pose, 1.0 / 60.0, 1.0);
        assert_eq!(spark.progress(), Some(1.0));
    }

    #[test]
    fn smoulder_waits_seven_to_nineteen_seconds_and_a_wisp_is_three_sparks_and_a_puff() {
        for seed in 0..200 {
            let smoulder = Smoulder::new(seed);
            assert!((7.0..=19.0).contains(&smoulder.wait), "{}", smoulder.wait);
        }
        let wisp = Smoulder::new(1).wisp(2.3);
        let motes: Vec<Mote> = wisp.iter().map(|(p, _)| p.mote).collect();
        assert_eq!(motes, [Mote::Spark, Mote::Spark, Mote::Spark, Mote::Smoke]);
        assert_eq!(wisp[3].0.size, 2.3 * 0.18);
    }
}
