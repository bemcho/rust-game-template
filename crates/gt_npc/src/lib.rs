//! Non-player characters with three behaviours: walking a route, following a
//! leader's trail, and noticing something and reacting to it.

// Nothing walks yet outside the tests. The compiler reports each of these
// expectations as unfulfilled once the crate does, and it goes then.
#[cfg_attr(not(test), expect(dead_code))]
mod grid;
#[cfg_attr(not(test), expect(dead_code))]
mod progress;
#[cfg_attr(not(test), expect(dead_code))]
mod react;
#[cfg_attr(not(test), expect(dead_code))]
mod route;
#[cfg_attr(not(test), expect(dead_code))]
mod trail;
#[cfg_attr(not(test), expect(dead_code))]
mod way;

pub use react::{React, Reaction, ReactionEnd};
pub use route::{Ends, Route, RouteEnd};
pub use trail::FollowEnd;
