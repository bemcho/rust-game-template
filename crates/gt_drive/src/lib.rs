//! A wheeled body: a car that drives over a height field and the solids round it, with a
//! four-tyre ground fit, steering by wheelbase, a ford and a road, an autopilot that follows
//! waypoints and slows for bends, and a seat to get in and out of. No plugin and no system: the
//! game calls `Wheeled::advance` once a frame and keeps the keys, the driver, the camera and
//! which solids stop the hull.
//!
//! The maths gives the same bits for the same inputs: keep each expression and its order.

mod plugin;
mod rules;
mod scalar;

pub use plugin::{
    Contact, DriveInput, Ground, Leg, PosedPillar, Seat, Wheeled, autopilot, bend_limit,
    exit_position, heading, hull_blocked, pose_wheel, sample,
};
pub use rules::{AutopilotRules, Build, Chassis, DriveRules};
