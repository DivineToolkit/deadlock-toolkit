// Places new particles on a spiral about a control point, the next one a fixed angle further round, and sizes them.
use s2_particle_sim::op::prelude::*;
use std::f32::consts::PI;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_CreatePhyllotaxis", list: List::Initializers, engine: &[0x12_8D30, 0x36_49C0], notes: &[], build };

const TURN: f32 = 6.283_185_5;

#[derive(Clone, Copy)]
struct Spiral {
    point: i32,
    scale_point: i32,
    component: i32,
    center: f32,
    per_point: f32,
    per_point_to: f32,
    angle: f32,
    size: f32,
    radius_bias: f32,
    least_radius: f32,
    distance_bias: f32,
    local: bool,
    continuous: bool,
    keep_radius: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::initializer(Spiral {
        point: b.int("m_nControlPointNumber")?,
        scale_point: b.int("m_nScaleCP")?,
        component: b.int("m_nComponent")?,
        center: b.float("m_fRadCentCore")?,
        per_point: b.float("m_fRadPerPoint")?,
        per_point_to: b.float("m_fRadPerPointTo")?,
        angle: b.float("m_fpointAngle")?,
        size: b.float("m_fsizeOverall")?,
        radius_bias: b.float("m_fRadBias")?,
        least_radius: b.float("m_fMinRad")?,
        distance_bias: b.float("m_fDistBias")?,
        local: b.bool("m_bUseLocalCoords")?,
        continuous: b.bool("m_bUseWithContEmit")?,
        keep_radius: b.bool("m_bUseOrigRadius")?,
    }))
}

// `3649C0`
fn biased(v: f32, bias: f32) -> f32 {
    let v = math::saturate(v);
    let bias = if bias >= f32::MIN_POSITIVE { bias.min(1.0) } else { f32::MIN_POSITIVE };
    v / ((1.0 / bias - 2.0) * (1.0 - v) + 1.0)
}

impl Spiral {
    /// Where the `i`th of `total` particles lies on the spiral, and its radius; `scale` is what the scale point says.
    fn place(&self, i: i32, total: i32, scale: Option<f32>) -> (Vec3, f32) {
        let (number, total) = (i as f32, total as f32);
        let (factor, size) = match scale {
            Some(s) => (math::saturate((s - 100.0) / 400.0) * 4.0 + 1.0, s),
            None => (1.0, 1.0),
        };
        let part = number / total.max(1.0);
        let (distance, radius) = if self.size != -1.0 && !self.continuous {
            let pull = if self.radius_bias == 0.5 { 1.0 } else { biased(part, self.radius_bias) };
            let radius = if self.per_point_to == -1.0 {
                (number * TURN * pull * 0.1).sqrt() * factor * self.per_point.abs() + self.least_radius
            } else {
                let to = self.per_point_to.abs();
                let base = (to - self.least_radius) * (pull * number) / total + self.least_radius;
                base * factor * self.per_point.abs()
            };
            (biased(part.sqrt(), self.distance_bias) * (self.size.abs() * size) + self.center, radius)
        } else {
            (number, (number * TURN).sqrt())
        };
        let angle = number * self.angle / 180.0 * PI;
        ([angle.cos() * distance, angle.sin() * distance, 0.0], radius)
    }
}

impl Initializer for Spiral {
    /// The particles placed so far.
    type State = i32;

    fn access(&self) -> Access {
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::RADIUS.set();
        Access { reads: Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    // The class has no slot 21.
    fn restart(&self, _: &mut i32, _: &mut StepCx) {}

    fn run(&self, placed: &mut i32, cx: &mut StepCx, new: Range<usize>) {
        if self.per_point == 0.0 || self.per_point_to == 0.0 {
            return;
        }
        let point = cx.points.get(usize::try_from(self.point).unwrap_or(0));
        let scale = (self.scale_point != -1 && self.component != -1).then(|| {
            let at = usize::try_from(self.scale_point).map(|n| cx.points.get(n).position).unwrap_or_default();
            usize::try_from(self.component).ok().and_then(|k| at.get(k).copied()).unwrap_or(0.0)
        });
        let total = placed.wrapping_add(i32::try_from(new.len()).unwrap_or(i32::MAX));
        let rows = std::array::from_fn(|k| [point.forward[k], point.left[k], point.up[k]]);
        for i in new {
            let (mut at, mut radius) = self.place(*placed, total, scale);
            if self.local {
                at = math::turn(&rows, at);
            }
            let at = math::add(point.position, at);
            cx.particles.set_vector(Attribute::POSITION, i, at);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, at);
            if self.keep_radius {
                radius *= cx.particles.float(Attribute::RADIUS, i);
            }
            cx.particles.set(Attribute::RADIUS, i, Cell::Float(radius));
            *placed = placed.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spiral() -> Spiral {
        Spiral {
            point: 0,
            scale_point: -1,
            component: -1,
            center: 2.0,
            per_point: -0.5,
            per_point_to: 9.0,
            angle: 90.0,
            size: -10.0,
            radius_bias: 0.5,
            least_radius: 1.0,
            distance_bias: 0.5,
            local: false,
            continuous: false,
            keep_radius: false,
        }
    }

    fn close(a: (Vec3, f32), at: Vec3, radius: f32) {
        assert!(a.0.iter().zip(at).all(|(a, b)| (a - b).abs() < 1e-3) && (a.1 - radius).abs() < 1e-5, "{a:?}");
    }

    // 129164 to 129231: a quarter of the way through, the distance is half the size past the core.
    #[test]
    fn the_distance_grows_with_the_root_of_the_number() {
        close(spiral().place(1, 4, None), [0.0, 7.0, 0.0], 1.5);
        close(spiral().place(0, 4, None), [2.0, 0.0, 0.0], 0.5);
    }

    #[test]
    fn a_scale_point_widens_both() {
        // 300 gives (300 - 100) / 400 * 4 + 1 = 3 for the radius and 300 times the size.
        close(spiral().place(1, 4, Some(300.0)), [0.0, 1502.0, 0.0], 4.5);
    }

    #[test]
    fn without_a_size_the_number_is_the_distance() {
        close(Spiral { size: -1.0, ..spiral() }.place(2, 4, None), [-2.0, 0.0, 0.0], (2.0 * TURN).sqrt());
    }
}
