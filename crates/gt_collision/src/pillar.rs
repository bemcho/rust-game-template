//! Upright pillars with a height band: a body steps over a low one, passes under a high
//! one, is fenced by one at any height, climbs one ahead, stands on tops. The data and the
//! maths: its types are public as they are, and `plugin/pillars.rs` poses pillars and
//! gives the public queries over the maths.
//!
//! The maths gives the same bits as the same expressions on a 2D vector type: do not
//! reorder a sum, fuse a multiply or turn a comparison round.

/// An upright cylinder: its axis at (`x`, `z`), from `bottom` to `top`, in its owner's frame
/// until posed, in the world after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pillar {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub bottom: f32,
    pub top: f32,
}

impl Pillar {
    /// One pillar on its owner's origin, `height` tall, centred on it in height too.
    pub const fn centered(radius: f32, height: f32) -> Self {
        Self {
            x: 0.0,
            z: 0.0,
            radius,
            bottom: -height / 2.0,
            top: height / 2.0,
        }
    }

    fn center(&self) -> [f32; 2] {
        [self.x, self.z]
    }
}

/// A moving body as pillars see it: an upright cylinder standing on its feet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Upright {
    pub radius: f32,
    pub height: f32,
}

/// How bodies meet pillars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PillarRules {
    /// In metres: a body walks straight over a top no higher than this above its feet, and
    /// stands on a top no higher than this above its feet.
    pub step: f32,
}

/// Ahead: the cosine of the widest angle from `toward` a climbed pillar may lie at.
const AHEAD: f32 = 0.7;

/// The slack under a ceiling's bottom, in metres.
const HAIR: f32 = 1e-4;

pub(crate) fn push_out(
    rules: PillarRules,
    point: [f32; 2],
    feet: f32,
    body: Upright,
    pillars: impl IntoIterator<Item = Pillar>,
) -> [f32; 2] {
    pillars.into_iter().fold(point, |point, pillar| {
        if pillar.top <= feet + rules.step || pillar.bottom >= feet + body.height {
            return point;
        }
        separate(point, pillar.center(), pillar.radius + body.radius)
    })
}

pub(crate) fn fence_out(
    point: [f32; 2],
    feet: f32,
    body: Upright,
    pillars: impl IntoIterator<Item = Pillar>,
) -> [f32; 2] {
    pillars.into_iter().fold(point, |point, pillar| {
        if pillar.bottom >= feet + body.height {
            return point;
        }
        separate(point, pillar.center(), pillar.radius + body.radius)
    })
}

pub(crate) fn support<T: Copy>(
    rules: PillarRules,
    point: [f32; 2],
    feet: f32,
    radius: f32,
    pillars: impl IntoIterator<Item = (Pillar, T)>,
) -> Option<(f32, T)> {
    pillars
        .into_iter()
        .filter_map(|(pillar, tag)| {
            let reach = pillar.radius + radius;
            let under = distance_squared(point, pillar.center()) < reach * reach;
            (under && pillar.top <= feet + rules.step).then_some((pillar.top, tag))
        })
        .reduce(|a, b| if b.0 > a.0 { b } else { a })
}

pub(crate) fn climb_top(
    rules: PillarRules,
    point: [f32; 2],
    feet: f32,
    body: Upright,
    toward: [f32; 2],
    pillars: impl IntoIterator<Item = Pillar>,
) -> Option<f32> {
    pillars
        .into_iter()
        .filter_map(|pillar| {
            let offset = sub(pillar.center(), point);
            let reach = pillar.radius + body.radius;
            let blocks = pillar.top > feet + rules.step && pillar.bottom < feet + body.height;
            let ahead = dot(offset, toward) > AHEAD * length(offset);
            (blocks && ahead && dot(offset, offset) < reach * reach).then_some(pillar.top)
        })
        .reduce(f32::max)
}

pub(crate) fn fits(
    rules: PillarRules,
    feet: [f32; 3],
    body: Upright,
    pillars: impl IntoIterator<Item = Pillar>,
) -> bool {
    !pillars.into_iter().any(|pillar| {
        pillar.top > feet[1] + rules.step
            && pillar.bottom < feet[1] + body.height
            && overlaps(feet, body, pillar)
    })
}

pub(crate) fn obstruction(
    rules: PillarRules,
    feet: [f32; 3],
    body: Upright,
    pillars: impl IntoIterator<Item = Pillar>,
) -> Option<Pillar> {
    pillars
        .into_iter()
        .filter(|pillar| {
            pillar.top > feet[1] + rules.step
                && pillar.bottom < feet[1] + body.height
                && overlaps(feet, body, *pillar)
        })
        .min_by(|a, b| a.bottom.total_cmp(&b.bottom))
}

