//! The engine's noise functions, in its order of operations.

use crate::math::{add, truncate, Vec3};
use crate::tables::Tables;

const LOW: u32 = 0x7FFF_FFFF;

fn fold(h: u32, by: u32) -> u32 {
    h ^ (h as i32 >> by) as u32
}

fn mix(key: u32, seed: u32) -> u32 {
    let a = key.wrapping_mul(0x4C9E_2D51) & LOW;
    let b = (a.rotate_left(15).wrapping_mul(0x1B87_3593) & LOW) ^ seed;
    (b as i32 >> 19) as u32 | b << 13
}

fn finish(h: u32) -> u32 {
    fold((h & LOW).wrapping_mul(0x04B2_AE35), 16)
}

/// The lattice cell a point is in, and where in it.
struct Cell {
    key: u32,
    within: Vec3,
}

impl Cell {
    fn of(p: Vec3) -> Cell {
        let floor = p.map(f32::floor);
        let [x, y, z] = floor.map(|v| truncate(v) as u32);
        Cell { key: key(x, y, z), within: std::array::from_fn(|i| p[i] - floor[i]) }
    }

    fn key(&self, corner: [u32; 3]) -> u32 {
        let [x, y, z] = corner;
        self.key.wrapping_add(key(x, y, z))
    }
}

fn key(x: u32, y: u32, z: u32) -> u32 {
    x.wrapping_add(y << 10).wrapping_add(z << 20)
}

/// Blends the values of a cell's eight corners along x, then y, then z.
fn blend<const N: usize>(t: Vec3, corner: impl Fn([u32; 3]) -> [f32; N]) -> [f32; N] {
    let mix = |a: [f32; N], b: [f32; N], t: f32| std::array::from_fn(|i| (b[i] - a[i]) * t + a[i]);
    let row = |y, z| mix(corner([0, y, z]), corner([1, y, z]), t[0]);
    let plane = |z| mix(row(0, z), row(1, z), t[1]);
    mix(plane(0), plane(1), t[2])
}

/// One number, -1 to 1 (`36EAC0`).
pub fn value(p: Vec3) -> f32 {
    let cell = Cell::of(p);
    let [v] = blend(cell.within, |c| [corner(&cell, c)]);
    (v - 0.5) * 2.0
}

fn corner(cell: &Cell, c: [u32; 3]) -> f32 {
    let h = mix(cell.key(c), 0).wrapping_mul(5).wrapping_add(0xE654_6B64);
    (finish(fold(h, 16)) & 0xFFFF) as f32 * (1.0 / 65535.0)
}

/// The same numbers summed corner by corner with their weights, as the code for one point does (`36E850`): the last
/// bits differ from [`value`].
pub fn value_of_one(p: Vec3) -> f32 {
    let cell = Cell::of(p);
    let [x, y, z] = cell.within.map(|t| [1.0 - t, t]);
    let row = |j: usize, k: usize| {
        let at = |i: usize| corner(&cell, [i as u32, j as u32, k as u32]) * (z[k] * (y[j] * x[i]));
        at(0) + at(1)
    };
    let plane = |k| row(1, k) + row(0, k);
    let sum = plane(1) + plane(0);
    (sum - 0.5) + (sum - 0.5)
}

/// Three numbers, -1 to 1 (`36CF10`).
pub fn vector(p: Vec3) -> Vec3 {
    let cell = Cell::of(p);
    blend(cell.within, |c| {
        let h = finish(mix(cell.key(c), 0));
        // Just above 1/127.5.
        [h, h >> 8, h >> 16].map(|b| (b & 0xFF) as f32 * f32::from_bits(0x3C00_8081) - 1.0)
    })
}

/// Three numbers from the engine's table (`370B80`). Below 0 the point counts double, as in the engine.
pub fn table(tables: &Tables, p: Vec3) -> Vec3 {
    let q = p.map(|v| (v + 32768.0).to_bits() & 0xFFFF);
    blend(q.map(|q| (q & 0xFF) as f32 * (1.0 / 256.0)), |c| tables.noise(std::array::from_fn(|i| (q[i] >> 8) + c[i])))
}

