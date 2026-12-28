//! One walking body's rules and its scalar state: postures and the fallback to what fits,
//! gaits, the action that owns a step, a jump's look, the fall, the pace and a roll's clock.
//! `plugin/walker.rs` moves the body with them over the game's ground and posed pillars.
//!
//! The maths gives the same bits for the same inputs: do not reorder a sum, fuse a multiply
//! or turn a comparison round.

use crate::pillar::{PillarRules, Upright};

/// How the body holds itself; each has its own [`Upright`] in [`WalkerRules`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Posture {
    #[default]
    Standing,
    Crouching,
    Prone,
}

impl Posture {
    /// The posture after `requested`: it if it fits, else the highest lower one that fits,
    /// else `requested` when it is no taller than `self` (the solver separates the body),
    /// else `self`. `fits` answers for a body at the feet. Ask even for an unchanged
    /// posture: a solid can appear over a body that holds still.
    pub(crate) fn resolve(
        self,
        requested: Self,
        rules: &WalkerRules,
        fits: impl Fn(Upright) -> bool,
    ) -> Self {
        if fits(rules.body(requested)) {
            requested
        } else if requested == Self::Standing && fits(rules.crouching) {
            Self::Crouching
        } else if requested != Self::Prone && fits(rules.prone) {
            Self::Prone
        } else if rules.body(requested).height <= rules.body(self).height {
            requested
        } else {
            self
        }
    }
}

/// What the body is doing, for the game's animation and sound. The numbers are stable, so a
/// game may write a gait down (`gait as u32`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gait {
    #[default]
    Idle = 0,
    Walk = 1,
    Run = 2,
    CrouchIdle = 3,
    CrouchWalk = 4,
    /// In the air: jumping or falling.
    Jump = 5,
    /// Crawling along the ground.
    Crawl = 6,
    /// Lying still, ready to crawl.
    Prone = 7,
    /// Scrambling up a pillar it presses against.
    Climb = 8,
}

impl Gait {
    pub fn is_prone(self) -> bool {
        matches!(self, Self::Crawl | Self::Prone)
    }

    /// Under way: anything but standing or lying still.
    pub fn is_moving(self) -> bool {
        !matches!(self, Self::Idle | Self::CrouchIdle | Self::Prone)
    }

    /// The gait of a body on the ground.
    pub(crate) fn on_ground(posture: Posture, moving: bool, running: bool) -> Self {
        match (posture, moving, running) {
            (Posture::Prone, false, _) => Self::Prone,
            (Posture::Prone, true, _) => Self::Crawl,
            (Posture::Crouching, false, _) => Self::CrouchIdle,
            (Posture::Crouching, true, _) => Self::CrouchWalk,
            (Posture::Standing, false, _) => Self::Idle,
            (Posture::Standing, true, false) => Self::Walk,
            (Posture::Standing, true, true) => Self::Run,
        }
    }
}

/// Who owns this step of the body. Takeoff outranks the ordinary walk and climb; a landing's
/// look ([`JumpPose`]) is deliberately not an owner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WalkAction {
    #[default]
    Free,
    /// The step a jump leaves the ground on.
    Takeoff,
    Airborne,
    Roll,
    /// The game's own grounded action (reaching for an item, pulling a lever). The walker
    /// never sets it; the game sets it after a step and the next step replaces it. The game
    /// ends it when the body was airborne before the step, is not standing, is asked to
    /// move in any direction, or has a jump or roll button pressed, even if refused.
    Busy,
    /// The game holds the body (`Walker::hold`): a cut scene, a death.
    Overridden,
}

impl WalkAction {
    pub(crate) fn choose(grounded: bool, jump: bool) -> Self {
        if !grounded {
            Self::Airborne
        } else if jump {
            Self::Takeoff
        } else {
            Self::Free
        }
    }
}

/// How a jump looks: follows the vertical motion; never holds the body.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum JumpPose {
    #[default]
    Grounded,
    Rising,
    Falling,
    Landing {
        age: f32,
    },
}

