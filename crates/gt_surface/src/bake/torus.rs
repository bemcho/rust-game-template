//! Noise that repeats. Every function takes its lattice's period in cells, so
//! a map spanning whole periods tiles exactly; and `Field`, a square map that
//! wraps at its edges.

/// A 32-bit hash of a lattice cell (PCG2D, Jarzynski and Olano).
pub fn hash(cell: [i32; 2], seed: u32) -> u32 {
    const MULTIPLIER: u32 = 1_664_525;
    const INCREMENT: u32 = 1_013_904_223;
    let seed = seed.wrapping_mul(0x9E37_79B9);
    let step = |v: u32| v.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT);
    let mut x = step((cell[0] as u32).wrapping_add(seed));
    let mut y = step((cell[1] as u32).wrapping_add(seed.rotate_left(16)));
    for _ in 0..2 {
        x = x.wrapping_add(y.wrapping_mul(MULTIPLIER));
        y = y.wrapping_add(x.wrapping_mul(MULTIPLIER));
        x ^= x >> 16;
        y ^= y >> 16;
    }
    x
}

/// The cell's random number, from 0 up to 1.
pub fn random(cell: [i32; 2], seed: u32) -> f32 {
    (hash(cell, seed) >> 8) as f32 / (1 << 24) as f32
}

/// Two independent random numbers of the cell.
pub fn random2(cell: [i32; 2], seed: u32) -> [f32; 2] {
    [random(cell, seed), random(cell, seed ^ 0x5851_F42D)]
}

/// The cell of the repeating lattice that `cell` stands for.
pub fn wrap(cell: [i32; 2], period: [u32; 2]) -> [i32; 2] {
    [
        cell[0].rem_euclid(period[0] as i32),
        cell[1].rem_euclid(period[1] as i32),
    ]
}

pub fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// Blends what the four corners round `p` give: `corner` gets the wrapped cell
/// and `p` seen from that corner.
fn interpolate(p: [f32; 2], period: [u32; 2], corner: impl Fn([i32; 2], [f32; 2]) -> f32) -> f32 {
    let base = [p[0].floor(), p[1].floor()];
    let f = [p[0] - base[0], p[1] - base[1]];
    let at = |x: i32, y: i32| {
        let cell = wrap([base[0] as i32 + x, base[1] as i32 + y], period);
        corner(cell, [f[0] - x as f32, f[1] - y as f32])
    };
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (ease(f[0]), ease(f[1]));
    mix(mix(at(0, 0), at(1, 0), u), mix(at(0, 1), at(1, 1), u), v)
}

/// Value noise, from 0 to 1.
pub fn value(p: [f32; 2], period: [u32; 2], seed: u32) -> f32 {
    interpolate(p, period, |cell, _| random(cell, seed))
}

/// Gradient noise, within -1 to 1.
pub fn gradient(p: [f32; 2], period: [u32; 2], seed: u32) -> f32 {
    interpolate(p, period, |cell, from| {
        let g = random2(cell, seed);
        (g[0] * 2.0 - 1.0) * from[0] + (g[1] * 2.0 - 1.0) * from[1]
    })
}

/// Octaves of gradient noise, each twice as fine as the one before and `gain`
/// times as strong, within -1 to 1.
pub fn fbm(p: [f32; 2], period: [u32; 2], octaves: u32, gain: f32, seed: u32) -> f32 {
    let (mut sum, mut total, mut amplitude) = (0.0, 0.0, 1.0);
    for octave in 0..octaves {
        let scale = 1 << octave;
        sum += amplitude
            * gradient(
                [p[0] * scale as f32, p[1] * scale as f32],
                [period[0] * scale, period[1] * scale],
                seed.wrapping_add(octave),
            );
        total += amplitude;
        amplitude *= gain;
    }
    sum / total
}

/// The two nearest of one random point per lattice cell.
#[derive(Clone, Copy, Debug)]
pub struct Cells {
    /// Distances to the nearest and second nearest points, in cells.
    pub near: f32,
    pub next: f32,
    /// From those points to `p`.
    pub offset: [f32; 2],
    pub next_offset: [f32; 2],
    /// The nearest point's (wrapped) cell.
    pub cell: [i32; 2],
}