/// Only pillars above the head count: a wall being stepped onto or climbed is no ceiling.
pub(crate) fn ceiling(
    feet: [f32; 3],
    body: Upright,
    pillars: impl IntoIterator<Item = Pillar>,
) -> Option<f32> {
    pillars
        .into_iter()
        .filter(|pillar| {
            pillar.bottom >= feet[1] + body.height - HAIR && overlaps(feet, body, *pillar)
        })
        .map(|pillar| pillar.bottom - body.height)
        .reduce(f32::min)
}

/// Moves `point` to at least `reach` from `center`; from the centre itself, along +x.
fn separate(point: [f32; 2], center: [f32; 2], reach: f32) -> [f32; 2] {
    let offset = sub(point, center);
    let distance = length(offset);
    if distance >= reach {
        point
    } else if distance > f32::EPSILON {
        [
            center[0] + offset[0] / distance * reach,
            center[1] + offset[1] / distance * reach,
        ]
    } else {
        // The unit +x vector times `reach`, both components, so that the bits stay.
        [center[0] + 1.0 * reach, center[1] + 0.0 * reach]
    }
}

/// Whether the body standing at `feet` and the pillar overlap on the ground plane.
fn overlaps(feet: [f32; 3], body: Upright, pillar: Pillar) -> bool {
    distance_squared(ground(feet), pillar.center()) < (body.radius + pillar.radius).powi(2)
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] * b[0]) + (a[1] * b[1])
}

fn length(a: [f32; 2]) -> f32 {
    dot(a, a).sqrt()
}

fn distance_squared(a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = sub(a, b);
    dot(d, d)
}

