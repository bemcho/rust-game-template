//! Non-player characters with three behaviours: walking a route, following a
//! leader's trail, and noticing something and reacting to it.

// The grid's length is only for its own tests. The compiler reports the
// expectation as unfulfilled once that changes, and it goes then.
#[cfg_attr(not(test), expect(dead_code))]
mod grid;
mod plugin;
mod progress;
mod react;
mod route;
mod trail;
mod way;

pub use plugin::{
    Body, BodyIndex, Follow, FollowEnded, Notice, Noticed, Npc, NpcMove, NpcPlugin, NpcState,
    NpcStats, NpcSystems, PointReached, ReactionEnded, Reacts, RouteEnded, WalkRoute,
};
pub use react::{React, Reaction, ReactionEnd};
pub use route::{Ends, Route, RouteEnd};
pub use trail::FollowEnd;
