//! The std maths of the trip search and the waypoint order against the glam expressions
//! it was written from, bit for bit: a sample off by one ulp can flip a cell, and so a
//! path.

use std::f32::consts::SQRT_2;

use bevy::prelude::*;

use crate::flat::{distance, larger, length, lerp, normalize_or_zero, smaller};
use crate::trip::heuristic;
use crate::waypoints::path_length;
use crate::{RouteRules, TripRules, leg_points};

struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0
    }

    fn point(&mut self, scale: f32) -> [f32; 2] {
        [(); 2].map(|()| (self.next() as f32 / u32::MAX as f32 - 0.5) * scale)
    }

    fn cell(&mut self) -> [i32; 2] {
        [(); 2].map(|()| (self.next() >> 16) as i32 % 20_000 - 10_000)
    }
}

/// 10,000 pairs of points over five scales.
fn random_pairs() -> Vec<([f32; 2], [f32; 2])> {
    const SCALES: [f32; 5] = [1e-6, 1e-2, 1.0, 1e2, 1e4];
    let mut lcg = Lcg(1);
    (0..10_000)
        .map(|i| {
            let scale = SCALES[i % SCALES.len()];
            (lcg.point(scale), lcg.point(scale))
        })
        .collect()
}

/// Every pair of points made of the values that round or divide badly.
fn edge_pairs() -> Vec<([f32; 2], [f32; 2])> {
    const VALUES: [f32; 5] = [0.0, -0.0, 1e-20, f32::MIN_POSITIVE, 1e10];
    let points: Vec<[f32; 2]> = VALUES
        .iter()
        .flat_map(|&x| VALUES.iter().map(move |&z| [x, z]))
        .collect();
    points
        .iter()
        .flat_map(|&a| points.iter().map(move |&b| (a, b)))
        .collect()
}

fn bits(point: [f32; 2]) -> [u32; 2] {
    point.map(f32::to_bits)
}

fn assert_flat_matches(a: [f32; 2], b: [f32; 2]) {
    let (va, vb) = (Vec2::from(a), Vec2::from(b));
    assert_eq!(distance(a, b).to_bits(), va.distance(vb).to_bits());
    assert_eq!(length(a).to_bits(), va.length().to_bits());
    let unit = va.normalize_or_zero();
    assert_eq!(bits(normalize_or_zero(a)), bits(unit.to_array()));
    for steps in 1..=7 {
        for i in 0..=steps {
            let s = i as f32 / steps as f32;
            assert_eq!(bits(lerp(a, b, s)), bits(va.lerp(vb, s).to_array()));
        }
    }
    let low = [0, 1].map(|axis| smaller(a[axis], b[axis]));
    let high = [0, 1].map(|axis| larger(a[axis], b[axis]));
    assert_eq!(bits(low), bits(va.min(vb).to_array()));
    assert_eq!(bits(high), bits(va.max(vb).to_array()));
}

fn assert_trip_box_matches(rules: TripRules, from: [f32; 2], to: [f32; 2], margin: f32) {
    let (va, vb) = (Vec2::from(from), Vec2::from(to));
    let low = va.min(vb) - margin;
    let high = va.max(vb) + margin;
    let area = (high - low).x * (high - low).y;
    let cell = rules.cell.max((area / rules.max_cells as f32).sqrt());
    let size = ((high - low) / cell).ceil().as_uvec2().max(UVec2::ONE);

    let grid = rules.grid(from, to, margin);
    assert_eq!(bits(grid.low()), bits(low.to_array()));
    assert_eq!(bits(grid.high()), bits(high.to_array()));
    assert_eq!(grid.cell_size().to_bits(), cell.to_bits());
    assert_eq!(grid.size(), size.to_array());

    for at in [from, to] {
        let found = ((Vec2::from(at) - low) / cell).floor().as_ivec2();
        assert_eq!(grid.cell_at(at), found.to_array());
        let center = low + (found.as_vec2() + 0.5) * cell;
        assert_eq!(bits(grid.center(found.to_array())), bits(center.to_array()));
    }
}

#[test]
fn flat_maths_and_the_trip_box_match_glam_bit_for_bit() {
    for (a, b) in random_pairs().into_iter().chain(edge_pairs()) {
        assert_flat_matches(a, b);
    }

    // Fine cells, and a cap low enough that every long trip coarsens.
    let rules = [260_000, 100].map(|max_cells| TripRules {
        cell: 0.5,
        margin: 28.0,
        wide_margin: 84.0,
        max_cells,
    });
    for (i, (from, to)) in random_pairs().into_iter().enumerate() {
        let rules = rules[i % 2];
        for margin in [rules.margin, rules.wide_margin] {
            assert_trip_box_matches(rules, from, to, margin);
        }
    }

    let mut lcg = Lcg(2);
    for _ in 0..10_000 {
        let (goal, cell) = (lcg.cell(), lcg.cell());
        let d = (IVec2::from(goal) - IVec2::from(cell)).abs().as_vec2();
        let octile = d.max_element() + (SQRT_2 - 1.0) * d.min_element();
        assert_eq!(heuristic(goal, cell).to_bits(), octile.to_bits());
    }
}

#[test]
fn path_lengths_match_glam_bit_for_bit() {
    let mut lcg = Lcg(3);
    for i in 0..1_000 {
        let from = lcg.point(1e2);
        let path: Vec<[f32; 2]> = (0..=i % 8).map(|_| lcg.point(1e2)).collect();
        let along = path
            .iter()
            .fold((Vec2::from(from), 0.0), |(at, sum), &next| {
                let next = Vec2::from(next);
                (next, sum + at.distance(next))
            })
            .1;
        assert_eq!(path_length(from, &path).to_bits(), f32::to_bits(along));
    }
}

/// The leg's points as the game wrote them with `Vec2`: the sampler `leg_points` was moved from.
fn glam_leg_points(from: Vec2, to: Vec2) -> impl Iterator<Item = Vec2> {
    const STEP: f32 = 2.0;
    const MAX_STEPS: usize = 64;
    let steps = ((from.distance(to) / STEP).ceil() as usize).clamp(1, MAX_STEPS);
    (0..=steps).map(move |i| {
        if i == steps {
            to
        } else {
            from.lerp(to, i as f32 / steps as f32)
        }
    })
}

#[test]
fn route_legs_match_glam_bit_for_bit() {
    for (a, b) in random_pairs().into_iter().chain(edge_pairs()) {
        let ours = leg_points(a, b, RouteRules::default()).map(bits);
        let glam = glam_leg_points(Vec2::from(a), Vec2::from(b)).map(|at| bits(at.to_array()));
        assert!(ours.eq(glam), "{a:?} to {b:?}");
    }
}
