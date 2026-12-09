//! The std helpers against glam's own, bit for bit, under the features this build has.
//! The helpers are written in glam's order of operations so the numbers a game had
//! before moving to them stay as they were.

use bevy::math::{FloatExt, Vec2, Vec3};

use crate::light::SkyLight;
use crate::noise::{from_angle_times, mix, mix2, mix3, rotate_by, smoothstep};
use crate::sun::SunPath;

fn bits2(v: [f32; 2]) -> [u32; 2] {
    v.map(f32::to_bits)
}

fn bits3(v: [f32; 3]) -> [u32; 3] {
    v.map(f32::to_bits)
}

/// Angles from -10 to 10 by 0.37.
fn angles() -> impl Iterator<Item = f32> {
    (0..55).map(|n| -10.0 + 0.37 * n as f32)
}

/// Blend factors from 0 to 1 by 0.013.
fn blends() -> impl Iterator<Item = f32> {
    (0..=76).map(|n| 0.013 * n as f32)
}

#[test]
fn mix_is_glams_lerp() {
    for t in blends() {
        let (a, b) = (0.37 + t, -2.9 * t);
        assert_eq!(mix(a, b, t).to_bits(), a.lerp(b, t).to_bits(), "t {t}");
        let (a2, b2) = ([a, b], [b, 1.0 - a]);
        assert_eq!(
            bits2(mix2(a2, b2, t)),
            bits2(
                Vec2::from_array(a2)
                    .lerp(Vec2::from_array(b2), t)
                    .to_array()
            ),
            "t {t}"
        );
        let (a3, b3) = ([a, b, 0.5], [b, 1.0 - a, t]);
        assert_eq!(
            bits3(mix3(a3, b3, t)),
            bits3(
                Vec3::from_array(a3)
                    .lerp(Vec3::from_array(b3), t)
                    .to_array()
            ),
            "t {t}"
        );
    }
}

#[test]
fn from_angle_times_is_glams_from_angle_scaled() {
    for angle in angles() {
        for k in [0.0, 0.75, 1.0, 3.5, 12.25] {
            assert_eq!(
                bits2(from_angle_times(angle, k)),
                bits2((Vec2::from_angle(angle) * k).to_array()),
                "angle {angle}, k {k}"
            );
        }
    }
}

#[test]
fn rotate_by_is_glams_rotate() {
    for angle in angles() {
        for v in [[1.5, -0.5], [0.0, 0.0], [-3.25, 8.75]] {
            assert_eq!(
                bits2(rotate_by(angle, v)),
                bits2(
                    Vec2::from_angle(angle)
                        .rotate(Vec2::from_array(v))
                        .to_array()
                ),
                "angle {angle}, v {v:?}"
            );
        }
    }
}

/// Today's colour and exposure code, as a game that wrote it with glam's vectors had it.
#[test]
fn the_sky_look_is_the_vector_code_it_replaces() {
    let (day_ev, night_ev) = (13.0_f32, 9.0_f32);
    let path = SunPath::default();
    let light = SkyLight::default();
    for step in 0..480 {
        let hour = step as f32 * 0.05;
        for cloud in [0.0, 0.65, 0.85] {
            let (sun, moon) = (path.sun(hour), path.moon(hour));
            let look = light.look(sun, moon, cloud);
            let y = sun[1];
            let day = smoothstep(-0.12, 0.25, y);
            let twilight = smoothstep(-0.14, 0.0, y) * (1.0 - smoothstep(0.04, 0.3, y));
            let haze = Vec3::new(0.72, 0.80, 0.76).lerp(Vec3::new(0.62, 0.66, 0.68), cloud);
            let dusk = Vec3::new(0.78, 0.52, 0.40) * 0.55;
            let night = Vec3::new(0.030, 0.042, 0.065);
            let colour = night.lerp(haze, day).lerp(dusk, twilight * 0.6);
            let at = format!("hour {hour}, cloud {cloud}");
            assert_eq!(bits3(look.fog), bits3(colour.to_array()), "fog at {at}");
            assert_eq!(
                look.ev100.to_bits(),
                (night_ev.lerp(day_ev, day) - cloud * day).to_bits(),
                "exposure at {at}"
            );
            assert_eq!(
                look.glow[3].to_bits(),
                (0.18 * smoothstep(-0.02, 0.1, y) * (1.0 - cloud)).to_bits(),
                "glow at {at}"
            );
            let shade = 1.0 - cloud * 0.7;
            assert_eq!(look.sun_lux.to_bits(), (130_000.0 * shade).to_bits());
            assert_eq!(look.moon_lux.to_bits(), (1_800.0 * shade).to_bits());
            assert_eq!(look.daylight.to_bits(), path.daylight(hour).to_bits());
        }
    }
}
