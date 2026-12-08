//! The map's layers, painted on the CPU. A layer is square RGBA, `pixels` wide,
//! row-major from the top-left, and colours are written as given.

use crate::area::MapArea;
use crate::view::MapView;

/// Where a world point lies in a layer, in pixels from its top-left corner.
pub(crate) fn layer_point(
    area: &MapArea,
    view: &MapView,
    pixels: u32,
    world: [f32; 2],
) -> [f32; 2] {
    view.to_frame(area.to_share(world))
        .map(|share| share * pixels as f32)
}

/// Makes a layer transparent again.
pub(crate) fn clear(data: &mut [u8]) {
    data.fill(0);
}

/// The whole map as a new layer, `colour` sampled at the world point of each
/// pixel's centre.
pub(crate) fn paint_background(
    pixels: u32,
    area: &MapArea,
    colour: &(dyn Fn([f32; 2]) -> [u8; 4] + Sync),
) -> Vec<u8> {
    let centre = |i: u32| (i as f32 + 0.5) / pixels as f32;
    (0..pixels)
        .flat_map(|y| (0..pixels).map(move |x| [x, y]))
        .flat_map(|at| colour(area.to_world(at.map(centre))))
        .collect()
}

/// Draws each dot as a square `dot` pixels wide around its world point, later
/// ones on top. Points off the map or not finite are skipped. Returns how many
/// dots touched the layer.
pub(crate) fn paint_dots(
    data: &mut [u8],
    pixels: u32,
    area: &MapArea,
    view: &MapView,
    dot: u32,
    dots: impl IntoIterator<Item = ([f32; 2], [u8; 4])>,
) -> usize {
    let mut drawn = 0;
    for (world, colour) in dots {
        if !area.contains(world) {
            continue;
        }
        // The layer's max edge belongs to its last pixel. Only the edge itself:
        // a point past it, off a zoomed view, stays off the layer.
        let at = layer_point(area, view, pixels, world).map(|v| {
            if v == pixels as f32 {
                i64::from(pixels) - 1
            } else {
                v.floor() as i64
            }
        });
        if fill_square(data, pixels, at, dot, colour) {
            drawn += 1;
        }
    }
    drawn
}

/// Draws the closed outline through four world corners, its lines one pixel
/// wide for every 512 pixels of the layer (at least one). A corner that is not
/// finite leaves the layer as it was.
pub(crate) fn paint_quad(
    data: &mut [u8],
    pixels: u32,
    area: &MapArea,
    view: &MapView,
    quad: [[f32; 2]; 4],
    colour: [u8; 4],
) {
    let corners = quad.map(|world| layer_point(area, view, pixels, world));
    if !corners.as_flattened().iter().all(|v| v.is_finite()) {
        return;
    }
    let width = (pixels / 512).max(1);
    let last = i64::from(pixels) - 1;
    for (i, &from) in corners.iter().enumerate() {
        let to = corners[(i + 1) % corners.len()];
        let Some([from, to]) = clipped(from, to, pixels as f32) else {
            continue;
        };
        // One step a pixel along the longer axis, so the line has no gaps.
        let delta = [to[0] - from[0], to[1] - from[1]];
        let steps = delta[0].abs().max(delta[1].abs()).ceil().max(1.0);
        for step in 0..=steps as u32 {
            let t = step as f32 / steps;
            // The layer's max edge belongs to its last pixel.
            let at = std::array::from_fn(|i| ((from[i] + delta[i] * t).floor() as i64).min(last));
            fill_square(data, pixels, at, width, colour);
        }
    }
}

/// The part of a segment inside the square `0..=side` (Liang-Barsky), or `None`
/// when it misses the square.
fn clipped(from: [f32; 2], to: [f32; 2], side: f32) -> Option<[[f32; 2]; 2]> {
    let delta = [to[0] - from[0], to[1] - from[1]];
    // The stretch of the segment, 0 at `from` and 1 at `to`, still inside.
    let (mut enter, mut leave) = (0.0_f32, 1.0_f32);
    for axis in 0..2 {
        // For each of the axis' two edges, inside is where `p * t <= q`.
        for (p, q) in [(-delta[axis], from[axis]), (delta[axis], side - from[axis])] {
            if p < 0.0 {
                enter = enter.max(q / p);
            } else if p > 0.0 {
                leave = leave.min(q / p);
            } else if q < 0.0 {
                return None;
            }
        }
    }
    // The clamp holds the ends on the square whatever rounding did to a segment
    // from far away, so that a line never costs more than the layer's side.
    let at = |t: f32| std::array::from_fn(|i| (from[i] + delta[i] * t).clamp(0.0, side));
    (enter <= leave).then(|| [at(enter), at(leave)])
}

