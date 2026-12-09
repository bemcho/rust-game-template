/// Marsaglia's xorshift64: the generator every voice draws from.
pub struct XorShift64(u64);

impl XorShift64 {
    /// A generator from `seed`; a zero seed runs as 1.
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    /// Uniform in `[0, 1)`.
    pub fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform in `[lo, hi)`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_seed_runs_as_one() {
        let mut zero = XorShift64::new(0);
        let mut one = XorShift64::new(1);
        for _ in 0..8 {
            assert_eq!(zero.next_f32(), one.next_f32());
        }
    }

    #[test]
    fn numbers_stay_in_their_interval() {
        let mut rng = XorShift64::new(0x5EED);
        for _ in 0..10_000 {
            let unit = rng.next_f32();
            assert!((0.0..1.0).contains(&unit), "{unit}");
            let signed = rng.range(-1.0, 1.0);
            assert!((-1.0..1.0).contains(&signed), "{signed}");
        }
    }

    #[test]
    fn a_seed_repeats_its_numbers() {
        let draw = |seed| {
            let mut rng = XorShift64::new(seed);
            (0..16).map(|_| rng.next_f32()).collect::<Vec<_>>()
        };
        assert_eq!(draw(42), draw(42));
        assert_ne!(draw(42), draw(43));
    }
}
