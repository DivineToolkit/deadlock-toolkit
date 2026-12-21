//! The texture compiler's float pictures: its mip filter, mean colour, 32x32 resample and 8-bit rounding.

/// One picture as the compiler holds it: RGBA floats from 0 to 1, colour in linear light for sRGB textures.
#[derive(Clone)]
pub(crate) struct Planes {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[f32; 4]>,
}

impl Planes {
    /// An 8-bit picture in floats (`v * (1/255)`), colour taken to linear light when `linear`.
    pub fn from_rgba8(rgba: &[u8], w: usize, h: usize, linear: bool) -> Planes {
        let f = |v: u8| f32::from(v) * (1.0f32 / 255.0);
        let px = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                let c = |i: usize| if linear { srgb_to_linear(f(p[i])) } else { f(p[i]) };
                [c(0), c(1), c(2), f(p[3])]
            })
            .collect();
        Planes { w, h, px }
    }

    fn at(&self, x: usize, y: usize) -> [f32; 4] {
        self.px[y.min(self.h - 1) * self.w + x.min(self.w - 1)]
    }

    /// The next mip: half the size (at least 1). Even sizes take the 2x2 mean; an odd side takes three taps
    /// weighted `(n - i)/N`, `n/N`, `(i + 1)/N` on both axes (`n` the new size, `N` the old one), even the even
    /// axis, whose weights then add up to a little over 1; a side of 1 falls back to the 2x2 mean.
    pub fn quarter(&self) -> Planes {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut px = Vec::with_capacity(w * h);
        let odd = self.w % 2 == 1 || self.h % 2 == 1;
        let fits = |n: usize, big: usize| big == 2 * n || big == 2 * n + 1;
        let three = odd && fits(w, self.w) && fits(h, self.h);
        let (iw, ih) = (1.0 / self.w as f32, 1.0 / self.h as f32);
        for y in 0..h {
            for x in 0..w {
                let (x0, y0) = (2 * x, 2 * y);
                let p: [f32; 4] = std::array::from_fn(|c| {
                    let v = |dx: usize, dy: usize| self.at(x0 + dx, y0 + dy)[c];
                    if three {
                        let wx = [(w - x) as f32 * iw, w as f32 * iw, (x + 1) as f32 * iw];
                        let wy = [(h - y) as f32 * ih, h as f32 * ih, (y + 1) as f32 * ih];
                        let row = |dy: usize| wx[1] * v(1, dy) + wx[0] * v(0, dy) + wx[2] * v(2, dy);
                        let last = wx[2] * v(2, 2) + (wx[1] * v(1, 2) + wx[0] * v(0, 2));
                        (row(1) * wy[1] + row(0) * wy[0]) + last * wy[2]
                    } else if odd {
                        (v(0, 0) + v(1, 0) + v(0, 1) + v(1, 1)) * 0.25
                    } else {
                        (v(0, 0) + v(0, 1) + v(1, 0) + v(1, 1)) * 0.25
                    }
                });
                px.push(p);
            }
        }
        Planes { w, h, px }
    }

    /// The mean of each channel, summed in four lanes by column (`x % 4`) as the compiler's vector loop does.
    pub fn mean(&self) -> [f32; 4] {
        let n = (self.w * self.h).max(1) as f32;
        std::array::from_fn(|c| {
            let mut lanes = [0f32; 4];
            for (i, p) in self.px.iter().enumerate() {
                lanes[i % self.w % 4] += p[c];
            }
            ((lanes[0] + lanes[1]) + (lanes[2] + lanes[3])) / n
        })
    }

    /// Colour taken back from linear light to sRGB when `linear`.
    pub fn to_output(&self, linear: bool) -> Planes {
        if !linear {
            return self.clone();
        }
        let px = self.px.iter().map(|p| [linear_to_srgb(p[0]), linear_to_srgb(p[1]), linear_to_srgb(p[2]), p[3]]).collect();
        Planes { w: self.w, h: self.h, px }
    }

    /// 8-bit RGBA: `(int)(clamp(v, 0, 1) * 255 + 0.5)`.
    pub fn to_rgba8(&self) -> Vec<u8> {
        self.px.iter().flat_map(|p| p.map(to_byte)).collect()
    }

    /// The picture resampled to 32x32, as for the thumbnail.
    pub fn resize32(&self, clamp: bool) -> Planes {
        self.resize(32, 32, clamp)
    }

    /// The picture resampled to `w` x `h`: each pixel sampled bilinearly at its centre (in steps of the old size over
    /// the new); the edges clamped when `clamp`, else wrapped round.
    pub fn resize(&self, w: usize, h: usize, clamp: bool) -> Planes {
        if (self.w, self.h) == (w, h) {
            return self.clone();
        }
        let (sx, sy) = (self.w as f32 / w as f32, self.h as f32 / h as f32);
        let mut px = Vec::with_capacity(w * h);
        let mut v = sy * 0.5;
        for _ in 0..h {
            let mut u = sx * 0.5;
            for _ in 0..w {
                px.push(std::array::from_fn(|c| self.sample(c, u, v, clamp)));
                u += sx;
            }
            v += sy;
        }
        Planes { w, h, px }
    }

    fn sample(&self, c: usize, u: f32, v: f32, clamp: bool) -> f32 {
        let axis = |t: f32, n: usize| -> (usize, usize, f32) {
            let last = (n - 1) as f32;
            if clamp {
                let t = (t - 0.5).max(0.0).min(last);
                let i = t.floor();
                (i as usize, (i as usize + 1).min(n - 1), t - i)
            } else {
                let mut t = t - 0.5;
                if t < 0.0 {
                    t += n as f32;
                }
                let i = t.floor();
                let i0 = (i as usize).min(n - 1);
                (i0, if i0 + 1 >= n { i0 + 1 - n } else { i0 + 1 }, t - i)
            }
        };
        let (x0, x1, fx) = axis(u, self.w);
        let (y0, y1, fy) = axis(v, self.h);
        let p = |x: usize, y: usize| self.px[y * self.w + x][c];
        let low = (p(x1, y1) - p(x0, y1)) * fx + p(x0, y1);
        let high = (p(x1, y0) - p(x0, y0)) * fx + p(x0, y0);
        (low - high) * fy + high
    }

    /// The next `AlphaWeighted` mip of a power-of-two picture: each 2x2 cell (edges clamped) gives its colour weighted
    /// by alpha, or the plain mean when the cell has no alpha, and a quarter of its alpha sum.
    pub fn quarter_alpha_weighted(&self) -> Planes {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let (p00, p10, p01, p11) = (self.at(2 * x, 2 * y), self.at(2 * x + 1, 2 * y), self.at(2 * x, 2 * y + 1), self.at(2 * x + 1, 2 * y + 1));
                let sum = ((p00[3] + p10[3]) + p01[3]) + p11[3];
                px.push(if sum > 0.0 {
                    let inv = 1.0 / sum;
                    let c = |i: usize| (((p00[i] * p00[3] + p10[i] * p10[3]) + p01[i] * p01[3]) + p11[i] * p11[3]) * inv;
                    [c(0), c(1), c(2), sum * 0.25]
                } else {
                    let c = |i: usize| (((p00[i] + p10[i]) + p01[i]) + p11[i]) * 0.25;
                    [c(0), c(1), c(2), 0.0]
                });
            }
        }
        Planes { w, h, px }
    }

    /// Gives every texel with alpha 0 or less the alpha-weighted colour of the texels with alpha within `r` of it
    /// (a square, edges not wrapped), all read from the picture as it was; texels with none around keep theirs.
    pub fn dilate(&mut self, r: usize) {
        let mut fills = Vec::new();
        for y in 0..self.h {
            for x in 0..self.w {
                if self.px[y * self.w + x][3] > 0.0 {
                    continue;
                }
                let (mut sum, mut c) = (0.0f32, [0.0f32; 3]);
                for ny in y.saturating_sub(r)..(y + r + 1).min(self.h) {
                    for nx in x.saturating_sub(r)..(x + r + 1).min(self.w) {
                        let p = self.px[ny * self.w + nx];
                        if p[3] > 0.0 {
                            sum += p[3];
                            for (v, i) in c.iter_mut().zip(0..3) {
                                *v += p[3] * p[i];
                            }
                        }
                    }
                }
                if sum > 0.0 {
                    let inv = 1.0 / sum;
                    fills.push((y * self.w + x, c.map(|v| v * inv)));
                }
            }
        }
        for (i, c) in fills {
            self.px[i][..3].copy_from_slice(&c);
        }
    }

    /// The share of alpha-tested samples, as the compiler's coverage filter counts it: every texel's alpha times
    /// `scale`, clamped to 0..1, then 16 bilinear samples inside each cell of 2x2 neighbours, counted when at least
    /// 0.5. A picture with a side of 1 has no cell and gives 0 / 0.
    pub fn coverage(&self, scale: f32) -> f32 {
        let a = |x: usize, y: usize| (scale * self.px[y * self.w + x][3]).clamp(0.0, 1.0);
        let mut count = 0u64;
        for y in 0..self.h.saturating_sub(1) {
            for x in 0..self.w - 1 {
                let (p10, p11, p00, p01) = (a(x + 1, y), a(x + 1, y + 1), a(x, y), a(x, y + 1));
                for t in COVERAGE_TAPS.as_chunks::<4>().0 {
                    let t = t.map(f32::from_bits);
                    let v = ((p11 * t[1] + p10 * t[0]) + p00 * t[2]) + p01 * t[3];
                    count += u64::from(v >= 0.5);
                }
            }
        }
        let cells = 16 * (self.w as u64 - 1) * (self.h as u64).saturating_sub(1);
        count as f32 / cells as f32
    }

    /// The next `PreserveCoverage` mip of a power-of-two picture's alpha: the box mip, its alpha then scaled (by a
    /// bisection between 0 and 8, to a step of 0.01) until its coverage reaches `target`, the coverage of the top
    /// mip, and clamped to 0..1; a texel whose 3x3 neighbourhood (read as it is rewritten) lies all on one side of
    /// 0.5 takes back its box alpha. Colour stays the box mean; no target above 0, or a 1x1 mip, stays the box mip.
    pub fn quarter_preserving(&self, target: f32) -> Planes {
        let boxed = self.quarter();
        if target <= 0.0 || (boxed.w == 1 && boxed.h == 1) {
            return boxed;
        }
        let (mut lo, mut hi) = (0.0f32, 8.0f32);
        loop {
            let mid = (hi + lo) * 0.5;
            if target > boxed.coverage(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
            if hi - lo <= 0.01 {
                break;
            }
        }
        let scale = (hi + lo) * 0.5;
        let mut out = boxed.clone();
        for p in &mut out.px {
            p[3] = (p[3] * scale).clamp(0.0, 1.0);
        }
        let (w, h) = (out.w, out.h);
        for y in 0..h {
            for x in 0..w {
                let (mut high, mut low) = (true, true);
                for ny in y.saturating_sub(1)..(y + 2).min(h) {
                    for nx in x.saturating_sub(1)..(x + 2).min(w) {
                        let v = out.px[ny * w + nx][3];
                        high &= v >= 0.5;
                        low &= v < 0.5;
                    }
                }
                if high || low {
                    out.px[y * w + x][3] = boxed.px[y * w + x][3];
                }
            }
        }
        out
    }
}