impl JumpPose {
    pub(crate) fn advance(
        self,
        was_grounded: bool,
        grounded: bool,
        speed: f32,
        dt: f32,
        landing_seconds: f32,
    ) -> Self {
        if !grounded {
            if speed > 0.0 {
                Self::Rising
            } else {
                Self::Falling
            }
        } else if !was_grounded {
            Self::Landing { age: 0.0 }
        } else if let Self::Landing { age } = self
            && age + dt < landing_seconds
        {
            Self::Landing { age: age + dt }
        } else {
            Self::Grounded
        }
    }
}

/// A roll's direction from the body's facing when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RollDirection {
    Forward = 0,
    Back = 1,
    Left = 2,
    Right = 3,
}

impl RollDirection {
    /// In the order a game's roll keys are read; `ALL[d as usize] == d`.
    pub const ALL: [Self; 4] = [Self::Forward, Self::Back, Self::Left, Self::Right];
}

/// A button this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyState {
    pub held: bool,
    pub released: bool,
}

/// A roll: a tap tumbles `speed * clip_seconds / 3` metres; holding the key past `tap_window`
/// spreads the rest of the tumble and the extra metres up to `speed * clip_seconds` over
/// `full_hold_seconds`. It turns toward the asked direction at up to `steer_rate` rad/s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RollRules {
    pub speed: f32,
    pub clip_seconds: f32,
    pub tap_window: f32,
    pub full_hold_seconds: f32,
    pub steer_rate: f32,
}

impl RollRules {
    fn full_metres(&self) -> f32 {
        self.speed * self.clip_seconds
    }

    fn tap_metres(&self) -> f32 {
        self.full_metres() / 3.0
    }
}

/// How one walking body moves. Lengths in metres, speeds in m/s, rates per second. The
/// default is a 1.8 m person.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkerRules {
    /// Step height for the pillar queries: tops within it are walked over and stood on.
    pub pillars: PillarRules,
    /// The three posture bodies share one radius: one query of what is overhead, made with
    /// the standing body, answers for all of them. `Walker::step` asserts it in debug builds.
    pub standing: Upright,
    pub crouching: Upright,
    pub prone: Upright,
    /// The body a roll sweeps: wider than standing, crouching height.
    pub rolling: Upright,
    pub walk: f32,
    pub run: f32,
    pub crouch: f32,
    pub crawl: f32,
    /// Take-off speed, up.
    pub jump: f32,
    /// The share of the walking and crouching pace left while limping.
    pub limp_pace: f32,
    /// How fast the body climbs a pillar it presses against.
    pub climb: f32,
    /// Toward the asked velocity (m/s²).
    pub acceleration: f32,
    /// While slowing or reversing (m/s²).
    pub braking: f32,
    /// How fast the body turns to face its travel (an exponential rate).
    pub turn_rate: f32,
    pub gravity: f32,
    /// A drop no deeper than this is followed while walking; a deeper one is fallen.
    pub snap_down: f32,
    /// The deepest water walked or crouched into; deeper water may only be left.
    pub wade_depth: f32,
    /// The same for crawling and rolling.
    pub crawl_wade_depth: f32,
    /// How long `JumpPose::Landing` lasts.
    pub landing_seconds: f32,
    pub roll: RollRules,
}

impl Default for WalkerRules {
    fn default() -> Self {
        let standing = Upright {
            radius: 0.35,
            height: 1.8,
        };
        let crouching = Upright {
            height: 1.15,
            ..standing
        };
        Self {
            pillars: PillarRules { step: 0.4 },
            standing,
            crouching,
            prone: Upright {
                height: 0.5,
                ..standing
            },
            // Encloses a tumbling body without tipping it through the floor or an obstacle.
            rolling: Upright {
                radius: 0.82,
                ..crouching
            },
            walk: 1.8,
            run: 4.5,
            crouch: 1.0,
            crawl: 0.7,
            jump: 3.65,
            limp_pace: 0.5,
            climb: 1.2,
            // A full run from rest in 30 ms, and out of one within a 120 Hz update.
            acceleration: 150.0,
            braking: 600.0,
            turn_rate: 10.0,
            gravity: 9.81,
            snap_down: 0.5,
            wade_depth: 1.05,
            crawl_wade_depth: 0.28,
            landing_seconds: 0.2,
            roll: RollRules {
                speed: 7.5,
                clip_seconds: 0.8,
                tap_window: 0.1,
                full_hold_seconds: 2.0,
                steer_rate: 0.8,
            },
        }
    }
}

