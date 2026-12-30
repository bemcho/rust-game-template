use super::*;
use crate::sweep::{
    CrawlRules, Prone,
    tests::{BODY, LIMITS, level, strip},
};

const SIDE: f32 = 8.;
const BORDER: f32 = 1.;

fn flat() -> SolidMesh {
    SolidMesh::new(&level()).unwrap()
}

#[test]
fn a_border_only_tile_protects_a_body_whose_centre_never_enters_the_wall_tile() {
    let a = Vec3::new(0.24, 0., -0.5);
    let b = Vec3::new(0.24, 0., -0.05);
    let wall = SolidMesh::new(&crate::sweep::tests::quad(
        a,
        b,
        b + Vec3::Y * 3.,
        a + Vec3::Y * 3.,
    ))
    .unwrap();
    // The wall belongs to x >= 0, z < 0. Its triangles must also live in
    // the three neighboring tiles that have no geometry of their own.
    let tiles = TiledMesh::new(SIDE, BORDER, |_| TileStatus::Ready(&wall));
    let small = BodySize {
        radius_m: 0.1,
        height_m: 0.6,
    };
    let from = Vec3::new(0.24, 1., 0.35);
    let v = Vec3::NEG_Z * 3.4;
    let reference = wall.step_in_air(from, v, 0., 0.1, small, LIMITS).unwrap();
    assert!(
        reference.met_wall && reference.feet.z > 0.049,
        "{reference:?}"
    );
    assert_eq!(
        tiles.step_in_air(from, v, 0., 0.1, small, LIMITS),
        Some(reference)
    );
}

#[test]
fn a_short_visit_to_a_missing_tile_must_not_round_onto_the_far_side() {
    // The true midpoint in this cell rounds to the exact grid corner in f32.
    let edge = 1024_f32;
    let a = edge - 0.125;
    let from = Vec3::new(a, 1., a.next_down());
    let to = Vec3::new(edge + 0.125, 1., edge + 0.125);
    let tiles = TiledMesh::new(SIDE, BORDER, |p| {
        if p.x >= edge && p.z < edge {
            TileStatus::Loading
        } else {
            TileStatus::Outside
        }
    });
    let flight = tiles
        .step_in_air(from, (to - from) * 60., 0., 1. / 60., BODY, LIMITS)
        .unwrap();
    assert!(flight.met_wall && flight.feet == from, "{flight:?}");
}

#[test]
fn the_unvisited_side_of_a_corner_does_not_close_the_route() {
    let mesh = flat();
    let tiles = TiledMesh::new(SIDE, BORDER, |p| {
        if p.x < 0. && p.z >= 0. {
            TileStatus::Failed
        } else {
            TileStatus::Ready(&mesh)
        }
    });
    let from = Vec3::new(-0.05, 0., -0.3);
    let step = tiles.step(from, Vec2::splat(0.4), BODY, LIMITS);
    assert!(
        !step.blocked && step.feet.x > 0.3 && step.feet.z > 0.09,
        "{step:?}"
    );
}

#[test]
fn zero_time_and_stationary_ground_queries_preserve_single_mesh_semantics() {
    let mesh = SolidMesh::new(&strip(-5., 0., -1.1, 0.)).unwrap();
    let tiles = divided(&mesh, TileStatus::Outside);
    let from = Vec3::new(-1.8, 0.12, 0.);
    let landed = tiles.step(from, Vec2::ZERO, BODY, LIMITS);
    assert_eq!(landed, mesh.step(from, Vec2::ZERO, BODY, LIMITS));
    assert!(landed.feet.y.abs() < 0.001 && !landed.blocked);
    for p in [from, -from] {
        let v = Vec3::new(3., -4., 0.);
        assert_eq!(
            tiles.step_in_air(p, v, 10., 0., BODY, LIMITS),
            mesh.step_in_air(p, v, 10., 0., BODY, LIMITS)
        );
    }
}

