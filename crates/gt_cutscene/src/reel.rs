//! The reel of a playing cut scene: which shot shows, how far into it, and how
//! black the card is.

use std::ops::Range;

use crate::fade::{response, smoothstep};

/// The cut scene playing: its shots, where it is, and the card's eased amount.
#[derive(Debug)]
pub(crate) struct Reel {
    seconds: Vec<f32>,
    cards: Vec<bool>,
    index: usize,
    age: f32,
    card: f32,
}

impl Reel {
    /// A reel at its start, from each shot's seconds and whether it is a card.
    pub fn new(shots: &[(f32, bool)]) -> Reel {
        let (seconds, cards) = shots.iter().copied().unzip();
        Reel {
            seconds,
            cards,
            index: 0,
            age: 0.0,
            card: 0.0,
        }
    }

    /// The shot shown; `None` once the reel has run out.
    pub fn index(&self) -> Option<usize> {
        (self.index < self.seconds.len()).then_some(self.index)
    }

    /// Seconds into the shot shown.
    // Nothing but the overlay reads this until Task 3 draws the captions.
    #[cfg_attr(not(test), expect(dead_code))]
    pub fn age(&self) -> f32 {
        self.age
    }

    /// The card's eased amount, 0 to 1.
    #[cfg_attr(not(test), expect(dead_code))]
    pub fn card(&self) -> f32 {
        self.card
    }

    /// Seconds since the reel began.
    pub fn elapsed(&self) -> f32 {
        self.seconds[..self.index.min(self.seconds.len())]
            .iter()
            .sum::<f32>()
            + self.age
    }

    /// Moves `dt` seconds on, the card easing at `card_rate` per second, and
    /// returns the shots begun by this step.
    pub fn advance(&mut self, dt: f32, card_rate: f32) -> Range<usize> {
        let first_begun = self.index + 1;
        self.age += dt;
        while let Some(&seconds) = self.seconds.get(self.index)
            && self.age >= seconds
        {
            self.age -= seconds;
            self.index += 1;
        }
        if let Some(&card) = self.cards.get(self.index) {
            let target = f32::from(u8::from(card));
            self.card += (target - self.card) * response(card_rate, dt);
        }
        // Both ends capped, so a reel that has run out gives `len..len`.
        let len = self.seconds.len();
        first_begun.min(len)..(self.index + 1).min(len)
    }

    /// How far through its shot the camera has eased, 0 to 1.
    pub fn progress(&self) -> f32 {
        self.seconds.get(self.index).map_or(1.0, |&seconds| {
            smoothstep((self.age / seconds).clamp(0.0, 1.0))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reel_runs_its_shots_in_turn_and_then_ends() {
        let mut reel = Reel::new(&[(2.0, false), (3.0, false)]);
        assert_eq!(reel.advance(1.0, 4.0), 1..1);
        assert_eq!(reel.index(), Some(0));
        assert!((reel.progress() - 0.5).abs() < 1e-6, "eased halfway");
        assert_eq!(reel.advance(1.5, 4.0), 1..2);
        assert_eq!(reel.index(), Some(1));
        reel.advance(3.0, 4.0);
        assert_eq!(reel.index(), None, "over");
        assert_eq!(reel.progress(), 1.0, "the last pose once over");
        assert_eq!(reel.advance(1.0, 4.0), 2..2, "no shot begins once over");
    }

    #[test]
    fn a_card_eases_in() {
        let mut reel = Reel::new(&[(4.0, true)]);
        for _ in 0..60 {
            reel.advance(1.0 / 30.0, 4.0);
        }
        assert!(
            reel.card() > 0.99,
            "black after two seconds: {}",
            reel.card()
        );
    }

    #[test]
    fn zero_length_shots_are_passed_in_order() {
        let mut reel = Reel::new(&[(1.0, false), (0.0, false), (1.0, false)]);
        assert_eq!(reel.advance(1.0, 4.0), 1..3);
        assert_eq!((reel.index(), reel.age()), (Some(2), 0.0));

        let mut zeros = Reel::new(&[(0.0, false), (0.0, false)]);
        assert_eq!(zeros.advance(0.0, 4.0), 1..2);
        assert_eq!(zeros.index(), None);
    }

    #[test]
    fn elapsed_counts_the_passed_shots() {
        let mut reel = Reel::new(&[(1.0, false), (2.0, false)]);
        reel.advance(1.0, 4.0);
        reel.advance(0.25, 4.0);
        assert!((reel.elapsed() - 1.25).abs() < 1e-6);
    }

    #[test]
    fn the_card_leaves_when_its_shot_ends() {
        let mut reel = Reel::new(&[(0.125, true), (1.0, false)]);
        // Into shot 1 in this step: eased toward 0 from 0.
        reel.advance(0.125, 4.0);
        assert_eq!(reel.card(), 0.0);
    }
}
