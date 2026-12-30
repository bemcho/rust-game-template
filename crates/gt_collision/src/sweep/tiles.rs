//! Borrow the overlapping meshes of a streamed world for one set of queries.

use parry3d::glamx::Vec3Swizzles;
use parry3d::math::{Vec2, Vec3};

use super::{BodySize, CrawlSurface, Flown, Route, SolidMesh, StepLimits, Stepped, Support, air};

#[cfg(test)]
mod tests;

/// Leave room for the wall cast and the probes behind a tread in `SolidMesh::step`.
const PROBE_MARGIN: f32 = 0.1;
/// Refuse a sliver of overlap left by rounding.
const MIN_TRAVEL: f32 = 0.1;
/// A frame's sweep must stay bounded even for a bad velocity or a tiny capsule.
const MAX_PIECES: u32 = 4096;

/// The collision geometry at a point in the world. The game owns the meshes.
/// Report a resident mesh first if a failed refresh left it usable.
#[derive(Clone, Copy, Debug)]
pub enum TileStatus<'a> {
    /// The mesh covers this tile and its border in world coordinates.
    Ready(&'a SolidMesh),
    /// Authored terrain that has yet to arrive.
    Loading,
    /// Authored terrain that could not be loaded.
    Failed,
    /// Known empty space, including the full border around the tile.
    /// Even a tile containing only border triangles must have a mesh.
    /// A fall continues here.
    Outside,
}

impl<'a> TileStatus<'a> {
    fn mesh(self) -> Option<&'a SolidMesh> {
        match self {
            Self::Ready(mesh) => Some(mesh),
            _ => None,
        }
    }

    fn known(self) -> bool {
        matches!(self, Self::Ready(_) | Self::Outside)
    }
}

/// A view of a square grid of overlapping collision meshes, with no loading or allocation.
/// Each query sees a stable set of tiles. The callback takes a world position, so a game
/// can choose a replacement mesh inside a building. Both meshes must agree at the join.
/// The grid checks cannot detect a narrow replacement region between sampled points.
///
/// The grid lines are multiples of `side` on x and z. Bake the same triangles into every
/// tile they reach, including a strip of width `border` **past** each edge. Use a single
/// coordinate grid so that shared vertices have the same bits. Use the mesh's units
/// throughout. For movement, allow the capsule radius plus at least 0.2 units of border.
/// The height of the capsule must be at least its diameter, even for walking.
/// Reserve [`TileStatus::Outside`] for tiles with no triangles in their border either.
///
/// ```
/// use gt_collision::{BodySize, SolidMesh, StepLimits, TileStatus, TiledMesh};
/// use parry3d::math::{Vec2, Vec3};
///
/// let ground = SolidMesh::new(&[[
///     Vec3::new(-4., 0., -5.), Vec3::new(0., 0., 5.), Vec3::new(4., 0., -5.)
/// ]]).unwrap();
/// let tiles = TiledMesh::new(8., 1., |p| {
///     if p.x < 0. { TileStatus::Ready(&ground) } else { TileStatus::Loading }
/// });
/// let body = BodySize { radius_m: 0.3, height_m: 1.8 };
/// let limits = StepLimits { up_m: 0.3, down_m: 0.4, steepest_rad: 0.8 };
/// let step = tiles.step(Vec3::NEG_X * 0.2, Vec2::X * 0.4, body, limits);
/// assert!(step.blocked && step.feet.x < 0.);
/// ```
pub struct TiledMesh<F> {
    side: f32,
    border: f32,
    lookup: F,
}

#[derive(Clone, Copy)]
enum Refusal {
    Unavailable,
    TooFar,
}

/// Keep only the previous turn and the first reason a path was unsafe.
/// A step can try several routes without storing their points.
#[derive(Clone, Copy)]
struct TileRoute<T> {
    tiles: T,
    start: Vec2,
    reach_squared: f32,
    last: Vec3,
    airborne: bool,
    result: Result<(), Refusal>,
}

