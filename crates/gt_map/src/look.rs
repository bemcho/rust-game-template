//! What the player's marks look like: the default palette, the pin's pixels,
//! where a note sits beside its pin and where a stroke's segment lies. All
//! plain numbers; the plugin turns them into nodes and images.

use crate::pen::{MIN_SEGMENT, NOTE_EDGE, NOTE_SIZE, PIN};
use crate::strokes::PEN_COLOURS;
use crate::view::MapView;

// The default palette, after Okabe and Ito's colour-blind-safe set. It leans
// on brightness and shape, not hue: a pale paper is read in a very dark tone
// and a near-black fog in a very bright one, and no single tone is both, so
// every mark wears a bright fill and a near-black keyline.

/// The near-black keyline around a bright fill, and the plate under a pin.
pub(crate) const KEYLINE: [u8; 3] = [10, 10, 12];
/// The bright fill of a note.
pub(crate) const FILL: [u8; 3] = [245, 243, 235];
/// The pin's cross: Okabe and Ito's sky blue.
pub(crate) const PIN_CROSS: [u8; 3] = [86, 180, 233];

/// The five bright colours of the pen, Okabe and Ito's colour-blind-safe set
/// without its dark members (which would not read over a near-black fog):
/// orange, sky blue, bluish green, yellow and reddish purple. The pen draws a
/// near-black keyline around each, which is what carries it over a pale
/// paper; the fill itself carries it over the fog.
pub(crate) const INKS: [[u8; 3]; PEN_COLOURS] = [
    [0xE6, 0x9F, 0x00],
    [0x56, 0xB4, 0xE9],
    [0x00, 0x9E, 0x73],
    [0xF0, 0xE4, 0x42],
    [0xCC, 0x79, 0xA7],
];

/// The pin image's side, in texels.
pub(crate) const PIN_IMAGE: usize = 32;

/// The pin, made once: a cross on a diamond plate, `PIN_IMAGE` texels square
/// as RGBA bytes. The diamond says pin by its shape as well as its colour, and
/// the plate is what carries the pin over a pale paper, where even a bright
/// fill is only a faint tint.
pub(crate) fn pin_image(plate: [u8; 3], cross: [u8; 3]) -> Vec<u8> {
    const SIZE: usize = PIN_IMAGE;
    /// The plate's half-diagonal, in texels: room for the cross, clear of the
    /// texture's edge.
    const HALF: f32 = 14.0;
    /// How thick the cross's strokes are, in texels, and how finely they are
    /// walked: a hand's wobble, not a line drawing.
    const RADIUS: f32 = 1.4;
    const STEPS: usize = 200;

    /// Blends the fill into one texel of the plate at `cover`; a texel off the
    /// plate stays clear, so the cross never spills past the diamond.
    fn blend(data: &mut [u8], size: usize, (x, y): (usize, usize), cover: f32, rgb: [u8; 3]) {
        let texel = &mut data[(y * size + x) * 4..][..4];
        if texel[3] == 0 {
            return;
        }
        for (channel, &over) in rgb.iter().enumerate() {
            let under = texel[channel] as f32;
            texel[channel] = (over as f32 * cover + under * (1.0 - cover)) as u8;
        }
        texel[3] = texel[3].max((cover * 255.0) as u8);
    }

    let mut data = vec![0u8; SIZE * SIZE * 4];
    let middle = SIZE as f32 / 2.0;
    for spot in 0..SIZE * SIZE {
        let (px, py) = ((spot % SIZE) as f32 + 0.5, (spot / SIZE) as f32 + 0.5);
        let cover = (HALF + 0.5 - ((px - middle).abs() + (py - middle).abs())).clamp(0.0, 1.0);
        if cover == 0.0 {
            continue;
        }
        let texel = &mut data[spot * 4..][..4];
        texel[..3].copy_from_slice(&plate);
        texel[3] = (cover * 255.0) as u8;
    }
    let span = RADIUS.ceil() as usize + 1;
    for (from, to) in [((10.0, 11.0), (22.0, 21.0)), ((22.0, 11.0), (10.0, 21.0))] {
        for step in 0..STEPS {
            let t = step as f32 / STEPS as f32 * 1.04 - 0.02;
            let wobble = (t * 11.0).sin() * 0.5;
            let at = (
                from.0 + (to.0 - from.0) * t + wobble,
                from.1 + (to.1 - from.1) * t - wobble,
            );
            for py in (at.1 as usize).saturating_sub(span)..SIZE.min(at.1 as usize + span + 1) {
                for px in (at.0 as usize).saturating_sub(span)..SIZE.min(at.0 as usize + span + 1) {
                    let (dx, dy) = (px as f32 + 0.5 - at.0, py as f32 + 0.5 - at.1);
                    let near = (dx * dx + dy * dy).sqrt();
                    let cover = (RADIUS + 0.5 - near).clamp(0.0, 1.0);
                    if cover > 0.0 {
                        blend(&mut data, SIZE, (px, py), cover, cross);
                    }
                }
            }
        }
    }
    data
}

