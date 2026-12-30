//! A row of upright capsules supports a long body on uneven ground.

use parry3d::glamx::Vec3Swizzles;
use parry3d::math::{Vec2, Vec3};

use super::{BodySize, SolidMesh, StepLimits, Stepped, TOUCH_M};

#[cfg(test)]
mod tests;

/// Ground queries for a prone body. Use a [`SolidMesh`] directly, or provide the
/// same queries over tiles, moving obstacles or a combination of surfaces.
pub trait CrawlSurface {
    /// Move one upright capsule as in [`SolidMesh::step`].
    fn step(&self, feet: Vec3, along: Vec2, body: BodySize, limits: StepLimits) -> Stepped;

    /// Is there room for this capsule, as in [`SolidMesh::is_clear`]?
    fn is_clear(&self, feet: Vec3, body: BodySize) -> bool;
}

impl CrawlSurface for SolidMesh {
    fn step(&self, feet: Vec3, along: Vec2, body: BodySize, limits: StepLimits) -> Stepped {
        self.step(feet, along, body, limits)
    }

    fn is_clear(&self, feet: Vec3, body: BodySize) -> bool {
        self.is_clear(feet, body)
    }
}

/// Dimensions in the mesh's units. The outermost capsules extend one radius
/// past their centers, so total length is `ahead_m + behind_m + 2 * post.radius_m`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrawlRules {
    /// The width and height of a cross section, represented by an upright capsule.
    pub post: BodySize,
    /// Distance from the middle to the center of the front capsule.
    pub ahead_m: f32,
    /// Distance from the middle to the center of the rear capsule.
    pub behind_m: f32,
    pub limits: StepLimits,
}

impl CrawlRules {
    /// Convert rules in metres to the units used by the mesh.
    pub fn scaled(self, units_per_metre: f32) -> Self {
        Self {
            post: self.post.scaled(units_per_metre),
            ahead_m: self.ahead_m * units_per_metre,
            behind_m: self.behind_m * units_per_metre,
            limits: self.limits.scaled(units_per_metre),
        }
    }

    /// Validate dimensions, step limits and support spacing before querying
    /// a level. The post height must cover the extra radial clearance too.
    pub fn is_valid_for(self, count: usize) -> bool {
        let half = count / 2;
        // The reach and radius are rounded independently on import and
        // again on scaling. Allow roundoff at exactly half a radius.
        let reach_limit = self.post.radius_m * 0.5 * half as f32 * (1.0 + 4.0 * f32::EPSILON);
        let reaches = [self.ahead_m, self.behind_m];
        count >= 3
            && count % 2 == 1
            && self.post.is_finite()
            && self.post.radius_m > 0.0
            && self.post.height_m >= 2.0 * (self.post.radius_m + EXTRA_ROOM)
            && reaches
                .into_iter()
                .all(|length| length.is_finite() && length > 0.0 && length <= reach_limit)
            && self.limits.is_finite()
            && self.limits.up_m >= 0.0
            && self.limits.down_m >= 0.0
            && (0.0..=std::f32::consts::FRAC_PI_2).contains(&self.limits.steepest_rad)
    }
}

// Leave clearance after the mesh's contact tolerance. A touching post can
// prevent the next cast from sliding along a wall.
const EXTRA_ROOM: f32 = TOUCH_M + 0.0002;
const ARRIVED: f32 = 0.002;

/// A prone body resting on `N` supports. Pick an odd number so that the middle
/// has the same number of neighbors ahead and behind. Adjacent supports must
/// be at most half a radius apart. Thirteen suit a reach of three radii each way.
///
/// Fit once on lying down and again at the requested heading on a turn. Keep
/// the old body if the turn cannot fit. A turn checks the destination pose,
/// so limit the angle per step. The game decides when and how to stand up.
///
/// ```
/// use gt_collision::{BodySize, CrawlRules, Prone, SolidMesh, StepLimits};
/// use parry3d::math::{Vec2, Vec3};
///
/// let floor = SolidMesh::new(&[
///     [Vec3::new(-5., 0., -5.), Vec3::new(0., 0., 5.), Vec3::new(5., 0., -5.)]
/// ]).unwrap();
/// let rules = CrawlRules {
///     post: BodySize { radius_m: 0.3, height_m: 0.72 },
///     ahead_m: 0.9,
///     behind_m: 0.66,
///     limits: StepLimits { up_m: 0.2, down_m: 0.25, steepest_rad: 0.7 },
/// };
/// let mut body = Prone::<13>::fit(&floor, Vec3::ZERO, Vec2::X, rules).unwrap();
/// let step = body.crawl(&floor, Vec2::X * 0.02);
/// assert!(!step.blocked);
/// assert_eq!(step.feet, body.middle());
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prone<const N: usize = 13> {
    posts: [Vec3; N],
    post: BodySize,
    limits: StepLimits,
}