impl<'a, F: Fn(Vec3) -> TileStatus<'a>> Route for TileRoute<&TiledMesh<F>> {
    fn visit(&mut self, at: Vec3) {
        if self.result.is_err() || self.last == at {
            return;
        }
        let accepts = |tile: TileStatus| {
            if self.airborne {
                tile.known()
            } else {
                tile.mesh().is_some()
            }
        };
        if at.xz().distance_squared(self.start) > self.reach_squared {
            self.result = Err(Refusal::TooFar);
            return;
        }
        self.result = self.tiles.check_leg(self.last, at, accepts);
        self.last = at;
    }
}

impl<'a, F: Fn(Vec3) -> TileStatus<'a>> TiledMesh<F> {
    /// `side` is the tile width before adding the border on each side.
    /// Both lengths must be finite and positive. Movement requires `side` of at least 0.1.
    pub fn new(side: f32, border: f32, lookup: F) -> Self {
        Self {
            side,
            border,
            lookup,
        }
    }

    fn tile(&self, at: Vec3) -> TileStatus<'a> {
        if at.is_finite()
            && self.side.is_finite()
            && self.side > 0.
            && self.border.is_finite()
            && self.border > 0.
        {
            (self.lookup)(at)
        } else {
            TileStatus::Failed
        }
    }

    /// The floor of the resident tile, as in [`SolidMesh::floor`].
    pub fn floor(&self, at: Vec3, up: f32, down: f32) -> Option<(f32, Vec3)> {
        self.tile(at).mesh()?.floor(at, up, down)
    }

    /// Whether a resident mesh covers the whole body and leaves room for it.
    pub fn is_clear(&self, feet: Vec3, body: BodySize) -> bool {
        body.radius_m <= self.border
            && body.is_capsule()
            && self
                .tile(feet)
                .mesh()
                .is_some_and(|mesh| mesh.is_clear(feet, body))
    }

    fn longest_piece(&self, body: BodySize) -> Option<f32> {
        let travel = self.border - body.radius_m - PROBE_MARGIN;
        // Compare lengths before subtracting. A radius of 0.3 and a border
        // of 0.5 leave slightly less than 0.1 in f32 after two subtractions.
        (body.is_capsule()
            && self.side.is_finite()
            && self.side >= MIN_TRAVEL
            && self.border.is_finite()
            && self.border >= body.radius_m + (PROBE_MARGIN + MIN_TRAVEL)
            && travel > 0.)
            .then_some(travel.min(self.side))
    }

    /// Two slopes may push the feet across several narrow tiles. While
    /// the mesh still covers the leg, check the cells on the line the
    /// solver took. Replaying a shorter flight can change the contacts.
    fn check_leg(
        &self,
        from: Vec3,
        to: Vec3,
        accepts: impl Fn(TileStatus<'a>) -> bool,
    ) -> Result<(), Refusal> {
        let extent = (to.xz() - from.xz()).abs().max_element();
        let parts = (extent / self.side).ceil().max(1.);
        if parts > MAX_PIECES as f32 {
            return Err(Refusal::TooFar);
        }
        let mut last = from;
        for i in 1..=parts as u32 {
            let next = if i == parts as u32 {
                to
            } else {
                from.lerp(to, i as f32 / parts)
            };
            if !accepts(self.tile(next)) || self.between(last, next)?.is_some_and(|t| !accepts(t)) {
                return Err(Refusal::Unavailable);
            }
            last = next;
        }
        Ok(())
    }

    /// Crossing one grid line on each axis at different times visits a
    /// third tile. Reject a segment rounded across more than one line.
    fn between(&self, from: Vec3, to: Vec3) -> Result<Option<TileStatus<'a>>, Refusal> {
        let start = (from.xz() / self.side).floor();
        let end = (to.xz() / self.side).floor();
        if (start - end).abs().max_element() > 1. {
            return Err(Refusal::TooFar);
        }
        if start.x == end.x || start.y == end.y {
            return Ok(None);
        }
        let edge = (start.max(end) * self.side).as_dvec2();
        let a = from.xz().as_dvec2();
        let cross = (edge - a) / (to.xz().as_dvec2() - a);
        if cross.x == cross.y {
            return Ok(None);
        }
        let mut mid = from.lerp(to, cross.x.midpoint(cross.y) as f32);
        // Rounding can put the midpoint on the far edge. The endpoints
        // supply one coordinate each known to belong to the middle tile.
        let (x, z) = if cross.x < cross.y {
            (to.x, from.z)
        } else {
            (from.x, to.z)
        };
        if (mid.x / self.side).floor() != (x / self.side).floor() {
            mid.x = x;
        }
        if (mid.z / self.side).floor() != (z / self.side).floor() {
            mid.z = z;
        }
        Ok(Some(self.tile(mid)))
    }

    fn route(&self, from: Vec3, body: BodySize, airborne: bool) -> TileRoute<&Self> {
        TileRoute {
            tiles: self,
            start: from.xz(),
            reach_squared: (self.border - body.radius_m).powi(2),
            last: from,
            airborne,
            result: Ok(()),
        }
    }

    /// Walk as in [`SolidMesh::step`]. Keep the last accepted feet and normal
    /// on a blocked step. A border supplies triangles but never grants entry to
    /// a missing tile. A push down a leaning wall that reaches past the
    /// overlap stops that piece, even on loaded ground. Use shorter steps
    /// or a wider border there. Requests over 4096 pieces or half-radius strides are refused.
    pub fn step(&self, feet: Vec3, along: Vec2, body: BodySize, limits: StepLimits) -> Stepped {
        let mut result = Stepped {
            feet,
            ground_normal: self
                .floor(feet, limits.up_m, limits.down_m)
                .map_or(Vec3::Y, |(_, normal)| normal),
            blocked: true,
        };
        let Some(longest) = self.longest_piece(body) else {
            return result;
        };
        let distance = along.length();
        if !limits.is_finite()
            || !distance.is_finite()
            || distance > longest.min(body.radius_m * 0.5) * MAX_PIECES as f32
        {
            return result;
        }
        let count = (distance / longest).ceil().max(1.);
        let motion = along / count;
        result.blocked = false;
        for _ in 0..count as u32 {
            let from = result.feet;
            let Some(mesh) = self.tile(from).mesh() else {
                result.blocked = true;
                break;
            };
            let mut route = self.route(from, body, false);
            let step = mesh.walk(from, motion, body, limits, &mut route);
            if route.result.is_err() {
                result.blocked = true;
                break;
            }
            result = Stepped {
                blocked: result.blocked || step.blocked,
                ..step
            };
            if step.blocked && step.feet == from {
                break;
            }
        }
        result
    }

    /// Fly as in [`SolidMesh::step_in_air`], including the time left on landing.
    /// On reaching a loading or failed tile, retry that piece vertically and
    /// report a wall. A known void permits free fall. An unknown starting tile,
    /// an unsafe vertical retry or more than 4096 attempts returns `None`.
    /// Wait for a pending read or recover at a known safe pose. Subdivide long
    /// frames before retrying. Do not retry the same invalid inputs indefinitely.
    pub fn step_in_air(
        &self,
        mut feet: Vec3,
        mut velocity: Vec3,
        gravity: f32,
        seconds: f32,
        body: BodySize,
        limits: StepLimits,
    ) -> Option<Flown> {
        if !air::valid_flight(feet, velocity, gravity, seconds, body, limits) {
            return None;
        }
        let longest = self.longest_piece(body)?;
        let mut left = seconds;
        let mut max_dt = seconds;
        let (mut met_wall, mut met_roof) = (false, false);
        for _ in 0..MAX_PIECES {
            // A steep face can turn the speed of the fall into horizontal speed.
            let fastest = velocity.xz().length() + velocity.y.abs() + gravity.abs() * left;
            let pieces = (fastest * left / longest).ceil().max(1.);
            if pieces > MAX_PIECES as f32 {
                return None;
            }
            let dt = (left / pieces).min(max_dt);
            if left > 0. && left - dt == left {
                return None;
            }
            let fly = |v| self.air_piece(feet, v, gravity, dt, body, limits);
            let mut tried = fly(velocity);
            if matches!(tried, Err(Refusal::Unavailable)) {
                tried = fly(Vec3::Y * velocity.y);
                met_wall |= tried.is_ok();
            }
            let flown = match tried {
                Ok(flown) => flown,
                // Several steep faces can add more level speed than one.
                // Retry from the same pose without spending any flight time.
                Err(Refusal::TooFar) => {
                    max_dt = 0.5 * dt;
                    continue;
                }
                Err(Refusal::Unavailable) => return None,
            };
            met_wall |= flown.met_wall;
            met_roof |= flown.met_roof;
            left -= dt;
            max_dt = left;
            if left <= 0. || matches!(flown.support, Support::Floor { .. }) {
                return Some(Flown {
                    met_wall,
                    met_roof,
                    seconds_left: flown.seconds_left + left,
                    ..flown
                });
            }
            (feet, velocity) = (flown.feet, flown.velocity);
        }
        None
    }

    fn air_piece(
        &self,
        feet: Vec3,
        velocity: Vec3,
        gravity: f32,
        seconds: f32,
        body: BodySize,
        limits: StepLimits,
    ) -> Result<Flown, Refusal> {
        let mesh = match self.tile(feet) {
            TileStatus::Ready(mesh) => mesh,
            TileStatus::Loading | TileStatus::Failed => return Err(Refusal::Unavailable),
            TileStatus::Outside => {
                let change = Vec3::NEG_Y * gravity * seconds;
                let end = feet + (velocity + 0.5 * change) * seconds;
                // The returning mesh covers this piece, even if the flight
                // only clips its corner and ends back in empty space.
                let destination = match self.tile(end) {
                    TileStatus::Outside => self.between(feet, end)?.unwrap_or(TileStatus::Outside),
                    other => other,
                };
                match destination {
                    TileStatus::Ready(mesh) => mesh,
                    TileStatus::Loading | TileStatus::Failed => return Err(Refusal::Unavailable),
                    TileStatus::Outside => {
                        return Ok(Flown::in_the_air(end, velocity + change));
                    }
                }
            }
        };
        let mut route = self.route(feet, body, true);
        let start = Flown::in_the_air(feet, velocity);
        let flown = mesh.fly(start, gravity, seconds, body, limits, &mut route);
        route.result?;
        Ok(flown)
    }
}

impl<'a, F: Fn(Vec3) -> TileStatus<'a>> CrawlSurface for TiledMesh<F> {
    fn step(&self, feet: Vec3, along: Vec2, body: BodySize, limits: StepLimits) -> Stepped {
        self.step(feet, along, body, limits)
    }

    fn is_clear(&self, feet: Vec3, body: BodySize) -> bool {
        self.is_clear(feet, body)
    }
}

impl SolidMesh {
    /// First contact across the supplied resident meshes, as a fraction of a
    /// camera sweep. Duplicated border faces are harmless. The game selects
    /// the meshes to include. An empty set leaves the whole way clear.
    pub fn ball_way_among<'a>(
        meshes: impl IntoIterator<Item = &'a SolidMesh>,
        from: Vec3,
        to: Vec3,
        radius: f32,
    ) -> f32 {
        if !(from.is_finite() && to.is_finite() && radius.is_finite() && radius >= 0.) {
            return 0.;
        }
        meshes
            .into_iter()
            .map(|m| m.ball_way(from, to, radius))
            .fold(1., f32::min)
    }
}