fn divided<'a>(
    west: &'a SolidMesh,
    east: TileStatus<'a>,
) -> TiledMesh<impl Fn(Vec3) -> TileStatus<'a>> {
    TiledMesh::new(SIDE, BORDER, move |p| {
        if p.x < 0. {
            TileStatus::Ready(west)
        } else {
            east
        }
    })
}

#[test]
fn the_overlap_does_not_authorise_a_step_onto_unavailable_floor() {
    let mesh = flat();
    let start = Vec3::NEG_X * 0.8;
    for absent in [TileStatus::Loading, TileStatus::Failed] {
        let tiles = divided(&mesh, absent);
        // 1.5 units split into three pieces. Only the first is safe.
        let step = tiles.step(start, Vec2::X * 1.5, BODY, LIMITS);
        assert!(
            step.blocked && (step.feet.x + 0.3).abs() < 0.001,
            "{step:?}"
        );
        assert_eq!(step.ground_normal, Vec3::Y);
        assert!(tiles.is_clear(step.feet, BODY));
        assert!(!tiles.is_clear(Vec3::ZERO, BODY));
        assert_eq!(tiles.floor(Vec3::ZERO, 1., 1.), None);
        let back = tiles.step(step.feet, -Vec2::X, BODY, LIMITS);
        assert!(!back.blocked && back.feet.x < -1.);
    }
    let loaded = divided(&mesh, TileStatus::Ready(&mesh));
    assert!(!loaded.step(start, Vec2::X * 1.5, BODY, LIMITS).blocked);
}

#[test]
fn a_long_step_hits_a_wall_beyond_the_first_tiles_overlap() {
    let west = SolidMesh::new(&strip(-5., 0., BORDER, 0.)).unwrap();
    let east =
        SolidMesh::new(&[strip(-BORDER, 0., 5., 0.), strip(2., 0., 2., 3.)].concat()).unwrap();
    let whole = SolidMesh::new(&[level(), strip(2., 0., 2., 3.)].concat()).unwrap();
    let tiles = divided(&west, TileStatus::Ready(&east));
    let from = Vec3::NEG_X * 1.6;
    let along = Vec2::X * 5.;
    let step = tiles.step(from, along, BODY, LIMITS);
    let reference = whole.step(from, along, BODY, LIMITS);
    assert!(step.blocked && reference.blocked);
    assert!(
        step.feet.distance(reference.feet) < 0.002,
        "{step:?} {reference:?}"
    );
    assert!(tiles.is_clear(step.feet, BODY));
}

#[test]
fn slope_and_normal_agree_in_both_directions_at_two_scales() {
    for scale in [1., 3.] {
        let slope = |lo: f32, hi: f32| {
            SolidMesh::new(&strip(
                lo * scale,
                0.25 * lo * scale,
                hi * scale,
                0.25 * hi * scale,
            ))
            .unwrap()
        };
        let (west, east, whole) = (slope(-5., 1.), slope(-1., 5.), slope(-5., 5.));
        let tiles = TiledMesh::new(SIDE * scale, BORDER * scale, |p| {
            TileStatus::Ready(if p.x < 0. { &west } else { &east })
        });
        for sign in [1., -1.] {
            let from = Vec3::new(-1., -0.25, 0.) * (sign * scale);
            let way = Vec2::X * (2. * sign * scale);
            let (body, limits) = (BODY.scaled(scale), LIMITS.scaled(scale));
            let step = tiles.step(from, way, body, limits);
            let reference = whole.step(from, way, body, limits);
            assert!(
                !step.blocked && step.feet.distance(reference.feet) < 0.002 * scale,
                "{step:?} {reference:?}"
            );
            assert!(step.ground_normal.distance(reference.ground_normal) < 0.001);
        }
    }
}

