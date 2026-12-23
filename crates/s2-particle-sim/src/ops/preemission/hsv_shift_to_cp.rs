// Turns a colour held by a control point into the shift from a default colour: a turn of the hue and two changes of scale.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_HSVShiftToCP", list: List::PreEmission, engine: &[0x288DB0, 0x288CE0, 0x366250, 0x360E0], notes: &[], build };

struct Shift {
    color: usize,
    /// The shift is nothing unless this point's first number is above 0.
    enable: usize,
    output: usize,
    /// The default colour as hue in degrees, saturation and value.
    base: Vec3,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut point = |field| b.int(field).map(|i| i.clamp(0, 63) as usize);
    let (color, enable, output) = (point("m_nColorCP")?, point("m_nColorGemEnableCP")?, point("m_nOutputCP")?);
    let base = hsv(b.color("m_DefaultHSVColor")?.rgb.map(|c| f32::from(c) / 255.0));
    Ok(Built::operator(Shift { color, enable, output, base }))
}

/// Hue in degrees, saturation and value (`366250`).
fn hsv([r, g, b]: Vec3) -> Vec3 {
    let pick = |a: f32, b: f32, first: bool| if first { a } else { b };
    let high = pick(r, g, r > g);
    let high = pick(high, b, high > b);
    let low = pick(r, g, r < g);
    let low = pick(low, b, low < b);
    let delta = high - low;
    let saturation = if high == 0.0 { 0.0 } else { delta / high };
    if saturation == 0.0 {
        return [0.0, saturation, high];
    }
    let hue = if r == high {
        (g - b) / delta
    } else if g == high {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    } * 60.0;
    [if 0.0 > hue { hue + 360.0 } else { hue }, saturation, high]
}

impl Shift {
    /// The hue's part of a full turn and how much the other two grew. Without a default saturation and value the hue
    /// stays.
    fn shift(&self, color: Vec3) -> Vec3 {
        let [hue, saturation, value] = hsv(color.map(|c| c * 0.003921569));
        let [base_hue, base_saturation, base_value] = self.base;
        let turn = (hue - base_hue) / 360.0;
        let turn = if 0.0 > turn { turn + 1.0 } else { turn };
        let mut held = 1.0;
        let mut over = |v: f32, base: f32| {
            if base > 0.0 {
                v / base
            } else {
                held = 0.0;
                1.0
            }
        };
        let (saturation, value) = (over(saturation, base_saturation), over(value, base_value));
        [held * turn, saturation - 1.0, value - 1.0]
    }
}

impl Operator for Shift {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let off = 0.0 >= cx.points.get(self.enable).position[0];
        let out = if off { [0.0; 3] } else { self.shift(cx.points.get(self.color).position) };
        cx.place_point(self.output, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 366250
    #[test]
    fn colours_as_hue_saturation_and_value() {
        assert_eq!(hsv([1.0, 0.0, 0.0]), [0.0, 1.0, 1.0]);
        assert_eq!(hsv([0.0, 1.0, 0.0]), [120.0, 1.0, 1.0]);
        assert_eq!(hsv([0.0, 0.0, 0.5]), [240.0, 1.0, 0.5]);
        assert_eq!(hsv([1.0, 0.0, 0.5]), [330.0, 1.0, 1.0]);
        assert_eq!(hsv([0.25; 3]), [0.0, 0.0, 0.25]);
        assert_eq!(hsv([0.0; 3]), [0.0; 3]);
    }

    // 288E8A to 288F0A
    #[test]
    fn the_shift_from_the_default() {
        let shift = Shift { color: 0, enable: 0, output: 0, base: [120.0, 0.5, 0.5] };
        // Full red: a third of a turn back, which counts forwards, and twice the saturation and value.
        let [turn, saturation, value] = shift.shift([255.0, 0.0, 0.0]);
        assert!((turn - 2.0 / 3.0).abs() < 1e-6 && (saturation - 1.0).abs() < 1e-6 && (value - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_default_without_saturation_keeps_the_hue() {
        let shift = Shift { color: 0, enable: 0, output: 0, base: [120.0, 0.0, 0.0] };
        assert_eq!(shift.shift([255.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
    }
}
