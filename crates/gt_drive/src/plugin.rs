//! The Bevy side: the car's maths on glam, the body, the seat. There is no system and no plugin.

mod autopilot;
mod contact;
mod wheeled;
mod wheels;

pub use autopilot::{Leg, autopilot, bend_limit};
pub use contact::{Contact, heading, sample};
pub use wheeled::{DriveInput, Ground, Wheeled};
pub use wheels::pose_wheel;
