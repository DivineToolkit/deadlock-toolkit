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

    /// The picture resampled to 32x32: each pixel sampled bilinearly at its centre (in steps of the old size over
    /// 32); the edges clamped when `clamp`, else wrapped round.
    pub fn resize32(&self, clamp: bool) -> Planes {
        if (self.w, self.h) == (32, 32) {
            return self.clone();
        }
        let (sx, sy) = (self.w as f32 / 32.0, self.h as f32 / 32.0);
        let mut px = Vec::with_capacity(1024);
        let mut v = sy * 0.5;
        for _ in 0..32 {
            let mut u = sx * 0.5;
            for _ in 0..32 {
                px.push(std::array::from_fn(|c| self.sample(c, u, v, clamp)));
                u += sx;
            }
            v += sy;
        }
        Planes { w: 32, h: 32, px }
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
}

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
}
