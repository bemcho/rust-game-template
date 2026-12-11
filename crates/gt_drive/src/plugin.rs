//! The Bevy side: the car's maths on glam, the body, the seat. There is no system and no plugin.

mod autopilot;
mod contact;
mod hull;
mod seat;
mod wheeled;
mod wheels;

pub use autopilot::{Leg, autopilot, bend_limit};
pub use contact::{Contact, heading, sample};
pub use hull::{PosedPillar, hull_blocked};
pub use seat::{Seat, exit_position};
pub use wheeled::{DriveInput, Ground, Wheeled};
pub use wheels::pose_wheel;