#[test]
fn a_jump_keeps_its_landing_time_and_wall_and_roof_contacts() {
    let ceiling = strip(-3., 2.2, 0., 2.2);
    let wall = strip(1.5, 0., 1.5, 3.);
    let west = SolidMesh::new(&[strip(-5., 0., BORDER, 0.), ceiling].concat()).unwrap();
    let east = SolidMesh::new(&[strip(-BORDER, 0., 5., 0.), ceiling, wall].concat()).unwrap();
    let whole = SolidMesh::new(&[level(), ceiling, wall].concat()).unwrap();
    let tiles = divided(&west, TileStatus::Ready(&east));
    let same_clock = divided(&whole, TileStatus::Ready(&whole));
    for rate in [1, 4, 20, 60, 144] {
        let dt = 1. / rate as f32;
        let mut a = (Vec3::new(-1.5, 0., 0.), Vec3::new(9., 6., 0.));
        let mut b = a;
        let (mut roof, mut wall, mut landed) = (false, false, false);
        for _ in 0..rate {
            let tiled = tiles.step_in_air(a.0, a.1, 10., dt, BODY, LIMITS).unwrap();
            let uncut = same_clock
                .step_in_air(a.0, a.1, 10., dt, BODY, LIMITS)
                .unwrap();
            let single = whole.step_in_air(b.0, b.1, 10., dt, BODY, LIMITS).unwrap();
            // Same intervals, different triangles in each tree.
            assert!(
                tiled.feet.distance(uncut.feet) < 0.002,
                "{tiled:?} {uncut:?}"
            );
            assert!((tiled.seconds_left - uncut.seconds_left).abs() < 0.001);
            assert_eq!(tiled.met_roof, single.met_roof);
            assert_eq!(tiled.met_wall, single.met_wall);
            // A roof cancels ascent in the solver interval that hits it.
            // Reslicing the frame can shift the start of descent by one
            // such interval. This only affects height and landing time.
            let tick = 1. / 60.;
            let descending = tiled.velocity.y.min(single.velocity.y).min(0.).abs();
            assert!(
                tiled.feet.xz().distance(single.feet.xz()) < 0.002
                    && (tiled.feet.y - single.feet.y).abs() < 0.002 + descending * tick
                    && (tiled.velocity.y - single.velocity.y).abs() < 0.001 + 10. * tick,
                "{rate} Hz {tiled:?} {single:?}"
            );
            roof |= tiled.met_roof;
            wall |= tiled.met_wall;
            if matches!(tiled.support, Support::Floor { .. }) {
                assert!(matches!(single.support, Support::Floor { .. }));
                assert!(
                    (tiled.seconds_left - single.seconds_left).abs() < tick,
                    "{tiled:?} {single:?}"
                );
                landed = true;
                break;
            }
            a = (tiled.feet, tiled.velocity);
            b = (single.feet, single.velocity);
        }
        assert!(
            landed && roof && wall,
            "{rate} Hz landed {landed}, roof {roof}, wall {wall}"
        );
    }
}

#[test]
fn a_fast_fall_across_several_tiles_returns_the_unspent_frame() {
    let tiles: Vec<_> = (-3..=3)
        .map(|column| {
            let left = column as f32 * 2.;
            SolidMesh::new(&strip(left - BORDER, 0., left + 2. + BORDER, 0.)).unwrap()
        })
        .collect();
    let grid = TiledMesh::new(2., BORDER, |p| {
        let i = (p.x / 2.).floor() as i32;
        TileStatus::Ready(&tiles[(i + 3) as usize])
    });
    let whole = SolidMesh::new(&strip(-7., 0., 9., 0.)).unwrap();
    let from = Vec3::new(-4.5, 1.25, 0.);
    let v = Vec3::X * 17.;
    let tiled = grid.step_in_air(from, v, 10., 0.75, BODY, LIMITS).unwrap();
    let single = whole.step_in_air(from, v, 10., 0.75, BODY, LIMITS).unwrap();
    assert!(matches!(tiled.support, Support::Floor { .. }));
    assert!(
        tiled.feet.distance(single.feet) < 0.002,
        "{tiled:?} {single:?}"
    );
    assert!(tiled.velocity.distance(single.velocity) < 0.001);
    assert!((tiled.seconds_left - 0.25).abs() < 0.001);
    assert!((tiled.seconds_left - single.seconds_left).abs() < 0.001);
}

