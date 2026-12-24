// Draws particles toward the place in a hitbox that they belong to.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_MoveToHitbox",
    list: List::Operators,
    engine: &[0x1EBCC0, 0x4EB80],
    notes: &[Note::Rounding("where a hitbox is comes from a matrix in the game and is given as a rotation here")],
    build,
};

struct MoveToHitbox {
    hitboxes: HitboxInput,
    start: f32,
    end: f32,
    previous_scale: f32,
    pull: Pull,
}

/// How much of the way a particle goes in one step.
enum Pull {
    /// More the older it is, up to an age where it stops.
    Age,
    Constant(FloatValue),
    Nothing,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // Only the box round the effect uses it.
    b.ignore(&["m_transformInput"]);
    let point = b.model_input("m_modelInput")?;
    let interpolation = b.float_input("m_flInterpolation")?;
    let move_to = MoveToHitbox {
        hitboxes: b.hitboxes(point)?,
        start: b.float("m_flLifeTimeLerpStart")?,
        end: b.float("m_flLifeTimeLerpEnd")?,
        previous_scale: b.float("m_flPrevPosScale")?,
        pull: match b.choice("m_nLerpType")? {
            0 => Pull::Age,
            1 => Pull::Constant(interpolation),
            _ => Pull::Nothing,
        },
    };
    Ok(Built::operator(move_to))
}

impl Operator for MoveToHitbox {
    type State = ();

    fn access(&self) -> Access {
        let moved = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        let hitbox = Attribute::HITBOX.set() | Attribute::HITBOX_RELATIVE.set();
        Access { reads: moved | hitbox | Attribute::CREATION_TIME.set(), writes: moved, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let Some(hitboxes) = cx.hitboxes(&self.hitboxes, false).filter(Hitboxes::have_moved) else { return };
        let end = if self.end <= 0.0 { 1.0e20 } else { self.end };
        let per_age = if self.end > self.start { 1.0 / (self.end - self.start) } else { 0.0 };
        let constant = match &self.pull {
            Pull::Age => None,
            Pull::Constant(v) => Some(v.reader(cx)),
            Pull::Nothing => return,
        };
        for i in 0..cx.particles.len() {
            let Some(hitbox) = usize::try_from(cx.particles.int(Attribute::HITBOX, i)).ok().and_then(|k| hitboxes.now.get(k)) else { continue };
            let part = match &constant {
                Some(v) => strength * v.at(cx, i),
                None => {
                    let age = cx.age(i);
                    if !(end > age && age > self.start) {
                        continue;
                    }
                    ((age - self.start) * per_age) * strength
                }
            };
            let to = hitbox.at(cx.particles.vector(Attribute::HITBOX_RELATIVE, i));
            for (field, part) in [(Attribute::POSITION, part), (Attribute::PREVIOUS_POSITION, part * self.previous_scale)] {
                let from = cx.particles.vector(field, i);
                cx.particles.set_vector(field, i, std::array::from_fn(|k| (to[k] - from[k]) * part + from[k]));
            }
        }
    }
}