/// The coverage filter's 16 sample points in a cell, as the bits of their bilinear weights of the texels at
/// (x+1, y), (x+1, y+1), (x, y) and (x, y+1).
const COVERAGE_TAPS: [u32; 64] = [
    0x3d80_0000,
    0x3e40_0000,
    0x3e40_0000,
    0x3f10_0000,
    0x3f10_0000,
    0x3e40_0000,
    0x3e40_0000,
    0x3d80_0000,
    0x3c80_0000,
    0x3de0_0000,
    0x3de0_0000,
    0x3f44_0000,
    0x3ec8_0000,
    0x3e70_0000,
    0x3e70_0000,
    0x3e10_0000,
    0x3e10_0000,
    0x3e70_0000,
    0x3e70_0000,
    0x3ec8_0000,
    0x3f44_0000,
    0x3de0_0000,
    0x3de0_0000,
    0x3c80_0000,
    0x3b80_0000,
    0x3d70_000d,
    0x3d70_000d,
    0x3f60_fffc,
    0x3ea1_fff8,
    0x3e7c_0011,
    0x3e7c_0011,
    0x3e43_ffef,
    0x3dc8_0007,
    0x3e5c_0011,
    0x3e5c_0011,
    0x3ef1_fff8,
    0x3f28_fffc,
    0x3e1c_0011,
    0x3e1c_0011,
    0x3d10_000d,
    0x3d10_000d,
    0x3e1c_0011,
    0x3e1c_0011,
    0x3f28_fffc,
    0x3ef1_fff8,
    0x3e5c_0011,
    0x3e5c_0011,
    0x3dc8_0007,
    0x3e43_ffef,
    0x3e7c_0011,
    0x3e7c_0011,
    0x3ea1_fff8,
    0x3f60_fffc,
    0x3d70_000d,
    0x3d70_000d,
    0x3b80_0000,
    0x3a80_0004,
    0x3cf7_ffec,
    0x3cf7_ffec,
    0x3f70_4007,
    0x3e90_800f,
    0x3e7e_ffe3,
    0x3e7e_ffe3,
    0x3e61_001d,
];

