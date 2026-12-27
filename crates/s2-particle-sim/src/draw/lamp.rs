use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::hash::Hash;

use super::DrawCx;
use crate::attribute::Attribute;
use crate::math::Vec3;
use crate::store::Particles;

/// What a light with a share in fog lacks (`2F9650`, `2F6A80`).
pub const IN_FOG: &str = "it brightens the air in the map's fog and nothing else";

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

/// The range, cut where the light is down to a thousandth (`37F930`).
pub fn reach([r, g, b]: Vec3, near: f32, linearity: f32, square: f32, range: f32) -> f32 {
    let seen = near * g * 0.7152 + near * r * 0.2126 + near * b * 0.0722;
    let mut far = 0.0;
    if seen > 0.0 {
        let share = 0.001 / seen;
        let (a, b) = (share * square, share * linearity);
        let c = -1.0;
        far = if a == 0.0 {
            -c / b
        } else {
            let root = (b * b - a * 4.0 * c).sqrt();
            ((root - b) / (a + a)).max((-b - root) / (a + a))
        }
        .max(0.0);
    }
    if range > 0.0 {
        far.min(range)
    } else {
        far
    }
}

/// Which particles have a light, when a renderer may only have so many. A particle keeps its light while it lives.
#[derive(Debug, Clone, Default)]
pub struct LightSlots<Id = i32> {
    most: usize,
    /// By the particles' ids. Which of the engine's slots one has is seen nowhere.
    held: HashMap<Id, Slot>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Slot {
    lit: bool,
    used: bool,
}

impl<Id: Eq + Hash> LightSlots<Id> {
    /// They are never fewer again (`2F6390`).
    pub fn grow(&mut self, n: usize) {
        self.most = self.most.max(n);
    }

    fn give(&mut self, wanted: impl Iterator<Item = (Id, usize)>, shines: impl Fn(usize) -> bool) {
        self.held.values_mut().for_each(|s| s.used = false);
        for (id, i) in wanted {
            let room = self.held.len() < self.most;
            let slot = match self.held.entry(id) {
                Entry::Occupied(slot) => slot.into_mut(),
                Entry::Vacant(free) if room => free.insert(Slot::default()),
                Entry::Vacant(_) => continue,
            };
            if shines(i) {
                *slot = Slot { lit: true, used: true };
            }
        }
        self.held.retain(|_, s| s.used || !s.lit);
    }

    /// Whether the particle with this id has a light.
    pub fn has(&self, id: Id) -> bool {
        self.held.contains_key(&id)
    }
}

impl LightSlots {
    /// Gives the wanted particles their lights in this order; `shines` says whether one has any light to give. A slot whose particle
    /// never shone is not given back: the engine only takes back lights (`2F6970`).
    pub fn assign(&mut self, cx: &DrawCx<'_>, wanted: impl Iterator<Item = usize>, shines: impl Fn(usize) -> bool) {
        let p = cx.particles();
        self.give(wanted.map(|i| (p.int(Attribute::ID, i), i)), shines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local!(static COMPARED: Cell<usize> = const { Cell::new(0) });

    #[derive(Default)]
    struct Counted(usize);

    impl Hash for Counted {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.0.hash(state);
        }
    }

    impl Eq for Counted {}

    impl PartialEq for Counted {
        fn eq(&self, other: &Self) -> bool {
            COMPARED.set(COMPARED.get() + 1);
            self.0 == other.0
        }
    }

    #[test]
    fn a_light_is_found_without_a_search() {
        const MANY: usize = 20_000;
        let mut slots = LightSlots::<Counted>::default();
        slots.grow(MANY);
        for step in 0..4 {
            slots.give((step..step + MANY).map(|i| (Counted(i), i)), |_| true);
            assert!((step..MANY).all(|i| slots.has(Counted(i))));
        }
        // Few for each question, where a search would take thousands.
        assert!(COMPARED.get() < 8 * MANY * 4, "{}", COMPARED.get());
    }

    #[test]
    fn bytes_become_linear_as_in_the_engine() {
        let bits = [0, 1, 10, 11, 128, 254, 255].map(|b| linear(b).to_bits());
        assert_eq!(bits, [0.0_f32, 0.000303527, 0.00303527, 0.0033465356, 0.21586053, 0.9911022, 1.0].map(f32::to_bits));
    }
}
