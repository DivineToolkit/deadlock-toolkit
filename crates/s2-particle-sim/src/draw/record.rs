use crate::attribute::Attribute;
use crate::draw::{put, DrawCx};
use crate::math::{saturate, truncate, Vec3};

/// Bytes of one encoded record.
pub const RECORD_LEN: usize = 76;

/// One sprite, in the layout of the engine's instance buffer (`2D4710`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct SpriteRecord {
    /// A number in 0 to 1 that stays with the particle.
    pub random: f32,
    pub extra1: f32,
    /// Seconds since its birth, whatever [`Animation`](super::Animation) is: the caller applies the animation type.
    pub age: f32,
    pub extra2: f32,
    /// Whole numbers as the effect has them. The game puts what its sheet has at that number here:
    /// [`SpriteBatch::map_sequences`](super::SpriteBatch::map_sequences).
    pub sequence: f32,
    pub sequence1: f32,
    /// sRGB red, green, blue and linear alpha.
    pub color: [u8; 4],
    pub position: Vec3,
    /// Radians.
    pub roll: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// Half the size of the quad.
    pub radius: f32,
    /// The particle's for the two orientations that use it, otherwise 1, 1, 1.
    pub normal: Vec3,
}

impl SpriteRecord {
    /// Little-endian, `RECORD_LEN` bytes: random 0, extra1 4, age 8, extra2 12, sequence 16, sequence1 20, zero 24,
    /// colour 32, position 36, roll 48, yaw 52, pitch 56, radius 60, normal 64.
    pub fn write(&self, out: &mut Vec<u8>) {
        put(out, &[self.random, self.extra1, self.age, self.extra2, self.sequence, self.sequence1]);
        out.extend([0; 8]);
        out.extend(self.color);
        put(out, &self.position);
        put(out, &[self.roll, self.yaw, self.pitch, self.radius]);
        put(out, &self.normal);
    }
}

/// What a renderer multiplies into its records.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scales {
    pub color: Vec3,
    /// How `color` joins the particle's own.
    pub blend: i64,
    pub alpha: f32,
    pub radius: f32,
    pub roll: f32,
    /// Replaces both sequence numbers.
    pub sequence: Option<i32>,
    pub alpha2: Attribute,
    /// Whether records carry the particle's normal (`358FA0`).
    pub normal: bool,
    /// Whether they carry its yaw, otherwise 0 (`31710`).
    pub yaw: bool,
    /// What the alpha is times before it is cut to 0 to 1, and the radius too: by how much of a control point is seen.
    pub seen: [f32; 2],
}

pub(super) fn record(cx: &DrawCx<'_>, i: usize, s: &Scales) -> SpriteRecord {
    let p = cx.particles();
    let id = p.int(Attribute::ID, i);
    let [r, g, b] = tinted(cx.vector(Attribute::TINT, i).map(byte), s.blend, s.color);
    let alpha = if cx.is_born(i) { saturate(cx.float(Attribute::ALPHA, i) * cx.float(s.alpha2, i) * s.seen[0]) } else { 0.0 };
    let sequence = |a| s.sequence.map_or_else(|| whole(p.float(a, i)), |n| n as f32);
    SpriteRecord {
        random: cx.random.at(id.wrapping_add(cx.random.seed()).wrapping_add(235)),
        extra1: p.float(Attribute::EXTRA_DATA1, i),
        age: cx.age(i),
        extra2: p.float(Attribute::EXTRA_DATA2, i),
        sequence: sequence(Attribute::SEQUENCE),
        sequence1: sequence(Attribute::SEQUENCE1),
        color: [r, g, b, scaled(byte(alpha), s.alpha)],
        position: cx.vector(Attribute::POSITION, i),
        roll: cx.float(Attribute::ROTATION, i) * s.roll,
        yaw: if s.yaw { cx.float(Attribute::YAW, i) } else { 0.0 },
        pitch: cx.float(Attribute::PITCH, i),
        radius: cx.float(Attribute::RADIUS, i) * s.seen[1] * s.radius,
        normal: if s.normal { cx.vector(Attribute::NORMAL, i) } else { [1.0; 3] },
    }
}

