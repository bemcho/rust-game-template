use super::*;
use crate::sweep::tests::{LIMITS, level, quad, strip, wall};

const RULES: CrawlRules = CrawlRules {
    post: BodySize {
        radius_m: 0.3,
        height_m: 0.72,
    },
    ahead_m: 0.9,
    behind_m: 0.66,
    limits: LIMITS,
};

#[test]
fn prone_needs_room_to_turn_its_head_beside_a_wall() {
    let ground = wall();
    let fits = |forward| Prone::<13>::fit(&ground, Vec3::ZERO, forward, RULES).is_some();
    // Wall at x = 1.0. The hands reach 1.2 forward and the heels 0.96 back.
    assert!(fits(Vec2::Y));
    assert!(fits(Vec2::NEG_X));
    assert!(
        !fits(Vec2::X),
        "a clear middle cannot let the hands through a wall"
    );
}

#[test]
fn an_end_stops_the_whole_body_in_either_direction() {
    let ground = wall();
    for (forward, stop) in [(Vec2::X, -0.20), (Vec2::NEG_X, 0.04)] {
        let start = Vec3::NEG_X;
        let mut prone = Prone::<13>::fit(&ground, start, forward, RULES).unwrap();
        let mut blocked = false;
        for _ in 0..100 {
            let result = prone.crawl(&ground, Vec2::X * 0.02);
            blocked |= result.blocked;
            assert_eq!(prone.middle(), result.feet);
            assert!(prone.posts().iter().all(|p| p.x < 0.7 && p.z.abs() < 0.001));
        }
        assert!(blocked);
        assert!((prone.middle().x - stop).abs() < 0.01, "{prone:?}");
    }
}

#[test]
fn a_low_opening_has_to_fit_more_than_the_middle() {
    for (roof, fits) in [(0.8, true), (0.7, false)] {
        let ground = SolidMesh::new(&[level(), strip(0.6, roof, 4., roof)].concat()).unwrap();
        assert_eq!(
            Prone::<13>::fit(&ground, Vec3::ZERO, Vec2::X, RULES).is_some(),
            fits
        );
    }
}

#[test]
fn a_longer_body_needs_enough_samples_to_keep_the_same_clearance() {
    let ground = SolidMesh::new(&level()).unwrap();
    let long = CrawlRules {
        ahead_m: 1.2,
        ..RULES
    };
    assert!(!long.is_valid_for(13));
    assert!(long.is_valid_for(17));
    assert!(Prone::<13>::fit(&ground, Vec3::ZERO, Vec2::X, long).is_none());
    let prone = Prone::<17>::fit(&ground, Vec3::ZERO, Vec2::X, long).unwrap();
    let [head, heels] = prone.ends();
    assert!((head.x - 1.2).abs() < 1e-5);
    assert!((heels.x + 0.66).abs() < 1e-5);
}

#[test]
fn no_support_at_the_head_keeps_the_body_off_a_drop() {
    let ground = SolidMesh::new(&strip(-4., 0., 0.5, 0.)).unwrap();
    assert!(Prone::<13>::fit(&ground, Vec3::ZERO, Vec2::X, RULES).is_none());
    let mut body = Prone::<13>::fit(&ground, Vec3::NEG_X, Vec2::X, RULES).unwrap();
    for _ in 0..100 {
        body.crawl(&ground, Vec2::X * 0.02);
    }
    assert!(body.middle().x > -0.6);
    assert!(body.ends()[0].x < 0.55);
}

#[test]
fn slopes_are_signed_and_do_not_change_with_world_scale() {
    for scale in [1.0, 3.0] {
        let hill = strip(-4. * scale, -scale, 4. * scale, scale);
        let ground = SolidMesh::new(&hill).unwrap();
        for sign in [1., -1.] {
            let prone =
                Prone::<13>::fit(&ground, Vec3::ZERO, Vec2::X * sign, RULES.scaled(scale)).unwrap();
            let (pitch, _) = prone.pitch_and_lift();
            assert!((pitch - sign * 0.25_f32.atan()).abs() < 0.02);
        }
    }
}

#[test]
fn a_hollow_is_bridged_a_ridge_carries_and_pitch_has_a_limit() {
    let slope = |head_y, middle_y| {
        let body = Prone {
            posts: [
                Vec3::Y * middle_y,
                Vec3::new(0.0, head_y, -0.9),
                Vec3::new(0.0, 0.0, 0.66),
            ],
            post: RULES.post,
            limits: LIMITS,
        };
        body.pitch_and_lift()
    };
    assert_eq!(slope(0.0, -0.2), (0.0, 0.2));
    assert_eq!(slope(0.0, 0.2), (0.0, 0.0));
    assert_eq!(slope(5.0, 0.0).0, std::f32::consts::FRAC_PI_4);
    assert_eq!(slope(-5.0, 0.0).0, -std::f32::consts::FRAC_PI_4);
}

