//! The car's feel and measure, as data.

/// The car's feel: speeds, steering, grip and the sub-stepping of the motor. Metres, seconds and
/// radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveRules {
    /// The acceleration at full throttle, in m/s².
    pub acceleration: f32,
    /// The steering lock at a standstill, in radians.
    pub max_steer: f32,
    /// The steering lock at `low_range_speed`, in radians; above it the lock keeps the turn rate
    /// that lock gives there.
    pub fast_steer: f32,
    /// The speed up to which the steering lock eases from `max_steer` to `fast_steer`, the top
    /// speed in water, and the speed that engine load counts in reverse, in m/s.
    pub low_range_speed: f32,
    /// The forward speed on dry, firm ground, in m/s.
    pub forward_speed: f32,
    /// The forward speed on a road (road mask 1), in m/s.
    pub road_speed: f32,
    /// The speed in reverse, in m/s.
    pub reverse_speed: f32,
    /// How fast the wheels spin on the spot against a solid at full throttle, in m/s.
    pub blocked_wheel_speed: f32,
    /// The deepest water the hull wades into, in metres; it leaves any water that is getting
    /// shallower.
    pub ford_depth: f32,
    /// The steepest slope, as rise over run, the tyres grip going up; on a steeper one the hull
    /// slides back.
    pub max_grip_grade: f32,
    /// The acceleration of a fall, in m/s².
    pub gravity: f32,
    /// The length of one sub-step at rest, in seconds.
    pub step_seconds: f32,
    /// The longest a sub-step may carry the hull at speed, in metres.
    pub max_step_travel: f32,
    /// How far above the ground the hull may sit and still count as on it, in metres.
    pub contact_snap: f32,
}

impl DriveRules {
    /// A four-wheeled all-terrain car: 16 m/s, 24 on a road.
    pub const STOCK: Self = Self {
        acceleration: 6.0,
        max_steer: 0.48,
        fast_steer: 0.27,
        low_range_speed: 10.0,
        forward_speed: 16.0,
        road_speed: 24.0,
        reverse_speed: 4.0,
        blocked_wheel_speed: 3.6,
        ford_depth: 0.60,
        max_grip_grade: 0.66,
        gravity: 9.81,
        step_seconds: 0.025,
        max_step_travel: 0.25,
        contact_snap: 0.014,
    };

    /// Whether every number makes sense; the error names the field.
    pub fn validate(&self) -> Result<(), String> {
        above_zero("rules.acceleration", self.acceleration)?;
        above_zero("rules.max_steer", self.max_steer)?;
        above_zero("rules.fast_steer", self.fast_steer)?;
        above_zero("rules.low_range_speed", self.low_range_speed)?;
        above_zero("rules.forward_speed", self.forward_speed)?;
        above_zero("rules.road_speed", self.road_speed)?;
        above_zero("rules.reverse_speed", self.reverse_speed)?;
        not_below_zero("rules.blocked_wheel_speed", self.blocked_wheel_speed)?;
        not_below_zero("rules.ford_depth", self.ford_depth)?;
        above_zero("rules.max_grip_grade", self.max_grip_grade)?;
        above_zero("rules.gravity", self.gravity)?;
        above_zero("rules.step_seconds", self.step_seconds)?;
        above_zero("rules.max_step_travel", self.max_step_travel)?;
        not_below_zero("rules.contact_snap", self.contact_snap)
    }
}

impl Default for DriveRules {
    fn default() -> Self {
        Self::STOCK
    }
}

/// The model's measure: its size, wheels and hull, in metres. There is no default: it is a
/// model's measurement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chassis {
    /// The model's scale: the tyre points are in model units and are multiplied by it.
    pub scale: f32,
    /// The wheels' radius, in metres.
    pub wheel_radius: f32,
    /// The distance between the axles, in metres.
    pub wheelbase: f32,
    /// Half the hull's footprint (x across, z along), in metres.
    pub half_extents: [f32; 2],
    /// The hull's height over its origin, in metres.
    pub height: f32,
    /// How far the hull's origin rides above the ground, in metres.
    pub clearance: f32,
    /// The tyre centres on the ground plane under each hub, in model units (x, y, z): front
    /// right, front left, rear right, rear left. The model faces +Z, its left is +X.
    pub tires: [[f32; 3]; 4],
    /// How far a wheel springs from its rest position either way, in model units.
    pub wheel_travel: f32,
    /// Where the hull's underside is checked for crests between the axles (x, z), in metres from
    /// the origin.
    pub crest_probes: [[f32; 2]; 5],
}

