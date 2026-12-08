//! The Bevy side of the pillar model: the component, posing, and the queries. No system and
//! no index: each query meets the posed pillars the game hands it.

use bevy::prelude::*;

use crate::pillar::{self, Pillar, PillarRules, Upright};

/// A solid made of upright pillars, posed by the entity's `GlobalTransform`: each axis
/// moved through the whole transform, its radius scaled by x, its bottom and top by y.
/// Tilt moves the axes but is not folded into the band: keep tilted solids upright or small.
#[derive(Component, Clone, Copy, Debug)]
pub struct Pillars(pub &'static [Pillar]);

impl Pillars {
    /// The pillars in world space as `transform` poses them.
    pub fn posed(&self, transform: &GlobalTransform) -> impl Iterator<Item = Pillar> + '_ {
        let (scale, _, _) = transform.to_scale_rotation_translation();
        let transform = *transform;
        self.0.iter().map(move |pillar| {
            let center = transform.transform_point(Vec3::new(pillar.x, 0.0, pillar.z));
            Pillar {
                x: center.x,
                z: center.z,
                radius: pillar.radius * scale.x,
                bottom: center.y + pillar.bottom * scale.y,
                top: center.y + pillar.top * scale.y,
            }
        })
    }
}

/// The posed pillars of several solids: solid by solid as given, each one's pillars in turn.
pub fn posed_pillars<'a>(
    colliders: impl IntoIterator<Item = (&'a Pillars, &'a GlobalTransform)>,
) -> impl Iterator<Item = Pillar> {
    colliders
        .into_iter()
        .flat_map(|(pillars, transform)| pillars.posed(transform))
}

impl Pillar {
    /// Where its axis stands on the ground plane.
    pub fn xz(&self) -> Vec2 {
        Vec2::new(self.x, self.z)
    }
}

/// The queries. Points are (x, z) on the ground plane, `feet` is a height, and the pillars are
/// posed ones, met in the order given.
impl PillarRules {
    /// Pushes `body`, with feet at `feet` and standing at `point`, out of every pillar it
    /// bumps into: low ones are stepped over and high ones passed under. The pillars are met
    /// in the order given, each moving the point the last one left.
    pub fn push_out(
        self,
        point: Vec2,
        feet: f32,
        body: Upright,
        pillars: impl IntoIterator<Item = Pillar>,
    ) -> Vec2 {
        pillar::push_out(self, point.to_array(), feet, body, pillars).into()
    }

    /// Keeps `body`, with feet at `feet` and standing at `point`, out of every pillar however
    /// high it stands, unless it fits under the pillar's bottom; `step` plays no part. The
    /// pillars are met in the order given.
    pub fn fence_out(
        self,
        point: Vec2,
        feet: f32,
        body: Upright,
        pillars: impl IntoIterator<Item = Pillar>,
    ) -> Vec2 {
        pillar::fence_out(point.to_array(), feet, body, pillars).into()
    }

    /// [`Self::support_height`] with what the supporting pillar was tagged with; of equal
    /// tops, the first in the order given.
    pub fn support<T: Copy>(
        self,
        point: Vec2,
        feet: f32,
        radius: f32,
        pillars: impl IntoIterator<Item = (Pillar, T)>,
    ) -> Option<(f32, T)> {
        pillar::support(self, point.to_array(), feet, radius, pillars)
    }

    /// The highest pillar top a body of `radius` at `point`, feet at `feet`, stands on: one
    /// under its footprint that it has climbed to within a step of. The pillars are met in
    /// the order given.
    pub fn support_height(
        self,
        point: Vec2,
        feet: f32,
        radius: f32,
        pillars: impl IntoIterator<Item = Pillar>,
    ) -> Option<f32> {
        let tagged = pillars.into_iter().map(|pillar| (pillar, ()));
        self.support(point, feet, radius, tagged)
            .map(|(top, ())| top)
    }

    /// The top of the highest pillar that blocks `body` at `point` (feet at `feet`) and lies
    /// ahead of it, within about 45° of the unit vector `toward`: what it climbs while
    /// pressing on. The pillars are met in the order given.
    pub fn climb_top(
        self,
        point: Vec2,
        feet: f32,
        body: Upright,
        toward: Vec2,
        pillars: impl IntoIterator<Item = Pillar>,
    ) -> Option<f32> {
        pillar::climb_top(
            self,
            point.to_array(),
            feet,
            body,
            toward.to_array(),
            pillars,
        )
    }