impl WalkerRules {
    /// These rules, stated in metres, for a world of `units_per_metre`: every length, speed and
    /// acceleration, gravity too, is multiplied by it, so times stay the same. Shares, seconds
    /// and turning rates stay.
    pub fn scaled(self, units_per_metre: f32) -> Self {
        let scale = |metres: f32| metres * units_per_metre;
        let upright = |body: Upright| Upright {
            radius: scale(body.radius),
            height: scale(body.height),
        };
        // Every field is named, so that a new one cannot be left unscaled unnoticed.
        Self {
            pillars: PillarRules {
                step: scale(self.pillars.step),
            },
            standing: upright(self.standing),
            crouching: upright(self.crouching),
            prone: upright(self.prone),
            rolling: upright(self.rolling),
            walk: scale(self.walk),
            run: scale(self.run),
            crouch: scale(self.crouch),
            crawl: scale(self.crawl),
            jump: scale(self.jump),
            limp_pace: self.limp_pace,
            climb: scale(self.climb),
            acceleration: scale(self.acceleration),
            braking: scale(self.braking),
            turn_rate: self.turn_rate,
            gravity: scale(self.gravity),
            snap_down: scale(self.snap_down),
            wade_depth: scale(self.wade_depth),
            crawl_wade_depth: scale(self.crawl_wade_depth),
            landing_seconds: self.landing_seconds,
            roll: RollRules {
                speed: scale(self.roll.speed),
                clip_seconds: self.roll.clip_seconds,
                tap_window: self.roll.tap_window,
                full_hold_seconds: self.roll.full_hold_seconds,
                steer_rate: self.roll.steer_rate,
            },
        }
    }

    pub fn body(&self, posture: Posture) -> Upright {
        match posture {
            Posture::Standing => self.standing,
            Posture::Crouching => self.crouching,
            Posture::Prone => self.prone,
        }
    }

    /// The pace over the ground, before [`WalkLimits::speed_scale`].
    pub(crate) fn pace(&self, posture: Posture, running: bool, limping: bool) -> f32 {
        if posture == Posture::Prone {
            self.crawl
        } else if posture == Posture::Crouching {
            self.crouch * if limping { self.limp_pace } else { 1.0 }
        } else if running {
            self.run
        } else if limping {
            self.walk * self.limp_pace
        } else {
            self.walk
        }
    }
}

/// What hinders the body this frame; nothing by default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkLimits {
    /// Scales the pace and the climb.
    pub speed_scale: f32,
    pub jump_scale: f32,
    /// Scales a roll's distance.
    pub roll_scale: f32,
    pub can_run: bool,
    /// A hurt leg: walk and crouch at `limp_pace`; no run, no jump, no roll.
    pub limping: bool,
}

impl Default for WalkLimits {
    fn default() -> Self {
        Self {
            speed_scale: 1.0,
            jump_scale: 1.0,
            roll_scale: 1.0,
            can_run: true,
            limping: false,
        }
    }
}

/// How far a roll has got. [`Walker`](crate::Walker) runs its own; a game that moves its body
/// itself starts one with `default()` and, once a step, calls `read_key` and then `advance`,
/// moves the body by the step's metres and ends the roll when `finished` or at the first thing
/// in the way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RollClock {
    held_seconds: f32,
    released: bool,
    /// Progress through the single tumble, expressed in tap-distance metres.
    tumble_metres: f32,
}

/// What one step of a roll's clock covered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RollStep {
    /// The seconds of the roll in it: fewer than asked for when a released roll ends within.
    pub seconds: f32,
    /// How far the body travels in it, in the lengths of the [`RollRules`].
    pub metres: f32,
    /// Whether the roll had tumbled before it, so that it may turn toward where it is steered.
    pub steers: bool,
}

impl RollClock {
    /// Reads the roll's key: a roll whose key is let go is not lengthened again.
    pub fn read_key(&mut self, key: KeyState) {
        self.released |= !key.held || (self.tumble_metres > 0.0 && key.released);
    }