/// The noise of curling forces (`370A90`).
pub fn curl(tables: &Tables, p: Vec3) -> Vec3 {
    let second = add(p, [43.256, -67.89, 1338.2]);
    let third = add(second, [-129.856, -967.23, 2338.98]);
    let [a, b, c] = [p, second, third].map(|p| table(tables, p));
    [c[1] - b[2], a[2] - c[0], b[0] - a[1]]
}

/// Smooth noise around 0 (`36AE40`).
pub fn gradient(p: Vec3) -> f32 {
    let cell = Cell::of(p);
    let fade = cell.within.map(|t| ((t * t) * t) * ((6.0 * t + -15.0) * t + 10.0));
    let [v] = blend(fade, |c| {
        let h = finish(mix(cell.key(c), 0)) & 15;
        let [x, y, z]: Vec3 = std::array::from_fn(|i| cell.within[i] - c[i] as f32);
        let u = if h < 8 { x } else { y };
        let v = match h {
            0..=3 => y,
            12 | 14 => x,
            _ => z,
        };
        [if h & 1 == 0 { u } else { -u } + if h & 2 == 0 { v } else { -v }]
    });
    v
}

/// The way from the point to the nearest of the points strewn over the cells, neither shortened nor stretched
/// (`36FCA0`). `jitter` is how far a point strays from its cell's corner.
pub fn nearest_cell(p: Vec3, jitter: f32, seed: f32) -> Vec3 {
    nearest(p, jitter, seed).0
}

/// The squared distance to that point, 0 to 1 stretched to -1 to 1 (`370310`).
pub fn cells(p: Vec3, jitter: f32, seed: f32) -> f32 {
    nearest(p, jitter, seed).1.clamp(0.0, 1.0) * 2.0 - 1.0
}

/// The way to the nearest strewn point and its square. The first of equals wins, and what is no number finds none.
fn nearest(p: Vec3, jitter: f32, seed: f32) -> (Vec3, f32) {
    let cell = Cell::of(p);
    let mut nearest = (p, f32::MAX);
    for i in 0..27_u32 {
        let c = [i / 9, i / 3 % 3, i % 3].map(|c| c.wrapping_sub(1));
        let h = finish(mix(cell.key(c), seed.to_bits()));
        let [x, y, z]: Vec3 = std::array::from_fn(|i| {
            let stray = (h >> (8 * i) & 0xFF) as f32 * (1.0 / 255.0) * jitter;
            stray + (c[i] as i32 as f32 - cell.within[i])
        });
        let square = (z * z + y * y) + x * x;
        if square < nearest.1 {
            nearest = ([x, y, z], square);
        }
    }
    nearest
}

