//! Non-player characters with three behaviours: walking a route, following a
//! leader's trail, and noticing something and reacting to it.

// Nothing follows or reacts yet outside the tests. The compiler reports each of
// these expectations as unfulfilled once the crate does, and it goes then.
#[cfg_attr(not(test), expect(dead_code))]
mod grid;
mod plugin;
mod progress;
#[cfg_attr(not(test), expect(dead_code))]
mod react;
mod route;
#[cfg_attr(not(test), expect(dead_code))]
mod trail;
mod way;

pub use plugin::{
    Body, BodyIndex, Npc, NpcMove, NpcPlugin, NpcState, NpcStats, NpcSystems, PointReached,
    RouteEnded, WalkRoute,
};
pub use react::{React, Reaction, ReactionEnd};
pub use route::{Ends, Route, RouteEnd};
pub use trail::FollowEnd;
