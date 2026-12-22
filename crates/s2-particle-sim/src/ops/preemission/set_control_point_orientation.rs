// Turns a control point, in the world or relative to another one.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_SetControlPointOrientation",
    list: List::PreEmission,
    engine: &[0x285170, 0x285120, 0x284FB0, 0x285110, 0x35260, 0x368FA0, 0x369110],
    notes: &[Note::Rounding("the sines and cosines of the angles are the platform's")],
    build,
};

struct Turn {
    point: usize,
    head: usize,
    angles: Vec3,
    /// The other end of the range a random turn is drawn from.
    random_to: Option<Vec3>,
    world: bool,
    once: bool,
    amount: FloatValue,
}

#[derive(Clone, Default)]
struct Turned {
    angles: Vec3,
    done: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let amount = b.float_input("m_flInterpolation")?;
    let mut point = |field| b.int(field).map(|i| i.clamp(0, 63) as usize);
    let (point, head) = (point("m_nCP")?, point("m_nHeadLocation")?);
    let other = b.vector("m_vecRotationB")?;
    Ok(Built::operator(Turn {
        point,
        head,
        angles: b.vector("m_vecRotation")?,
        random_to: b.bool("m_bRandomize")?.then_some(other),
        world: b.bool("m_bUseWorldLocation")?,
        once: b.bool("m_bSetOnce")?,
        amount,
    }))
}

impl Operator for Turn {
    type State = Turned;

    fn access(&self) -> Access {
        Access::default()
    }

    fn create(&self, random: &mut Random) -> Turned {
        let from = self.angles;
        let angles = self.random_to.map_or(from, |to| std::array::from_fn(|k| (to[k] - from[k]) * random.query() + from[k]));
        Turned { angles, done: false }
    }

    // The angles drawn at the creation stay.
    fn restart(&self, turned: &mut Turned, _cx: &mut StepCx) {
        turned.done = false;
    }

    fn run(&self, turned: &mut Turned, cx: &mut StepCx, _strength: f32) {
        if self.once && std::mem::replace(&mut turned.done, true) {
            return;
        }
        let amount = self.amount.collection(cx);
        let point = cx.points.get(self.point);
        let part = !self.once && amount != 1.0;
        let rotation = if self.world {
            let to = math::from_angles(turned.angles);
            if part {
                math::turn_towards(math::unit_rotation(point.rotation().0), to, amount)
            } else {
                to
            }
        } else {
            // Relative to itself it does nothing at all.
            if self.head == self.point {
                return;
            }
            let (head, _) = cx.points.get(self.head).rotation();
            let still = [Some(self.angles), self.random_to].into_iter().flatten().all(|a| a == [0.0; 3]);
            if still && amount == 1.0 {
                head
            } else {
                let turn = math::from_angles(turned.angles);
                let near = (head[1] * turn[1] + head[0] * turn[0]) + (head[3] * turn[3] + head[2] * turn[2]);
                let to = math::product(head, if near.is_sign_negative() { turn.map(|c| -c) } else { turn });
                if part {
                    math::turn_towards(point.rotation().0, to, amount)
                } else {
                    to
                }
            }
        };
        cx.set_point(self.point, point.turned(rotation));
    }
}