#[test]
fn loading_and_failed_tiles_stop_sideways_motion_but_let_a_jump_land() {
    let mesh = flat();
    for missing in [TileStatus::Loading, TileStatus::Failed] {
        let tiles = divided(&mesh, missing);
        assert_eq!(
            tiles.step_in_air(Vec3::ZERO, Vec3::NEG_X, 10., 0.1, BODY, LIMITS),
            None
        );
        let start = Vec3::new(-0.02, 0.8, 0.);
        let down = tiles
            .step_in_air(start, Vec3::new(5., -1., 0.), 10., 0.5, BODY, LIMITS)
            .unwrap();
        assert_eq!(down.feet.x, start.x);
        assert!(
            matches!(down.support, Support::Floor { .. }) && down.met_wall && !down.met_roof,
            "{down:?}"
        );
        assert!(down.seconds_left > 0.15 && down.seconds_left < 0.25);
    }
}

#[test]
fn known_empty_space_permits_a_fall_and_reentry_sweeps_the_arriving_mesh() {
    let bank = SolidMesh::new(&strip(-5., 0., -1.1, 0.)).unwrap();
    let tiles = divided(&bank, TileStatus::Outside);
    let from = Vec3::new(-1.25, 1., 0.);
    let fall = tiles
        .step_in_air(from, Vec3::X * 4., 10., 0.6, BODY, LIMITS)
        .unwrap();
    assert!(fall.feet.distance(Vec3::new(1.15, -0.8, 0.)) < 0.001 && !fall.met_wall);
    assert_eq!(fall.support, Support::Air);
    let shore = SolidMesh::new(&strip(-1.1, -3., -1.1, 3.)).unwrap();
    let tiles = divided(&shore, TileStatus::Outside);
    let back = tiles
        .step_in_air(Vec3::X * 0.05, Vec3::NEG_X * 5., 0., 0.3, BODY, LIMITS)
        .unwrap();
    assert!(
        back.met_wall && (back.feet.x + 0.8).abs() < 0.002,
        "{back:?}"
    );
}

#[test]
fn neither_steps_nor_flights_can_skip_a_missing_middle_cell_at_a_corner() {
    let mesh = flat();
    for x in [-1., 1.] {
        for z in [-1., 1.] {
            let from = Vec3::new(-0.05 * x, 0., -0.3 * z);
            let way = Vec3::new(0.4 * x, 0., 0.4 * z);
            let tiles = TiledMesh::new(SIDE, BORDER, |p| {
                if p.x * x > 0. && p.z * z < 0. {
                    TileStatus::Failed
                } else {
                    TileStatus::Ready(&mesh)
                }
            });
            let step = tiles.step(from, way.xz(), BODY, LIMITS);
            assert!(step.blocked && step.feet == from, "{step:?}");
            let flight = tiles
                .step_in_air(from + Vec3::Y, way * 10., 0., 0.1, BODY, LIMITS)
                .unwrap();
            assert!(
                flight.met_wall && flight.feet.xz() == from.xz(),
                "{flight:?}"
            );
            // Reverse the trip. Now z crosses first.
            let back = tiles.step(from + way, -way.xz(), BODY, LIMITS);
            assert!(back.blocked && back.feet == from + way, "{back:?}");
        }
    }
}