#[test]
fn slides_along_oblique_walls_far_from_the_origin() {
    let origin = Vec3::new(327., 65., -252.);
    let scale = 3.0;
    for angle in [0.4, 1.9] {
        let along = Vec2::from_angle(angle);
        let across = along.perp();
        let point = |distance: f32, height: f32| {
            let p = along * distance + across * 0.31;
            origin + Vec3::new(p.x, height, p.y) * scale
        };
        let side = quad(point(-4., 0.), point(4., 0.), point(4., 3.), point(-4., 3.));
        let floor = level().map(|face| face.map(|p| origin + p * scale));
        let ground = SolidMesh::new(&[floor, side].concat()).unwrap();
        for hz in [20, 60, 144] {
            let mut body = Prone::<13>::fit(&ground, origin, along, RULES.scaled(scale)).unwrap();
            let way = (along + across) * (0.5 * scale / hz as f32);
            for _ in 0..2 * hz {
                body.crawl(&ground, way);
            }
            let travel = (body.middle() - origin).xz() / scale;
            assert!(travel.dot(along) > 0.94, "{angle}, {hz} Hz, {travel}");
            for p in body.posts() {
                assert!((*p - origin).xz().dot(across) <= 0.01 * scale);
            }
        }
    }
}

#[test]
fn the_spacing_limit_survives_conversion_to_world_units() {
    // Seven intervals of half a radius put the front exactly 0.4515 m from the middle.
    let rules = CrawlRules {
        post: BodySize {
            radius_m: 0.129,
            height_m: 0.4,
        },
        ahead_m: 0.4515,
        behind_m: 0.35,
        limits: LIMITS,
    };
    let floor = SolidMesh::new(&level()).unwrap();
    for scale in [1.0, 3.0] {
        assert!(Prone::<15>::fit(&floor, Vec3::ZERO, Vec2::X, rules.scaled(scale)).is_some());
    }
}

#[test]
fn a_floor_within_stepping_distance_does_not_support_a_floating_middle() {
    let floor = SolidMesh::new(&level()).unwrap();
    assert!(Prone::<13>::fit(&floor, Vec3::Y * 0.3, Vec2::X, RULES).is_none());
}

#[test]
fn the_body_can_slide_past_a_wall_end_and_turn_afterwards() {
    let tip = quad(
        Vec3::new(0.45, 0., 0.4),
        Vec3::new(0.45, 0., 0.5),
        Vec3::new(0.45, 2., 0.5),
        Vec3::new(0.45, 2., 0.4),
    );
    let ground = SolidMesh::new(&[level(), tip].concat()).unwrap();
    let mut body = Prone::<13>::fit(&ground, Vec3::ZERO, Vec2::Y, RULES).unwrap();
    for _ in 0..240 {
        let start = body.middle();
        let step = body.crawl(&ground, Vec2::splat(0.008));
        assert!(step.feet.z > start.z, "stuck beside the wall at {start}");
        for &post in body.posts() {
            assert!(ground.is_clear(post, RULES.post));
        }
    }
    assert!(body.middle().z > 1.6);
    assert!(Prone::<13>::fit(&ground, body.middle(), Vec2::X, RULES).is_some());
}

#[test]
fn invalid_inputs_never_move_the_body() {
    let ground = SolidMesh::new(&level()).unwrap();
    let fit = |rules| Prone::<13>::fit(&ground, Vec3::ZERO, Vec2::X, rules);
    assert!(Prone::<12>::fit(&ground, Vec3::ZERO, Vec2::X, RULES).is_none());
    assert!(Prone::<1>::fit(&ground, Vec3::ZERO, Vec2::X, RULES).is_none());
    assert!(Prone::<13>::fit(&ground, Vec3::ZERO, Vec2::ZERO, RULES).is_none());
    assert!(Prone::<13>::fit(&ground, Vec3::NAN, Vec2::X, RULES).is_none());
    assert!(
        fit(CrawlRules {
            behind_m: f32::NAN,
            ..RULES
        })
        .is_none()
    );
    assert!(
        fit(CrawlRules {
            ahead_m: -0.1,
            ..RULES
        })
        .is_none()
    );
    assert!(
        fit(CrawlRules {
            post: BodySize {
                height_m: 0.5,
                ..RULES.post
            },
            ..RULES
        })
        .is_none()
    );
    let mut prone = fit(RULES).unwrap();
    let before = prone;
    assert!(prone.crawl(&ground, Vec2::NAN).blocked);
    assert_eq!(prone, before);
}
