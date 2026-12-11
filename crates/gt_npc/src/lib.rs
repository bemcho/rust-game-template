//! Non-player characters with three behaviours: walking a route, following a
//! leader (along its trail, or in a straight line keeping a gap), and noticing
//! something and reacting to it.
//!
//! The game adds an [`Npc`] and a [`Body`] to each one, and a [`WalkRoute`], a
//! [`Follow`], a [`StandOff`] or a [`Reacts`] to say what it does; `Body::tags` names what it
//! notices and waits for. The crate writes each frame's [`NpcMove`] (a velocity
//! in metres a second on (world x, world z), not a fraction of a speed as
//! `gt_path`'s `NavDirection` is) and [`NpcState`]; the game's own movement
//! system moves the entity, ordered after [`NpcSystems`]. The crate writes no
//! `Transform`.
//!
//! Every behaviour ends, and its message names the cause: [`RouteEnded`],
//! [`FollowEnded`] and [`ReactionEnded`], the first two removing the component
//! they are about ([`WalkRoute`], [`Follow`] or [`StandOff`]); [`Reacts`] stays for the next
//! notice. A walk the game told to go on when blocked ([`WhenBlocked`]) says so
//! with a [`RouteBlocked`] instead of ending. All timers use virtual time, so
//! hold [`NpcSystems`] with the game's motor: a motor that stops while time runs
//! would end routes never walked.
//!
//! It steers straight, as all of Roadside's NPCs do: no pathfinding, no line of
//! sight, no avoidance beyond waiting and passing on the right. A route leg a
//! straight line cannot walk goes through `gt_path` by the game's own bridge;
//! followers and reactions never need one.

// The grid's length is only for its own tests. The compiler reports the
// expectation as unfulfilled once that changes, and it goes then.
#[cfg_attr(not(test), expect(dead_code))]
mod grid;
mod plugin;
mod progress;
mod react;
mod route;
mod stand_off;
mod trail;
mod way;

pub use plugin::{
    Body, BodyIndex, Follow, FollowEnded, Notice, Noticed, Npc, NpcMove, NpcPlugin, NpcState,
    NpcStats, NpcSystems, PointReached, ReactionEnded, Reacts, RouteBlocked, RouteEnded, StandOff,
    TrailMark, WalkRoute,
};
pub use react::{React, Reaction, ReactionEnd};
pub use route::{Ends, Route, RouteEnd, WhenBlocked};
pub use trail::FollowEnd;