    /// Whether `body` can be at `feet`: no pillar there is both too high to step over and
    /// too low to pass under. The pillars are met in the order given, up to the first that
    /// is in the way.
    pub fn fits(
        self,
        feet: Vec3,
        body: Upright,
        pillars: impl IntoIterator<Item = Pillar>,
    ) -> bool {
        pillar::fits(self, feet.to_array(), body, pillars)
    }

    /// The lowest pillar that limits a body of that size at `feet`, so that one pass can
    /// answer for every lower posture of the same radius; of equal bottoms, the first in the
    /// order given.
    pub fn obstruction(
        self,
        feet: Vec3,
        body: Upright,
        pillars: impl IntoIterator<Item = Pillar>,
    ) -> Option<Pillar> {
        pillar::obstruction(self, feet.to_array(), body, pillars)
    }

    /// How high the feet of `body` may rise at `feet` before its head meets a pillar above
    /// it; `None` under open sky. Pillars that start below the head are not ceilings, and
    /// `step` plays no part. Ask before rising. The pillars are met in the order given.
    pub fn ceiling(
        self,
        feet: Vec3,
        body: Upright,
        pillars: impl IntoIterator<Item = Pillar>,
    ) -> Option<f32> {
        pillar::ceiling(feet.to_array(), body, pillars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    const RULES: PillarRules = PillarRules { step: 0.4 };
    const BODY: Upright = Upright {
        radius: 0.3,
        height: 1.8,
    };
    const TRUNK: &[Pillar] = &[Pillar {
        x: 0.0,
        z: 0.0,
        radius: 0.05,
        bottom: 0.0,
        top: 1.0,
    }];
    const LOG: &[Pillar] = &[Pillar {
        top: 0.02,
        ..TRUNK[0]
    }];
    const BRANCH: &[Pillar] = &[Pillar {
        bottom: 0.1,
        ..TRUNK[0]
    }];

    /// A pillar scaled ten times, at (10, 0, 0).
    fn posed(pillars: &'static [Pillar]) -> (Pillars, GlobalTransform) {
        let transform = Transform::from_xyz(10.0, 0.0, 0.0).with_scale(Vec3::splat(10.0));
        (Pillars(pillars), GlobalTransform::from(transform))
    }

    #[test]
    fn walls_fence_bodies_out_at_any_height_and_tops_carry_climbers() {
        let (collider, transform) = posed(TRUNK);
        // Ten meters up, far above the 10 m pillar's top, it still fences out.
        let fenced = RULES.fence_out(Vec2::new(10.2, 0.0), 10.0, BODY, collider.posed(&transform));
        assert!((fenced.distance(Vec2::new(10.0, 0.0)) - 0.8).abs() < 1e-5);
        // A body that fits under a raised pillar passes below it.
        let (raised, pose) = posed(BRANCH);
        let crawler = Upright {
            radius: 0.3,
            height: 0.5,
        };
        let under = Vec2::new(10.2, 0.0);
        assert_eq!(
            RULES.fence_out(under, 0.0, crawler, raised.posed(&pose)),
            under
        );
        assert_ne!(
            RULES.fence_out(under, 0.0, BODY, raised.posed(&pose)),
            under
        );
        // Its top carries a climber who reached it, under any part of the
        // body's footprint, but not one still below.
        let solid = || collider.posed(&transform);
        assert_eq!(
            RULES.support_height(Vec2::new(10.7, 0.0), 9.9, 0.3, solid()),
            Some(10.0)
        );
        assert_eq!(
            RULES.support_height(Vec2::new(10.1, 0.0), 5.0, 0.3, solid()),
            None
        );
        assert_eq!(
            RULES.support_height(Vec2::new(12.0, 0.0), 10.0, 0.3, solid()),
            None
        );
    }

    #[test]
    fn a_body_climbs_only_what_blocks_it_ahead() {
        let (collider, transform) = posed(TRUNK);
        let solid = || collider.posed(&transform);
        let body = Upright {
            radius: 0.3,
            height: 1.8,
        };
        let at = Vec2::new(9.3, 0.0);
        assert_eq!(RULES.climb_top(at, 0.0, body, Vec2::X, solid()), Some(10.0));
        assert_eq!(RULES.climb_top(at, 0.0, body, Vec2::NEG_X, solid()), None);
        assert_eq!(RULES.climb_top(at, 0.0, body, Vec2::Y, solid()), None);
        // Once within a step of its top, the body walks on instead.
        assert_eq!(RULES.climb_top(at, 9.7, body, Vec2::X, solid()), None);
    }

    #[test]
    fn scaled_pillars_push_bodies_out_but_leave_clear_ground_alone() {
        let (collider, transform) = posed(TRUNK);
        let pushed = RULES.push_out(Vec2::new(10.2, 0.0), 0.0, BODY, collider.posed(&transform));
        assert!((pushed.distance(Vec2::new(10.0, 0.0)) - 0.8).abs() < 1e-5);
        let clear = Vec2::new(5.0, 5.0);
        assert_eq!(
            RULES.push_out(clear, 0.0, BODY, collider.posed(&transform)),
            clear
        );
    }

    #[test]
    fn bodies_step_over_low_logs_and_pass_under_high_branches() {
        let inside = Vec2::new(10.1, 0.0);
        let (collider, transform) = posed(LOG);
        assert_eq!(
            RULES.push_out(inside, 0.0, BODY, collider.posed(&transform)),
            inside
        );
        // Jumping clears a trunk's top.
        let (collider, transform) = posed(TRUNK);
        assert_eq!(
            RULES.push_out(inside, 9.8, BODY, collider.posed(&transform)),
            inside
        );
        // A branch 1 m up stops a standing body; a crawling one slips under.
        let (collider, transform) = posed(BRANCH);
        assert_ne!(
            RULES.push_out(inside, 0.0, BODY, collider.posed(&transform)),
            inside
        );
        let crawling = Upright {
            height: 0.5,
            ..BODY
        };
        assert_eq!(
            RULES.push_out(inside, 0.0, crawling, collider.posed(&transform)),
            inside
        );
    }

    #[test]
    fn posing_scales_the_radius_by_x_and_the_band_by_y_and_moves_the_axis() {
        const OFF_AXIS: &[Pillar] = &[Pillar {
            x: 1.0,
            z: 0.0,
            radius: 0.5,
            bottom: -1.0,
            top: 2.0,
        }];
        let only = |transform: Transform| {
            Pillars(OFF_AXIS)
                .posed(&GlobalTransform::from(transform))
                .next()
                .unwrap()
        };
        let close = |value: f32, expected: f32| {
            assert!((value - expected).abs() < 1e-5, "{value} != {expected}");
        };
        let upright = Transform::from_xyz(10.0, 5.0, 0.0)
            .with_rotation(Quat::from_rotation_y(FRAC_PI_2))
            .with_scale(vec3(2.0, 3.0, 2.0));
        let pillar = only(upright);
        close(pillar.x, 10.0);
        close(pillar.z, -2.0);
        close(pillar.radius, 1.0);
        close(pillar.bottom, 2.0);
        close(pillar.top, 11.0);

        // Tilted about X, the axis swings up and the band follows its centre, as long as before.
        let tilt = 0.5_f32;
        let pillar = only(upright.with_rotation(Quat::from_rotation_x(tilt) * upright.rotation));
        let center_y = 5.0 + 2.0 * tilt.sin();
        close(pillar.z, -2.0 * tilt.cos());
        close(pillar.bottom, center_y - 3.0);
        close(pillar.top, center_y + 6.0);
    }

    #[test]
    fn posed_pillars_keep_collider_then_pillar_order() {
        const A: &[Pillar] = &[Pillar::centered(0.1, 1.0), Pillar::centered(0.2, 1.0)];
        const B: &[Pillar] = &[Pillar::centered(0.3, 1.0), Pillar::centered(0.4, 1.0)];
        let (a, b) = (Pillars(A), Pillars(B));
        let pose = GlobalTransform::IDENTITY;
        let radii: Vec<f32> = posed_pillars([(&a, &pose), (&b, &pose)])
            .map(|pillar| pillar.radius)
            .collect();
        assert_eq!(radii, [0.1, 0.2, 0.3, 0.4]);
    }

    /// The push a game written on `Vec2` computes, operation for operation.
    fn glam_push(point: Vec2, center: Vec2, reach: f32) -> Vec2 {
        let offset = point - center;
        let distance = offset.length();
        if distance >= reach {
            point
        } else if distance > f32::EPSILON {
            center + offset / distance * reach
        } else {
            center + Vec2::X * reach
        }
    }

    fn pillar_at(center: Vec2, radius: f32, top: f32) -> Pillar {
        Pillar {
            x: center.x,
            z: center.y,
            radius,
            bottom: 0.0,
            top,
        }
    }

    #[test]
    fn the_vec2_surface_matches_glams_maths_bit_for_bit() {
        // (point, center, pillar radius): outside, inside, on the edge, tiny offsets (1e-7 is
        // under `f32::EPSILON`), on the axis, a negative centre, large coordinates.
        let mut cases = vec![
            (vec2(5.0, 5.0), vec2(1.0, 1.0), 0.5),
            (vec2(1.2, 1.1), vec2(1.0, 1.0), 0.5),
            (vec2(0.5 + BODY.radius, 0.0), Vec2::ZERO, 0.5),
            (vec2(2.001, 3.001), vec2(2.0, 3.0), 0.5),
            (vec2(1e-3, 0.0), Vec2::ZERO, 0.5),
            (vec2(1e-7, 0.0), Vec2::ZERO, 0.5),
            (vec2(2.0, 3.0), vec2(2.0, 3.0), 0.5),
            (vec2(-7.0, -4.4), vec2(-7.3, -4.1), 0.45),
            (vec2(10_000.3, -10_000.7), vec2(10_000.0, -10_000.0), 1.1),
        ];
        // A spiral through a pillar, for the roundings that a few picked points miss.
        let center = vec2(-3.7, 12.9);
        cases.extend((0..1000).map(|i| {
            let i = i as f32;
            (
                center + Vec2::from_angle(i * 0.7) * (i * 0.0017),
                center,
                0.9,
            )
        }));
        for (point, center, radius) in cases {
            let pillar = pillar_at(center, radius, 1.0);
            let pushed = RULES.push_out(point, 0.0, BODY, [pillar]);
            let expected = glam_push(point, center, radius + BODY.radius);
            assert_eq!(
                pushed.to_array().map(f32::to_bits),
                expected.to_array().map(f32::to_bits),
                "{point} from {center}: {pushed} != {expected}"
            );
        }

        // One ulp either side of the reach, along and across the axes.
        let center = vec2(-7.3, -4.1);
        let radius = 0.5;
        let reach: f32 = radius + BODY.radius;
        let edges = [reach.to_bits() - 1, reach.to_bits(), reach.to_bits() + 1];
        // The last lies right at the widest angle a climbed pillar may be ahead at.
        let widest = 0.7_f32.acos();
        let turns = [0.0, widest - 1e-3, widest, widest + 1e-3, FRAC_PI_2];
        for distance in edges.map(f32::from_bits) {
            for direction in [Vec2::X, Vec2::Y, vec2(0.6, 0.8), vec2(-0.8, -0.6)] {
                let point = center - direction * distance;
                let low = pillar_at(center, radius, 0.3);
                assert_eq!(
                    RULES
                        .support_height(point, 0.0, BODY.radius, [low])
                        .is_some(),
                    point.distance_squared(center) < reach * reach,
                    "support at {point}"
                );
                let tall = pillar_at(center, radius, 1.0);
                let offset = center - point;
                for turn in turns {
                    let toward = Vec2::from_angle(turn).rotate(direction);
                    assert_eq!(
                        RULES.climb_top(point, 0.0, BODY, toward, [tall]).is_some(),
                        offset.dot(toward) > 0.7 * offset.length()
                            && offset.length_squared() < reach * reach,
                        "climb at {point} toward {toward}"
                    );
                }
            }
        }
    }

    #[test]
    fn support_returns_the_tag_and_ceiling_and_obstruction_take_feet_in_3d() {
        let (post, pose) = (Pillars(TRUNK), GlobalTransform::from_xyz(4.0, 0.0, -6.0));
        let pillar = post.posed(&pose).next().unwrap();
        assert_eq!(pillar.xz(), vec2(4.0, -6.0));
        let tagged = [(pillar, "post")];
        assert_eq!(
            RULES.support(pillar.xz(), 1.0, 0.3, tagged),
            Some((1.0, "post"))
        );
        // The post stands at (x, z): a query that mistook y for z would miss it.
        let feet = vec3(4.0, 0.0, -6.0);
        assert!(!RULES.fits(feet, BODY, [pillar]));
        assert_eq!(RULES.obstruction(feet, BODY, [pillar]), Some(pillar));
        assert_eq!(RULES.ceiling(feet.with_y(-3.0), BODY, [pillar]), Some(-1.8));
    }
}