/// The engine's sine (`369C80`).
pub fn sine(x: f32) -> f32 {
    let quarter = std::f32::consts::FRAC_PI_2;
    let turns = truncate(x.abs() * std::f32::consts::FRAC_2_PI);
    let mut r = x.abs() - turns as f32 * quarter;
    if turns & 1 == 1 {
        r = quarter - r;
    }
    let r2 = r * r;
    let [a, b, c] = [0xB941_25D0, 0x3C08_37B4, 0xBE2A_A8EB].map(f32::from_bits);
    let s = (((a * r2 + b) * r2 + c) * (r2 * r) + r).abs();
    f32::from_bits(s.to_bits() | (((turns as u32) << 30) ^ x.to_bits()) & 0x8000_0000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const POINTS: [Vec3; 5] = [[0.0; 3], [0.5; 3], [1.25, 2.5, 3.75], [-0.3, 10.7, 100.1], [123.456, -7.89, 0.001]];

    fn close(got: &[f32], want: &[f32]) {
        assert!(got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{got:?} is not {want:?}");
    }

    // The expected values come from a separate transcription of the engine's code.
    #[test]
    fn hashed_noise() {
        close(&POINTS.map(value), &[-0.881529, -0.173926, 0.350438, -0.042708, -0.385013]);
        let vectors = [
            [-1.0, -1.0, -1.0],
            [0.082353, -0.271569, -0.293137],
            [-0.113971, -0.268137, 0.110539],
            [0.085491, -0.306251, 0.370572],
            [-0.591801, 0.101699, -0.156131],
        ];
        close(POINTS.map(vector).as_flattened(), vectors.as_flattened());
        close(&POINTS.map(gradient), &[0.0, 0.375, -0.110_721_11, 0.113_160_305, 0.147_756_62]);
    }

    #[test]
    fn cell_noise() {
        close(&POINTS.map(|p| cells(p, 0.9, 132.0)), &[-0.8768, -0.969_123_9, -0.694_384_75, -0.663_815_56, -0.337_744_36]);
        close(&POINTS.map(|p| cells(p, 0.97, -22.0)), &[0.026_238_203, -0.073_044_66, -0.473_761_68, -0.181_560_22, -0.652_388_2]);
    }

    // The engine's own code, run outside the game on these points.
    #[test]
    fn the_way_to_the_nearest_cell_point() {
        for ((p, [jitter, seed]), want) in POINTS.into_iter().zip([[1.0, 0.0], [1.0, 0.0], [0.5, 0.0], [1.0, 7.0], [0.0, -22.0]]).zip([
            [0.0; 3],
            [0.150_980_41, -0.511_764_65, -0.245_098_02],
            [-0.200_980_4, -0.194_117_64, -0.514_705_9],
            [0.429_411_77, -0.088_235_08, -0.092_155_34],
            [-0.456_001_28, -0.110_000_13, -0.001],
        ]) {
            assert_eq!(nearest_cell(p, jitter, seed), want, "{p:?}");
            let square: f32 = want.iter().map(|v| v * v).sum();
            close(&[cells(p, jitter, seed)], &[square * 2.0 - 1.0]);
        }
        let lost = nearest_cell([f32::NAN, 0.5, 2.0], 1.0, 0.0);
        assert!(lost[0].is_nan() && lost[1..] == [0.5, 2.0]);
    }

    #[test]
    fn sines() {
        let x = [0.0, 0.5, 2.0, -1.0, 4.0, -5.5, 100.0];
        close(&x.map(sine), &[0.0, 0.479_425_88, 0.909_297, -0.841_469_9, -0.756_801_84, 0.705_540_2, -0.506_371_2]);
        assert!((-3000..3000).map(|k| k as f32 * 0.01).all(|x| (sine(x) - x.sin()).abs() < 2.1e-5));
    }

    #[test]
    fn table_noise_blends_lattice_vectors() {
        let t = Tables::substitute();
        assert_eq!(table(&t, [3.0, 0.0, 255.0]), t.noise([3, 0, 255]));
        assert_eq!(table(&t, [259.0, 256.0, 511.0]), t.noise([3, 0, 255]));
        let (a, b) = (t.noise([3, 7, 9]), t.noise([4, 7, 9]));
        assert_eq!(table(&t, [3.25, 7.0, 9.0]), std::array::from_fn(|i| (b[i] - a[i]) * 0.25 + a[i]));
        // Below 0 one step is 1/512.
        assert_eq!(table(&t, [-1.0, 0.0, 0.0]), t.noise([254, 0, 0]));
        let at = |p| table(&t, p);
        let (b, c) = ([43.256, -67.89, 1338.2], [43.256 - 129.856, -67.89 - 967.23, 1338.2 + 2338.98]);
        assert_eq!(curl(&t, [0.0; 3]), [at(c)[1] - at(b)[2], at([0.0; 3])[2] - at(c)[0], at(b)[0] - at([0.0; 3])[1]]);
    }

    #[test]
    fn far_away_and_no_number_do_not_panic() {
        for v in [1e9, -1e30, f32::MAX, f32::INFINITY, f32::NAN] {
            let p = [v, 0.5, -v];
            let _ = (value(p), vector(p), gradient(p), sine(v), curl(&Tables::substitute(), p));
            assert!((-1.0..=1.0).contains(&cells(p, v, v)));
        }
    }
}