#[test]
fn a_camera_checks_all_supplied_meshes_and_takes_the_first_hit_once() {
    let wall = |x| SolidMesh::new(&strip(x, 0., x, 3.)).unwrap();
    let (near, far) = (wall(0.8), wall(3.));
    let (from, to) = (Vec3::new(-2., 1., 0.), Vec3::new(4., 1., 0.));
    let expected = near.ball_way(from, to, 0.2);
    assert!(expected > 0.4 && expected < 0.5);
    assert_eq!(
        SolidMesh::ball_way_among([&far, &near, &near], from, to, 0.2),
        expected
    );
    assert_eq!(SolidMesh::ball_way_among([], from, to, 0.2), 1.);
    assert_eq!(SolidMesh::ball_way_among([], from, Vec3::NAN, 0.2), 0.);
}

#[test]
fn a_prone_body_needs_its_front_tile() {
    let mesh = flat();
    let post = BodySize {
        height_m: 0.72,
        ..BODY
    };
    let rules = CrawlRules {
        post,
        ahead_m: 0.9,
        behind_m: 0.66,
        limits: LIMITS,
    };
    let fit = |east| Prone::<13>::fit(&divided(&mesh, east), Vec3::NEG_X * 0.5, Vec2::X, rules);
    assert!(fit(TileStatus::Loading).is_none());
    assert!(fit(TileStatus::Ready(&mesh)).is_some());
}

#[test]
fn the_documented_minimum_border_survives_rounding() {
    let mesh = flat();
    for radius in [0.3, 0.6, 0.9] {
        let body = BodySize {
            radius_m: radius,
            height_m: 2. * radius,
        };
        let border = radius + 0.2;
        let tiles = TiledMesh::new(SIDE, border, |_| TileStatus::Ready(&mesh));
        let step = tiles.step(Vec3::ZERO, Vec2::X * 0.05, body, LIMITS);
        assert!(
            !step.blocked && step.feet.x > 0.049,
            "radius {radius}, border {border}, {step:?}"
        );
        assert!(
            tiles
                .step_in_air(Vec3::Y, Vec3::X, 0., 0.05, body, LIMITS)
                .is_some()
        );
        // A genuine shortfall or a border swallowed by the radius must still fail.
        let small = TiledMesh::new(SIDE, border - 0.001, |_| TileStatus::Ready(&mesh));
        assert!(small.step(Vec3::ZERO, Vec2::X * 0.05, body, LIMITS).blocked);
    }
}

#[test]
fn invalid_grid_dimensions_do_not_reach_the_tile_lookup() {
    for bad in [0., -1., f32::NAN, f32::INFINITY] {
        for (side, border) in [(bad, BORDER), (SIDE, bad)] {
            let tiles = TiledMesh::new(side, border, |_| panic!("invalid grid reached the loader"));
            assert!(tiles.step(Vec3::ZERO, Vec2::X, BODY, LIMITS).blocked);
            assert!(
                tiles
                    .step_in_air(Vec3::ZERO, Vec3::X, 0., 0.1, BODY, LIMITS)
                    .is_none()
            );
            assert!(!tiles.is_clear(Vec3::ZERO, BODY));
            assert!(tiles.floor(Vec3::ZERO, 1., 1.).is_none());
        }
    }
}

#[test]
fn two_steep_faces_can_turn_a_vertical_fall_farther_than_one_border() {
    let steep = 46_f32.to_radians().tan();
    let slope = strip(-5., 5. * steep, 5., -5. * steep);
    for (scale, border, dt) in [(1., 1., 0.059), (3., 2., 0.033)] {
        let faces: Vec<_> = slope
            .into_iter()
            .chain(slope.map(|t| t.map(|p| p.zyx())))
            .map(|t| t.map(|p| p * scale))
            .collect();
        let mesh = SolidMesh::new(&faces).unwrap();
        let tiles = TiledMesh::new(SIDE * scale, border, |_| TileStatus::Ready(&mesh));
        let body = BODY.scaled(scale);
        let limits = LIMITS.scaled(scale);
        let from = Vec3::Y * (0.133 * scale);
        let v = Vec3::NEG_Y * (10. * scale);
        let reference = mesh.step_in_air(from, v, 0., dt, body, limits).unwrap();
        assert!(
            reference.feet.xz().length() > border - body.radius_m,
            "{scale} {reference:?}"
        );
        let result = tiles.step_in_air(from, v, 0., dt, body, limits);
        assert!(result.is_some(), "{scale} {reference:?}, got {result:?}");
        let flown = result.unwrap();
        assert!(flown.met_wall && flown.support == Support::Air);
        assert!(
            flown.feet.distance(reference.feet) < 0.01 * scale,
            "{flown:?} {reference:?}"
        );
    }
}