impl<const N: usize> Prone<N> {
    /// Fit at a supported middle, with a unit direction on (x, z). Returns
    /// `None` if the body cannot fit, the inputs are invalid or the posts
    /// would be too far apart. The post must fit the extra 0.0022 units of
    /// radial clearance within its height.
    pub fn fit(
        ground: &impl CrawlSurface,
        middle: Vec3,
        forward: Vec2,
        rules: CrawlRules,
    ) -> Option<Self> {
        if !middle.is_finite() || !forward.is_normalized() || !rules.is_valid_for(N) {
            return None;
        }
        let (post, limits) = (rules.post, rules.limits);
        // A step can find a lower floor across a drop. Lying down cannot
        // leave the middle suspended there. On a slope the rounded foot can
        // rest higher than the supplied floor point, as in SolidMesh::is_clear.
        let support = ground.step(middle, Vec2::ZERO, post, limits);
        if support.blocked
            || !support.feet.is_finite()
            || middle.y - support.feet.y > ARRIVED
            || !ground.is_clear(middle, post)
        {
            return None;
        }

        // Sweep from each support to the next. A slightly narrower first
        // sweep gets around a wall end, then the full capsule must fit.
        let feeler = BodySize {
            radius_m: post.radius_m * 0.96,
            ..post
        };
        let mut posts = [middle; N];
        let (ahead, behind) = posts[1..].split_at_mut(N / 2);
        for (row, reach) in [(ahead, rules.ahead_m), (behind, -rules.behind_m)] {
            let along = forward * reach;
            let mut at = middle;
            for (i, point) in row.iter_mut().enumerate() {
                let place = middle.xz() + along * ((i + 1) as f32 / (N / 2) as f32);
                let near = ground.step(at, place - at.xz(), feeler, limits).feet;
                let landed = ground.step(near, place - near.xz(), post, limits);
                at = standing_at(ground, place, landed.feet, post)?;
                *point = at;
            }
        }
        Some(Self {
            posts,
            post,
            limits,
        })
    }

    /// The middle of the body at ground level.
    pub fn middle(&self) -> Vec3 {
        self.posts[0]
    }

    /// Support points, middle first, then toward the head, then toward the heels.
    pub fn posts(&self) -> &[Vec3; N] {
        &self.posts
    }

    /// Ground points under the front and rear capsule centers, respectively.
    pub fn ends(&self) -> [Vec3; 2] {
        [self.posts[N / 2], self.posts[N - 1]]
    }

    /// Pitch in radians (positive head up) and lift above the middle in mesh
    /// units. A hollow is bridged by the ends, a ridge carries the middle.
    pub fn pitch_and_lift(&self) -> (f32, f32) {
        let [head, heels] = self.ends();
        let limit = self.limits.steepest_rad;
        let length = head.xz().distance(heels.xz());
        let pitch = (head.y - heels.y).atan2(length).clamp(-limit, limit);
        let reach = self.middle().xz().distance(heels.xz());
        let carried_at = heels.y + reach * pitch.tan();
        (pitch, (carried_at - self.middle().y).max(0.0))
    }

    /// Try a horizontal displacement. A wall may shorten or turn the entire
    /// stride. The result describes the middle. If no common move fits, every
    /// support stays in its original place and `blocked` is true.
    pub fn crawl(&mut self, ground: &impl CrawlSurface, along: Vec2) -> Stepped {
        if along.is_finite() {
            let result = self.try_move(ground, along).or_else(|left| {
                // Retry the part left by the wall. Turning the original
                // request instead lets a body sway under steady pressure.
                for angle in [0.2, -0.2, 0.5, -0.5] {
                    let aside = Vec2::from_angle(angle).rotate(left);
                    if let Ok((mut step, posts)) = self.try_move(ground, aside) {
                        step.blocked = true;
                        return Ok((step, posts));
                    }
                }
                Err(left)
            });
            if let Ok((step, posts)) = result {
                self.posts = posts;
                return step;
            }
        }
        Stepped {
            feet: self.middle(),
            blocked: true,
            ..ground.step(self.middle(), Vec2::ZERO, self.post, self.limits)
        }
    }

    fn try_move(
        &self,
        ground: &impl CrawlSurface,
        along: Vec2,
    ) -> Result<(Stepped, [Vec3; N]), Vec2> {
        let step = |at, way| ground.step(at, way, self.post, self.limits);
        let (way, landed) = self.common_step(along, step);
        let mut moved = self.posts;
        for (point, result) in moved.iter_mut().zip(&landed) {
            *point = standing_at(ground, point.xz() + way, result.feet, self.post).ok_or(way)?;
        }
        let middle = Stepped {
            feet: moved[0],
            blocked: way != along || landed.iter().any(|step| step.blocked),
            ..landed[0]
        };
        Ok((middle, moved))
    }

    // A wall that deflects one point may push another point into a second
    // wall. Limit the number of passes, then test one displacement for all.
    fn common_step(
        &self,
        along: Vec2,
        step: impl Fn(Vec3, Vec2) -> Stepped,
    ) -> (Vec2, [Stepped; N]) {
        let mut way = along;
        for _ in 0..4 {
            let tried = way;
            let landed = self.posts.map(|at| {
                let result = step(at, way);
                if result.blocked {
                    way = (result.feet - at).xz();
                }
                result
            });
            if way == tried {
                return (way, landed);
            }
        }
        (way, self.posts.map(|at| step(at, way)))
    }
}

fn standing_at(
    ground: &impl CrawlSurface,
    place: Vec2,
    landed: Vec3,
    post: BodySize,
) -> Option<Vec3> {
    let point = Vec3::new(place.x, landed.y, place.y);
    let wider = BodySize {
        radius_m: post.radius_m + EXTRA_ROOM,
        ..post
    };
    (point.distance(landed) <= ARRIVED && ground.is_clear(point, wider)).then_some(point)
}
