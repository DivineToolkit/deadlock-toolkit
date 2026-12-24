use super::DrawCx;
use crate::attribute::Attribute;
use crate::math::Vec3;
use crate::store::Particles;

/// A byte of an sRGB colour as linear light (the table at `45EB20`).
pub fn linear(byte: u8) -> f32 {
    let v = f32::from(byte) * (1.0 / 255.0);
    if v <= 0.04045 {
        v / 12.92
    } else {
        f64::from((v + 0.055) / 1.055).powf(f64::from(2.4_f32)) as f32
    }
}

/// The colour of a light: linear, dimmed by the strength and by the particle's alpha (`2F6A80`).
pub fn shine(rgb: [u8; 3], strength: f32, alpha: f32) -> Vec3 {
    rgb.map(|v| linear(v) * strength * alpha)
}

const DEGREES: f32 = 57.295776;

/// Where a particle with angles looks.
pub fn facing(p: &Particles, i: usize) -> Vec3 {
    let [pitch, yaw] = [Attribute::PITCH, Attribute::YAW].map(|a| p.float(a, i) * DEGREES * 0.017_453_292);
    let ((sp, cp), (sy, cy)) = (pitch.sin_cos(), yaw.sin_cos());
    [cy * cp, sy * cp, -sp]
}

/// The falloff `1 / (c + l * d + q * d * d)` of [`Falloff::New`](super::Falloff::New) as `[c, l, q]`, from the distances where the light should be
/// down to a half and to 1/256 (`380A00`, `3665A0`). A curve that would fall first is bent towards a straight line, and then all of it is scaled so
/// that the half stays: near the light it is then brighter than its colour.
pub fn falloff_curve(half: f32, zero: f32) -> [f32; 3] {
    let (y1, y2, y3) = (1.0_f32, 2.0_f32, 256.0_f32);
    let zero = if half > zero { half + half } else { zero };
    let divisor = (0.0 - half) * (0.0 - zero) * (half - zero);
    let [mut q, mut l, mut c] = [0.0, 1.0, 0.0];
    let mut bent = 0.0_f32;
    // 21 tries at most.
    while divisor != 0.0 && bent <= 1.0 {
        let y = (half * (y3 - y1) / zero + y1) * bent + (1.0 - bent) * y2;
        q = ((y - y1) * zero + (y1 - y3) * half) / divisor;
        l = ((y1 - y) * (zero * zero) + half * half * (y3 - y1)) / divisor;
        c = (y1 * zero * (half * half) + (0.0 - zero * zero * y1) * half) / divisor;
        bent += 0.05;
        if q + q + l >= 0.0 {
            break;
        }
    }
    let scale = 2.0 / ((q * half + l) * half + c);
    [c * scale, l * scale, q * scale]
}

/// Which particles have a light, when a renderer may only have so many. A particle keeps its light while it lives.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LightSlots(Vec<Slot>);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Slot {
    id: i32,
    taken: bool,
    lit: bool,
}

impl LightSlots {
    /// They are never fewer again (`2F6390`).
    pub fn grow(&mut self, n: usize) {
        if self.0.len() < n {
            self.0.resize(n, Slot::default());
        }
    }

    /// Gives the wanted particles their lights in this order; `shines` says whether one has any light to give. A slot whose particle
    /// never shone is not given back: the engine only takes back lights (`2F6970`).
    pub fn assign(&mut self, cx: &DrawCx<'_>, wanted: impl Iterator<Item = usize>, shines: impl Fn(usize) -> bool) {
        let p = cx.particles();
        let mut used = vec![false; self.0.len()];
        for i in wanted {
            let id = p.int(Attribute::ID, i);
            let Some(k) = self.0.iter().position(|s| s.taken && s.id == id).or_else(|| self.0.iter().position(|s| !s.taken)) else { continue };
            let slot = &mut self.0[k];
            slot.lit &= slot.taken;
            (slot.id, slot.taken) = (id, true);
            if shines(i) {
                (slot.lit, used[k]) = (true, true);
            }
        }
        for (slot, _) in self.0.iter_mut().zip(used).filter(|(s, used)| s.lit && !used) {
            *slot = Slot::default();
        }
    }

    pub fn has(&self, id: i32) -> bool {
        self.0.iter().any(|s| s.taken && s.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_become_linear_as_in_the_engine() {
        let bits = [0, 1, 10, 11, 128, 254, 255].map(|b| linear(b).to_bits());
        assert_eq!(bits, [0.0_f32, 0.000303527, 0.00303527, 0.0033465356, 0.21586053, 0.9911022, 1.0].map(f32::to_bits));
    }
}