#[test]
fn a_wall_slide_must_check_the_tiles_on_the_bent_path() {
    let plane = 0.1 + BODY.radius_m * std::f32::consts::SQRT_2;
    let a = Vec3::new(plane - 4., 0., -4.);
    let b = Vec3::new(plane + 4., 0., 4.);
    let wall = crate::sweep::tests::quad(a, b, b + Vec3::Y * 4., a + Vec3::Y * 4.);
    let mesh = SolidMesh::new(&[level(), wall].concat()).unwrap();
    let from = Vec3::new(-0.25, 0., -0.05);
    let way = Vec2::X * 0.57;
    let direct = mesh.step(from, way, BODY, LIMITS);
    assert!(
        direct.blocked && direct.feet.x > 0.15 && direct.feet.z > 0.05,
        "{direct:?}"
    );
    // The body goes east first, then slides northeast. A line between the
    // endpoints would instead cross the north tile and miss the east tile.
    for missing_east in [true, false] {
        let tiles = TiledMesh::new(SIDE, BORDER, |p| {
            let east = p.x >= 0. && p.z < 0.;
            let north = p.x < 0. && p.z >= 0.;
            if (missing_east && east) || (!missing_east && north) {
                TileStatus::Loading
            } else {
                TileStatus::Ready(&mesh)
            }
        });
        let step = tiles.step(from, way, BODY, LIMITS);
        assert_eq!(step.feet.x < 0., missing_east, "{step:?}");
        let flight = tiles
            .step_in_air(
                from + Vec3::Y,
                Vec3::X * (way.x * 60.),
                0.,
                1. / 60.,
                BODY,
                LIMITS,
            )
            .unwrap();
        assert_eq!(flight.feet.x < 0., missing_east, "{flight:?}");
    }
}

// Two planes form a descending channel along x. The rounded foot starts
// 0.001 above the point where it touches both planes.
fn channel(angle: f32, x: f32) -> (SolidMesh, Vec3) {
    let slope = angle.to_radians().tan();
    let face = strip(-5., 5. * slope, 5., -5. * slope);
    let y = BODY.radius_m * (angle.to_radians().cos().recip() - 1.) + 0.001;
    let turn = |p: Vec3| {
        let c = std::f32::consts::FRAC_1_SQRT_2;
        Vec3::new((p.x + p.z) * c + x, p.y, (p.z - p.x) * c)
    };
    let faces: Vec<_> = face
        .into_iter()
        .chain(face.map(|t| t.map(|p| p.zyx())))
        .map(|t| t.map(turn))
        .collect();
    (SolidMesh::new(&faces).unwrap(), Vec3::new(x, y, 0.))
}