/// Fills the part on the layer of the square `side` pixels wide around the pixel
/// `at`. Returns whether any of it was on the layer.
fn fill_square(data: &mut [u8], pixels: u32, at: [i64; 2], side: u32, colour: [u8; 4]) -> bool {
    let on_layer = |v: i64| v.clamp(0, i64::from(pixels)) as usize;
    let [columns, rows] = at.map(|centre| {
        let first = centre.saturating_sub(i64::from(side / 2));
        on_layer(first)..on_layer(first.saturating_add(i64::from(side)))
    });
    if columns.is_empty() || rows.is_empty() {
        return false;
    }
    for row in rows {
        let start = row * pixels as usize;
        let bytes = (start + columns.start) * 4..(start + columns.end) * 4;
        data[bytes].as_chunks_mut::<4>().0.fill(colour);
    }
    true
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;
    use std::time::Instant;

    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];

    /// One metre a pixel in a 256 pixel layer.
    fn area() -> MapArea {
        MapArea::centred(256.0)
    }

    fn layer(pixels: u32) -> Vec<u8> {
        vec![0; (pixels * pixels * 4) as usize]
    }

    fn px(data: &[u8], pixels: u32, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * pixels + x) * 4) as usize;
        data[at..at + 4].try_into().unwrap()
    }

    fn painted(data: &[u8]) -> usize {
        let pixels = data.as_chunks::<4>().0;
        pixels.iter().filter(|&&p| p != [0; 4]).count()
    }

    /// `paint_dots` of the whole map into a fresh 256 pixel layer.
    fn dots_of(view: MapView, dots: &[[f32; 2]]) -> (Vec<u8>, usize) {
        let mut d = layer(256);
        let dots = dots.iter().map(|&at| (at, RED));
        let n = paint_dots(&mut d, 256, &area(), &view, 2, dots);
        (d, n)
    }

    fn quad_of(pixels: u32, quad: [[f32; 2]; 4]) -> Vec<u8> {
        let mut d = layer(pixels);
        paint_quad(&mut d, pixels, &area(), &MapView::default(), quad, RED);
        d
    }

    #[test]
    fn the_background_samples_pixel_centres() {
        let f = |p: [f32; 2]| {
            [
                (p[0] * 10.0 + 100.0) as u8,
                (p[1] * 10.0 + 100.0) as u8,
                0,
                255,
            ]
        };
        let d = paint_background(4, &MapArea::centred(4.0), &f);
        assert_eq!(d.len(), 64);
        assert_eq!(
            (px(&d, 4, 0, 0), px(&d, 4, 3, 0), px(&d, 4, 3, 3)),
            ([85, 85, 0, 255], [115, 85, 0, 255], [115, 115, 0, 255])
        ); // x right, z down
    }

    #[test]
    fn a_dot_lands_on_the_pinned_pixels() {
        let (d, n) = dots_of(MapView::default(), &[[0.0, 0.0]]);
        assert_eq!(n, 1);
        for (x, y) in [(127, 127), (128, 127), (127, 128), (128, 128)] {
            assert_eq!(px(&d, 256, x, y), RED);
        }
        assert_eq!(painted(&d), 4); // only those four pixels
    }

    #[test]
    fn a_later_dot_overwrites_an_earlier_one() {
        let mut d = layer(256);
        let blue = [0, 0, 255, 128];
        let dots = [([0.0, 0.0], RED), ([0.0, 0.0], blue)];
        assert_eq!(
            paint_dots(&mut d, 256, &area(), &MapView::default(), 2, dots),
            2
        );
        assert_eq!(px(&d, 256, 127, 127), blue); // as given, not blended
        clear(&mut d);
        assert_eq!(painted(&d), 0);
    }

    #[test]
    fn edge_dots_clip_to_the_layer() {
        let (d, n) = dots_of(MapView::default(), &[[-128.0, -128.0], [128.0, 128.0]]);
        assert_eq!(n, 2);
        assert_eq!((px(&d, 256, 0, 0), px(&d, 256, 255, 255)), (RED, RED));
        // One pixel left of the square at the min corner; all of the one around
        // the last pixel at the max corner.
        assert_eq!(painted(&d), 1 + 4);
    }

    #[test]
    fn a_one_pixel_dot_on_the_max_edge_is_drawn() {
        let mut d = layer(256);
        let edges = [([128.0, 0.0], RED), ([0.0, 128.0], RED)];
        let n = paint_dots(&mut d, 256, &area(), &MapView::default(), 1, edges);
        assert_eq!(n, 2);
        assert_eq!((px(&d, 256, 255, 128), px(&d, 256, 128, 255)), (RED, RED));
        assert_eq!(painted(&d), 2);
    }

    #[test]
    fn off_map_and_non_finite_dots_are_skipped() {
        let off = [[200.0, 0.0], [f32::NAN, 0.0], [0.0, f32::INFINITY]];
        let (d, n) = dots_of(MapView::default(), &off);
        assert_eq!(n, 0);
        assert!(d.iter().all(|&b| b == 0));
    }

    #[test]
    fn a_zoomed_view_skips_dots_outside_it() {
        let v = MapView {
            zoom: 2.0,
            centre: [0.5, 0.5],
            ..MapView::default()
        };
        let (d, n) = dots_of(v, &[[0.0, 0.0], [-100.0, 0.0]]);
        assert_eq!(n, 1);
        assert_eq!(px(&d, 256, 127, 127), RED);
        assert_eq!(painted(&d), 4);
    }

    #[test]
    fn the_map_border_quad_draws_the_layer_border() {
        let d = quad_of(
            256,
            [
                [-128.0, -128.0],
                [128.0, -128.0],
                [128.0, 128.0],
                [-128.0, 128.0],
            ],
        );
        for (x, y) in (0..256).flat_map(|y| (0..256).map(move |x| (x, y))) {
            let border = [x, y].iter().any(|&v| v == 0 || v == 255);
            let expected = if border { RED } else { [0; 4] };
            assert_eq!(px(&d, 256, x, y), expected, "at {x}, {y}");
        }
    }

    #[test]
    fn a_far_quad_costs_no_more_than_the_layer() {
        const FAR: f32 = 1e6;
        // The first side crosses the map; the other three never meet it.
        let d = quad_of(256, [[-FAR, 0.0], [FAR, 0.0], [FAR, FAR], [-FAR, FAR]]);
        assert_eq!((px(&d, 256, 0, 128), px(&d, 256, 255, 128)), (RED, RED));
        assert!(painted(&d) <= 4 * 256);
        // Both diagonals, from far off one corner to far off the other.
        let d = quad_of(256, [[-FAR, -FAR], [FAR, FAR], [FAR, -FAR], [-FAR, FAR]]);
        assert!((1..=4 * 256).contains(&painted(&d)), "{}", painted(&d));
    }

    #[test]
    fn non_finite_corners_draw_nothing() {
        let d = quad_of(
            256,
            [[-50.0, 0.0], [50.0, 0.0], [f32::NAN, 50.0], [-50.0, 50.0]],
        );
        assert_eq!(painted(&d), 0);
    }

    #[test]
    fn the_line_width_follows_the_layer() {
        let ends = [[-128.0, 0.0], [128.0, 0.0]];
        let d = quad_of(1024, [ends[0], ends[1], ends[1], ends[0]]);
        let row = |y| px(&d, 1024, 300, y);
        assert_eq!(
            [row(510), row(511), row(512), row(513)],
            [[0; 4], RED, RED, [0; 4]]
        );
    }

    /// Smoothly interpolated noise over a lattice of spacing 1, in `0..=1`.
    fn value_noise([x, z]: [f32; 2]) -> f32 {
        let corner = |dx: f32, dz: f32| {
            let h = ((x.floor() + dx) as i32 as u32).wrapping_mul(0x8da6_b343)
                ^ ((z.floor() + dz) as i32 as u32).wrapping_mul(0xd816_3841);
            (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d) as f32 / u32::MAX as f32
        };
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let (u, v) = (ease(x - x.floor()), ease(z - z.floor()));
        lerp(
            lerp(corner(0.0, 0.0), corner(1.0, 0.0), u),
            lerp(corner(0.0, 1.0), corner(1.0, 1.0), u),
            v,
        )
    }

    /// A terrain-like colour: six octaves of value noise as a grey.
    fn noise_colour(at: [f32; 2]) -> [u8; 4] {
        let height: f32 = (0..6)
            .map(|octave| {
                let scale = f32::powi(2.0, octave);
                value_noise(at.map(|v| v * scale / 500.0)) / scale
            })
            .sum();
        let grey = (height * 127.0) as u8;
        [grey, grey, grey, 255]
    }

    /// The mean time of `run` in microseconds.
    fn micros(times: u32, mut run: impl FnMut()) -> f64 {
        let start = Instant::now();
        for _ in 0..times {
            run();
        }
        start.elapsed().as_secs_f64() * 1e6 / f64::from(times)
    }

    #[test]
    #[ignore = "prints timings; run with --release -- --ignored timing --nocapture"]
    fn timing() {
        let area = MapArea::centred(4096.0);
        let view = MapView::default();
        // A fixed xorshift sequence, so every run paints the same dots.
        let mut seed = 0x2545_f491_u32;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32 - 0.5) * 4096.0
        };
        let dots: Vec<_> = (0..5000).map(|_| ([random(), random()], RED)).collect();
        // A tilted camera's trapezoid, its far side off the map.
        let quad = [
            [-3000.0, -3000.0],
            [3000.0, -3000.0],
            [600.0, 500.0],
            [-600.0, 500.0],
        ];
        for (pixels, dot) in [(256, 2), (1024, 4)] {
            let mut d = layer(pixels);
            for count in [1000, 5000] {
                let us = micros(200, || {
                    clear(&mut d);
                    let dots = dots[..count].iter().copied();
                    black_box(paint_dots(&mut d, pixels, &area, &view, dot, dots));
                });
                println!("{pixels} px: clear and {count} dots {us:.1} µs");
            }
            let us = micros(200, || {
                clear(&mut d);
                paint_quad(&mut d, pixels, &area, &view, black_box(quad), RED);
                black_box(&d);
            });
            println!("{pixels} px: clear and the outline {us:.1} µs");
        }
        let us = micros(3, || {
            black_box(paint_background(1024, &area, &noise_colour));
        });
        println!("1024 px: background from 6-octave noise {us:.0} µs");
    }
}
