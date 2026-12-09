//! How a ragdoll is simulated and hit, and when it counts as lying still.

/// How a ragdoll's bodies are simulated and hit. SI units. The defaults suit a human.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RagdollRules {
    /// kg/m³ of every part. Default 800.
    pub density: f32,
    /// Each part's inertia times this: steadier than solid capsules. Default 6.
    pub inertia_scale: f32,
    /// Linear damping of every part. Default 0.5.
    pub linear_damping: f32,
    /// Angular damping of every part. Default 12.
    pub angular_damping: f32,
    /// A part may sleep below this linear speed (m/s). Default 0.12.
    pub sleep_linear: f32,
    /// A part may sleep below this angular speed (rad/s). Default 0.8.
    pub sleep_angular: f32,
    /// Friction of every part. Default 0.8.
    pub friction: f32,
    /// Restitution of every part. Default 0.
    pub restitution: f32,
    /// Angular damping of every joint. Default 3.
    pub joint_damping: f32,
    /// The most a hit changes the whole body's speed (m/s). Default 4.
    pub hit_max_speed: f32,
    /// The longest lever from the hit part's centre to the contact (m). Default 0.22.
    pub hit_max_lever: f32,
    /// The most a hit changes the hit part's own speed (m/s). Default 7.
    pub hit_max_part_speed: f32,
    /// The most a hit spins the hit part (rad/s). Default 14.
    pub hit_max_spin: f32,
}

impl Default for RagdollRules {
    fn default() -> Self {
        Self {
            density: 800.0,
            // Capsules stand for the thick interior of a clothed character, not its full
            // rotational envelope. The larger effective inertia also damps sharp contact
            // projections: on a bind-pose drop, going from 1 to 6 with damped bodies
            // reduced them, with deliberately no post-solver speed guard. This is tuning,
            // not a measurement of a character's inertia.
            inertia_scale: 6.0,
            linear_damping: 0.5,
            angular_damping: 12.0,
            sleep_linear: 0.12,
            sleep_angular: 0.8,
            friction: 0.8,
            restitution: 0.0,
            joint_damping: 3.0,
            hit_max_speed: 4.0,
            hit_max_lever: 0.22,
            hit_max_part_speed: 7.0,
            hit_max_spin: 14.0,
        }
    }
}

impl RagdollRules {
    /// The share of a hit's momentum the hit part takes: all of it, unless that would
    /// change the part's speed or spin by more than the rules allow.
    pub(crate) fn hit_fraction(&self, part_mass: f32, impulse: f32, spin: f32) -> f32 {
        (self.hit_max_part_speed * part_mass / impulse)
            .min(self.hit_max_spin / spin.max(f32::EPSILON))
            .min(1.0)
    }
}

/// When a ragdoll counts as lying still: every part slower than these, and over the window
/// no core part (torso, head) or limb drifted further than these (metres, any point of the
/// part).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RestRules {
    /// m/s. Default 0.5.
    pub max_linear: f32,
    /// rad/s. Default 4.
    pub max_angular: f32,
    /// Default 0.035.
    pub max_core_drift: f32,
    /// Default 0.055.
    pub max_limb_drift: f32,
}

impl Default for RestRules {
    fn default() -> Self {
        Self {
            max_linear: 0.50,
            max_angular: 4.0,
            max_core_drift: 0.035,
            max_limb_drift: 0.055,
        }
    }
}

impl RestRules {
    /// Whether one sample counts toward rest: supported by the world and within every bound.
    pub fn admits(
        &self,
        supported: bool,
        linear: f32,
        angular: f32,
        core: f32,
        limbs: f32,
    ) -> bool {
        supported
            && linear < self.max_linear
            && angular < self.max_angular
            && core < self.max_core_drift
            && limbs < self.max_limb_drift
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_rules_are_the_documented_numbers() {
        assert_eq!(
            RagdollRules::default(),
            RagdollRules {
                density: 800.0,
                inertia_scale: 6.0,
                linear_damping: 0.5,
                angular_damping: 12.0,
                sleep_linear: 0.12,
                sleep_angular: 0.8,
                friction: 0.8,
                restitution: 0.0,
                joint_damping: 3.0,
                hit_max_speed: 4.0,
                hit_max_lever: 0.22,
                hit_max_part_speed: 7.0,
                hit_max_spin: 14.0,
            }
        );
        assert_eq!(
            RestRules::default(),
            RestRules {
                max_linear: 0.5,
                max_angular: 4.0,
                max_core_drift: 0.035,
                max_limb_drift: 0.055,
            }
        );
    }

    #[test]
    fn a_hit_is_bounded_by_the_part_speed_and_the_spin() {
        let rules = RagdollRules::default();
        assert_eq!(rules.hit_fraction(1.0, 14.0, 1.0), 0.5);
        assert_eq!(rules.hit_fraction(1.0, 3.5, 28.0), 0.5);
        assert_eq!(rules.hit_fraction(1.0, 1.0, 1.0), 1.0);
        assert_eq!(rules.hit_fraction(1.0, 1.0, 0.0), 1.0);
    }

    #[test]
    fn the_rest_window_tells_chatter_from_motion() {
        let rules = RestRules::default();
        // Instantaneous derivative from a tiny distal joint oscillation exceeds a
        // 0.8 rad/s gate. The actual stable envelope admits it.
        assert!(rules.admits(true, 0.18, 1.5, 0.012, 0.02));
        // The same slow reading cannot conceal cumulative sliding or rolling.
        assert!(!rules.admits(true, 0.09, 0.4, 0.06, 0.02));
        assert!(!rules.admits(true, 0.09, 0.4, 0.01, 0.07));
        assert!(!rules.admits(false, 0.01, 0.1, 0.0, 0.0));
        assert!(!rules.admits(true, 0.6, 0.1, 0.0, 0.0));
        assert!(!rules.admits(true, 0.1, 5.0, 0.0, 0.0));
    }
}