/// Keep both keyline margins when there is room, but never ask the text
/// engine to wrap at less than one em (about one wide glyph).
pub(crate) fn note_width(frame_width: f32) -> f32 {
    (frame_width - 2.0 * NOTE_EDGE).max(NOTE_SIZE)
}

/// Where the top-left of a measured label goes, in logical frame pixels.
/// Prefer the right, then the left, and as a last resort clamp to the frame.
/// Keep the usual baseline beside the pin, or lift the label above it.
#[allow(
    clippy::manual_clamp,
    reason = "glam's order, `max` then `min`: a size that is not a number gives 0, where `clamp` keeps it"
)]
pub(crate) fn note_origin(pin: [f32; 2], size: [f32; 2], frame: [f32; 2]) -> [f32; 2] {
    let gap = PIN * 0.6;
    let right = pin[0] + gap;
    let left = pin[0] - gap - size[0];
    // If the measured box fits but the margins do not, reduce the margins.
    // An over-tall wrapped note cannot fit: top-align it instead. The same
    // fallback on x covers a transient old measurement or a sub-glyph frame.
    let edge: [f32; 2] =
        std::array::from_fn(|i| ((frame[i] - size[i]) / 2.0).max(0.0).min(NOTE_EDGE));
    let limit: [f32; 2] = std::array::from_fn(|i| (frame[i] - size[i] - edge[i]).max(edge[i]));
    let x = if right <= limit[0] || left < edge[0] {
        right
    } else {
        left
    };
    let top = pin[1] - NOTE_SIZE * 0.6;
    let y = if top <= limit[1] {
        top
    } else {
        pin[1] - size[1]
    };
    [x.max(edge[0]).min(limit[0]), y.max(edge[1]).min(limit[1])]
}

/// One stroke segment as a bar: its middle in sheet percent, its length in
/// screen pixels and its angle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Segment {
    pub middle: [f32; 2],
    pub length: f32,
    pub angle: f32,
}