/// Worley noise.
pub fn worley(p: [f32; 2], period: [u32; 2], seed: u32) -> Cells {
    let home = [p[0].floor() as i32, p[1].floor() as i32];
    let mut cells = Cells {
        near: f32::MAX,
        next: f32::MAX,
        offset: [0.0; 2],
        next_offset: [0.0; 2],
        cell: [0; 2],
    };
    for y in -1..=1 {
        for x in -1..=1 {
            let cell = [home[0] + x, home[1] + y];
            let wrapped = wrap(cell, period);
            let point = random2(wrapped, seed);
            let offset = [
                p[0] - cell[0] as f32 - point[0],
                p[1] - cell[1] as f32 - point[1],
            ];
            let distance = offset[0].hypot(offset[1]);
            if distance < cells.near {
                cells.next = cells.near;
                cells.next_offset = cells.offset;
                cells.near = distance;
                cells.offset = offset;
                cells.cell = wrapped;
            } else if distance < cells.next {
                cells.next = distance;
                cells.next_offset = offset;
            }
        }
    }
    cells
}

/// A square map of `size` x `size` values, row by row, that repeats.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub size: usize,
    pub data: Vec<f32>,
}

impl Field {
    /// The value at a texel, wrapped round the edges.
    pub fn get(&self, x: isize, y: isize) -> f32 {
        let size = self.size as isize;
        self.data[(y.rem_euclid(size) * size + x.rem_euclid(size)) as usize]
    }

    /// The mean of the square reaching `radius` texels each way, wrapped.
    pub fn blurred(&self, radius: usize) -> Field {
        let radius = radius as isize;
        let pass = |of: &Field, step: (isize, isize)| {
            let data = (0..of.data.len())
                .map(|i| {
                    let (x, y) = ((i % of.size) as isize, (i / of.size) as isize);
                    let sum: f32 = (-radius..=radius)
                        .map(|k| of.get(x + k * step.0, y + k * step.1))
                        .sum();
                    sum / (2 * radius + 1) as f32
                })
                .collect();
            Field {
                size: of.size,
                data,
            }
        };
        pass(&pass(self, (1, 0)), (0, 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: [u32; 2] = [4, 6];

    /// Points all over the lattice, none on a cell's edge.
    fn points() -> impl Iterator<Item = [f32; 2]> {
        (0..200).map(|k| {
            let k = k as f32;
            [(k * 0.618_034).fract() * 4.0, (k * 0.414_214).fract() * 6.0]
        })
    }

    #[test]
    fn every_noise_repeats_on_its_period() {
        let noises: [fn([f32; 2]) -> f32; 4] = [
            |p| value(p, PERIOD, 7),
            |p| gradient(p, PERIOD, 7),
            |p| fbm(p, PERIOD, 4, 0.5, 7),
            |p| {
                let cells = worley(p, PERIOD, 7);
                cells.next - cells.near
            },
        ];
        for noise in noises {
            for p in points() {
                for shifted in [[p[0] + 4.0, p[1]], [p[0], p[1] - 6.0]] {
                    let (here, there) = (noise(p), noise(shifted));
                    assert!(
                        (here - there).abs() < 1.0e-4,
                        "{here} {there} at {shifted:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_noise_map_has_no_seam_at_its_edges() {
        const SIZE: usize = 64;
        for noise in [value, gradient] {
            let at = |x: usize, y: usize| {
                let uv = |i: usize| (i as f32 + 0.5) / SIZE as f32 * 4.0;
                noise([uv(x), uv(y)], [4, 4], 3)
            };
            // The mean step between two columns, over every row.
            let step = |from: usize, to: usize| {
                (0..SIZE)
                    .map(|y| (at(from, y) - at(to, y)).abs())
                    .sum::<f32>()
                    / SIZE as f32
            };
            let widest = (1..SIZE).map(|x| step(x - 1, x)).fold(0.0, f32::max);
            assert!(step(SIZE - 1, 0) <= widest * 1.25);
        }
    }

    #[test]
    fn noise_stays_in_its_range_and_follows_the_seed() {
        for p in points() {
            assert!((0.0..=1.0).contains(&value(p, PERIOD, 1)));
            assert!((-1.0..=1.0).contains(&gradient(p, PERIOD, 1)));
            let cells = worley(p, PERIOD, 1);
            assert!(cells.near <= cells.next);
        }
        assert!(points().any(|p| gradient(p, PERIOD, 1) != gradient(p, PERIOD, 2)));
    }

    #[test]
    fn a_field_blurs_across_its_edges() {
        let mut data = vec![0.0; 16];
        data[0] = 9.0;
        let blurred = Field { size: 4, data }.blurred(1);
        for (x, y) in [(0, 0), (3, 0), (0, 3), (3, 3), (1, 1)] {
            assert!((blurred.get(x, y) - 1.0).abs() < 1.0e-5);
        }
        assert_eq!(blurred.get(2, 2), 0.0);
    }
}