/// `(int)(clamp(v, 0, 1) * 255 + 0.5)`, as the compiler writes 8-bit pixels.
pub(crate) fn to_byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

pub(crate) fn srgb_to_linear(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v > 0.04045 {
        ((v + 0.055) / 1.055).powf(2.4)
    } else {
        v / 12.92
    }
}

pub(crate) fn linear_to_srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v > 0.003_130_8 {
        v.powf(1.0 / 2.4) * 1.055 - 0.055
    } else {
        v * 12.92
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(w: usize, h: usize, v: &[u8]) -> Planes {
        let rgba: Vec<u8> = v.iter().flat_map(|&g| [g, g, g, 255]).collect();
        Planes::from_rgba8(&rgba, w, h, false)
    }

    #[test]
    fn every_byte_comes_back_through_the_floats() {
        for k in 0..=255u8 {
            assert_eq!(grey(1, 1, &[k]).to_rgba8()[0], k);
            assert_eq!(to_byte(linear_to_srgb(srgb_to_linear(f32::from(k) / 255.0))), k);
        }
    }

    #[test]
    fn even_sizes_take_the_2x2_mean() {
        let m = grey(2, 2, &[10, 20, 30, 41]).quarter();
        assert_eq!((m.w, m.h, m.to_rgba8()[0]), (1, 1, 25));
    }

    #[test]
    fn odd_sizes_take_three_taps_with_the_compilers_weights() {
        // 3x3: weights 1/3 each over columns and rows 0, 1, 2.
        let m = grey(3, 3, &[0, 255, 0].repeat(3)).quarter();
        assert_eq!(m.to_rgba8()[0], 85);
        // 5x3: the first pixel weighs columns 0, 1, 2 by 2/5, 2/5, 1/5.
        let m = grey(5, 3, &[100, 200, 50, 0, 0].repeat(3)).quarter();
        assert_eq!((m.w, m.h, m.to_rgba8()[0]), (2, 1, 130));
        // 3x2: the even axis is weighted 1/2, 1/2, 1/2 too, so a flat 100 comes out at 150.
        let m = grey(3, 2, &[100; 6]).quarter();
        assert_eq!(m.to_rgba8()[0], 150);
    }

    #[test]
    fn a_side_of_one_takes_the_2x2_mean() {
        let m = grey(1, 2, &[100, 201]).quarter();
        assert_eq!((m.w, m.h, m.to_rgba8()[0]), (1, 1, 151));
        // 3x1 is odd but does not halve to 1x0, so it is the clamped 2x2 mean of columns 0 and 1.
        assert_eq!(grey(3, 1, &[0, 255, 0]).quarter().to_rgba8()[0], 128);
    }

    #[test]
    fn the_mean_sums_columns_in_four_lanes() {
        let p = grey(5, 1, &[255, 0, 0, 0, 255]);
        assert_eq!(p.mean()[0], 2.0 / 5.0);
        assert_eq!(p.mean()[3], 1.0);
    }

    #[test]
    fn the_32x32_resample_clamps_or_wraps_its_edges() {
        // 16x1, the last pixel white: the first column samples left of pixel 0, which clamps to pixel 0 or wraps
        // to a quarter of the last pixel.
        let row: Vec<u8> = (0..16).map(|x| if x == 15 { 255 } else { 0 }).collect();
        let p = grey(16, 1, &row);
        assert_eq!(p.resize32(true).to_rgba8()[0], 0);
        assert_eq!(p.resize32(false).to_rgba8()[0], 64);
        assert_eq!(p.resize32(true).px.len(), 1024);
    }

    fn alpha(w: usize, h: usize, a: &[f32]) -> Planes {
        Planes { w, h, px: a.iter().map(|&v| [0.0, 0.0, 0.0, v]).collect() }
    }

    #[test]
    fn alpha_weighted_mips_weigh_the_colour_by_alpha() {
        // One opaque red texel and three clear blue ones: the colour is red, the alpha the mean.
        let p = Planes { w: 2, h: 2, px: vec![[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
        assert_eq!(p.quarter_alpha_weighted().px, vec![[1.0, 0.0, 0.0, 0.25]]);
        // Alpha 0.5 and 0.25 weigh 2 to 1.
        let p = Planes { w: 2, h: 1, px: vec![[0.9, 0.0, 0.0, 0.5], [0.3, 0.0, 0.0, 0.25]] };
        let m = p.quarter_alpha_weighted();
        assert_eq!((m.w, m.h), (1, 1));
        assert_eq!(m.px[0][0], (((0.9f32 * 0.5 + 0.3 * 0.25) + 0.9 * 0.5) + 0.3 * 0.25) * (1.0 / 1.5));
        assert_eq!(m.px[0][3], 1.5 * 0.25);
        // No alpha at all: the plain mean and alpha 0.
        let p = Planes { w: 2, h: 2, px: vec![[0.1, 0.0, 0.0, 0.0], [0.2, 0.0, 0.0, 0.0], [0.4, 0.0, 0.0, 0.0], [0.8, 0.0, 0.0, 0.0]] };
        assert_eq!(p.quarter_alpha_weighted().px, vec![[((0.1f32 + 0.2) + 0.4 + 0.8) * 0.25, 0.0, 0.0, 0.0]]);
    }

    #[test]
    fn each_texel_of_a_cell_weighs_its_own_colour_by_its_own_alpha() {
        // Red, green, blue and grey with alpha 0.1 to 0.4 (sum 1): each tap shows in its own channel.
        let p = Planes { w: 2, h: 2, px: vec![[1.0, 0.0, 0.0, 0.1], [0.0, 1.0, 0.0, 0.2], [0.0, 0.0, 1.0, 0.3], [0.5, 0.5, 0.5, 0.4]] };
        let m = p.quarter_alpha_weighted().px[0];
        for (got, want) in m.iter().zip([0.3, 0.4, 0.5, 0.25]) {
            assert!((got - want).abs() < 1e-6, "{m:?}");
        }
    }

    #[test]
    fn the_coverage_search_reaches_scales_above_four() {
        // Left half at 0.1: coverage needs a scale near 7, past 4, or every texel falls under half and is given back.
        let top = alpha(4, 4, &[0.1, 0.1, 0.0, 0.0].repeat(4));
        let target = top.quarter().coverage(7.0);
        assert!(target > 0.0);
        let m = top.quarter_preserving(target);
        assert!(m.px[0][3] > 0.6 && m.px[2][3] > 0.6, "{:?}", m.px);
        assert_eq!((m.px[1][3], m.px[3][3]), (0.0, 0.0));
    }

    #[test]
    fn clear_texels_take_the_colour_of_texels_with_alpha_within_two() {
        // 6x1: red opaque, green half alpha, then four clear texels.
        let mut p = Planes {
            w: 6,
            h: 1,
            px: vec![[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.5], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
        };
        p.dilate(2);
        let third = 1.0 / 1.5f32;
        assert_eq!(p.px[2], [1.0 * third, 0.5 * third, 0.0, 0.0]);
        assert_eq!(p.px[3], [0.0, 0.5 * (1.0 / 0.5), 0.0, 0.0]);
        // Three away from any alpha, and texels with alpha, stay as they were.
        assert_eq!(p.px[4], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(p.px[..2], [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.5]]);
    }

    #[test]
    fn coverage_counts_sixteen_bilinear_samples_a_cell_at_half() {
        assert_eq!(alpha(2, 2, &[1.0; 4]).coverage(1.0), 1.0);
        assert_eq!(alpha(2, 2, &[0.0; 4]).coverage(1.0), 0.0);
        // The left column alone: 8 of the compiler's 16 samples reach 0.5.
        assert_eq!(alpha(2, 2, &[1.0, 0.0, 1.0, 0.0]).coverage(1.0), 0.5);
        // The top left texel alone reaches 0.5 nowhere, and scaled values are clamped to 1 first.
        assert_eq!(alpha(2, 2, &[1.0, 0.0, 0.0, 0.0]).coverage(8.0), 0.0);
        assert_eq!(alpha(2, 2, &[0.2, 0.0, 0.2, 0.0]).coverage(5.0), 0.5);
        // A side of 1 has no cell: 0 / 0.
        assert!(alpha(2, 1, &[1.0, 1.0]).coverage(1.0).is_nan());
    }

    #[test]
    fn preserved_coverage_rescales_alpha_where_its_neighbourhood_crosses_half() {
        // Box gives 0.5 everywhere; no scale below 1 reaches half, so the search ends at 0.99609375. The first texel,
        // its neighbourhood all under half, takes back 0.5, which then puts every other neighbourhood across half.
        let cols = alpha(4, 4, &[1.0, 0.0, 1.0, 0.0].repeat(4));
        let m = cols.quarter_preserving(cols.coverage(1.0));
        let s = 0.5 * 0.996_093_75f32;
        assert_eq!(m.px.iter().map(|p| p[3]).collect::<Vec<_>>(), [0.5, s, s, s]);
        // A bright corner: box loses coverage, the scaled mip keeps the share of the top mip within the search's step.
        let mut a = vec![0.0f32; 64];
        for (i, v) in a.iter_mut().enumerate() {
            let (x, y) = (i % 8, i / 8);
            *v = if x < 3 && y < 3 {
                1.0
            } else if x < 5 && y < 5 {
                0.3
            } else {
                0.0
            };
        }
        let top = alpha(8, 8, &a);
        let target = top.coverage(1.0);
        let boxed = top.quarter();
        let kept = top.quarter_preserving(target);
        assert!((kept.coverage(1.0) - target).abs() < (boxed.coverage(1.0) - target).abs(), "{} {} {}", kept.coverage(1.0), boxed.coverage(1.0), target);
        // Texels far from the edge keep their box value; colour is untouched.
        assert_eq!(kept.px[15], boxed.px[15]);
        assert!(kept.px.iter().zip(&boxed.px).all(|(k, b)| k[..3] == b[..3]));
        // No coverage to keep, or a 1x1 mip: plain box.
        assert_eq!(alpha(2, 2, &[0.2; 4]).quarter_preserving(0.0).px, alpha(2, 2, &[0.2; 4]).quarter().px);
    }
}