    /// The opening burst and the recovery both travel at the roll's speed. While held, the
    /// remainder of the tumble and the extra metres are spread over the full hold. A `dt` that
    /// is not finite is no time.
    pub fn advance(&mut self, rules: &RollRules, dt: f32) -> RollStep {
        let dt = if dt.is_finite() { dt } else { 0.0 };
        let before = self.tumble_metres;
        let mut extension = 0.0;
        let seconds = if self.released {
            let step = dt.min((rules.tap_metres() - before) / rules.speed);
            self.tumble_metres = (before + rules.speed * dt).min(rules.tap_metres());
            step
        } else {
            let old = self.held_seconds;
            self.held_seconds = (old + dt).min(rules.full_hold_seconds);
            let extending = |t: f32| {
                ((t - rules.tap_window) / (rules.full_hold_seconds - rules.tap_window)).max(0.0)
            };
            let fraction = extending(self.held_seconds);
            self.tumble_metres = self.held_seconds.min(rules.tap_window) * rules.speed
                + fraction * (rules.tap_metres() - rules.tap_window * rules.speed);
            extension = (fraction - extending(old)) * (rules.full_metres() - rules.tap_metres());
            self.held_seconds - old
        };
        RollStep {
            seconds,
            metres: self.tumble_metres - before + extension,
            steers: before > 0.0,
        }
    }

    pub fn finished(&self, rules: &RollRules) -> bool {
        self.tumble_metres >= rules.tap_metres()
    }

    /// Where the clip is, in seconds of [`RollRules::clip_seconds`].
    pub fn clip_time(&self, rules: &RollRules) -> f32 {
        rules.clip_seconds * self.clip_share(rules)
    }

    /// The share of the clip that is played, from 0 to 1.
    pub fn clip_share(&self, rules: &RollRules) -> f32 {
        self.tumble_metres / rules.tap_metres()
    }
}

/// Advances height `y` with vertical speed `vy` over `dt` under gravity, landing on
/// `ground`. Returns the new height, speed, and whether grounded.
///
/// A grounded body follows ordinary steps downhill, but falls over larger drops.
pub(crate) fn fall(
    y: f32,
    vy: f32,
    grounded: bool,
    ground: f32,
    dt: f32,
    rules: &WalkerRules,
) -> (f32, f32, bool) {
    if grounded && vy <= 0.0 && y <= ground + rules.snap_down {
        return (ground, 0.0, true);
    }
    let (y, vy) = freefall(y, vy, dt, rules.gravity);
    if y <= ground {
        (ground, 0.0, true)
    } else {
        (y, vy, false)
    }
}

pub(crate) fn freefall(y: f32, vy: f32, dt: f32, gravity: f32) -> (f32, f32) {
    (y + (vy - 0.5 * gravity * dt) * dt, vy - gravity * dt)
}

