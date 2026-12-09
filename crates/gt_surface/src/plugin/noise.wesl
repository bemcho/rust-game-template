// Hashes and noise for the surfaces' live layers. `w` is the pixel's footprint
// in meters. No derivative is taken here, so these may run in branches.
import gt_surface::plugin::filter::shows;

// A cheap hash of a lattice point, from 0 to 1.
fn patch_hash(cell: vec2<f32>) -> f32 {
    let p = fract(vec3<f32>(cell.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    let q = p + dot(p, p.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// PCG2D (Jarzynski and Olano, "Hash Functions for GPU Rendering").
fn pcg2d(seed: vec2<u32>) -> vec2<u32> {
    var v = seed * 1664525u + 1013904223u;
    v.x += v.y * 1664525u;
    v.y += v.x * 1664525u;
    v ^= v >> vec2<u32>(16u);
    v.x += v.y * 1664525u;
    v.y += v.x * 1664525u;
    v ^= v >> vec2<u32>(16u);
    return v;
}

// Two random numbers from 0 to 1 for a lattice cell.
fn hash2(cell: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(pcg2d(bitcast<vec2<u32>>(vec2<i32>(cell)))) * (1.0 / 4294967295.0);
}

// Gradient noise with its analytic derivative: x the value, yz its gradient.
fn gnoise(p: vec2<f32>) -> vec3<f32> {
    let i = floor(p);
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let ga = hash2(i) * 2.0 - 1.0;
    let gb = hash2(i + vec2<f32>(1.0, 0.0)) * 2.0 - 1.0;
    let gc = hash2(i + vec2<f32>(0.0, 1.0)) * 2.0 - 1.0;
    let gd = hash2(i + vec2<f32>(1.0, 1.0)) * 2.0 - 1.0;
    let va = dot(ga, f);
    let vb = dot(gb, f - vec2<f32>(1.0, 0.0));
    let vc = dot(gc, f - vec2<f32>(0.0, 1.0));
    let vd = dot(gd, f - vec2<f32>(1.0, 1.0));
    let twist = va - vb - vc + vd;
    let value = va + u.x * (vb - va) + u.y * (vc - va) + u.x * u.y * twist;
    let gradient = ga + u.x * (gb - ga) + u.y * (gc - ga) + u.x * u.y * (ga - gb - gc + gd)
        + du * (u.yx * twist + vec2<f32>(vb - va, vc - va));
    return vec3<f32>(value, gradient);
}

// Fractal noise whose coarsest features are `period` meters wide: x from about
// -0.5 to 0.5, yz its gradient per meter. Octaves finer than a pixel fade out.
fn fbm(p: vec2<f32>, period: f32, octaves: i32, w: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    var frequency = 1.0 / period;
    var amplitude = 1.0;
    for (var i = 0; i < octaves; i++) {
        let seen = shows(1.0 / frequency, w);
        if seen <= 0.0 {
            break;
        }
        let n = gnoise(p * frequency + vec2<f32>(19.7, 7.3) * f32(i));
        sum += vec3<f32>(n.x, n.yz * frequency) * (amplitude * seen);
        frequency *= 2.03;
        amplitude *= 0.5;
    }
    return sum;
}

// The two nearest of one random point per unit cell.
struct Cells {
    near: f32,
    next: f32,
    // From the nearest points to here.
    near_offset: vec2<f32>,
    next_offset: vec2<f32>,
    // Two random numbers of the nearest point's cell.
    random: vec2<f32>,
}

// Worley noise.
fn worley(p: vec2<f32>) -> Cells {
    let home = floor(p);
    var cells: Cells;
    cells.near = 8.0;
    cells.next = 8.0;
    var nearest = home;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let cell = home + vec2<f32>(f32(i), f32(j));
            let offset = p - cell - hash2(cell);
            let d = length(offset);
            if d < cells.near {
                cells.next = cells.near;
                cells.next_offset = cells.near_offset;
                cells.near = d;
                cells.near_offset = offset;
                nearest = cell;
            } else if d < cells.next {
                cells.next = d;
                cells.next_offset = offset;
            }
        }
    }
    cells.random = hash2(nearest + 37.0);
    return cells;
}