fn ground([x, _, z]: [f32; 3]) -> [f32; 2] {
    [x, z]
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: PillarRules = PillarRules { step: 0.4 };
    const BODY: Upright = Upright {
        radius: 0.3,
        height: 1.8,
    };
    const FEET: [f32; 3] = [0.0; 3];

    fn at(x: f32, z: f32, radius: f32, bottom: f32, top: f32) -> Pillar {
        Pillar {
            x,
            z,
            radius,
            bottom,
            top,
        }
    }

    #[test]
    fn centered_pillar_straddles_its_origin() {
        assert_eq!(Pillar::centered(0.5, 3.0), at(0.0, 0.0, 0.5, -1.5, 1.5));
    }

    #[test]
    fn a_top_at_exactly_one_step_is_stepped_over_and_stood_on() {
        let log = at(0.0, 0.0, 0.5, 0.0, 0.4);
        assert_eq!(push_out(RULES, [0.1, 0.0], 0.0, BODY, [log]), [0.1, 0.0]);
        assert_eq!(
            support(RULES, [0.1, 0.0], 0.0, 0.3, [(log, 7u8)]),
            Some((0.4, 7))
        );
        assert_eq!(
            climb_top(RULES, [-0.5, 0.0], 0.0, BODY, [1.0, 0.0], [log]),
            None
        );
        let higher = at(0.0, 0.0, 0.5, 0.0, 0.41);
        assert_ne!(push_out(RULES, [0.1, 0.0], 0.0, BODY, [higher]), [0.1, 0.0]);
    }

    #[test]
    fn a_bottom_at_exactly_head_height_is_passed_under() {
        let point = [0.1, 0.0];
        let beam = at(0.0, 0.0, 0.5, 1.8, 3.0);
        assert_eq!(push_out(RULES, point, 0.0, BODY, [beam]), point);
        assert_eq!(fence_out(point, 0.0, BODY, [beam]), point);
        assert!(fits(RULES, [0.1, 0.0, 0.0], BODY, [beam]));
        let lower = at(0.0, 0.0, 0.5, 1.79, 3.0);
        assert_ne!(push_out(RULES, point, 0.0, BODY, [lower]), point);
        assert_ne!(fence_out(point, 0.0, BODY, [lower]), point);
        assert!(!fits(RULES, [0.1, 0.0, 0.0], BODY, [lower]));
    }

    #[test]
    fn a_body_on_the_axis_leaves_along_plus_x() {
        let post = at(2.0, 3.0, 0.5, 0.0, 1.0);
        let out = [2.0 + 0.8, 3.0];
        assert_eq!(push_out(RULES, [2.0, 3.0], 0.0, BODY, [post]), out);
        assert_eq!(fence_out([2.0, 3.0], 0.0, BODY, [post]), out);
    }

    #[test]
    fn pushes_go_in_the_order_given() {
        let a = at(0.0, 0.0, 0.5, 0.0, 1.0);
        let b = at(0.6, 0.0, 0.5, 0.0, 1.0);
        let point = [0.2, 0.1];
        let reach = a.radius + BODY.radius;
        let a_then_b = separate(separate(point, a.center(), reach), b.center(), reach);
        let b_then_a = separate(separate(point, b.center(), reach), a.center(), reach);
        assert_ne!(a_then_b, b_then_a);
        assert_eq!(push_out(RULES, point, 0.0, BODY, [a, b]), a_then_b);
        assert_eq!(push_out(RULES, point, 0.0, BODY, [b, a]), b_then_a);
        assert_eq!(fence_out(point, 0.0, BODY, [a, b]), a_then_b);
        assert_eq!(fence_out(point, 0.0, BODY, [b, a]), b_then_a);
    }

    #[test]
    fn equal_tops_keep_the_first_tag() {
        let first = at(0.0, 0.0, 0.5, 0.0, 0.3);
        let second = at(0.1, 0.0, 0.5, 0.0, 0.3);
        let higher = at(0.0, 0.1, 0.5, 0.0, 0.35);
        assert_eq!(
            support(RULES, [0.0, 0.0], 0.0, 0.3, [(first, 1u8), (second, 2)]),
            Some((0.3, 1))
        );
        assert_eq!(
            support(
                RULES,
                [0.0, 0.0],
                0.0,
                0.3,
                [(first, 1u8), (second, 2), (higher, 3)]
            ),
            Some((0.35, 3))
        );
    }

    #[test]
    fn the_first_lowest_obstruction_is_kept() {
        let first = at(0.0, 0.0, 0.5, 1.0, 2.0);
        let second = at(0.1, 0.0, 0.5, 1.0, 2.0);
        let lower = at(0.0, 0.1, 0.5, 0.9, 2.0);
        assert_eq!(obstruction(RULES, FEET, BODY, [first, second]), Some(first));
        assert_eq!(
            obstruction(RULES, FEET, BODY, [second, first]),
            Some(second)
        );
        assert_eq!(
            obstruction(RULES, FEET, BODY, [first, second, lower]),
            Some(lower)
        );
    }

    #[test]
    fn fence_out_holds_at_any_height_but_lets_a_small_body_under() {
        let point = [0.1, 0.0];
        let post = at(0.0, 0.0, 0.5, 0.0, 1.0);
        assert_ne!(fence_out(point, 50.0, BODY, [post]), point);
        let raised = at(0.0, 0.0, 0.5, 1.0, 2.0);
        let small = Upright {
            radius: 0.3,
            height: 0.5,
        };
        assert_eq!(fence_out(point, 0.0, small, [raised]), point);
        assert_ne!(fence_out(point, 0.0, BODY, [raised]), point);
    }

    #[test]
    fn climbing_needs_a_blocking_pillar_ahead() {
        let rock = at(1.0, 0.0, 0.5, 0.0, 1.0);
        let climb = |feet, toward| climb_top(RULES, [0.3, 0.0], feet, BODY, toward, [rock]);
        assert_eq!(climb(0.0, [1.0, 0.0]), Some(1.0));
        assert_eq!(climb(0.0, [-1.0, 0.0]), None);
        assert_eq!(climb(0.0, [0.0, 1.0]), None);
        // Within a step of the top, the body walks on instead.
        assert_eq!(climb(0.7, [1.0, 0.0]), None);
    }

    #[test]
    fn a_ceiling_is_the_lowest_bottom_above_the_head() {
        let over = |bottom| at(0.0, 0.0, 0.5, bottom, 4.0);
        assert_eq!(
            ceiling(FEET, BODY, [over(2.5), over(2.2)]),
            Some(2.2_f32 - 1.8)
        );
        let grazing = 1.8 - 0.5e-4;
        assert_eq!(ceiling(FEET, BODY, [over(grazing)]), Some(grazing - 1.8));
        // Further under the head than the hair is no longer above it.
        assert_eq!(ceiling(FEET, BODY, [over(1.8 - 2e-4)]), None);
        assert_eq!(ceiling(FEET, BODY, [over(1.7)]), None);
    }

    #[test]
    fn fits_refuses_a_blocking_pillar_and_takes_a_low_or_high_one() {
        let fit = |pillar| fits(RULES, FEET, BODY, [pillar]);
        assert!(!fit(at(0.0, 0.0, 0.5, 0.0, 1.0)));
        assert!(fit(at(0.0, 0.0, 0.5, 0.0, 0.3)));
        assert!(fit(at(0.0, 0.0, 0.5, 2.0, 3.0)));
        assert!(fit(at(2.0, 0.0, 0.5, 0.0, 1.0)));
    }

    #[test]
    fn no_pillars_change_nothing() {
        let point = [1.0, 2.0];
        assert_eq!(push_out(RULES, point, 0.0, BODY, []), point);
        assert_eq!(fence_out(point, 0.0, BODY, []), point);
        assert_eq!(support::<()>(RULES, point, 0.0, 0.3, []), None);
        assert_eq!(climb_top(RULES, point, 0.0, BODY, [1.0, 0.0], []), None);
        assert_eq!(obstruction(RULES, FEET, BODY, []), None);
        assert_eq!(ceiling(FEET, BODY, []), None);
        assert!(fits(RULES, FEET, BODY, []));
    }
}