/// The share of the way to a target covered in `dt` at the exponential `rate`.
pub(crate) fn response(rate: f32, dt: f32) -> f32 {
    -(-rate * dt).exp_m1()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn body(radius: f32, height: f32) -> Upright {
        Upright { radius, height }
    }

    #[test]
    fn the_default_rules_are_the_documented_numbers() {
        let expected = WalkerRules {
            pillars: PillarRules { step: 0.4 },
            standing: body(0.35, 1.8),
            crouching: body(0.35, 1.15),
            prone: body(0.35, 0.5),
            rolling: body(0.82, 1.15),
            walk: 1.8,
            run: 4.5,
            crouch: 1.0,
            crawl: 0.7,
            jump: 3.65,
            limp_pace: 0.5,
            climb: 1.2,
            acceleration: 150.0,
            braking: 600.0,
            turn_rate: 10.0,
            gravity: 9.81,
            snap_down: 0.5,
            wade_depth: 1.05,
            crawl_wade_depth: 0.28,
            landing_seconds: 0.2,
            roll: RollRules {
                speed: 7.5,
                clip_seconds: 0.8,
                tap_window: 0.1,
                full_hold_seconds: 2.0,
                steer_rate: 0.8,
            },
        };
        assert_eq!(WalkerRules::default(), expected);
        let limits = WalkLimits::default();
        assert_eq!(
            (limits.speed_scale, limits.jump_scale, limits.roll_scale),
            (1.0, 1.0, 1.0)
        );
        assert!(limits.can_run && !limits.limping);
    }

    #[test]
    fn scaled_rules_grow_lengths_speeds_and_gravity_and_keep_times() {
        let expected = WalkerRules {
            pillars: PillarRules { step: 0.8 },
            standing: body(0.7, 3.6),
            crouching: body(0.7, 2.3),
            prone: body(0.7, 1.0),
            rolling: body(1.64, 2.3),
            walk: 3.6,
            run: 9.0,
            crouch: 2.0,
            crawl: 1.4,
            jump: 7.3,
            limp_pace: 0.5,
            climb: 2.4,
            acceleration: 300.0,
            braking: 1200.0,
            turn_rate: 10.0,
            gravity: 19.62,
            snap_down: 1.0,
            wade_depth: 2.1,
            crawl_wade_depth: 0.56,
            landing_seconds: 0.2,
            roll: RollRules {
                speed: 15.0,
                clip_seconds: 0.8,
                tap_window: 0.1,
                full_hold_seconds: 2.0,
                steer_rate: 0.8,
            },
        };
        assert_eq!(WalkerRules::default().scaled(2.0), expected);
    }

    #[test]
    fn a_jump_rises_then_lands_on_the_ground() {
        let rules = WalkerRules::default();
        let (mut y, mut vy, mut grounded) = (0.0, rules.jump, false);
        let mut peak: f32 = 0.0;
        let mut frames = 0;
        while !grounded {
            (y, vy, grounded) = fall(y, vy, grounded, 0.0, DT, &rules);
            peak = peak.max(y);
            frames += 1;
            assert!(frames < 120, "never landed");
        }
        assert_eq!(y, 0.0);
        assert!((0.5..1.0).contains(&peak), "jump peak {peak} m");
    }

    #[test]
    fn walking_downhill_stays_grounded() {
        let (y, vy, grounded) = fall(10.0, 0.0, true, 9.5, DT, &WalkerRules::default());
        assert_eq!((y, vy, grounded), (9.5, 0.0, true));
    }

    #[test]
    fn stepping_off_a_ledge_falls_instead_of_snapping_down() {
        let (y, vy, grounded) = fall(5.0, 0.0, true, 0.0, 0.25, &WalkerRules::default());
        assert!(!grounded);
        assert!((y - 4.6934375).abs() < 0.001);
        assert!((vy + 2.4525).abs() < 0.001);
    }

    #[test]
    fn a_posture_falls_back_to_the_highest_that_fits() {
        let rules = WalkerRules::default();
        let under = |limit: f32, from: Posture, requested| {
            from.resolve(requested, &rules, |body| body.height <= limit)
        };
        let standing = |limit| under(limit, Posture::Standing, Posture::Standing);
        assert_eq!(standing(2.0), Posture::Standing);
        assert_eq!(standing(1.2), Posture::Crouching);
        assert_eq!(standing(0.6), Posture::Prone);
        // Nothing fits: a taller request is refused, a lower one taken.
        assert_eq!(
            under(0.1, Posture::Crouching, Posture::Standing),
            Posture::Crouching
        );
        assert_eq!(
            under(0.1, Posture::Standing, Posture::Prone),
            Posture::Prone
        );
    }

    #[test]
    fn gaits_on_the_ground_and_their_numbers() {
        use Posture::{Crouching, Prone, Standing};
        assert_eq!(Gait::on_ground(Prone, false, true), Gait::Prone);
        assert_eq!(Gait::on_ground(Prone, true, true), Gait::Crawl);
        assert_eq!(Gait::on_ground(Crouching, false, true), Gait::CrouchIdle);
        assert_eq!(Gait::on_ground(Crouching, true, true), Gait::CrouchWalk);
        assert_eq!(Gait::on_ground(Standing, false, true), Gait::Idle);
        assert_eq!(Gait::on_ground(Standing, true, false), Gait::Walk);
        assert_eq!(Gait::on_ground(Standing, true, true), Gait::Run);
        assert_eq!(Gait::Idle as u32, 0);
        assert_eq!(Gait::Climb as u32, 8);

        let all = [
            Gait::Idle,
            Gait::Walk,
            Gait::Run,
            Gait::CrouchIdle,
            Gait::CrouchWalk,
            Gait::Jump,
            Gait::Crawl,
            Gait::Prone,
            Gait::Climb,
        ];
        let prone: Vec<Gait> = all.into_iter().filter(|gait| gait.is_prone()).collect();
        assert_eq!(prone, [Gait::Crawl, Gait::Prone]);
        let still: Vec<Gait> = all.into_iter().filter(|gait| !gait.is_moving()).collect();
        assert_eq!(still, [Gait::Idle, Gait::CrouchIdle, Gait::Prone]);
    }

    #[test]
    fn a_limp_slows_the_walk_and_the_crouch_only() {
        let rules = WalkerRules::default();
        assert_eq!(rules.pace(Posture::Standing, false, true), 1.8 * 0.5);
        assert_eq!(rules.pace(Posture::Crouching, false, true), 1.0 * 0.5);
        assert_eq!(rules.pace(Posture::Prone, false, true), 0.7);
        assert_eq!(rules.pace(Posture::Standing, true, false), 4.5);
        assert_eq!(rules.pace(Posture::Crouching, false, false), 1.0);
    }

    #[test]
    fn a_tap_roll_tumbles_a_third_of_the_full_roll() {
        let rules = WalkerRules::default().roll;
        let mut clock = RollClock::default();
        let mut metres = clock.advance(&rules, DT).metres;
        clock.read_key(KeyState {
            held: false,
            released: true,
        });
        for _ in 0..60 {
            if clock.finished(&rules) {
                break;
            }
            metres += clock.advance(&rules, DT).metres;
        }
        assert!(clock.finished(&rules));
        assert!((metres - rules.tap_metres()).abs() < 1e-5, "{metres} m");
        assert_eq!(clock.clip_time(&rules), rules.clip_seconds);
    }

    #[test]
    fn a_held_roll_spreads_the_rest_over_the_hold() {
        let rules = WalkerRules::default().roll;
        let mut clock = RollClock::default();
        let mut metres = 0.0;
        for frame in 0..150 {
            let tumble = clock.advance(&rules, DT);
            metres += tumble.metres;
            assert_eq!(tumble.steers, frame > 0, "frame {frame}");
        }
        assert!((metres - rules.full_metres()).abs() < 1e-4, "{metres} m");
    }

    #[test]
    fn half_way_through_a_roll_half_of_the_clip_is_played() {
        let rules = WalkerRules::default().roll;
        let mut clock = RollClock::default();
        clock.read_key(KeyState {
            held: false,
            released: true,
        });
        // A released roll takes a third of the clip's seconds.
        clock.advance(&rules, rules.clip_seconds / 6.0);
        let share = clock.clip_share(&rules);
        assert!((share - 0.5).abs() < 1e-5, "{share}");
    }

    #[test]
    fn a_time_that_is_not_finite_moves_no_roll() {
        let rules = WalkerRules::default().roll;
        for dt in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut clock = RollClock::default();
            clock.advance(&rules, DT);
            let before = clock;
            let step = clock.advance(&rules, dt);
            assert_eq!((step.metres, step.seconds), (0.0, 0.0), "{dt}");
            assert_eq!(clock, before, "{dt}");
        }
    }

    #[test]
    fn a_landing_lasts_its_seconds() {
        let landed = JumpPose::Grounded.advance(false, true, 0.0, 0.1, 0.2);
        assert_eq!(landed, JumpPose::Landing { age: 0.0 });
        let settling = landed.advance(true, true, 0.0, 0.1, 0.2);
        assert_eq!(settling, JumpPose::Landing { age: 0.1 });
        assert_eq!(
            settling.advance(true, true, 0.0, 0.1, 0.2),
            JumpPose::Grounded
        );
        assert_eq!(
            settling.advance(true, false, 1.0, 0.1, 0.2),
            JumpPose::Rising
        );
        assert_eq!(
            settling.advance(false, false, 0.0, 0.1, 0.2),
            JumpPose::Falling
        );
    }

    #[test]
    fn the_roll_keys_are_read_in_their_order() {
        for (index, direction) in RollDirection::ALL.into_iter().enumerate() {
            assert_eq!(direction as usize, index);
        }
    }
}
