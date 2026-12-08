//! Non-player characters with three behaviours: walking a route, following a
//! leader's trail, and noticing something and reacting to it.

// Nothing walks a route yet outside the tests. The compiler reports this
// expectation as unfulfilled once the crate does, and it goes then.
#[cfg_attr(not(test), expect(dead_code))]
mod route;

pub use route::{Ends, Route, RouteEnd};