// The engine adds 2^23 and keeps the low byte: halves round to even, and values outside 0 to 1 wrap.
fn byte(v: f32) -> u8 {
    (v * 255.0 + 8_388_608.0).to_bits() as u8
}

/// A byte of a colour times a factor.
pub fn scaled(v: u8, scale: f32) -> u8 {
    byte_of(f32::from(v) * scale)
}

/// The engine rounds, then packs to 16 and to 8 bits: what is past 32767 comes out as 0.
fn byte_of(v: f32) -> u8 {
    let wide = truncate(v.round_ties_even()).clamp(0, 0xFFFF) as u16 as i16;
    wide.clamp(0, 255) as u8
}

/// The luma of red, green and blue in a sprite's or model's own arithmetic.
const LUMA: Vec3 = [0.2125, 0.7154, 0.0721];

/// A colour in bytes under the colour scale of a renderer that blends the two (`A0810`), by the number of
/// `m_nColorBlendType`.
pub fn tinted(rgb: [u8; 3], blend: i64, scale: Vec3) -> [u8; 3] {
    let scale = scale.map(|s| match blend {
        1 | 5 => s * 2.0,
        3 | 4 | 7..=10 => s * 255.0,
        6 => 1.0 - s,
        _ => s,
    });
    let luma = scale[1] * LUMA[1] + scale[0] * LUMA[0] + scale[2] * LUMA[2];
    std::array::from_fn(|k| {
        let (v, s) = (f32::from(rgb[k]), scale[k]);
        byte_of(match blend {
            2 => v / s,
            3 => v + s,
            4 => v - s,
            6 => 255.0 - (255.0 - v) * s,
            7 => v.max(s),
            8 => v.min(s),
            9 => s,
            10 => (v + s) * 0.5,
            11 => 255.0 - v * s,
            12 => v * luma,
            _ => v * s,
        })
    })
}

fn whole(v: f32) -> f32 {
    f32::from(truncate(v.round_ties_even()).clamp(i16::MIN.into(), i16::MAX.into()) as i16)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2D4710
    #[test]
    fn colours_become_bytes_as_in_the_engine() {
        assert_eq!([0.0, 1.0, 0.5, 0.8903531, 2.5 / 255.0, 3.5 / 255.0].map(byte), [0, 255, 128, 227, 2, 4]);
        // 1.5 is 382.5, which rounds to 382 and wraps.
        assert_eq!(byte(1.5), 126);
        assert_eq!([scaled(100, 1.0), scaled(101, 0.5), scaled(103, 0.5), scaled(100, 9.0), scaled(100, -1.0)], [100, 50, 52, 255, 0]);
        assert_eq!([scaled(200, 163.0), scaled(200, 170.0), scaled(200, 1e30), scaled(0, f32::NAN)], [255, 0, 0, 0]);
    }

    #[test]
    fn the_layout_is_the_engine_s() {
        let r = SpriteRecord {
            random: 1.0,
            extra1: 2.0,
            age: 3.0,
            extra2: 4.0,
            sequence: 5.0,
            sequence1: 6.0,
            color: [7, 8, 9, 10],
            position: [11.0, 12.0, 13.0],
            roll: 14.0,
            yaw: 15.0,
            pitch: 16.0,
            radius: 17.0,
            normal: [18.0, 19.0, 20.0],
        };
        let mut b = Vec::new();
        r.write(&mut b);
        assert_eq!(b.len(), RECORD_LEN);
        let f = |at: usize| f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        assert_eq!([0, 4, 8, 12, 16, 20].map(f), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(b[24..36], [0, 0, 0, 0, 0, 0, 0, 0, 7, 8, 9, 10]);
        assert_eq!([36, 40, 44, 48, 52, 56, 60, 64, 68, 72].map(f), [11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 19.0, 20.0]);
    }

    #[test]
    fn sequence_numbers_are_whole() {
        assert_eq!([2.5, 3.5, -1.2, 1e9].map(whole), [2.0, 4.0, -1.0, 32767.0]);
    }
}