impl Chassis {
    /// Whether every number makes sense; the error names the field.
    pub fn validate(&self) -> Result<(), String> {
        above_zero("chassis.scale", self.scale)?;
        above_zero("chassis.wheel_radius", self.wheel_radius)?;
        above_zero("chassis.wheelbase", self.wheelbase)?;
        above_zero("chassis.half_extents[0]", self.half_extents[0])?;
        above_zero("chassis.half_extents[1]", self.half_extents[1])?;
        above_zero("chassis.height", self.height)?;
        finite("chassis.clearance", self.clearance)?;
        above_zero("chassis.wheel_travel", self.wheel_travel)?;
        for (slot, tire) in self.tires.iter().enumerate() {
            for (axis, value) in tire.iter().enumerate() {
                finite(&format!("chassis.tires[{slot}][{axis}]"), *value)?;
            }
        }
        for (slot, probe) in self.crest_probes.iter().enumerate() {
            for (axis, value) in probe.iter().enumerate() {
                finite(&format!("chassis.crest_probes[{slot}][{axis}]"), *value)?;
            }
        }
        let [fr, fl, rr, rl] = self.tires;
        if fr[2] <= rr[2] || fl[2] <= rl[2] {
            return Err(
                "chassis.tires: the front pair must lie ahead (above in z) of the rear pair"
                    .to_string(),
            );
        }
        if fl[0] <= fr[0] || rl[0] <= rr[0] {
            return Err(
                "chassis.tires: each left tyre must lie left (above in x) of its right one"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// The car's feel and measure together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Build {
    pub rules: DriveRules,
    pub chassis: Chassis,
}

impl Build {
    /// Whether every number makes sense; the error names the field.
    pub fn validate(&self) -> Result<(), String> {
        self.rules.validate()?;
        self.chassis.validate()
    }
}

/// How the autopilot drives: its reverse, its braking and the bends it slows for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutopilotRules {
    /// The throttle it backs away from an obstacle with: full, so the car clears its back-off
    /// distance in about two seconds.
    pub reverse: f32,
    /// The deceleration assumed when planning the stop at the target, or the slowdown for a
    /// bend, in m/s².
    pub braking: f32,
    /// Turns adding up to this much, in radians (0.35 is 20°), within `bend_span` of the route
    /// make a bend the autopilot slows for.
    pub bend_turn: f32,
    /// The length of route over which a bend's turns add up, in metres.
    pub bend_span: f32,
    /// How far before a waypoint a vehicle turns onto the next leg: about where the order
    /// follower passes it, in metres.
    pub bend_lead: f32,
}

impl AutopilotRules {
    /// The stock car's: a full-throttle reverse, 8 m/s² braking, a bend from 20° within 8 m.
    pub const STOCK: Self = Self {
        reverse: 1.0,
        braking: 8.0,
        bend_turn: 0.35,
        bend_span: 8.0,
        bend_lead: 5.0,
    };

    /// Whether every number makes sense; the error names the field.
    pub fn validate(&self) -> Result<(), String> {
        above_zero("autopilot.reverse", self.reverse)?;
        above_zero("autopilot.braking", self.braking)?;
        above_zero("autopilot.bend_turn", self.bend_turn)?;
        above_zero("autopilot.bend_span", self.bend_span)?;
        not_below_zero("autopilot.bend_lead", self.bend_lead)
    }
}

impl Default for AutopilotRules {
    fn default() -> Self {
        Self::STOCK
    }
}

fn finite(name: &str, value: f32) -> Result<(), String> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(format!("{name} must be finite, not {value}"))
    }
}

fn above_zero(name: &str, value: f32) -> Result<(), String> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(format!("{name} must be above 0, not {value}"))
    }
}

fn not_below_zero(name: &str, value: f32) -> Result<(), String> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(format!("{name} must be 0 or more, not {value}"))
    }
}

#[cfg(test)]
impl Chassis {
    /// The measure of a car 5.2 times its model: the numbers the tests drive.
    pub(crate) const TEST: Self = Self {
        scale: 5.2,
        wheel_radius: 0.1008 * 5.2,
        wheelbase: 2.8,
        half_extents: [0.283 * 5.2, 0.5 * 5.2],
        height: 0.47 * 5.2,
        clearance: 0.035,
        tires: [
            [-0.2131, 0.0, 0.3223],
            [0.2119, 0.0, 0.3247],
            [-0.2129, 0.0, -0.2761],
            [0.2134, 0.0, -0.2759],
        ],
        wheel_travel: 0.32,
        crest_probes: [
            [0.0, 0.0],
            [-0.95, 0.0],
            [0.95, 0.0],
            [0.0, 2.35],
            [0.0, -2.35],
        ],
    };
}

