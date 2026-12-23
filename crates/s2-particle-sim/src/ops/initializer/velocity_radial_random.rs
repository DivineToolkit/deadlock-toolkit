// Throws each new particle away from a centre: a control point, or a place of its own.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_VelocityRadialRandom", list: List::Initializers, engine: &[0x141AD0, 0x141A70, 0x367350, 0xC23E0], notes: &[], build };

struct Radial {
    /// The centre and the way the speed scale is turned, when every particle has its own.
    own: Option<[VectorValue; 2]>,
    point: usize,
    speed: [FloatValue; 2],
    /// The speed's factors on a frame's axes, when any is not 1.
    scale: Option<Vec3>,
    ignore_dt: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let own = b.bool("m_bPerParticleCenter")?;
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let own_values = [b.vector_input("m_vecPosition")?, b.vector_input("m_vecFwd")?];
    let speed = [b.float_input("m_fSpeedMin")?, b.float_input("m_fSpeedMax")?];
    let scale = b.vector("m_vecLocalCoordinateSystemSpeedScale")?;
    let ignore_dt = b.bool("m_bIgnoreDelta")?;
    let scale = (scale != [1.0; 3]).then_some(scale);
    Ok(Built::initializer(Radial { own: own.then_some(own_values), point, speed, scale, ignore_dt }))
}

/// A vector on the axes `forward`, `left` and `up`.
fn on_axes([forward, left, up]: [Vec3; 3], v: Vec3) -> Vec3 {
    math::turn(&std::array::from_fn(|k| [forward[k], left[k], up[k]]), v)
}

/// The axes that go with a forward direction and the world's up (`367350`).
fn frame(forward: Vec3) -> [Vec3; 3] {
    const UP: Vec3 = [0.0, 0.0, 1.0];
    let side = math::cross(UP, forward);
    let [x, y, z] = side;
    let left = if ((y * y + z * z) + x * x).sqrt() < f32::EPSILON { math::basis(UP).0 } else { math::unit(side) };
    [forward, left, math::unit(math::cross(forward, left))]
}

impl Initializer for Radial {
    type State = ();

    fn access(&self) -> Access {
        let reads = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::CREATION_TIME.set();
        Access { reads, writes: Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let [min, max] = self.speed.each_ref().map(|v| v.reader(cx));
        let mut own = self.own.as_ref().map(|v| v.each_ref().map(|v| v.reader(cx)));
        for i in new {
            let at = cx.particles.vector(Attribute::POSITION, i);
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let velocity = if let Some([centre, forward]) = &mut own {
                let centre = centre.at(cx, i);
                let forward = forward.at(cx, i);
                let out = math::unit(math::sub(at, centre));
                self.scale.map_or(out, |s| math::mul(out, on_axes(frame(forward), s)))
            } else {
                let p = cx.points.born_at_frame(self.point, &cx.time, born);
                let out = math::unit(math::sub(at, p.position));
                self.scale.map_or(out, |s| math::mul(out, on_axes([p.forward, p.left, p.up], s)))
            };
            let (min, max) = (min.at(cx, i), max.at(cx, i));
            let speed = (max - min) * cx.random.query() + min;
            let mut velocity = math::scale(velocity, speed);
            if !self.ignore_dt {
                velocity = math::scale(velocity, cx.time.previous_dt);
            }
            let previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::sub(previous, velocity));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 367350: forward, then what is across the world's up, then what completes them.
    #[test]
    fn a_forward_direction_gets_its_axes() {
        assert_eq!(frame([1.0, 0.0, 0.0]), [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        assert_eq!(frame([0.0, 2.0, 0.0]), [[0.0, 2.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
    }

    // 3673E7: straight up or down has no side, so the left is that of up itself.
    #[test]
    fn a_vertical_forward_keeps_a_left() {
        assert_eq!(frame([0.0, 0.0, 1.0]), [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]]);
    }

    // 180142B8E: the factors are summed over the axes, each component of its own.
    #[test]
    fn the_scale_is_turned_by_the_axes() {
        let axes = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        assert_eq!(on_axes(axes, [2.0, 3.0, 4.0]), [-3.0, 2.0, 4.0]);
    }
}