/// The bar for the segment between two sheet shares, at a view and a frame in
/// pixels; none when it is under [`MIN_SEGMENT`] on screen or not a number.
pub(crate) fn segment(
    from: [f32; 2],
    to: [f32; 2],
    view: &MapView,
    frame: [f32; 2],
) -> Option<Segment> {
    let (a, b) = (view.to_frame(from), view.to_frame(to));
    let across: [f32; 2] = std::array::from_fn(|i| (b[i] - a[i]) * frame[i]);
    let length = (across[0] * across[0] + across[1] * across[1]).sqrt();
    if length < MIN_SEGMENT || !length.is_finite() {
        return None;
    }
    Some(Segment {
        middle: std::array::from_fn(|i| (from[i] + to[i]) * 0.5 * 100.0),
        length,
        angle: across[1].atan2(across[0]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_fit_right_left_and_clamped_inside_the_frame() {
        let frame = [600.0, 300.0];
        let size = [200.0, 22.0];
        let pin = [100.0, 100.0];
        assert!(note_origin(pin, size, frame)[0] > pin[0]);
        let pin = [590.0, 100.0];
        assert!(note_origin(pin, size, frame)[0] + size[0] < pin[0]);
        let pin = [300.0, 295.0];
        let wide = [576.0, 44.0];
        let origin = note_origin(pin, wide, frame);
        assert!(origin.iter().all(|v| *v >= NOTE_EDGE));
        assert!((0..2).all(|i| origin[i] + wide[i] <= frame[i] - NOTE_EDGE));
        assert!(origin[1] + wide[1] <= pin[1]);
        let top = note_origin([100.0, 0.0], size, frame);
        assert_eq!(top[1], NOTE_EDGE);
    }

    /// The five corners and the middle of a frame, as shares of it.
    const CORNERS: [[f32; 2]; 5] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0], [0.5, 0.5]];

    fn times(share: [f32; 2], frame: [f32; 2]) -> [f32; 2] {
        [share[0] * frame[0], share[1] * frame[1]]
    }

    #[test]
    fn note_bounds_for_long_words_at_corners_and_centre() {
        // A conservative measured 40-character word: simulate WordOrCharacter
        // wrapping at each cap, with a 22 px measured line height.
        let word_width = crate::pins::NOTE_CHARS as f32 * NOTE_SIZE;
        for width in [150.0, 200.0, 300.0, 600.0, 1030.0] {
            let frame = [width, 200.0];
            let cap = note_width(width);
            assert_eq!(cap, width - 2.0 * NOTE_EDGE);
            let size = [word_width.min(cap), (word_width / cap).ceil() * 22.0];
            for corner in CORNERS {
                let origin = note_origin(times(corner, frame), size, frame);
                assert!(origin.iter().all(|v| *v >= NOTE_EDGE));
                assert!((0..2).all(|i| origin[i] + size[i] <= frame[i] - NOTE_EDGE));
            }
        }
        // A frame narrower than a glyph cannot fit it; the cap does not
        // shrink the glyph. A taller-than-frame word starts at the top.
        assert_eq!(note_width(10.0), NOTE_SIZE);
        let size = [210.0, 240.0];
        for corner in CORNERS {
            let frame = [200.0, 100.0];
            assert_eq!(note_origin(times(corner, frame), size, frame), [0.0, 0.0]);
            let frame = [20.0, 12.0];
            let size = [NOTE_SIZE, 22.0];
            let origin = note_origin(times(corner, frame), size, frame);
            assert_eq!(origin[1], 0.0);
            assert!(origin[0] >= 0.0 && origin[0] + size[0] <= frame[0]);
        }
    }

    #[test]
    fn the_pin_wears_a_diamond_plate_so_shape_says_pin_and_not_only_hue() {
        const HALF: f32 = 14.0;
        let data = pin_image(KEYLINE, PIN_CROSS);
        assert_eq!(data.len(), PIN_IMAGE * PIN_IMAGE * 4);
        let middle = PIN_IMAGE as f32 / 2.0;
        let (mut keyline, mut fill, mut off_plate) = (0usize, 0usize, 0usize);
        for py in 0..PIN_IMAGE {
            for px in 0..PIN_IMAGE {
                let texel = &data[(py * PIN_IMAGE + px) * 4..][..4];
                if texel[3] == 0 {
                    continue;
                }
                let (dx, dy) = (px as f32 + 0.5 - middle, py as f32 + 0.5 - middle);
                if dx.abs() + dy.abs() > HALF + 0.5 {
                    off_plate += 1;
                }
                if texel[..3] == KEYLINE {
                    keyline += 1;
                } else if texel[..3] == PIN_CROSS {
                    fill += 1;
                }
            }
        }
        assert_eq!(off_plate, 0, "the silhouette is a diamond, not a cross");
        assert!(keyline > 150, "a plate of the keyline: {keyline} texels");
        assert!(fill > 30, "a cross of the fill over it: {fill} texels");
    }

    // The palette's contrast, measured offline before the thresholds were
    // chosen. A colour is an sRGB triple; the dichromacy matrices are Machado,
    // Oliveira and Fernandes (2009) at full severity, working in linear RGB.

    /// The contrast a mark must reach against whatever it lies on.
    const READABLE: f32 = 7.0;

    /// A pale stretch of a painted paper: what a note usually sits on. It is
    /// not the palest tone (white is), but a sample the keyline must read on.
    const PAPER: [u8; 3] = [184, 168, 138];

    /// A near-black fog, a shade lighter in patches.
    const FOG: [u8; 3] = [22, 24, 28];

    /// A colour as linear RGB: the space the dichromacy matrices work in.
    fn linear(rgb: [u8; 3]) -> [f32; 3] {
        rgb.map(|channel| {
            let value = f32::from(channel) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        })
    }

    /// WCAG relative luminance of a colour given as linear RGB.
    fn luminance(lin: [f32; 3]) -> f32 {
        0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]
    }

    /// A colour as a dichromacy sees it, by one of the matrices below.
    fn seen(rgb: [u8; 3], vision: [[f32; 3]; 3]) -> [f32; 3] {
        let c = linear(rgb);
        vision.map(|r| (r[0] * c[0] + r[1] * c[1] + r[2] * c[2]).clamp(0.0, 1.0))
    }

    /// The WCAG contrast ratio of two colours as one colour vision sees them.
    fn contrast(a: [u8; 3], b: [u8; 3], vision: [[f32; 3]; 3]) -> f32 {
        let (a, b) = (luminance(seen(a, vision)), luminance(seen(b, vision)));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The ordinary eye, and the three dichromacies.
    const VISION: [(&str, [[f32; 3]; 3]); 4] = [
        (
            "ordinary",
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        ),
        (
            "protanopia",
            [
                [0.152_286, 1.052_583, -0.204_868],
                [0.114_503, 0.786_281, 0.099_216],
                [-0.003_882, -0.048_116, 1.051_998],
            ],
        ),
        (
            "deuteranopia",
            [
                [0.367_322, 0.860_646, -0.227_968],
                [0.280_085, 0.672_501, 0.047_413],
                [-0.011_820, 0.042_940, 0.968_881],
            ],
        ),
        (
            "tritanopia",
            [
                [1.255_528, -0.076_749, -0.178_779],
                [-0.078_411, 0.930_809, 0.147_602],
                [0.004_733, 0.691_367, 0.303_900],
            ],
        ),
    ];

    /// A colour as CIELAB, for the pen palette's distances.
    fn lab(colour: [f32; 3]) -> [f32; 3] {
        let (x, y, z) = (
            0.412_456_4 * colour[0] + 0.357_576_1 * colour[1] + 0.180_437_5 * colour[2],
            0.212_672_9 * colour[0] + 0.715_152_2 * colour[1] + 0.072_175_0 * colour[2],
            0.019_333_9 * colour[0] + 0.119_192 * colour[1] + 0.950_304_1 * colour[2],
        );
        let f = |t: f32| {
            let limit = (6.0_f32 / 29.0).powi(3);
            if t > limit {
                t.cbrt()
            } else {
                t / (3.0 * (6.0_f32 / 29.0).powi(2)) + 4.0 / 29.0
            }
        };
        let (fx, fy, fz) = (f(x / 0.950_47), f(y), f(z / 1.088_83));
        [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
    }

    /// How far apart two colours look to a colour vision, as CIE76 ΔE.
    fn delta_e76(a: [u8; 3], b: [u8; 3], vision: [[f32; 3]; 3]) -> f32 {
        let (a, b) = (lab(seen(a, vision)), lab(seen(b, vision)));
        let d: [f32; 3] = std::array::from_fn(|i| a[i] - b[i]);
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    #[test]
    fn the_pens_five_colours_are_distinct_and_read_on_its_keyline() {
        // The five fills, measured under the ordinary eye and the three
        // dichromacies: every pair is at least ΔE76 15 apart (the worst is sky
        // blue against bluish green under tritanopia, 16.05). Each fill reads
        // at least 5:1 off the near-black keyline (the worst is bluish green
        // under deuteranopia, 5.42:1) and at least 4.5:1 off the fog (the worst
        // is bluish green under deuteranopia, 4.87:1); the keyline itself is
        // 8.48:1 off the sampled pale paper.
        assert!(contrast(KEYLINE, PAPER, VISION[0].1) >= READABLE);
        for (vision_name, vision) in VISION {
            for (index, &fill) in INKS.iter().enumerate() {
                let on_keyline = contrast(fill, KEYLINE, vision);
                assert!(
                    on_keyline >= 5.0,
                    "colour {index} against the keyline: {on_keyline:.2}:1 under {vision_name}"
                );
                let on_fog = contrast(fill, FOG, vision);
                assert!(
                    on_fog >= 4.5,
                    "colour {index} over the fog: {on_fog:.2}:1 under {vision_name}"
                );
            }
            for (first, a) in INKS.iter().enumerate() {
                for (second, b) in INKS.iter().enumerate().skip(first + 1) {
                    let apart = delta_e76(*a, *b, vision);
                    assert!(
                        apart >= 15.0,
                        "colours {first} and {second} look alike: ΔE76 {apart:.2} under {vision_name}"
                    );
                }
            }
        }
    }

    /// The view of a frame as wide as the map, zoom 1, centred.
    fn whole() -> MapView {
        MapView::new([1.0, 1.0], 1.0, [0.5; 2])
    }

    #[test]
    fn a_segment_lies_between_its_ends() {
        let frame = [1000.0, 600.0];
        let bar = segment([0.25, 0.5], [0.75, 0.5], &whole(), frame).expect("a bar");
        assert_eq!(bar.middle, [50.0, 50.0]);
        assert!((bar.length - 500.0).abs() < 1e-3, "{}", bar.length);
        assert!(bar.angle.abs() < 1e-6, "{}", bar.angle);
        let back = segment([0.75, 0.5], [0.25, 0.5], &whole(), frame).expect("a bar");
        assert!((back.angle - std::f32::consts::PI).abs() < 1e-6);
        assert_eq!(back.middle, bar.middle);
    }

    #[test]
    fn a_segment_under_a_pixel_is_not_drawn() {
        let frame = [1000.0, 600.0];
        // 0.9 px apart on screen.
        assert_eq!(segment([0.5, 0.5], [0.5009, 0.5], &whole(), frame), None);
        assert_eq!(segment([0.5, 0.5], [f32::NAN, 0.5], &whole(), frame), None);
    }
}