#[cfg(test)]
impl Build {
    /// `DriveRules::STOCK` on `Chassis::TEST`.
    pub(crate) const TEST: Self = Self {
        rules: DriveRules::STOCK,
        chassis: Chassis::TEST,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_is_the_cars_numbers() {
        let stock = DriveRules::STOCK;
        assert_eq!(stock.acceleration, 6.0);
        assert_eq!(stock.max_steer, 0.48);
        assert_eq!(stock.fast_steer, 0.27);
        assert_eq!(stock.low_range_speed, 10.0);
        assert_eq!(stock.forward_speed, 16.0);
        assert_eq!(stock.road_speed, 24.0);
        assert_eq!(stock.reverse_speed, 4.0);
        assert_eq!(stock.blocked_wheel_speed, 3.6);
        assert_eq!(stock.ford_depth, 0.60);
        assert_eq!(stock.max_grip_grade, 0.66);
        assert_eq!(stock.gravity, 9.81);
        assert_eq!(stock.step_seconds, 0.025);
        assert_eq!(stock.max_step_travel, 0.25);
        assert_eq!(stock.contact_snap, 0.014);
    }

    #[test]
    fn default_is_stock() {
        assert_eq!(DriveRules::default(), DriveRules::STOCK);
    }

    #[test]
    fn a_bad_rule_names_its_field() {
        let rules = DriveRules {
            low_range_speed: 0.0,
            ..DriveRules::STOCK
        };
        assert_eq!(
            rules.validate(),
            Err("rules.low_range_speed must be above 0, not 0".to_string())
        );
        let rules = DriveRules {
            gravity: f32::NAN,
            ..DriveRules::STOCK
        };
        assert!(rules.validate().is_err_and(|e| e.contains("rules.gravity")));

        let chassis = Chassis {
            scale: -1.0,
            ..Chassis::TEST
        };
        assert!(
            chassis
                .validate()
                .is_err_and(|e| e.contains("chassis.scale"))
        );
        let chassis = Chassis {
            clearance: f32::INFINITY,
            ..Chassis::TEST
        };
        assert!(
            chassis
                .validate()
                .is_err_and(|e| e.contains("chassis.clearance"))
        );
        let build = Build {
            rules: DriveRules {
                step_seconds: 0.0,
                ..DriveRules::STOCK
            },
            chassis: Chassis::TEST,
        };
        assert!(
            build
                .validate()
                .is_err_and(|e| e.contains("rules.step_seconds"))
        );
    }

    #[test]
    fn a_tyre_table_in_the_wrong_order_is_refused() {
        let mut chassis = Chassis::TEST;
        chassis.tires.swap(0, 2);
        assert!(
            chassis
                .validate()
                .is_err_and(|e| e.contains("chassis.tires"))
        );
        let mut chassis = Chassis::TEST;
        chassis.tires.swap(0, 1);
        assert!(
            chassis
                .validate()
                .is_err_and(|e| e.contains("chassis.tires"))
        );
    }

    #[test]
    fn autopilot_stock_is_the_cars_numbers() {
        let stock = AutopilotRules::STOCK;
        assert_eq!(stock.reverse, 1.0);
        assert_eq!(stock.braking, 8.0);
        assert_eq!(stock.bend_turn, 0.35);
        assert_eq!(stock.bend_span, 8.0);
        assert_eq!(stock.bend_lead, 5.0);
        assert_eq!(AutopilotRules::default(), stock);
        assert_eq!(stock.validate(), Ok(()));
    }

    #[test]
    fn a_bad_autopilot_rule_names_its_field() {
        let rules = AutopilotRules {
            braking: 0.0,
            ..AutopilotRules::STOCK
        };
        assert_eq!(
            rules.validate(),
            Err("autopilot.braking must be above 0, not 0".to_string())
        );
        let rules = AutopilotRules {
            bend_lead: f32::NAN,
            ..AutopilotRules::STOCK
        };
        assert!(
            rules
                .validate()
                .is_err_and(|e| e.contains("autopilot.bend_lead"))
        );
    }

    #[test]
    fn stock_and_the_test_car_are_valid() {
        assert_eq!(DriveRules::STOCK.validate(), Ok(()));
        assert_eq!(Chassis::TEST.validate(), Ok(()));
        assert_eq!(Build::TEST.validate(), Ok(()));
    }
}