#[test]
fn checking_multiple_grid_lines_preserves_the_flight_on_loaded_terrain() {
    // The fall covers at most one tile width. The sideways push can cross two lines.
    for angle in [45.5, 46., 47., 50.] {
        for side in [0.125, 0.25, 0.375, 0.5] {
            for start in [-0.01, -0.05, -0.1, -0.2] {
                let (mesh, from) = channel(angle, side * start);
                let tiles = TiledMesh::new(side, BORDER, |_| TileStatus::Ready(&mesh));
                for factor in [0.91, 0.96, 0.99, 1.] {
                    let v = Vec3::NEG_Y * (60. * side * factor);
                    let dt = 1. / 60.;
                    let full = mesh.step_in_air(from, v, 0., dt, BODY, LIMITS).unwrap();
                    let tiled = tiles.step_in_air(from, v, 0., dt, BODY, LIMITS);
                    assert!(
                        tiled.is_some_and(|f| f.feet.distance(full.feet) < 0.01),
                        "{angle} degrees, side {side}, {from:?}, speed {v:?}: {full:?} versus {tiled:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn deflection_keeps_sideways_input_but_cannot_skip_a_missing_tile() {
    let side = 0.25;
    let dt = 1. / 60.;
    let (mesh, from) = channel(45.5, -0.0025);
    let step = |v| mesh.step_in_air(from, v, 0., dt, BODY, LIMITS).unwrap();
    let straight = step(Vec3::NEG_Y * 13.65);
    let grid = TiledMesh::new(side, BORDER, |_| TileStatus::Ready(&mesh));
    for vx in [-0.5, 0., 0.5] {
        for vz in [-0.7, 0.7] {
            let v = Vec3::new(vx, -13.65, vz);
            let full = step(v);
            assert!(full.feet.x > side && full.feet != straight.feet);
            assert_eq!(grid.step_in_air(from, v, 0., dt, BODY, LIMITS), Some(full));
            for column in [0., 1.] {
                for gap in [TileStatus::Loading, TileStatus::Failed] {
                    let partly_loaded = TiledMesh::new(side, BORDER, |p| {
                        if (p.x / side).floor() == column {
                            gap
                        } else {
                            TileStatus::Ready(&mesh)
                        }
                    });
                    let stopped = partly_loaded.step_in_air(from, v, 0., dt, BODY, LIMITS);
                    assert!(
                        stopped.is_none_or(|f| f.feet.x < column * side),
                        "{v:?}, missing {column}, {stopped:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn invalid_overlap_body_or_flight_is_rejected_even_in_empty_space() {
    let mesh = flat();
    for border in [0., 0.45, f32::NAN, f32::INFINITY] {
        let tiles = TiledMesh::new(SIDE, border, |_| TileStatus::Ready(&mesh));
        let step = tiles.step(Vec3::ZERO, Vec2::X, BODY, LIMITS);
        assert!(step.blocked && step.feet == Vec3::ZERO);
        assert_eq!(
            tiles.step_in_air(Vec3::ZERO, Vec3::Y, 1., 0.1, BODY, LIMITS),
            None
        );
    }
    let void = TiledMesh::new(SIDE, BORDER, |_| TileStatus::Outside);
    for t in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
        assert_eq!(
            void.step_in_air(Vec3::ZERO, Vec3::X, 1., t, BODY, LIMITS),
            None
        );
    }
    let short = BodySize {
        height_m: 0.2,
        ..BODY
    };
    assert_eq!(
        void.step_in_air(Vec3::ZERO, Vec3::X, 1., 0.1, short, LIMITS),
        None
    );
    let bad_slope = StepLimits {
        steepest_rad: 0.2,
        ..LIMITS
    };
    assert_eq!(
        void.step_in_air(Vec3::ZERO, Vec3::X, 1., 0.1, BODY, bad_slope),
        None
    );
}

#[test]
fn excessive_motion_cannot_exhaust_the_frame_or_restart_as_a_vertical_flight() {
    let mesh = flat();
    let tiles = divided(&mesh, TileStatus::Ready(&mesh));
    for distance in [f32::NAN, f32::INFINITY, f32::MAX, 1e8] {
        let step = tiles.step(Vec3::ZERO, Vec2::new(distance, 0.), BODY, LIMITS);
        assert!(step.blocked && step.feet == Vec3::ZERO);
        assert_eq!(
            tiles.step_in_air(Vec3::Y, Vec3::new(distance, 0., 0.), 10., 0.1, BODY, LIMITS),
            None
        );
    }
}
